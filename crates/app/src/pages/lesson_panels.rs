//! Lesson head rename, the docked Document panel's state and actions, and where a source mark opens.
//! Service reads and projections live in `records::lesson_panels`; More dialogs and export live
//! in `pages::lesson_actions`.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable as _, Pixels, ScrollHandle, SharedString, Subscription, Task, Window};

use super::lesson::LessonPage;
use super::lesson_quoted::QuotedWords;
pub(crate) use super::lesson_state::{CitationOpened, LessonDialogKind};
use crate::bridge;
use crate::derive::lesson_dock::{LessonDocument, cited_file, document_choices, shown_document};
use crate::frame::keep_later;
use crate::kit::dialog::Open;
use crate::kit::field::on_left;
use crate::kit::pane::PaneGlide;
use crate::later::update_later;
use crate::motion::scroll::{self, Glide};
use crate::os::open::open_external_url;
use crate::reading::cite::Source;
use crate::view_state::{OpenRightFile, dock_key};
use gs_json::{Json, Obj};
use crate::records::lesson_panels::{LessonDocumentsSnapshot, LessonStatsData, fetch_doc_page_png, read_documents_from};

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

/// Logs why a title was not saved, and gives the words that say so.
fn rename_failed(why: &str) -> &'static str {
	eprintln!("[lesson] rename failed: {why}");
	"Couldn't rename this lesson."
}

/// Maximum rendered PDF page PNGs cached at once in the lesson Document panel.
const MAX_DOC_PAGES: usize = 24;

/// How long changes to the spaces' files gather before the documents are read again: a scan changes
/// the files in a burst, and each read opens the PDFs.
const CHANGES_GATHER: Duration = Duration::from_secs(1);

/// All lesson head, More menu, and docked panel state held by `LessonPage`.
pub(crate) struct LessonPanels {
	pub(crate) rename: Option<RenameState>,
	pub(crate) dialog: Option<LessonDialogModal>,
	pub(crate) stats: LessonStatsData,
	/// The learner opened the Document panel; it shows while the lesson has a document.
	pub(crate) document_asked: bool,
	pub(crate) documents: Vec<LessonDocument>,
	pub(crate) list_file_id: Option<SharedString>,
	pub(crate) picked_doc_id: Option<SharedString>,
	pub(crate) doc_page: usize,
	pub(crate) doc_scroll: ScrollHandle,
	/// The page view's glide to a cited page.
	pub(crate) doc_glide: Glide,
	/// The page view's offset and the furthest it could go as the last draw laid them out, or None
	/// once the app has put the view elsewhere at once. An offset that differs was scrolled to.
	pub(crate) doc_laid: Rc<Cell<Option<(Pixels, Pixels)>>>,
	/// The panel is to go to the open problem once its picture is here (`aim_at_open_problem`).
	pub(super) problem_to_aim: bool,
	/// The dock's width on its way back to its first width, while its edge is double-clicked.
	dock_glide: Option<PaneGlide>,
	pub(crate) doc_pages: HashMap<(SharedString, usize), Arc<[u8]>>,
	/// Pages that could not be drawn since the document was opened, so their sheets say it.
	pub(crate) failed_doc_pages: HashSet<(SharedString, usize)>,
	doc_tasks: HashMap<(SharedString, usize), Task<()>>,
	/// The words the opened source mark quotes, marked on their page.
	pub(crate) quoted: Option<QuotedWords>,
	docs_load: Task<()>,
	/// The wait before the documents are read again, while the spaces' files change.
	docs_wait: Option<Task<()>>,
	pub(super) _export: Task<()>,
}

impl LessonPanels {
	pub(crate) fn new() -> Self {
		Self {
			rename: None,
			dialog: None,
			stats: LessonStatsData::default(),
			document_asked: false,
			documents: Vec::new(),
			list_file_id: None,
			picked_doc_id: None,
			doc_page: 1,
			doc_scroll: ScrollHandle::new(),
			doc_glide: Glide::default(),
			doc_laid: Rc::default(),
			problem_to_aim: false,
			dock_glide: None,
			doc_pages: HashMap::new(),
			failed_doc_pages: HashSet::new(),
			doc_tasks: HashMap::new(),
			quoted: None,
			docs_load: Task::ready(()),
			docs_wait: None,
			_export: Task::ready(()),
		}
	}

	pub(crate) fn reset(&mut self) {
		self.rename = None;
		self.dialog = None;
		self.stats = LessonStatsData::default();
		self.document_asked = false;
		self.documents.clear();
		self.list_file_id = None;
		self.picked_doc_id = None;
		self.document_to_top();
		self.dock_glide = None;
		self.doc_pages.clear();
		self.doc_tasks.clear();
		self.quoted = None;
		self.docs_load = Task::ready(());
		self.docs_wait = None;
		self._export = Task::ready(());
	}

	/// Puts the Document panel at the top of its document, at rest, as another document comes on
	/// show. The scroll handle is a new one, since the old one can still hold a cited page that no
	/// draw has moved to yet.
	fn document_to_top(&mut self) {
		self.doc_page = 1;
		self.doc_scroll = ScrollHandle::new();
		self.doc_glide = Glide::default();
		self.doc_laid.set(None);
		self.problem_to_aim = false;
		self.failed_doc_pages.clear();
	}

	/// The dock's width as of this frame while it glides, moved on once before anything reads the
	/// width; `None` once it has landed, with the trackpad's tap, or when it does not glide.
	pub(crate) fn dock_width_gliding(&mut self, window: &mut Window, cx: &App) -> Option<f32> {
		let glide = self.dock_glide.as_mut()?;
		if glide.advance(window, cx) {
			self.dock_glide = None;
			return None;
		}
		Some(glide.shown())
	}

	/// Cancels in-flight reads of the documents and their pages when leaving the lesson.
	pub(crate) fn cancel_doc_loads(&mut self) {
		self.doc_tasks.clear();
		self.quoted = None;
		self.docs_load = Task::ready(());
		self.docs_wait = None;
	}

	/// Takes a newly read list of documents. A PDF written over keeps its id, so the pages kept or
	/// on their way from it as it was are dropped, as are those of a file that left. When the
	/// document on show left, the next one opens at its top. Gives the files written over.
	fn take_documents(&mut self, documents: Vec<LessonDocument>) -> Vec<SharedString> {
		let same = |old: &LessonDocument| documents.iter().any(|new| new.id == old.id && new.version == old.version);
		let mut changed: Vec<SharedString> = self.documents.iter().filter(|old| !same(old)).map(|old| old.id.clone()).collect();
		self.doc_pages.retain(|(id, _), _| !changed.contains(id));
		self.failed_doc_pages.retain(|(id, _)| !changed.contains(id));
		self.doc_tasks.retain(|(id, _), _| !changed.contains(id));
		changed.retain(|id| documents.iter().any(|new| new.id == *id && new.version.is_some()));
		let shown = self.shown_doc().map(|doc| doc.id.clone());
		self.documents = documents;
		if shown.is_some_and(|id| self.shown_doc().is_none_or(|doc| doc.id != id)) {
			self.document_to_top();
		}
		changed
	}

	/// Stores a rendered PDF page and evicts pages farthest from the active document page past `MAX_DOC_PAGES`.
	pub(crate) fn insert_doc_page(&mut self, key: (SharedString, usize), bytes: Arc<[u8]>) {
		self.failed_doc_pages.remove(&key);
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

	pub(crate) fn document_open(&self) -> bool {
		self.document_asked && self.has_documents()
	}

	pub(crate) fn shown_doc(&self) -> Option<&LessonDocument> {
		shown_document(&self.documents, self.picked_doc_id.as_deref())
	}

	/// The panel kept for a lesson: whether the Document panel is open, and its file. Any other
	/// kept panel opens nothing.
	pub(crate) fn restore_dock(&mut self, kept: Option<&Json>) {
		let Some(kept) = kept else { return };
		self.document_asked = kept["panel"].as_str() == Some("document");
		self.picked_doc_id = kept["fileId"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
	}

	fn kept_dock(&self) -> Option<Json> {
		let mut kept = Obj::new();
		if self.document_asked {
			kept.insert("panel", "document");
		}
		if let Some(id) = &self.picked_doc_id {
			kept.insert("fileId", id.as_ref());
		}
		(!kept.is_empty()).then_some(Json::Obj(kept))
	}
}

impl LessonPage {
	/// True while the inline title rename field is active in the lesson head.
	pub(crate) fn is_renaming(&self) -> bool {
		self.panels.rename.is_some()
	}

	/// Enters inline title rename (from clicking the title, pressing `F2`, or picking Rename in More).
	pub(crate) fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.is_renaming() {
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
		let typed = cx.subscribe_in(&field, window, |page, _, event: &InputEvent, window, cx| match event {
			InputEvent::PressEnter { .. } => page.commit_rename(window, cx),
			InputEvent::Change => {
				if let Some(st) = &mut page.panels.rename
					&& st.error.take().is_some()
				{
					cx.notify();
				}
			}
			_ => {}
		});
		let _sub = Subscription::join(typed, on_left(&field, window, cx, Self::leave_rename));
		self.panels.rename = Some(RenameState { field, back_to, busy: false, error: None, _sub, _save: Task::ready(()) });
		cx.notify();
	}

	/// Keeps the typed title, or drops one that already failed to save.
	fn leave_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.panels.rename.as_ref().is_some_and(|st| st.error.is_some()) {
			self.cancel_rename(window, cx);
		} else {
			self.commit_rename(window, cx);
		}
	}

	/// Closes the title's field without saving, and gives the keyboard back unless the learner has
	/// already moved it.
	pub(crate) fn cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(state) = self.panels.rename.take() else { return };
		if state.field.read(cx).focus_handle(cx).is_focused(window) {
			window.focus(&state.back_to, cx);
		}
		cx.notify();
	}

	/// Leaves the chat's panels. A title still being typed is saved here, since its field goes before
	/// it can say that the keyboard left it.
	pub(super) fn leave_panels(&mut self, cx: &mut Context<Self>) {
		self.panels.cancel_doc_loads();
		let Some(app) = self.app.clone() else { return };
		let Some(state) = self.panels.rename.take_if(|st| !st.busy && st.error.is_none()) else { return };
		let Some((id, title)) = self.new_title(&state, cx) else { return };
		bridge::read(cx, "lesson-rename", move || app.stores.chats.rename_chat(&id, &title), |page, saved, cx| {
			if let Err(why) = saved.and_then(|r| r) {
				page.push_notice(rename_failed(&why).to_owned(), true, cx);
			}
		})
		.detach();
	}

	/// The chat and the title typed for it, or none when that is empty or the one the chat has.
	fn new_title(&self, state: &RenameState, cx: &App) -> Option<(SharedString, String)> {
		let typed = state.field.read(cx).value().trim().to_owned();
		self.chat_id.clone().filter(|_| !typed.is_empty() && typed != self.title.as_ref()).map(|id| (id, typed))
	}

	/// Commits the inline rename draft; empty or unchanged text closes without calling the server.
	pub(crate) fn commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(state) = self.panels.rename.as_ref().filter(|state| !state.busy) else { return };
		let Some((id, next)) = self.new_title(state, cx) else { return self.cancel_rename(window, cx) };
		let Some(app) = self.app.clone() else {
			self.show_title(next.into(), cx);
			return self.cancel_rename(window, cx);
		};
		let window_handle = window.window_handle();
		let save = bridge::read(
			cx,
			"lesson-rename",
			move || app.stores.chats.rename_chat(&id, &next).map(|rec| rec["title"].str_or_empty().to_owned()),
			move |page, result, cx| {
				match result.and_then(|r| r) {
					Ok(saved) => {
						page.show_title(saved.into(), cx);
						update_later(window_handle, cx.entity(), cx, Self::cancel_rename);
						page.feed.update(cx, |feed, cx| feed.read_lessons(cx));
					}
					Err(why) => {
						let words = rename_failed(&why);
						if let Some(state) = &mut page.panels.rename {
							(state.busy, state.error) = (false, Some(words.into()));
						}
					}
				}
				cx.notify();
			},
		);
		if let Some(state) = &mut self.panels.rename {
			(state.busy, state.error, state._save) = (true, None, save);
		}
		cx.notify();
	}

	/// Shows the chat's new title on the page and on its tab.
	fn show_title(&mut self, title: SharedString, cx: &mut Context<Self>) {
		self.title = title.clone();
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.set_lesson_topic(&title, cx)));
		}
	}

	/// Applies lesson stats computed from the shared chat load.
	pub(super) fn apply_stats(&mut self, stats: LessonStatsData) {
		self.panels.stats = stats;
	}

	/// Refreshes the Document list from an already loaded chat record without re-reading disk.
	pub(super) fn reload_documents_from(&mut self, chat_id: SharedString, chat: Arc<Json>, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.panels.docs_load = bridge::run(
			cx,
			"lesson-docs-read",
			async move { read_documents_from(&app, chat).await },
			move |page, result, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				match result {
					Ok(snap) => page.show_documents(snap, cx),
					Err(why) => eprintln!("[lesson-panels] could not read documents for {chat_id}: {why}"),
				}
			},
		);
	}

	/// Shows the documents just read. A panel kept open from the last visit opens with the first of
	/// them, on the open problem.
	pub(crate) fn show_documents(&mut self, snap: LessonDocumentsSnapshot, cx: &mut Context<Self>) {
		let was_open = self.panels.document_open();
		let written_over = self.panels.take_documents(snap.documents);
		self.panels.list_file_id = snap.list_file_id;
		self.redraw_problem_piece(&written_over, cx);
		if self.panels.document_open() {
			if !was_open || self.panels.problem_to_aim {
				self.aim_at_open_problem(cx);
			}
			self.ensure_document_pages_loaded(cx);
		}
		cx.notify();
	}

	/// Reads the documents again on their own: a file can change on disk with no word of it.
	fn read_documents_again(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(chat_id)) = (self.app.clone(), self.chat_id.clone()) else { return };
		let id = chat_id.to_string();
		self.panels.docs_load = bridge::read(cx, "lesson-docs-chat", move || app.stores.chats.get_chat(&id), move |page, read, cx| match read {
			Ok(Some(chat)) => page.reload_documents_from(chat_id, Arc::new(chat), cx),
			Ok(None) => eprintln!("[lesson-panels] no saved lesson {chat_id} to read documents for"),
			Err(why) => eprintln!("[lesson-panels] could not read {chat_id} for its documents: {why}"),
		});
	}

	/// The files of a space changed: the documents are read again after `CHANGES_GATHER`, and that
	/// read sees every change made until then. A change never starts the wait over or drops a read
	/// under way, so a long import still shows the list.
	pub(super) fn space_files_changed(&mut self, cx: &mut Context<Self>) {
		if self.panels.docs_wait.is_some() {
			return;
		}
		self.panels.docs_wait = Some(cx.spawn(async move |page, cx| {
			loop {
				cx.background_executor().timer(CHANGES_GATHER).await;
				let read = page.update(cx, |page, cx| {
					let landed = page.panels.docs_load.is_ready();
					if landed {
						page.panels.docs_wait = None;
						page.read_documents_again(cx);
						page.find_quoted_words(cx);
					}
					landed
				});
				// Err only when the page is gone, and then no list is left to read.
				if read.unwrap_or(true) {
					return;
				}
			}
		}));
	}

	/// Keeps which panel this lesson shows, so it is there when the lesson opens again.
	fn keep_dock(&self, cx: &mut Context<Self>) {
		if let Some(chat_id) = &self.chat_id {
			keep_later(&self.frame, dock_key(chat_id), self.panels.kept_dock(), cx);
		}
	}

	/// Opens or closes the docked Document panel. In a wide space chat it opens the shown PDF in the
	/// right column's `File` tab instead.
	pub(crate) fn toggle_document(&mut self, cx: &mut Context<Self>) {
		if self.in_wide_workspace.get()
			&& let Some(key) = self.space.clone()
			&& let Some(doc) = self.panels.shown_doc().cloned()
		{
			let page = self.panels.doc_page.max(1);
			cx.emit(CitationOpened {
				workspace_key: key,
				file: OpenRightFile { file_id: doc.id, page, opened_from_chat: true },
			});
			cx.notify();
			return;
		}
		if !self.panels.document_asked {
			self.aim_at_open_problem(cx);
		}
		self.panels.document_asked = !self.panels.document_asked;
		if self.panels.document_open() {
			self.panels.failed_doc_pages.clear();
			self.ensure_document_pages_loaded(cx);
			self.read_documents_again(cx);
		} else {
			self.file_shown(None, cx);
		}
		self.keep_dock(cx);
		cx.notify();
	}

	/// Closes the docked Document panel.
	pub(crate) fn close_dock(&mut self, cx: &mut Context<Self>) {
		self.panels.dock_glide = None;
		if std::mem::take(&mut self.panels.document_asked) {
			self.file_shown(None, cx);
			self.keep_dock(cx);
			cx.notify();
		}
	}

	/// Glides the dock's width from `from` to `to`; the owner has saved `to`.
	pub(crate) fn glide_dock(&mut self, from: f32, to: f32, cx: &mut Context<Self>) {
		self.panels.dock_glide = Some(PaneGlide::start(from, to, cx));
		cx.notify();
	}

	/// Ends a glide where it is drawn, as a drag takes the edge, and says that width.
	pub(crate) fn stop_dock_glide(&mut self) -> Option<f32> {
		self.panels.dock_glide.take().map(|glide| glide.shown().round())
	}

	/// Selects a different PDF file inside the Document panel.
	pub(crate) fn pick_document(&mut self, file_id: SharedString, cx: &mut Context<Self>) {
		self.file_shown(Some(&file_id), cx);
		self.panels.picked_doc_id = Some(file_id);
		self.panels.document_to_top();
		self.ensure_document_pages_loaded(cx);
		self.read_documents_again(cx);
		self.keep_dock(cx);
		cx.notify();
	}

	/// The file a source mark cites and the page to open it on, looked for among the lesson's documents
	/// and the space's files. Until the space's files are read, it is the file the mark names.
	pub(super) fn resolve_citation(&self, source: &Source, cx: &App) -> Option<(SharedString, usize)> {
		let Source::File { file_id, name, .. } = source else { return None };
		let documents = &self.panels.documents;
		let mut files: Vec<_> = documents.iter().map(|doc| (doc.id.clone(), doc.name.clone())).collect();
		let mut unread = false;
		if let Some(space_id) = &self.space {
			match self.feed.read(cx).data().progress.get(space_id).and_then(|read| read.ready()) {
				Some(progress) => files.extend(progress.space_files.iter().map(|file| (file.id.clone(), file.name.clone()))),
				None => unread = true,
			}
		}
		let found = cited_file(file_id, name, &files).or_else(|| unread.then(|| SharedString::from(file_id.clone())))?;
		let page = source.page().unwrap_or(1);
		let pages = documents.iter().find(|doc| doc.id == found).and_then(LessonDocument::pages);
		Some((found, pages.map_or(page, |last| page.min(last).max(1))))
	}

	/// Opens a clicked source mark and keeps the chat: a web page in the browser, and a file at its
	/// cited page in the right column's `File` tab (`CitationOpened`) where the window has room for
	/// it, else in the Document panel, which shows the lesson's PDFs. A notice says when it cannot.
	pub(crate) fn open_source(&mut self, source: &Source, cx: &mut Context<Self>) {
		let name = match source {
			Source::Web { url } => {
				if let Err(why) = open_external_url(url) {
					eprintln!("[lesson] could not open {url}: {why}");
					self.push_notice(why, true, cx);
				}
				return;
			}
			Source::File { name, .. } => name,
		};
		let found = self.resolve_citation(source, cx);
		if self.in_wide_workspace.get()
			&& let Some(key) = self.space.clone()
			&& let Some((file_id, page_num)) = &found
		{
			let page_num = *page_num;
			// The Document panel stands at the cited page too, should the window grow too narrow for the column.
			if self.aim_document(file_id, page_num) && self.panels.document_open() {
				self.ensure_document_pages_loaded(cx);
			}
			self.mark_quoted_words(source, file_id, page_num, cx);
			cx.emit(CitationOpened {
				workspace_key: key,
				file: OpenRightFile { file_id: file_id.clone(), page: page_num, opened_from_chat: true },
			});
			cx.notify();
			return;
		}
		if let Some((file_id, page_num)) = &found
			&& self.open_source_in_document(file_id, *page_num, cx)
		{
			self.mark_quoted_words(source, file_id, *page_num, cx);
			return;
		}
		let words = if self.space.is_none() {
			format!("Couldn't open {name}. This chat isn't in a space.")
		} else if found.is_some() {
			format!("This window is too narrow to show {name}. Make it wider, then click again.")
		} else {
			format!("Couldn't open {name}. It isn't in this space's files.")
		};
		self.push_notice(words, true, cx);
	}

	/// Picks `file_id` at `page_num` for the Document panel, open or not, when it is one of the
	/// lesson's PDFs, and says whether it is.
	pub(super) fn aim_document(&mut self, file_id: &SharedString, page_num: usize) -> bool {
		let Some(doc) = document_choices(&self.panels.documents).into_iter().find(|doc| doc.id == *file_id) else { return false };
		let page_num = doc.pages().map_or(page_num, |last| page_num.min(last));
		let showing = !self.in_wide_workspace.get() && self.panels.document_open() && self.panels.shown_doc().is_some_and(|shown| shown.id == *file_id);
		if !showing {
			self.panels.failed_doc_pages.clear();
		}
		self.panels.picked_doc_id = Some(file_id.clone());
		self.panels.doc_page = page_num;
		self.panels.problem_to_aim = false;
		let (scroll, at) = (&self.panels.doc_scroll, page_num - 1);
		// A document that already shows glides to the cited page, laid out as last drawn. Otherwise the
		// panel opens now or later, or on another document: it opens on the cited page, at rest.
		if !(showing && self.panels.doc_glide.to_item(scroll, at)) {
			scroll::place_at_item(scroll, at);
			self.panels.doc_laid.set(None);
		}
		true
	}

	/// Opens `file_id` at `page_num` in the Document panel, when it is one of the lesson's PDFs.
	fn open_source_in_document(&mut self, file_id: &SharedString, page_num: usize, cx: &mut Context<Self>) -> bool {
		if !self.aim_document(file_id, page_num) {
			return false;
		}
		self.panels.document_asked = true;
		self.ensure_document_pages_loaded(cx);
		self.read_documents_again(cx);
		self.keep_dock(cx);
		cx.notify();
		true
	}

	/// Updates the 1-based page counter shown in the Document panel header as the learner scrolls,
	/// and fetches nearby pages for longer PDFs.
	pub(crate) fn set_doc_page(&mut self, page_num: usize, cx: &mut Context<Self>) {
		self.panels.problem_to_aim = false;
		if self.panels.doc_page != page_num {
			self.panels.doc_page = page_num;
			self.ensure_document_pages_loaded(cx);
			cx.notify();
		}
	}

	pub(super) fn ensure_document_pages_loaded(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(expected_chat), Some(doc)) = (self.app.clone(), self.chat_id.clone(), self.panels.shown_doc()) else {
			return;
		};
		let Some(page_count) = doc.pages() else { return };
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
						Ok(Err(why)) | Err(why) => {
							eprintln!("[lesson-panels] could not render page {page_num} of {}: {why}", done_key.0);
							page.panels.failed_doc_pages.insert(done_key);
							cx.notify();
						}
					}
				},
			);
			self.panels.doc_tasks.insert(key, task);
		}
	}

	/// Test-only fixture setter for Document panel and Lesson stats checks. The page lets go of its
	/// app, whose own list of documents would take the place of these.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture_panels(&mut self, documents: Vec<LessonDocument>, pages: HashMap<(SharedString, usize), Arc<[u8]>>, stats: LessonStatsData, cx: &mut Context<Self>) {
		self.app = None;
		self.panels.cancel_doc_loads();
		self.panels.documents = documents;
		self.panels.doc_pages = pages;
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
	use gpui_kit::px;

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

	fn doc(id: &str, version: Option<&str>) -> LessonDocument {
		LessonDocument {
			id: id.to_owned().into(),
			name: "Notes".into(),
			path: None,
			pdf: true,
			aspects: Some([0.77; 2].into()),
			version: version.map(|version| version.to_owned().into()),
		}
	}

	#[test]
	fn a_pdf_written_over_loses_its_kept_pages_and_the_others_keep_theirs() {
		let mut panels = LessonPanels::new();
		assert!(panels.take_documents(vec![doc("doc-a", Some("1")), doc("doc-b", Some("1")), doc("doc-c", Some("1"))]).is_empty(), "a first list has nothing written over");
		for id in ["doc-a", "doc-b", "doc-c"] {
			panels.insert_doc_page((id.into(), 1), Arc::from(&[1u8][..]));
			panels.doc_tasks.insert((id.into(), 2), Task::ready(()));
			panels.failed_doc_pages.insert((id.into(), 3));
		}

		let written_over = panels.take_documents(vec![doc("doc-a", Some("2")), doc("doc-b", Some("1")), doc("doc-c", None)]);
		assert_eq!(written_over, vec![SharedString::from("doc-a")], "a file that can't be read has no new pages to show");
		let kept = |id: &'static str| (panels.doc_pages.contains_key(&(id.into(), 1)), panels.doc_tasks.contains_key(&(id.into(), 2)), panels.failed_doc_pages.contains(&(id.into(), 3)));
		assert_eq!(kept("doc-a"), (false, false, false), "pages of the file as it was are kept");
		assert_eq!(kept("doc-b"), (true, true, true), "an unchanged file lost its pages");
		assert_eq!(kept("doc-c"), (false, false, false));
	}

	#[test]
	fn the_next_document_opens_at_its_top_when_the_shown_one_leaves() {
		let mut panels = LessonPanels::new();
		panels.picked_doc_id = Some("doc-b".into());
		panels.doc_page = 30;
		scroll::place(&panels.doc_scroll, px(1800.));
		let place = |panels: &LessonPanels| (panels.shown_doc().map(|doc| doc.id.to_string()), panels.doc_page, panels.doc_scroll.offset().y);

		panels.take_documents(vec![doc("doc-a", Some("1")), doc("doc-b", Some("1"))]);
		assert_eq!(place(&panels), (Some("doc-b".to_owned()), 30, px(-1800.)), "a first list moved a panel that already had its place");
		panels.take_documents(vec![doc("doc-b", Some("2"))]);
		assert_eq!(place(&panels), (Some("doc-b".to_owned()), 30, px(-1800.)), "a document still on show lost its place");
		panels.doc_glide.to(px(900.));
		panels.take_documents(vec![doc("doc-a", Some("1"))]);
		assert_eq!(place(&panels), (Some("doc-a".to_owned()), 1, px(0.)), "the next document stands where the one that left stood");
		assert!(!panels.doc_glide.gliding(), "a glide in the document that left moves the next one");
	}

	#[test]
	fn another_chats_document_opens_at_its_top() {
		let mut panels = LessonPanels::new();
		panels.doc_page = 5;
		scroll::place(&panels.doc_scroll, px(1800.));
		panels.reset();
		assert_eq!((panels.doc_page, panels.doc_scroll.offset().y), (1, px(0.)), "the pages stand where the last chat's stood");
	}

	#[test]
	fn a_page_that_loads_after_all_no_longer_counts_as_failed() {
		let mut panels = LessonPanels::new();
		panels.failed_doc_pages.insert(("doc-a".into(), 1));
		panels.failed_doc_pages.insert(("doc-a".into(), 2));
		panels.insert_doc_page(("doc-a".into(), 1), Arc::from(&[1u8][..]));
		assert!(!panels.failed_doc_pages.contains(&("doc-a".into(), 1)), "a loaded page still counts as failed");
		assert!(panels.failed_doc_pages.contains(&("doc-a".into(), 2)), "a page that has not loaded was forgotten");
	}
}
