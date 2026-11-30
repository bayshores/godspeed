//! Lesson head, More menu, dialogs and docked Document / Cheat sheet panel state and actions.
//! Service reads and projections live in `records::lesson_panels`.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, ClipboardItem, Context, Entity, FocusHandle, ScrollHandle, SharedString, Subscription, Task, Window, point, px};
use gs_base::fsx::write_atomic;
use gs_core::contracts::space::display_name;
use gs_core::session::download_slug::slugify;
use gs_core::session::session_markdown::session_markdown;
use gs_services::cheat_sheets::cheat_sheet_view;
use gs_services::spaces::move_chat_to_space;

use super::lesson::LessonPage;
use super::{Place, SpacePage};
use crate::bridge;
use crate::derive::lesson_dock::{DockPanelKind, LessonDocument, PieceBox, ProblemPlace, document_choices, open_panel, parse_source_citation, problem_place, scroll_target, shown_document};
use crate::kit::dialog::Open;
use crate::kit::files_in::{PickOptions, pick_paths};
use crate::kit::notice::NoticeSpec;
use crate::records::lesson_panels::{LessonStatsData, SheetDeadline, SheetViewData, delete_lesson_now, dismiss_problem_now, fetch_doc_page_png, parse_sheet_view, read_panels_snapshot};

/// Active inline title rename state in the lesson head.
pub(crate) struct RenameState {
	pub(crate) field: Entity<InputState>,
	back_to: FocusHandle,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	_sub: Subscription,
	_save: Task<()>,
}

/// Modal dialogs opened from the Lesson More menu.
pub(crate) enum LessonDialogKind {
	SkipQuestion,
	DiscardProblem,
	MoveSpace { picked: Option<SharedString> },
	DeleteLesson,
}

/// Open or leaving lesson modal dialog with single-send busy guard.
pub(crate) struct LessonDialogModal {
	pub(crate) open: Open,
	pub(crate) kind: LessonDialogKind,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	_task: Task<()>,
}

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
	doc_loading: HashSet<(SharedString, usize)>,
	pub(crate) sheet_deadlines: Vec<SheetDeadline>,
	pub(crate) picked_sheet_id: Option<SharedString>,
	pub(crate) sheet_view: Option<SheetViewData>,
	pub(crate) sheet_scroll: ScrollHandle,
	_docs_load: Task<()>,
	_sheet_load: Task<()>,
	_export: Task<()>,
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
			doc_loading: HashSet::new(),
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
		self.doc_loading.clear();
		self.sheet_deadlines.clear();
		self.picked_sheet_id = None;
		self.sheet_view = None;
		self._docs_load = Task::ready(());
		self._sheet_load = Task::ready(());
		self._export = Task::ready(());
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
			self.find = None;
		}
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		let current = self.title.clone();
		let field = cx.new(|cx| InputState::new(window, cx).default_value(current));
		field.update(cx, |input, cx| {
			input.focus(window, cx);
			input.select_all(window, cx);
		});
		let _sub = cx.subscribe_in(&field, window, |page, _, event: &InputEvent, window, cx| match event {
			InputEvent::PressEnter { .. } | InputEvent::Blur => page.commit_rename(window, cx),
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
				if let Ok(Some(snap)) = result {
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
				if let Ok(Ok(json)) = result {
					page.panels.sheet_view = Some(parse_sheet_view(&deadline_id, &json));
					cx.notify();
				}
			},
		);
	}

	/// Toggles the Document or Cheat sheet docked panel (opening one closes the other).
	pub(crate) fn toggle_dock(&mut self, kind: DockPanelKind, cx: &mut Context<Self>) {
		self.panels.asked_dock = if self.panels.asked_dock == Some(kind) { None } else { Some(kind) };
		match self.panels.active_dock() {
			Some(DockPanelKind::Document) => self.ensure_document_pages_loaded(cx),
			Some(DockPanelKind::Sheet) => self.reload_sheet_view(cx),
			None => {}
		}
		cx.notify();
	}

	/// Closes whichever docked panel is open.
	pub(crate) fn close_dock(&mut self, cx: &mut Context<Self>) {
		if self.panels.asked_dock.take().is_some() {
			cx.notify();
		}
	}

	/// Selects a different PDF file inside the Document panel.
	pub(crate) fn pick_document(&mut self, file_id: SharedString, cx: &mut Context<Self>) {
		self.panels.picked_doc_id = Some(file_id);
		self.panels.doc_page = 1;
		self.panels.doc_scroll.scroll_to_top_of_item(0);
		self.ensure_document_pages_loaded(cx);
		cx.notify();
	}

	/// Selects a different deadline's cheat sheet inside the Cheat sheet panel.
	pub(crate) fn pick_sheet_deadline(&mut self, deadline_id: SharedString, cx: &mut Context<Self>) {
		self.panels.picked_sheet_id = Some(deadline_id);
		self.reload_sheet_view(cx);
		cx.notify();
	}

	/// Opens a clicked `[[...]]` source mark in the Document panel when a matching PDF exists.
	pub(super) fn open_source_in_document(&mut self, source: &str, cx: &mut Context<Self>) -> bool {
		let Some((file_name, page_num)) = parse_source_citation(source) else { return false };
		let (want_display, want_raw) = (display_name(&file_name).to_ascii_lowercase(), file_name.to_ascii_lowercase());
		let Some(doc) = document_choices(&self.panels.documents).into_iter().find(|doc| {
			let lower = doc.name.to_ascii_lowercase();
			lower == want_display || lower == want_raw
		}) else {
			return false;
		};
		let (doc_id, aspect) = (doc.id.clone(), doc.aspect.unwrap_or(0.77).clamp(0.4, 2.5));
		let clamped = doc.pages.map_or(page_num, |max| page_num.min(max).max(1));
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
		cx.notify();
		true
	}

	/// Updates the 1-based page counter shown in the Document panel header as the learner scrolls.
	pub(crate) fn set_doc_page(&mut self, page_num: usize, cx: &mut Context<Self>) {
		if self.panels.doc_page != page_num {
			self.panels.doc_page = page_num;
			cx.notify();
		}
	}

	fn ensure_document_pages_loaded(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(doc)) = (self.app.clone(), self.panels.shown_doc()) else { return };
		let Some(page_count) = doc.pages.filter(|&n| n > 0) else { return };
		let file_id = doc.id.clone();
		let center = self.panels.doc_page.clamp(1, page_count);
		let mut order: Vec<usize> = (1..=page_count).collect();
		order.sort_by_key(|&p| p.abs_diff(center));
		for page_num in order.into_iter().take(12) {
			let key = (file_id.clone(), page_num);
			if self.panels.doc_pages.contains_key(&key) || !self.panels.doc_loading.insert(key.clone()) {
				continue;
			}
			let (app, fid) = (app.clone(), file_id.to_string());
			bridge::run(
				cx,
				"lesson-doc-page",
				async move { fetch_doc_page_png(&app, &fid, page_num).await },
				move |page, result, cx| {
					page.panels.doc_loading.remove(&key);
					if let Ok(Ok(bytes)) = result {
						page.panels.doc_pages.insert(key, bytes);
						cx.notify();
					}
				},
			)
			.detach();
		}
	}

	/// Opens one of the Lesson More confirmation or Move dialogs.
	pub(crate) fn open_dialog(&mut self, kind: LessonDialogKind, window: &mut Window, cx: &mut Context<Self>) {
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		self.panels.dialog = Some(LessonDialogModal { open: Open::new(back_to, window, cx), kind, busy: false, error: None, _task: Task::ready(()) });
		cx.notify();
	}

	pub(crate) fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.panels.dialog
			&& !modal.busy
		{
			modal.open.close(window, cx);
			cx.notify();
		}
	}

	pub(crate) fn set_move_target(&mut self, space_id: Option<SharedString>, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.panels.dialog
			&& let LessonDialogKind::MoveSpace { picked } = &mut modal.kind
		{
			*picked = space_id;
			cx.notify();
		}
	}

	/// Confirms the active Lesson dialog with a single-send busy guard.
	pub(crate) fn confirm_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(modal) = &mut self.panels.dialog else { return };
		if modal.busy || modal.open.closing() {
			return;
		}
		match &modal.kind {
			LessonDialogKind::SkipQuestion => {
				modal.open.close(window, cx);
				self.send_skip_question(cx);
			}
			LessonDialogKind::DiscardProblem => {
				modal.open.close(window, cx);
				if self.busy() {
					self.send_stop(cx);
				}
				self.discard_open_problem(cx);
			}
			LessonDialogKind::MoveSpace { picked } => {
				let target = picked.clone();
				self.run_move_space(target, window, cx);
			}
			LessonDialogKind::DeleteLesson => self.run_delete_lesson(window, cx),
		}
	}

	fn discard_open_problem(&mut self, cx: &mut Context<Self>) {
		let Some(problem) = self.homework.open_problem.clone() else { return };
		let Some(app) = self.app.clone() else {
			self.homework.open_problem = None;
			self.homework.problem_picked.clear();
			self.sync_writing_box(cx);
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		let (id, call_id) = (chat_id.to_string(), problem.tool_call_id.to_string());
		bridge::read(
			cx,
			"lesson-discard-problem",
			move || dismiss_problem_now(&app, &id, &call_id),
			move |page, result, cx| match result.and_then(|r| r) {
				Ok(()) => {
					page.homework.open_problem = None;
					page.homework.problem_picked.clear();
					page.sync_writing_box(cx);
					cx.notify();
				}
				Err(why) => {
					eprintln!("[lesson] discard problem failed: {why}");
					page.push_notice(why, true, cx);
				}
			},
		)
		.detach();
	}

	fn run_move_space(&mut self, target: Option<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
		let Some(modal) = &mut self.panels.dialog else { return };
		if target == self.space {
			modal.open.close(window, cx);
			cx.notify();
			return;
		}
		let Some(app) = self.app.clone() else {
			self.space = target;
			modal.open.close(window, cx);
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		modal.busy = true;
		modal.error = None;
		let (id, dst, window_handle) = (chat_id.to_string(), target.as_ref().map(ToString::to_string), window.window_handle());
		let task = bridge::run(
			cx,
			"lesson-move-space",
			async move { move_chat_to_space(&app, &id, dst.as_deref()).await.map_err(|f| f.error) },
			move |page, result, cx| match result.and_then(|r| r) {
				Ok(moved_space) => {
					page.space = moved_space.map(SharedString::from);
					page.panels.picked_sheet_id = None;
					page.panels.sheet_view = None;
					if let Some(modal) = &mut page.panels.dialog {
						modal.busy = false;
						let _ = window_handle.update(cx, |_, window, cx| modal.open.close(window, cx));
					}
					page.feed.update(cx, |feed, cx| feed.read_lessons(cx));
					page.reload_chat(chat_id.clone(), cx);
					page.reload_panels(chat_id, cx);
					cx.notify();
				}
				Err(why) => {
					if let Some(modal) = &mut page.panels.dialog {
						modal.busy = false;
						modal.error = Some(SharedString::from(why));
					}
					cx.notify();
				}
			},
		);
		if let Some(modal) = &mut self.panels.dialog {
			modal._task = task;
		}
		cx.notify();
	}

	fn run_delete_lesson(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(modal) = &mut self.panels.dialog else { return };
		let return_place = self.space.clone().map_or(Place::Home, |id| Place::Space { id, page: SpacePage::Progress });
		let Some(app) = self.app.clone() else {
			modal.open.close(window, cx);
			if let Some(frame) = self.frame.upgrade() {
				cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(return_place, cx)));
			}
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		modal.busy = true;
		modal.error = None;
		let (id, window_handle) = (chat_id.to_string(), window.window_handle());
		let task = bridge::run(
			cx,
			"lesson-delete",
			async move { delete_lesson_now(&app, &id).await },
			move |page, result, cx| match result.and_then(|r| r) {
				Ok(()) => {
					if let Some(modal) = &mut page.panels.dialog {
						modal.busy = false;
						let _ = window_handle.update(cx, |_, window, cx| modal.open.close(window, cx));
					}
					page.feed.update(cx, |feed, cx| feed.read_lessons(cx));
					if let Some(frame) = page.frame.upgrade() {
						cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(return_place, cx)));
					}
					cx.notify();
				}
				Err(why) => {
					if let Some(modal) = &mut page.panels.dialog {
						modal.busy = false;
						modal.error = Some(SharedString::from(why));
					}
					cx.notify();
				}
			},
		);
		if let Some(modal) = &mut self.panels.dialog {
			modal._task = task;
		}
		cx.notify();
	}

	/// Exports the lesson to Markdown: copies to clipboard immediately and opens a folder picker
	/// via `kit::files_in::pick_paths` when running live so the learner can save `<slug>.md`.
	pub(crate) fn export_markdown(&mut self, cx: &mut Context<Self>) {
		let title = self.title.to_string();
		let filename = format!("{}.md", slugify(&title));
		let markdown = if let (Some(app), Some(chat_id)) = (&self.app, &self.chat_id) {
			app.stores.chats.get_chat(chat_id).map(|rec| session_markdown(rec["messages"].items(), Some(&title))).unwrap_or_else(|| format!("# {title}\n"))
		} else {
			format!("# {title}\n")
		};
		cx.write_to_clipboard(ClipboardItem::new_string(markdown.clone()));
		if self.app.is_none() {
			self.push_notice("Copied lesson Markdown.".to_owned(), false, cx);
			return;
		}
		let page = cx.entity();
		let on_pick = Rc::new(move |paths: Vec<std::path::PathBuf>, cx: &mut App| {
			let Some(dir) = paths.into_iter().next() else { return };
			match write_atomic(&dir.join(&filename), markdown.as_bytes(), None) {
				Ok(()) => page.update(cx, |page, cx| page.push_notice(format!("Saved {filename}."), false, cx)),
				Err(err) => page.update(cx, |page, cx| page.push_notice(format!("Couldn't save {filename}: {err}"), true, cx)),
			}
		});
		self.panels._export = pick_paths(PickOptions { files: false, directories: true, multiple: false, prompt: Some("Save lesson Markdown".into()) }, on_pick, cx);
	}

	fn push_notice(&self, words: String, error: bool, cx: &mut Context<Self>) {
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| {
					let _ = frame.notify_notice(NoticeSpec { space_color: None, words: words.into(), error, undo: None }, cx);
				});
			});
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
}
