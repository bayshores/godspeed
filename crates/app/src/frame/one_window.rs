//! One Window frame actions: integrated Space Files column toggle (`Files ⌘B`), inline Files
//! filter (`⌘F`), Finder reveal, vault note launch, and native file/folder pickers.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::{App, AppContext as _, Context, ElementId, Entity, Focusable as _, SharedString, Task, Window};

use super::Frame;
use crate::bridge;
use crate::kit::deadlines::model::DeadlineSeed;
use crate::kit::files_in::{PickOptions, pick_paths};
use crate::kit::notice::NoticeSpec;
use crate::kit::one_window::{effective_page_width, fits_three_columns, fits_two_columns};
use crate::look::quiet;
use crate::motion::travel::PageRenderer;
use crate::pages::cheat_sheet::CheatSheetModel;
use crate::pages::deadline_dialog_state::{DeadlineDialogInit, DeadlineDialogState};
use crate::pages::home::HomeModel;
use crate::pages::progress::{MiddleInline, ProgressModel, ProgressPage};
use crate::pages::{Place, SpacePage};
use crate::records::files_ops::{copy_paths_into_space, link_folder_now};
use crate::view_state::{HOME_WORKSPACE_KEY, OpenRightFile, RightTab, workspace_key};

/// Background native picker and file/folder I/O tasks owned by `Frame`.
pub(super) struct OneWindowTasks {
	picker: Task<()>,
	io: Task<()>,
}

impl Default for OneWindowTasks {
	fn default() -> Self {
		Self { picker: Task::ready(()), io: Task::ready(()) }
	}
}

impl Frame {
	pub(super) fn build_home_model(&mut self, frame: &Entity<Frame>, cx: &App) -> Rc<HomeModel> {
		let ask_model = self.cached_ask_model(None, cx);
		let has_left = self.home_has_left(cx);
		let has_right = self.home_has_right(cx);
		let (feed, corner, changes, now, view) = (self.feed.read(cx), &self.corner, self.changes, self.now, self.view_state.state());
		let fv = changes.feed;
		let overview = (fv.spaces, fv.deadlines, fv.progress, fv.teacher);
		let entities = (frame.clone(), self.home.clone());
		let extra = (fv.lessons, fv.models, changes.ask, self.lesson_start.version, has_left, has_right);
		self.models.home.of((overview, changes.home, now, corner.version, extra), || {
			let right_gap = super::corner::right_column_gap(feed, corner, None);
			HomeModel::new((feed, view), now, entities, ask_model, right_gap, (has_left, has_right), cx)
		})
	}

	pub(super) fn home_page(&mut self, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
		let model = self.build_home_model(frame, cx);
		Rc::new(move |room, window, cx| quiet::home(&model, room, window, cx))
	}

	pub(super) fn build_progress_model(&mut self, id: &SharedString, frame: &Entity<Frame>, cx: &App) -> Rc<ProgressModel> {
		let ask_model = self.cached_ask_model(Some(id.clone()), cx);
		let (feed, corner, changes, now, view) = (self.feed.read(cx), &self.corner, self.changes, self.now, self.view_state.state());
		let fv = changes.feed;
		let overview = (fv.spaces, fv.deadlines, fv.progress, fv.teacher);
		let entities = (frame.clone(), self.progress.clone(), self.files.clone());
		let sheet_id = self.cheat_sheet.read(cx).deadline_id.clone();
		let cheat_sheet_model = sheet_id.map(|dl_id| {
			let sheet = self.cheat_sheet.clone();
			self.models.cheat_sheet.of((fv.teacher, changes.cheat_sheet, dl_id), || CheatSheetModel::new(feed, sheet, cx))
		});
		let extra = (fv.lessons, fv.models, changes.ask, changes.files, changes.cheat_sheet, corner.version, self.lesson_start.version);
		self.models.progress.of((overview, changes.progress, now, id.clone(), extra), || {
			let right_gap = super::corner::right_column_gap(feed, corner, Some(id.as_ref()));
			ProgressModel::new((feed, view), id, now, entities, (ask_model, cheat_sheet_model), right_gap, cx)
		})
	}

	pub(super) fn progress_page(&mut self, id: &SharedString, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
		let model = self.build_progress_model(id, frame, cx);
		let space = ElementId::Name(format!("space:{id}").into());
		Rc::new(move |room, window, cx| window.with_element_namespace(space.clone(), |window| quiet::progress(&model, room, window, cx)))
	}

	/// Resolves a space file's display name from `Feed`, falling back to `file_id`.
	pub(super) fn space_file_name(&self, space_id: &SharedString, file_id: &SharedString, cx: &App) -> SharedString {
		self.feed
			.read(cx)
			.data()
			.progress
			.get(space_id)
			.and_then(|r| r.ready())
			.and_then(|p| p.space_files.iter().find(|f| &f.id == file_id).map(|f| f.name.clone()))
			.unwrap_or_else(|| file_id.clone())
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
		if workspace_key.as_ref() != HOME_WORKSPACE_KEY {
			self.files.update(cx, |files, cx| files.preview_space_file_at(&workspace_key, file_id.clone(), page, cx));
			let name = self.space_file_name(&workspace_key, &file_id, cx);
			self.ask_page.update(cx, |ask, cx| ask.set_inline_file(Some((file_id, name)), cx));
		}
		self.changes.home += 1;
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
		if workspace_key.as_ref() != HOME_WORKSPACE_KEY {
			self.ask_page.update(cx, |ask, cx| ask.set_inline_file(None, cx));
		}
		self.changes.home += 1;
		self.changes.progress += 1;
		self.changes.lesson += 1;
		cx.notify();
	}

	/// Switches the active right-column mode (`Plan`, `File`, or `Deadlines`) for `workspace_key`.
	pub(crate) fn select_right_tab(&mut self, workspace_key: SharedString, tab: RightTab, cx: &mut Context<Self>) {
		self.view_state.set_right_tab(&workspace_key, tab);
		self.changes.home += 1;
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
		self.changes.home += 1;
		self.changes.progress += 1;
		self.changes.lesson += 1;
		cx.notify();
	}

	/// Opens `deadline_id`'s cheat sheet inline in `space_id`'s middle sheet (falling back to
	/// `Place::CheatSheet` if no owning space can be resolved).
	pub(crate) fn open_cheat_sheet_inline(
		&mut self,
		space_hint: Option<SharedString>,
		deadline_id: SharedString,
		title: Option<SharedString>,
		cx: &mut Context<Self>,
	) {
		let (space_id, resolved_title) = {
			let data = self.feed.read(cx).data();
			let space_from_key = gs_core::study::cheat_sheet::space_id_from_sheet_key(&deadline_id).map(SharedString::from);
			let dl_match = data
				.deadlines
				.ready()
				.and_then(|d| d.open.iter().chain(&d.done_today).find(|x| x.id == deadline_id));
			let space_id = space_hint
				.or(space_from_key)
				.or_else(|| dl_match.map(|d| d.space_id.clone()))
				.or_else(|| self.active_space(cx));
			let fallback_title: SharedString = if let Some(t) = title.filter(|t| !t.is_empty()) {
				t
			} else if let Some(dl) = dl_match {
				format!("{} cheat sheet", dl.name).into()
			} else if let Some(sid) = &space_id
				&& let Some(sp) = data.spaces.ready().and_then(|list| list.iter().find(|s| &s.id == sid))
			{
				format!("{} cheat sheet", sp.name).into()
			} else {
				"Cheat sheet".into()
			};
			(space_id, fallback_title)
		};

		let Some(space_id) = space_id else {
			self.go(Place::CheatSheet(deadline_id), cx);
			return;
		};

		let target_place = Place::Space { id: space_id, page: SpacePage::Progress };
		if *self.place.shown() != target_place {
			self.go(target_place, cx);
		}
		self.ask_page.update(cx, |ask, cx| ask.set_inline_file(None, cx));
		self.cheat_sheet.update(cx, |sheet, cx| sheet.open_deadline(deadline_id.clone(), cx));
		self.progress
			.update(cx, |p, cx| p.open_inline(MiddleInline::CheatSheet { deadline_id, title: resolved_title }, cx));
		cx.notify();
	}

	/// Closes any file or cheat sheet currently open inline in Space's middle sheet, swapping back
	/// to the Space's teacher/composer/Earlier view.
	pub(crate) fn close_space_inline(&mut self, cx: &mut Context<Self>) {
		if !self.progress.read(cx).inline_open() {
			return;
		}
		if matches!(self.progress.read(cx).inline_shown(), MiddleInline::CheatSheet { .. }) {
			self.cheat_sheet.update(cx, |s, _| s.leave_sheet());
		}
		self.ask_page.update(cx, |ask, cx| ask.set_inline_file(None, cx));
		self.progress.update(cx, ProgressPage::close_inline);
		cx.notify();
	}

	/// Opens the Add a deadline dialog directly over Home or Space for `space_id`.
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
		let space_color = self
			.feed
			.read(cx)
			.data()
			.spaces
			.ready()
			.and_then(|spaces| spaces.iter().find(|s| s.id == space_id))
			.map(|s| s.color_index);
		let feed = self.feed.clone();
		let init = DeadlineDialogInit {
			app: self.app.clone(),
			space_id,
			space_color,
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

	/// True when `place` is a Space landing view whose space has a linked folder or study files.
	pub(crate) fn active_space_has_files(&self, cx: &App) -> bool {
		let Place::Space { id, page: SpacePage::Progress } = self.place.shown() else {
			return false;
		};
		self.feed.read(cx).data().space_has_folder_or_files(id)
	}

	/// Resolves the owning space id of a saved chat/lesson, or `None` for an unspaced Home chat.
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
			Place::Home => None,
			Place::SavedLesson(id) => self.lesson_space_id(id, cx),
			_ => place.space().cloned().or_else(|| self.last_space.clone()),
		}
	}

	/// True when at least one non-closed space exists (false on the empty New Learner view).
	pub(crate) fn has_open_spaces(&self, cx: &App) -> bool {
		self.feed.read(cx).data().spaces.ready().is_some_and(|spaces| spaces.iter().any(|s| !s.closed))
	}

	/// True when Home mounts its left `Chats` rail (at least one open space, any saved chat, or
	/// an active Home chat filter query).
	pub(crate) fn home_has_left(&self, cx: &App) -> bool {
		self.has_open_spaces(cx)
			|| self.feed.read(cx).data().lessons.ready().is_some_and(|rows| !rows.is_empty())
			|| !self.home.read(cx).chat_filter_query.is_empty()
	}

	/// True when Home's right column has content (at least one open space, an open deadline, or a
	/// teacher question card).
	pub(crate) fn home_has_right(&self, cx: &App) -> bool {
		if self.has_open_spaces(cx) {
			return true;
		}
		let feed = self.feed.read(cx);
		let has_deadline = feed.data().deadlines.ready().is_some_and(|d| !d.open.is_empty());
		let has_gap = super::corner::right_column_gap(feed, &self.corner, None).is_some();
		has_deadline || has_gap
	}

	/// Workspace key (`"home"` or owning space id) for the active workspace shell, or `None` on
	/// non-workspace pages (Graph, Deadline, Mock, CheatSheet, Settings).
	pub(crate) fn workspace_key_for_place(&self, cx: &App) -> Option<SharedString> {
		match self.place.shown() {
			Place::Home => Some(SharedString::from(HOME_WORKSPACE_KEY)),
			Place::Space { id, page: SpacePage::Progress } => Some(id.clone()),
			Place::SavedLesson(id) => Some(SharedString::from(workspace_key(self.lesson_space_id(id, cx).as_deref()).to_owned())),
			_ => None,
		}
	}

	/// True when the current screen displays a collapsible right column (`>= TWO_COL_AT` on Home
	/// with right content, any Space overview, or any chat with right content).
	pub(crate) fn has_right_column(&self, window: &Window, cx: &App) -> bool {
		let page_w = effective_page_width(window.viewport_size().width, self.activity.is_open(), self.activity_width(), cx);
		if !fits_two_columns(page_w) {
			return false;
		}
		match self.place.shown() {
			Place::Home => self.home_has_right(cx),
			Place::Space { page: SpacePage::Progress, .. } => true,
			Place::SavedLesson(id) => {
				if self.lesson_space_id(id, cx).is_some() {
					return true;
				}
				let lesson = self.lesson.read(cx);
				lesson.has_active_plan() || !lesson.kept.is_empty() || self.home_has_right(cx)
			}
			_ => false,
		}
	}

	/// Whether the current workspace's right column is open in `ViewState`.
	pub(crate) fn right_column_open(&self, cx: &App) -> bool {
		self.workspace_key_for_place(cx).is_some_and(|key| self.view_state.state().right_open(&key))
	}

	/// Whether the leading `[◧]` toggle reads as open: inline left column at `>= THREE_COL_AT`
	/// on workspace pages, or the overlay `Chats & files` drawer otherwise.
	pub(crate) fn left_column_open(&self, window: &Window, cx: &App) -> bool {
		if let Some(key) = self.inline_left_workspace(window, cx) {
			return self.view_state.state().left_open(&key);
		}
		self.file_tree.read(cx).open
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
		self.changes.home += 1;
		self.changes.progress += 1;
		self.changes.lesson += 1;
		cx.notify();
	}

	/// Saved Activity panel width clamped to its pane bounds.
	pub(super) fn activity_width(&self) -> Option<f32> {
		self.view_state.state().pane_width("activity", 260., 560.)
	}

	pub(super) fn inline_left_workspace(&self, window: &Window, cx: &App) -> Option<SharedString> {
		let page_w = effective_page_width(window.viewport_size().width, self.activity.is_open(), self.activity_width(), cx);
		if !fits_three_columns(page_w) {
			return None;
		}
		match self.place.shown() {
			Place::Home if self.home_has_left(cx) => Some(SharedString::from(HOME_WORKSPACE_KEY)),
			Place::Space { id, page: SpacePage::Progress } => Some(id.clone()),
			Place::SavedLesson(id) => {
				let sp = self.lesson_space_id(id, cx);
				Some(SharedString::from(workspace_key(sp.as_deref()).to_owned()))
			}
			_ => None,
		}
	}

	/// Toggles the inline left column (`ow-left`) on Home, Space overview, and `SavedLesson` at
	/// `>= THREE_COL_AT`, or the overlay `Chats & files` drawer at `< THREE_COL_AT` and other pages.
	pub(crate) fn toggle_file_tree(&mut self, window: &Window, cx: &mut Context<Self>) {
		if let Some(key) = self.inline_left_workspace(window, cx) {
			self.view_state.toggle_left_open(&key);
			if self.file_tree.read(cx).open {
				self.file_tree.update(cx, |drawer, cx| drawer.close(cx));
			}
			self.changes.home += 1;
			self.changes.progress += 1;
			self.changes.lesson += 1;
			cx.notify();
			return;
		}
		let fallback = self.feed.read(cx).data().spaces.ready().and_then(|spaces| spaces.iter().find(|s| !s.closed).map(|s| s.id.clone()));
		let default_space = self.active_space(cx).or(fallback);
		self.file_tree.update(cx, |drawer, cx| drawer.toggle(default_space, cx));
		cx.notify();
	}

	/// Opens the inline `Find chats` (or `Files` filter when focused in files) on Space overview
	/// at `>= THREE_COL_AT`, Home's `Find chats` on Home, or the Search palette otherwise.
	pub(crate) fn open_one_window_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if *self.place.shown() == Place::Home {
			self.open_home_find(window, cx);
			return;
		}
		let page_w = effective_page_width(window.viewport_size().width, self.activity.is_open(), self.activity_width(), cx);
		if let Place::Space { id, page: SpacePage::Progress } = self.place.shown().clone()
			&& fits_three_columns(page_w)
		{
			self.view_state.set_left_open(&id, true);
			self.changes.progress += 1;
			let has_files = self.feed.read(cx).data().space_has_folder_or_files(&id);
			let files_focused = {
				let prog = self.progress.read(cx);
				prog.files_filter_open || prog.files_filter_input.read(cx).focus_handle(cx).is_focused(window)
			};
			self.progress.update(cx, |p, cx| {
				if files_focused && has_files {
					p.open_files_filter(window, cx);
				} else {
					p.focus_chat_filter(window, cx);
				}
			});
			cx.notify();
		} else {
			self.show_search(window, cx);
		}
	}

	/// Opens Home's left column if hidden and focuses Home's inline `Find chats` field on wide
	/// windows, or opens the Search palette when the inline rail is not mounted.
	pub(crate) fn open_home_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let page_w = effective_page_width(window.viewport_size().width, self.activity.is_open(), self.activity_width(), cx);
		if fits_three_columns(page_w) && self.home_has_left(cx) {
			self.view_state.set_left_open(HOME_WORKSPACE_KEY, true);
			self.changes.home += 1;
			self.home.update(cx, |p, cx| p.focus_chat_filter(window, cx));
			cx.notify();
		} else {
			self.show_search(window, cx);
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

	fn run_add_files(&mut self, space_id: SharedString, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
		if paths.is_empty() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let space = space_id.to_string();
		self.one_window.io = bridge::read(
			cx,
			"one-window-add-files",
			move || copy_paths_into_space(&app, &space, &paths).map(|_| ()),
			move |frame, result, cx| {
				if let Err(why) = result.and_then(|r| r) {
					eprintln!("[frame] couldn't add files to space {space_id}: {why}");
					frame.notify_notice(NoticeSpec { space_color: None, words: why.into(), error: true, undo: None }, cx);
				}
			},
		);
	}

	fn run_link_folder(&mut self, space_id: SharedString, folder: String, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let space = space_id.to_string();
		self.one_window.io = bridge::read(
			cx,
			"one-window-link-folder",
			move || link_folder_now(&app, &space, &folder),
			move |frame, result, cx| {
				if let Err(why) = result.and_then(|r| r) {
					eprintln!("[frame] couldn't link folder to space {space_id}: {why}");
					frame.notify_notice(NoticeSpec { space_color: None, words: why.into(), error: true, undo: None }, cx);
				}
			},
		);
	}
}
