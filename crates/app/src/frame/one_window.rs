//! One Window frame actions: integrated Space Files column toggle (`Files ⌘B`), inline Files
//! filter (`⌘F`), Finder reveal, vault note launch, and native file/folder pickers.

use gpui_kit::{App, Context, SharedString, Window};

use super::Frame;
use crate::pages::progress::ProgressPage;
use crate::pages::{Place, SpacePage};

impl Frame {
	/// True when `place` is a Space landing view whose space has a linked folder or study files.
	pub(crate) fn active_space_has_files(&self, cx: &App) -> bool {
		let Place::Space { id, page: SpacePage::Progress } = self.place.shown() else {
			return false;
		};
		self.feed.read(cx).data().space_has_folder_or_files(id)
	}

	/// Toggles the integrated Space `Files` column on Space landing (when it has files/folder), or
	/// the global Quick File Tree drawer elsewhere (`⌘B` or top-bar `Files ⌘B`).
	pub(crate) fn toggle_file_tree(&mut self, cx: &mut Context<Self>) {
		if self.active_space_has_files(cx) {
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
		self.files.update(cx, |files, cx| {
			files.open_space(&space_id, self.window, cx);
			files.pick_files_to_add(cx);
		});
	}

	/// Opens the native folder picker and links the chosen folder to `space_id`.
	pub(crate) fn link_folder_to_space(&mut self, space_id: SharedString, cx: &mut Context<Self>) {
		self.files.update(cx, |files, cx| {
			files.open_space(&space_id, self.window, cx);
			files.pick_folder_to_link(cx);
		});
	}
}
