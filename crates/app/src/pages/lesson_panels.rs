//! Lesson head rename and docked Document / Cheat sheet panel state and actions.
//! Service reads and projections live in `records::lesson_panels`; More dialogs and export live
//! in `pages::lesson_actions`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, ScrollHandle, SharedString, Subscription, Task, Window, point, px};
use gs_core::contracts::space::display_name;
use gs_services::cheat_sheets::cheat_sheet_view;

use super::lesson::LessonPage;
pub(crate) use super::lesson_state::{CitationOpened, HoveredCitation, LessonDialogKind};
use super::{Place, SpacePage};
use crate::bridge;
use crate::derive::lesson_dock::{DockPanelKind, LessonDocument, PieceBox, ProblemPlace, document_choices, open_panel, parse_source_citation, problem_place, scroll_target, shown_document};
use crate::frame::keep_later;
use crate::kit::dialog::Open;
use crate::view_state::{OpenRightFile, dock_key, workspace_key};
use gs_json::{Json, Obj};
use crate::records::lesson_panels::{LessonStatsData, SheetDeadline, SheetViewData, fetch_doc_page_png, parse_sheet_view, read_panels_snapshot};

impl EventEmitter<CitationOpened> for LessonPage {}

/// Active inline title rename state in the lesson head.
pub(crate) struct RenameState {
	pub(crate) field: Entity<InputState>,
	back_to: FocusHandle,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	_sub: Subscription,
	_save: Task<()>,
}

/// Open or leaving lesson modal dialog with single-send busy guard.
pub(crate) struct LessonDialogModal {
	pub(crate) open: Open,
	pub(crate) kind: LessonDialogKind,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	pub(super) _task: Task<()>,
}

/// Maximum rendered PDF page PNGs cached at once in the lesson Document panel.
const MAX_DOC_PAGES: usize = 24;

/// All lesson head, More menu, and docked panel state held by `LessonPage`.
pub(crate) struct LessonPanels {
	pub(crate) rename: Option<RenameState>,
	pub(crate) dialog: Option<LessonDialogModal>,
	pub(crate) stats: LessonStatsData,
	pub(crate) asked_dock: Option<DockPanelKind>,
	pub(crate) documents: Vec<LessonDocument>,
	pub(crate) list_file_id: Option<SharedString>,
	pub(crate) picked_doc_id: Option<SharedString>,
	pub(crate) doc_page: usize,
	pub(crate) doc_scroll: ScrollHandle,
	pub(crate) doc_pages: HashMap<(SharedString, usize), Arc<[u8]>>,
	doc_tasks: HashMap<(SharedString, usize), Task<()>>,
	pub(crate) sheet_deadlines: Vec<SheetDeadline>,
	pub(crate) picked_sheet_id: Option<SharedString>,
	pub(crate) sheet_view: Option<SheetViewData>,
	pub(crate) sheet_scroll: ScrollHandle,
	_docs_load: Task<()>,
	_sheet_load: Task<()>,
	pub(super) _export: Task<()>,
}

impl LessonPanels {
	pub(crate) fn new() -> Self {
		Self {
			rename: None,
			dialog: None,
			stats: LessonStatsData::default(),
			asked_dock: None,
			documents: Vec::new(),
			list_file_id: None,
			picked_doc_id: None,
			doc_page: 1,
			doc_scroll: ScrollHandle::new(),
			doc_pages: HashMap::new(),
			doc_tasks: HashMap::new(),
			sheet_deadlines: Vec::new(),
			picked_sheet_id: None,
			sheet_view: None,
			sheet_scroll: ScrollHandle::new(),
			_docs_load: Task::ready(()),
			_sheet_load: Task::ready(()),
			_export: Task::ready(()),
		}
	}

	pub(crate) fn reset(&mut self) {
		self.rename = None;
		self.dialog = None;
		self.stats = LessonStatsData::default();
		self.asked_dock = None;
		self.documents.clear();
		self.list_file_id = None;
		self.picked_doc_id = None;
		self.doc_page = 1;
		self.doc_pages.clear();
		self.doc_tasks.clear();
		self.sheet_deadlines.clear();
		self.picked_sheet_id = None;
		self.sheet_view = None;
		self._docs_load = Task::ready(());
		self._sheet_load = Task::ready(());
		self._export = Task::ready(());
	}

	/// Cancels in-flight PDF page renders when leaving the lesson.
	pub(crate) fn cancel_doc_loads(&mut self) {
		self.doc_tasks.clear();
	}

	/// Stores a rendered PDF page and evicts pages farthest from the active document page past `MAX_DOC_PAGES`.
	pub(crate) fn insert_doc_page(&mut self, key: (SharedString, usize), bytes: Arc<[u8]>) {
		self.doc_pages.insert(key, bytes);
		let active_id = self.shown_doc().map(|d| d.id.clone()).or_else(|| self.picked_doc_id.clone());
		let center = self.doc_page;
		while self.doc_pages.len() > MAX_DOC_PAGES {
			let victim = self
				.doc_pages
				.keys()
				.max_by_key(|(fid, page_num)| {
					let other_doc = usize::from(active_id.as_ref() != Some(fid));
					(other_doc, page_num.abs_diff(center), *page_num)
				})
				.cloned();
			let Some(victim) = victim else { break };
			self.doc_pages.remove(&victim);
		}
	}

	pub(crate) fn has_documents(&self) -> bool {
		!document_choices(&self.documents).is_empty()
	}

	pub(crate) fn has_sheets(&self) -> bool {
		!self.sheet_deadlines.is_empty()
	}

	pub(crate) fn active_dock(&self) -> Option<DockPanelKind> {
		open_panel(self.asked_dock, self.has_sheets(), self.has_documents())
	}

	pub(crate) fn shown_doc(&self) -> Option<&LessonDocument> {
		shown_document(&self.documents, self.picked_doc_id.as_deref())
	}

	/// The panel kept for a lesson: which panel, its deadline, its file.
	pub(crate) fn restore_dock(&mut self, kept: Option<&Json>) {
		let Some(kept) = kept else { return };
		let text = |field: &str| kept[field].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
		self.asked_dock = match kept["panel"].as_str() {
			Some("sheet") => Some(DockPanelKind::Sheet),
			Some("document") => Some(DockPanelKind::Document),
			_ => None,
		};
		(self.picked_sheet_id, self.picked_doc_id) = (text("deadlineId"), text("fileId"));
	}

	fn kept_dock(&self) -> Option<Json> {
		let mut kept = Obj::new();
		if let Some(panel) = self.asked_dock {
			kept.insert("panel", if panel == DockPanelKind::Sheet { "sheet" } else { "document" });
		}
		for (field, id) in [("deadlineId", &self.picked_sheet_id), ("fileId", &self.picked_doc_id)] {
			if let Some(id) = id {
				kept.insert(field, id.as_ref());
			}
		}
		(!kept.is_empty()).then_some(Json::Obj(kept))
	}
}

impl LessonPage {
	/// True while the inline title rename field is active in the lesson head.
	pub(crate) fn is_renaming(&self) -> bool {
		self.panels.rename.is_some()
	}

	/// Where the open problem is printed inside the lesson's documents, if known.
	pub(crate) fn open_problem_place(&self) -> Option<ProblemPlace> {
		let open = self.homework.open_problem.as_ref()?;
		let piece = open.piece.as_ref().map(|p| PieceBox {
			file_id: p.file_id.clone(),
			page: p.page as usize,
			aspect: p.aspect,
			crop: [p.crop[0] as f32, p.crop[1] as f32, p.crop[2] as f32, p.crop[3] as f32],
		});
		let list_page = open.number.as_ref().and_then(|num| self.homework.problem_list.iter().find(|item| &item.number == num).and_then(|item| item.page));
		problem_place(piece.as_ref(), list_page, self.panels.list_file_id.as_deref())
	}

	/// Enters inline title rename (from clicking the title, pressing `F2`, or picking Rename in More).
	pub(crate) fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.panels.rename.is_some() {
			return;
		}
		if self.find.is_some() {
			self.close_find(cx);
		}
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		let current = self.title.clone();
		let field = cx.new(|cx| InputState::new(window, cx).default_value(current));
		field.update(cx, |input, cx| {
			input.focus(window, cx);
			input.select_all(window, cx);
		});
		let _sub = cx.subscribe_in(&field, window, |page, _, event: &InputEvent, window, cx| match event {
			InputEvent::PressEnter { .. } => page.commit_rename(window, cx),
			InputEvent::Blur => {
				if page.panels.rename.as_ref().is_some_and(|st| st.error.is_some()) {
					page.cancel_rename(window, cx);
				} else {
					page.commit_rename(window, cx);
				}
			}
			InputEvent::Change => {
				if let Some(st) = &mut page.panels.rename
					&& st.error.take().is_some()
				{
					cx.notify();
				}
			}
			_ => {}
		});
		self.panels.rename = Some(RenameState { field, back_to, busy: false, error: None, _sub, _save: Task::ready(()) });
		cx.notify();
	}

	/// Cancels inline title rename without saving and restores keyboard focus.
	pub(crate) fn cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(state) = self.panels.rename.take() else { return };
		window.focus(&state.back_to, cx);
		cx.notify();
	}

	/// Commits the inline rename draft; empty or unchanged text closes without calling the server.
	pub(crate) fn commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(state) = &mut self.panels.rename else { return };
		if state.busy {
			return;
		}
		let next = state.field.read(cx).value().trim().to_owned();
		if next.is_empty() || next == self.title.as_ref() {
			self.cancel_rename(window, cx);
			return;
		}
		let Some(app) = self.app.clone() else {
			self.title = SharedString::from(next.clone());
			if let Some(frame) = self.frame.upgrade() {
				let title = self.title.clone();
				cx.defer(move |cx| frame.update(cx, |frame, cx| frame.set_lesson_topic(&title, cx)));
			}
			self.cancel_rename(window, cx);
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else {
			self.cancel_rename(window, cx);
			return;
		};
		state.busy = true;
		state.error = None;
		let id = chat_id.to_string();
		let back_to = state.back_to.clone();
		let window_handle = window.window_handle();
		let title_for_save = next.clone();
		let save = bridge::read(
			cx,
			"lesson-rename",
			move || app.stores.chats.rename_chat(&id, &title_for_save).map(|rec| rec["title"].str_or_empty().to_owned()),
			move |page, result, cx| match result.and_then(|r| r) {
				Ok(saved) => {
					page.title = SharedString::from(saved.clone());
					page.panels.rename = None;
					let _ = window_handle.update(cx, |_, window, cx| window.focus(&back_to, cx));
					page.feed.update(cx, |feed, cx| feed.read_lessons(cx));
					if let Some(frame) = page.frame.upgrade() {
						cx.defer(move |cx| frame.update(cx, |frame, cx| frame.set_lesson_topic(&saved, cx)));
					}
					cx.notify();
				}
				Err(why) => {
					eprintln!("[lesson] rename failed: {why}");
					if let Some(state) = &mut page.panels.rename {
						state.busy = false;
						state.error = Some(SharedString::from("Couldn't rename this lesson."));
					}
					cx.notify();
				}
			},
		);
		if let Some(state) = &mut self.panels.rename {
			state._save = save;
		}
		cx.notify();
	}

	/// Refreshes lesson stats, Document list and Cheat sheet deadlines from `gs_services`.
	pub(super) fn reload_panels(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let id = chat_id.to_string();
		self.panels._docs_load = bridge::run(
			cx,
			"lesson-panels-read",
			async move { read_panels_snapshot(&app, &id).await },
			move |page, result, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				match result {
					Ok(Some(snap)) => {
						page.panels.stats = snap.stats;
						page.panels.documents = snap.documents;
						page.panels.list_file_id = snap.list_file_id;
						page.panels.sheet_deadlines = snap.sheet_deadlines;
						if page.panels.picked_sheet_id.is_none() {
							page.panels.picked_sheet_id = snap.default_deadline_id.or_else(|| page.panels.sheet_deadlines.first().map(|d| d.id.clone()));
						}
						if page.panels.active_dock() == Some(DockPanelKind::Document) {
							page.ensure_document_pages_loaded(cx);
						}
						if page.panels.active_dock() == Some(DockPanelKind::Sheet) {
							page.reload_sheet_view(cx);
						}
						cx.notify();
					}
					Ok(None) => {}
					Err(why) => eprintln!("[lesson-panels] could not read panels for {chat_id}: {why}"),
				}
			},
		);
	}

	/// Reloads the active Cheat sheet view (called on open and on `EventKind::CheatSheetChanged`).
	pub(crate) fn reload_sheet_view(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(space_id), Some(deadline_id)) = (self.app.clone(), self.space.clone(), self.panels.picked_sheet_id.clone()) else {
			return;
		};
		let (space_str, dl_str) = (space_id.to_string(), deadline_id.to_string());
		self.panels._sheet_load = bridge::run(
			cx,
			"lesson-sheet-read",
			async move { cheat_sheet_view(&app, &space_str, &dl_str).await.map_err(|err| format!("{err:?}")) },
			move |page, result, cx| {
				if page.panels.picked_sheet_id.as_ref() != Some(&deadline_id) {
					return;
				}
				match result {
					Ok(Ok(json)) => {
						page.panels.sheet_view = Some(parse_sheet_view(&deadline_id, &json));
						cx.notify();
					}
					Ok(Err(why)) | Err(why) => {
						eprintln!("[lesson-panels] could not load cheat sheet {deadline_id}: {why}");
						if let Some(view) = &mut page.panels.sheet_view
							&& view.deadline_id == deadline_id
						{
							view.error = Some(SharedString::from("Couldn't load this cheat sheet."));
						} else {
							let name = page.panels.sheet_deadlines.iter().find(|d| d.id == deadline_id).map(|d| d.name.clone()).unwrap_or_default();
							page.panels.sheet_view = Some(SheetViewData {
								deadline_id,
								deadline_name: name,
								date: None,
								version_count: 0,
								rules: Vec::new(),
								sections: Vec::new(),
								running: false,
								error: Some(SharedString::from("Couldn't load this cheat sheet.")),
							});
						}
						cx.notify();
					}
				}
			},
		);
	}

	/// Keeps which panel this lesson shows, so it is there when the lesson opens again.
	fn keep_dock(&self, cx: &mut Context<Self>) {
		if let Some(chat_id) = &self.chat_id {
			keep_later(&self.frame, dock_key(chat_id), self.panels.kept_dock(), cx);
		}
	}

	/// Toggles the Document or Cheat sheet docked panel (opening one closes the other). On wide
	/// workspace Space chats, `Document` opens the shown PDF in the right-column `File` tab.
	pub(crate) fn toggle_dock(&mut self, kind: DockPanelKind, cx: &mut Context<Self>) {
		if self.in_wide_workspace.get()
			&& self.space.is_some()
			&& kind == DockPanelKind::Document
			&& let Some(doc) = self.panels.shown_doc().cloned()
		{
			let key = SharedString::from(workspace_key(self.space.as_deref()).to_owned());
			let page = self.panels.doc_page.max(1);
			cx.emit(CitationOpened {
				workspace_key: key,
				file: OpenRightFile { file_id: doc.id, page, opened_from_chat: true },
			});
			cx.notify();
			return;
		}
		self.panels.asked_dock = if self.panels.asked_dock == Some(kind) { None } else { Some(kind) };
		match self.panels.active_dock() {
			Some(DockPanelKind::Document) => self.ensure_document_pages_loaded(cx),
			Some(DockPanelKind::Sheet) => self.reload_sheet_view(cx),
			None => {}
		}
		self.keep_dock(cx);
		cx.notify();
	}

	/// Clears space-scoped panel selections and reloads documents/sheets when the lesson's space changes.
	pub(super) fn reset_space_panels(&mut self, cx: &mut Context<Self>) {
		self.panels.picked_sheet_id = None;
		self.panels.sheet_view = None;
		if let Some(chat_id) = self.chat_id.clone() {
			self.reload_panels(chat_id, cx);
		}
	}

	/// Closes whichever docked panel is open.
	pub(crate) fn close_dock(&mut self, cx: &mut Context<Self>) {
		if self.panels.asked_dock.take().is_some() {
			self.keep_dock(cx);
			cx.notify();
		}
	}

	/// Selects a different PDF file inside the Document panel.
	pub(crate) fn pick_document(&mut self, file_id: SharedString, cx: &mut Context<Self>) {
		self.panels.picked_doc_id = Some(file_id);
		self.panels.doc_page = 1;
		self.panels.doc_scroll.scroll_to_top_of_item(0);
		self.ensure_document_pages_loaded(cx);
		self.keep_dock(cx);
		cx.notify();
	}

	/// Selects a different deadline's cheat sheet inside the Cheat sheet panel.
	pub(crate) fn pick_sheet_deadline(&mut self, deadline_id: SharedString, cx: &mut Context<Self>) {
		self.panels.picked_sheet_id = Some(deadline_id);
		self.reload_sheet_view(cx);
		self.keep_dock(cx);
		cx.notify();
	}

	/// Matches a citation file name against `self.panels.documents` (optionally PDFs only).
	fn find_lesson_document(&self, file_name: &str, pdf_only: bool) -> Option<&LessonDocument> {
		let (want_display, want_raw) = (display_name(file_name).to_ascii_lowercase(), file_name.to_ascii_lowercase());
		let matches_name = |name: &str| {
			let lower = name.to_ascii_lowercase();
			let disp = display_name(name).to_ascii_lowercase();
			lower == want_display || lower == want_raw || disp == want_display || disp == want_raw
		};
		if pdf_only {
			document_choices(&self.panels.documents).into_iter().find(|doc| matches_name(&doc.name))
		} else {
			self.panels.documents.iter().find(|doc| matches_name(&doc.name))
		}
	}

	/// Resolves a citation label (`"Week 6 slides.pdf, p. 12"`) against the lesson's documents
	/// and space files into `(file_id, clamped_page)`.
	pub(crate) fn resolve_citation_file(&self, source: &str, cx: &App) -> Option<(SharedString, usize)> {
		let (file_name, page_num) = parse_source_citation(source)?;
		if let Some(doc) = self.find_lesson_document(&file_name, false) {
			let clamped = doc.pages.map_or(page_num.max(1), |max| page_num.min(max).max(1));
			return Some((doc.id.clone(), clamped));
		}
		let space_id = self.space.as_ref()?;
		let progress = self.feed.read(cx).data().progress.get(space_id)?.ready()?;
		let (want_display, want_raw) = (display_name(&file_name).to_ascii_lowercase(), file_name.to_ascii_lowercase());
		let file = progress.space_files.iter().find(|f| {
			let lower = f.name.to_ascii_lowercase();
			let disp = display_name(&f.name).to_ascii_lowercase();
			lower == want_display || lower == want_raw || disp == want_display || disp == want_raw
		})?;
		Some((file.id.clone(), page_num.max(1)))
	}

	/// Updates the hovered citation chip for the right-column warm-paper File viewer tether, only
	/// notifying when the hovered citation actually changes.
	pub(crate) fn hover_source(&mut self, source: Option<&str>, cx: &mut Context<Self>) {
		let next = source.map(|label| {
			let resolved = self.resolve_citation_file(label, cx);
			let page = resolved.as_ref().map(|(_, p)| *p).or_else(|| parse_source_citation(label).map(|(_, p)| p));
			let file_id = resolved.map(|(id, _)| id);
			HoveredCitation { file_id, label: SharedString::from(label.to_owned()), page }
		});
		if self.hovered_citation != next {
			self.hovered_citation = next;
			self.refresh_frame(cx);
			cx.notify();
		}
	}

	/// Routes a clicked file/slide citation chip: on wide workspace Space chats emits
	/// `CitationOpened` to open the right-column `File` tab at page `N`; on narrow windows or
	/// unspaced Home chats opens the chat's Document dock at page `N`, falling back to the owning
	/// space page if unresolved.
	pub(crate) fn open_source(&mut self, source: &str, cx: &mut Context<Self>) {
		if self.in_wide_workspace.get()
			&& self.space.is_some()
			&& let Some((file_id, page_num)) = self.resolve_citation_file(source, cx)
		{
			self.panels.picked_doc_id = Some(file_id.clone());
			self.panels.doc_page = page_num;
			let key = SharedString::from(workspace_key(self.space.as_deref()).to_owned());
			cx.emit(CitationOpened {
				workspace_key: key,
				file: OpenRightFile { file_id, page: page_num, opened_from_chat: true },
			});
			cx.notify();
			return;
		}
		if self.open_source_in_document(source, cx) {
			return;
		}
		match self.space.clone() {
			Some(space) => {
				if let Some(frame) = self.frame.upgrade() {
					cx.defer(move |cx| {
						frame.update(cx, |frame, cx| frame.go(Place::Space { id: space, page: SpacePage::Progress }, cx));
					});
				}
			}
			None => eprintln!("[lesson] {source} was pressed in a lesson with no space, whose files have no page"),
		}
	}

	/// Opens a clicked `[[...]]` source mark in the Document panel when a matching PDF exists.
	pub(crate) fn open_source_in_document(&mut self, source: &str, cx: &mut Context<Self>) -> bool {
		let Some((file_name, page_num)) = parse_source_citation(source) else { return false };
		let Some(doc) = self.find_lesson_document(&file_name, true) else {
			return false;
		};
		let (doc_id, aspect) = (doc.id.clone(), doc.aspect.unwrap_or(0.77).clamp(0.4, 2.5));
		let clamped = doc.pages.map_or(page_num.max(1), |max| page_num.min(max).max(1));
		self.panels.asked_dock = Some(DockPanelKind::Document);
		self.panels.picked_doc_id = Some(doc_id);
		self.panels.doc_page = clamped;
		let bounds = self.panels.doc_scroll.bounds();
		let room = f32::from(self.panels.doc_scroll.max_offset().y);
		if f32::from(bounds.size.width) > 40.0 && room > 0.0 {
			let page_h = (f32::from(bounds.size.width) - 24.0) / aspect;
			let page_top = (clamped.saturating_sub(1) as f32) * (page_h + 12.0);
			let target = scroll_target(page_top, page_h, None, f32::from(bounds.size.height), room);
			self.panels.doc_scroll.set_offset(point(px(0.), px(-target)));
		} else {
			self.panels.doc_scroll.scroll_to_top_of_item(clamped.saturating_sub(1));
		}
		self.ensure_document_pages_loaded(cx);
		self.keep_dock(cx);
		cx.notify();
		true
	}

	/// Updates the 1-based page counter shown in the Document panel header as the learner scrolls,
	/// and fetches nearby pages for longer PDFs.
	pub(crate) fn set_doc_page(&mut self, page_num: usize, cx: &mut Context<Self>) {
		if self.panels.doc_page != page_num {
			self.panels.doc_page = page_num;
			self.ensure_document_pages_loaded(cx);
			cx.notify();
		}
	}

	fn ensure_document_pages_loaded(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(expected_chat), Some(doc)) = (self.app.clone(), self.chat_id.clone(), self.panels.shown_doc()) else {
			return;
		};
		let Some(page_count) = doc.pages.filter(|&n| n > 0) else { return };
		let file_id = doc.id.clone();
		let center = self.panels.doc_page.clamp(1, page_count);
		let mut order: Vec<usize> = (1..=page_count).collect();
		order.sort_by_key(|&p| p.abs_diff(center));
		let window: Vec<usize> = order.into_iter().take(12).collect();
		let wanted: HashSet<(SharedString, usize)> = window.iter().map(|&p| (file_id.clone(), p)).collect();
		self.panels.doc_tasks.retain(|key, _| wanted.contains(key));
		for page_num in window {
			let key = (file_id.clone(), page_num);
			if self.panels.doc_pages.contains_key(&key) || self.panels.doc_tasks.contains_key(&key) {
				continue;
			}
			let (app, fid, expected_chat, done_key) = (app.clone(), file_id.to_string(), expected_chat.clone(), key.clone());
			let task = bridge::run(
				cx,
				"lesson-doc-page",
				async move { fetch_doc_page_png(&app, &fid, page_num).await },
				move |page, result, cx| {
					page.panels.doc_tasks.remove(&done_key);
					if page.chat_id.as_ref() != Some(&expected_chat) {
						return;
					}
					match result {
						Ok(Ok(bytes)) => {
							page.panels.insert_doc_page(done_key, bytes);
							cx.notify();
						}
						Ok(Err(why)) | Err(why) => eprintln!("[lesson-panels] could not render page {page_num} of {}: {why}", done_key.0),
					}
				},
			);
			self.panels.doc_tasks.insert(key, task);
		}
	}

	/// Test-only fixture setter for Document panel, Cheat sheet panel, and Lesson stats checks.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture_panels(
		&mut self,
		documents: Vec<LessonDocument>,
		pages: HashMap<(SharedString, usize), Arc<[u8]>>,
		sheet_deadlines: Vec<SheetDeadline>,
		sheet_view: Option<SheetViewData>,
		stats: LessonStatsData,
		cx: &mut Context<Self>,
	) {
		self.panels.documents = documents;
		self.panels.doc_pages = pages;
		self.panels.sheet_deadlines = sheet_deadlines;
		self.panels.picked_sheet_id = sheet_view.as_ref().map(|s| s.deadline_id.clone());
		self.panels.sheet_view = sheet_view;
		self.panels.stats = stats;
		cx.notify();
	}

	/// Test-only setter for inspecting the floating `rename-field` error pill state.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture_rename_error(&mut self, error: &'static str, cx: &mut Context<Self>) {
		if let Some(state) = &mut self.panels.rename {
			state.error = Some(SharedString::from(error));
			cx.notify();
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn doc_page_cache_evicts_other_files_and_farthest_pages_past_cap() {
		let mut panels = LessonPanels::new();
		panels.picked_doc_id = Some("doc-a".into());
		panels.doc_page = 15;
		panels.insert_doc_page(("doc-b".into(), 15), Arc::from(&[1u8][..]));
		for page in 1..=30 {
			panels.insert_doc_page(("doc-a".into(), page), Arc::from(&[page as u8][..]));
		}
		assert_eq!(panels.doc_pages.len(), MAX_DOC_PAGES);
		assert!(!panels.doc_pages.contains_key(&("doc-b".into(), 15)), "inactive document evicted first");
		assert!(panels.doc_pages.contains_key(&("doc-a".into(), 15)), "current page retained");
		assert!(!panels.doc_pages.contains_key(&("doc-a".into(), 1)), "distant page evicted");
	}
}
