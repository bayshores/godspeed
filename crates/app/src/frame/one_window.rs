//! One Window frame actions: integrated Space Files column toggle (`Files ⌘B`), inline Files
//! filter (`⌘F`), Finder reveal, vault note launch, and native file/folder pickers.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::{App, AppContext as _, Context, ElementId, Entity, SharedString, Task, Window};

use super::Frame;
use crate::bridge;
use crate::kit::deadlines::model::DeadlineSeed;
use crate::kit::files_in::{PickOptions, pick_paths};
use crate::kit::notice::NoticeSpec;
use crate::kit::one_window::{effective_page_width, fits_three_columns};
use crate::look::quiet;
use crate::motion::travel::PageRenderer;
use crate::pages::cheat_sheet::CheatSheetModel;
use crate::pages::deadline_dialog_state::{DeadlineDialogInit, DeadlineDialogState};
use crate::pages::home::HomeModel;
use crate::pages::progress::{MiddleInline, ProgressModel, ProgressPage};
use crate::pages::{Place, SpacePage};
use crate::records::files_ops::{copy_paths_into_space, link_folder_now};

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
	pub(super) fn home_page(&mut self, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
		let ask_model = self.cached_ask_model(None, self.last_space.clone(), cx);
		let (feed, corner, changes, now) = (self.feed.read(cx), &self.corner, self.changes, self.now);
		let fv = changes.feed;
		let overview = (fv.spaces, fv.deadlines, fv.progress, fv.teacher);
		let entities = (frame.clone(), self.home.clone());
		let extra = (fv.lessons, fv.models, changes.ask, self.lesson_start.version, self.last_space.clone());
		let model = self.models.home.of((overview, changes.home, now, corner.version, extra), || {
			let right_gap = super::corner::right_column_gap(feed, corner, None);
			HomeModel::new(feed, now, entities, ask_model, right_gap, cx)
		});
		Rc::new(move |room, window, cx| quiet::home(&model, room, window, cx))
	}

	pub(super) fn progress_page(&mut self, id: &SharedString, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
		let ask_model = self.cached_ask_model(None, Some(id.clone()), cx);
		let (feed, corner, changes, now) = (self.feed.read(cx), &self.corner, self.changes, self.now);
		let fv = changes.feed;
		let overview = (fv.spaces, fv.deadlines, fv.progress, fv.teacher);
		let entities = (frame.clone(), self.progress.clone(), self.files.clone());
		let sheet_id = self.cheat_sheet.read(cx).deadline_id.clone();
		let cheat_sheet_model = sheet_id.map(|dl_id| {
			let sheet = self.cheat_sheet.clone();
			self.models.cheat_sheet.of((fv.teacher, changes.cheat_sheet, dl_id), || CheatSheetModel::new(feed, sheet, cx))
		});
		let extra = (fv.lessons, fv.models, changes.ask, changes.files, changes.cheat_sheet, corner.version, self.lesson_start.version);
		let model = self.models.progress.of((overview, changes.progress, now, id.clone(), extra), || {
			let right_gap = super::corner::right_column_gap(feed, corner, Some(id.as_ref()));
			ProgressModel::new(feed, id, now, entities, (ask_model, cheat_sheet_model), right_gap, cx)
		});
		let space = ElementId::Name(format!("space:{id}").into());
		Rc::new(move |room, window, cx| window.with_element_namespace(space.clone(), |window| quiet::progress(&model, room, window, cx)))
	}

	/// Opens `file_id` inline in `space_id`'s middle sheet (swapping the middle sheet interior
	/// while keeping the 3-column Space shell and highlighting the file in the left column).
	pub(crate) fn open_inline_file(&mut self, space_id: SharedString, file_id: SharedString, cx: &mut Context<Self>) {
		let name: SharedString = self
			.feed
			.read(cx)
			.data()
			.progress
			.get(&space_id)
			.and_then(|r| r.ready())
			.and_then(|p| p.space_files.iter().find(|f| f.id == file_id).map(|f| f.name.clone()))
			.unwrap_or_else(|| file_id.clone());

		let target_place = Place::Space { id: space_id.clone(), page: SpacePage::Progress };
		if *self.place.shown() != target_place {
			self.go(target_place, cx);
		}
		if matches!(self.progress.read(cx).inline_shown(), MiddleInline::CheatSheet { .. }) {
			self.cheat_sheet.update(cx, |s, _| s.leave_sheet());
		}
		self.files.update(cx, |files, cx| files.preview_space_file(&space_id, file_id.clone(), cx));
		self.ask_page.update(cx, |ask, cx| ask.set_inline_file(Some((file_id.clone(), name.clone())), cx));
		self.progress.update(cx, |p, cx| p.open_inline(MiddleInline::File { file_id, name }, cx));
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

	/// Saved Activity panel width clamped to its pane bounds.
	pub(super) fn activity_width(&self) -> Option<f32> {
		self.view_state.state().pane_width("activity", 260., 560.)
	}

	/// Toggles the integrated Space `Files` column on wide Space landing (when it has files/folder),
	/// or the global Quick File Tree drawer at narrow widths (`< THREE_COL_AT`) and other pages.
	pub(crate) fn toggle_file_tree(&mut self, window: &Window, cx: &mut Context<Self>) {
		let page_w = effective_page_width(window.viewport_size().width, self.activity.is_open(), self.activity_width(), cx);
		if self.active_space_has_files(cx) && fits_three_columns(page_w) {
			self.progress.update(cx, ProgressPage::toggle_files_col);
			cx.notify();
			return;
		}
		let fallback = self.feed.read(cx).data().spaces.ready().and_then(|spaces| spaces.iter().find(|s| !s.closed).map(|s| s.id.clone()));
		let default_space = self.active_space(cx).or(fallback);
		self.file_tree.update(cx, |drawer, cx| drawer.toggle(default_space, cx));
		cx.notify();
	}

	/// Opens the inline Files filter on Space landing (if the space has files), or Search sessions.
	pub(crate) fn open_one_window_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.active_space_has_files(cx) {
			self.progress.update(cx, |p, cx| p.open_files_filter(window, cx));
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
