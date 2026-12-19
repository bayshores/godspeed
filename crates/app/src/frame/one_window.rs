//! One Window frame actions: the open file and the right column of a space, Find (`⌘F`), Finder
//! reveal, vault note launch, and native file/folder pickers.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Context, Entity, SharedString, Task, Window};

use super::Frame;
use crate::bridge;
use crate::kit::deadlines::model::DeadlineSeed;
use crate::kit::files_in::{PickOptions, pick_paths};
use crate::kit::notice::NoticeSpec;
use crate::kit::one_window::fits_two_columns;
use crate::look::quiet;
use crate::motion::travel::PageRenderer;
use crate::pages::deadline_dialog_state::{DeadlineDialogInit, DeadlineDialogState};
use crate::pages::progress::ProgressModel;
use crate::pages::{Place, SpacePage};
use crate::records::files_ops::{copy_paths_into_space, drop_into_space, link_first_folder_now};
use crate::view_state::{OpenRightFile, PdfViewMode, RightTab};

/// The native picker task owned by `Frame`.
pub(super) struct OneWindowTasks {
	picker: Task<()>,
}

impl Default for OneWindowTasks {
	fn default() -> Self {
		Self { picker: Task::ready(()) }
	}
}

impl Frame {
	pub(super) fn build_progress_model(&mut self, id: &SharedString, frame: &Entity<Frame>, cx: &App) -> Rc<ProgressModel> {
		// While a chat starts from the space's page (sent from its box or a lesson started there), the
		// page keeps what it showed: the new chat must not turn it into the overview before the window
		// steps into the chat. Its box is not held, so it answers the press at once.
		let held = (self.ask_page.read(cx).sending() || self.lesson_start_busy()).then(|| self.models.progress.held(|key| key.3 == *id)).flatten();
		let ask_model = self.cached_ask_model(id.clone(), cx);
		let (feed, corner, changes, now, view) = (self.feed.read(cx), &self.corner, self.changes, self.now, self.view_state.state());
		let fv = changes.feed;
		let overview = (fv.spaces, fv.deadlines, fv.progress, fv.teacher);
		let entities = (frame.clone(), self.progress.clone(), self.files.clone());
		let extra = (fv.lessons, fv.models, changes.ask, changes.files, corner.version, self.lesson_start.version);
		self.models.progress.of((overview, changes.progress, now, id.clone(), extra), || {
			let right_gap = super::corner::right_column_gap(feed, corner, id);
			let mut model = ProgressModel::new((feed, view), id, now, entities, ask_model, right_gap, cx);
			if let Some(held) = held {
				(model.shown, model.starts) = (held.shown.clone(), held.starts.clone());
			}
			model
		})
	}

	/// A space's page. Every space draws in the same element namespace, so the large words and the
	/// panel keep their glides from one space's tab to the next.
	pub(super) fn progress_page(&mut self, id: &SharedString, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
		let model = self.build_progress_model(id, frame, cx);
		Rc::new(move |room, outgoing, window, cx| quiet::progress(&model, room, outgoing, window, cx))
	}

	/// Resolves a space file's display name from `Feed`, falling back to `file_id`.
	pub(super) fn space_file_name(&self, space_id: &SharedString, file_id: &SharedString, cx: &App) -> SharedString {
		self.feed.read(cx).data().space_file_name(space_id, file_id)
	}

	/// Opens `file_id` at 1-based `page` inside `workspace_key`'s right-column `File` tab,
	/// revealing the right column and switching to `RightTab::File` without replacing the middle
	/// sheet.
	pub(crate) fn open_right_file(
		&mut self,
		workspace_key: SharedString,
		file_id: SharedString,
		page: usize,
		opened_from_chat: bool,
		cx: &mut Context<Self>,
	) {
		let page = page.max(1);
		self.view_state.set_open_right_file(&workspace_key, Some(OpenRightFile { file_id: file_id.clone(), page, opened_from_chat }));
		self.view_state.set_right_tab(&workspace_key, RightTab::File);
		self.view_state.set_right_open(&workspace_key, true);
		self.files.update(cx, |files, cx| files.preview_space_file_at(&workspace_key, file_id.clone(), page, cx));
		let name = self.space_file_name(&workspace_key, &file_id, cx);
		self.ask_page.update(cx, |ask, cx| ask.set_inline_file(Some((file_id, name)), cx));
		self.changes.progress += 1;
		self.changes.lesson += 1;
		cx.notify();
	}

	/// Navigates to `space_id`'s Space overview (when outside that space) and opens `file_id` in
	/// its right-column `File` tab. Used by external links such as Graph and Deadline covers.
	pub(crate) fn open_space_file(&mut self, space_id: SharedString, file_id: SharedString, cx: &mut Context<Self>) {
		let target_place = Place::Space { id: space_id.clone(), page: SpacePage::Progress };
		if *self.place.shown() != target_place {
			self.go(target_place, cx);
		}
		self.open_right_file(space_id, file_id, 1, false, cx);
	}

	/// Closes the right-column `File` tab for `workspace_key`, returning to `Plan` if active or
	/// `Deadlines` otherwise.
	pub(crate) fn close_right_file(&mut self, workspace_key: SharedString, has_active_plan: bool, cx: &mut Context<Self>) {
		self.view_state.set_open_right_file(&workspace_key, None);
		self.view_state.set_right_tab(&workspace_key, if has_active_plan { RightTab::Plan } else { RightTab::Deadlines });
		self.ask_page.update(cx, |ask, cx| ask.set_inline_file(None, cx));
		self.changes.progress += 1;
		self.changes.lesson += 1;
		cx.notify();
	}

	/// Switches the active right-column mode (`Plan`, `File`, or `Deadlines`) for `workspace_key`.
	pub(crate) fn select_right_tab(&mut self, workspace_key: SharedString, tab: RightTab, cx: &mut Context<Self>) {
		self.view_state.set_right_tab(&workspace_key, tab);
		self.changes.progress += 1;
		self.changes.lesson += 1;
		cx.notify();
	}

	/// Updates the current 1-based PDF page in `workspace_key`'s right-column `File` tab.
	pub(crate) fn set_right_file_page(&mut self, workspace_key: SharedString, page: usize, cx: &mut Context<Self>) {
		let page = page.max(1);
		if let Some(mut open) = self.view_state.state().open_right_file(&workspace_key).cloned() {
			open.page = page;
			self.view_state.set_open_right_file(&workspace_key, Some(open));
		}
		self.files.update(cx, |files, cx| files.set_preview_pdf_page(page, cx));
		self.changes.progress += 1;
		self.changes.lesson += 1;
		cx.notify();
	}

	/// Updates the saved PDF preview view mode (`SinglePage` or `Continuous`) and notifies views.
	pub(crate) fn set_pdf_view_mode(&mut self, mode: PdfViewMode, cx: &mut Context<Self>) {
		if self.view_state.pdf_view_mode() == mode {
			return;
		}
		self.view_state.set_pdf_view_mode(mode);
		self.changes.progress += 1;
		self.changes.lesson += 1;
		cx.notify();
	}

	/// Opens the Add a deadline dialog directly over `space_id`'s page.
	pub(crate) fn open_add_deadline(&mut self, space_id: SharedString, seed: Option<DeadlineSeed>, window: &mut Window, cx: &mut Context<Self>) {
		let files = self
			.feed
			.read(cx)
			.data()
			.progress
			.get(&space_id)
			.and_then(|r| r.ready())
			.map(|p| p.space_files.clone())
			.unwrap_or_default();
		let feed = self.feed.clone();
		let init = DeadlineDialogInit {
			app: self.app.clone(),
			space_id,
			saved: None,
			seed,
			files,
			on_saved: Rc::new(move |cx| feed.update(cx, |f, cx| f.reload_deadlines(cx))),
			on_removed: Rc::new(|_| {}),
		};
		let entity = cx.new(|cx| DeadlineDialogState::new(init, window, cx));
		self._deadline_dialog_sub = Some(cx.observe(&entity, |_, _, cx| cx.notify()));
		self.deadline_dialog = Some(entity);
		cx.notify();
	}

	/// Whether the bar offers to link a folder on the space's page shown: not to a space that has a
	/// folder or files, nor to one that holds nothing, whose page is only its question and Ask box.
	pub(crate) fn offer_folder(&self, cx: &App) -> bool {
		let Place::Space { id, page: SpacePage::Progress } = self.place.shown() else {
			return false;
		};
		let data = self.feed.read(cx).data();
		!data.space_has_folder_or_files(id) && !data.space_is_empty(id)
	}

	/// Resolves the owning space id of a saved chat/lesson, or `None` for a chat in no space.
	pub(super) fn lesson_space_id(&self, lesson_id: &SharedString, cx: &App) -> Option<SharedString> {
		let lesson = self.lesson.read(cx);
		if lesson.chat_id.as_ref() == Some(lesson_id) {
			if let Some(space) = lesson.space() {
				return Some(space.clone());
			}
			if lesson.is_record_loaded() {
				return None;
			}
		}
		let feed_data = self.feed.read(cx).data();
		self.lesson_space_hint
			.as_ref()
			.or_else(|| feed_data.lessons.ready()?.iter().find(|row| row.id == *lesson_id)?.space_id.as_ref())
			.cloned()
	}

	/// Resolves the owning space id used by `motion::travel::place_coord` for `place`.
	pub(super) fn travel_space_for(&self, place: &Place, cx: &App) -> Option<SharedString> {
		match place {
			Place::NewSpace => None,
			Place::SavedLesson(id) => self.lesson_space_id(id, cx),
			_ => place.space().cloned().or_else(|| self.last_space.clone()),
		}
	}

	/// The space whose page or chat the window shows with side columns, or `None` on pages without
	/// them (Graph, Deadline, Mock, Settings, the "+" page, and a chat in no space).
	pub(crate) fn workspace_key_for_place(&self, cx: &App) -> Option<SharedString> {
		match self.place.shown() {
			Place::Space { id, page: SpacePage::Progress } => Some(id.clone()),
			Place::SavedLesson(id) => self.lesson_space_id(id, cx),
			_ => None,
		}
	}

	/// Whether the page shown is a chat in a space, the one page with a right column.
	pub(super) fn chat_in_space(&self, cx: &App) -> bool {
		matches!(self.place.shown(), Place::SavedLesson(id) if self.lesson_space_id(id, cx).is_some())
	}

	/// Whether the page shown has a right column once it rests: a chat in a space, its page wide
	/// enough. What a key does is decided by this; what a frame draws, by `FrameParts::has_right_column`.
	pub(crate) fn has_right_column(&self, window: &Window, cx: &App) -> bool {
		self.chat_in_space(cx) && fits_two_columns(self.page_width(window, cx), cx)
	}

	/// Whether the current workspace's right column is open in `ViewState`.
	pub(crate) fn right_column_open(&self, cx: &App) -> bool {
		self.workspace_key_for_place(cx).is_some_and(|key| self.view_state.state().right_open(&key))
	}

	/// Toggles the collapsible right column (`⌘⌥B`) for the active workspace and persists it.
	pub(crate) fn toggle_right_column(&mut self, window: &Window, cx: &mut Context<Self>) {
		if !self.has_right_column(window, cx) {
			return;
		}
		let Some(key) = self.workspace_key_for_place(cx) else {
			return;
		};
		self.view_state.toggle_right_open(&key);
		self.changes.progress += 1;
		self.changes.lesson += 1;
		cx.notify();
	}

	/// Finds in the sidebar on a space's page, or opens the Search sheet otherwise.
	pub(crate) fn open_one_window_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		match self.place.shown() {
			Place::Space { page: SpacePage::Progress, .. } => self.find_in_sidebar(window, cx),
			_ => self.show_search(window, cx),
		}
	}

	/// Reveals `space_id`'s linked folder in Finder / OS file explorer.
	pub(crate) fn show_space_in_finder(&self, space_id: &SharedString, cx: &App) {
		let folder = self
			.feed
			.read(cx)
			.data()
			.spaces
			.ready()
			.and_then(|spaces| spaces.iter().find(|s| &s.id == space_id))
			.and_then(|s| s.linked_folder.as_ref())
			.cloned();
		if let Some(path) = folder
			&& let Err(why) = crate::os::open::show_in_folder(&path)
		{
			eprintln!("[frame] couldn't show space folder {path}: {why}");
		}
	}

	/// Opens a resolved vault note in Obsidian or the system file browser.
	pub(crate) fn open_vault_note(&self, path: &str, obsidian: bool) {
		if let Err(why) = crate::records::files_ops::open_vault_path(path, obsidian) {
			eprintln!("[frame] couldn't open note {path}: {why}");
		}
	}

	/// Opens the native file picker and copies selected files into `space_id`.
	pub(crate) fn add_files_to_space(&mut self, space_id: SharedString, cx: &mut Context<Self>) {
		let entity = cx.entity();
		self.one_window.picker = pick_paths(
			PickOptions { files: true, directories: false, multiple: true, prompt: Some("Add files".into()) },
			Rc::new(move |paths, cx| entity.update(cx, |frame, cx| frame.run_add_files(space_id.clone(), paths, cx))),
			cx,
		);
	}

	/// Opens the native folder picker and links the chosen folder to `space_id`.
	pub(crate) fn link_folder_to_space(&mut self, space_id: SharedString, cx: &mut Context<Self>) {
		let entity = cx.entity();
		self.one_window.picker = pick_paths(
			PickOptions { files: false, directories: true, multiple: false, prompt: Some("Link a folder".into()) },
			Rc::new(move |paths, cx| {
				if let Some(path) = paths.into_iter().next() {
					let folder = path.to_string_lossy().into_owned();
					entity.update(cx, |frame, cx| frame.run_link_folder(space_id.clone(), folder, cx));
				}
			}),
			cx,
		);
	}

	/// Files and folders dropped on the sidebar's Files.
	pub(crate) fn drop_paths_into_space(&mut self, space_id: SharedString, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
		self.run_on_space("one-window-drop", space_id, move |app, space| drop_into_space(app, space, &paths), cx);
	}

	fn run_add_files(&mut self, space_id: SharedString, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
		if !paths.is_empty() {
			self.run_on_space("one-window-add-files", space_id, move |app, space| copy_paths_into_space(app, space, &paths), cx);
		}
	}

	fn run_link_folder(&mut self, space_id: SharedString, folder: String, cx: &mut Context<Self>) {
		self.run_on_space("one-window-link-folder", space_id, move |app, space| link_first_folder_now(app, space, &folder), cx);
	}

	/// Runs a pick's or a drop's work on `space_id` and puts what it refused in a notice. Each runs
	/// to its end, so a newer drop never drops an older one's notice.
	fn run_on_space(&mut self, label: &'static str, space_id: SharedString, work: impl FnOnce(&Arc<gs_services::App>, &str) -> Result<(), String> + Send + 'static, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let space = space_id.to_string();
		bridge::read(
			cx,
			label,
			move || work(&app, &space),
			move |frame, result, cx| {
				if let Err(why) = result.and_then(|r| r) {
					eprintln!("[frame] {label} on space {space_id}: {why}");
					frame.notify_notice(NoticeSpec { space_color: None, words: why.into(), error: true, undo: None }, cx);
				}
			},
		)
		.detach();
	}
}
