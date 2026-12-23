//! The tools of a file's row in a space's sidebar: copy its name or its path, mention it in a
//! chat, show it in the file browser, rename it and move it to the Trash.

use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{App, ClipboardItem, Context, Entity, SharedString, Subscription, Task, WeakEntity, Window};

use crate::bridge;
use crate::derive::one_window::LeftFileRow;
use crate::frame::Frame;
use crate::kit::dialog;
use crate::kit::notice::NoticeSpec;
use crate::later::update_later;
use crate::records::files_ops::{check_name, move_entry_now, names_trashed_with, reveal_or_open_path, space_file_place, trash_file_now};

const NOT_FOUND: &str = "Can't find this file on your computer.";

/// A file of a space's linked folder, by its path inside that folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LinkedFile {
	pub(crate) space: SharedString,
	pub(crate) path: SharedString,
	pub(crate) name: SharedString,
}

/// The question before a file moves to the Trash.
pub(crate) struct TrashAsk {
	space: SharedString,
	file: LeftFileRow,
	/// The names of the files that go: a .tex and its PDF go together.
	names: Vec<String>,
	pub(crate) open: dialog::Open,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
}

impl TrashAsk {
	/// The question's title and its words.
	pub(crate) fn words(&self) -> (SharedString, SharedString) {
		trash_words(&self.file.name, self.file.linked, &self.names)
	}
}

/// The title and the words of the question before `name` goes to the Trash with the files `names`.
/// A linked file put back from the Trash is in its folder again, so in the space; one copied into
/// the space has to be added again.
fn trash_words(name: &str, linked: bool, names: &[String]) -> (SharedString, SharedString) {
	if let [first, second] = names {
		let body = format!("{first} and {second} belong together, so both move to your Trash and leave this space along with their facts. To have them back, take them out of the Trash and add them again.");
		return ("Move 2 files to Trash?".into(), body.into());
	}
	let back = if linked { "You can restore it from Trash later." } else { "To have it back, take it out of the Trash and add it again." };
	(format!("Move {name} to Trash?").into(), format!("This file moves to your Trash and leaves this space along with its facts. {back}").into())
}

pub(crate) struct SpaceFileTools {
	app: Option<Arc<gs_services::App>>,
	frame: WeakEntity<Frame>,
	/// The file whose row is its name's field, and that file's id.
	renaming: Option<(SharedString, LinkedFile)>,
	pub(crate) name_input: Entity<InputState>,
	pub(crate) trash: Option<TrashAsk>,
	/// A rename is out.
	saving_name: bool,
	_rename: Task<()>,
	_trash: Task<()>,
	_enter: Subscription,
}

impl SpaceFileTools {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("File name"));
		let enter = cx.subscribe_in(&name_input, window, |tools, _, event, _, cx| {
			if matches!(event, InputEvent::PressEnter { .. }) {
				tools.commit_rename(cx);
			}
		});
		Self { app, frame, renaming: None, name_input, trash: None, saving_name: false, _rename: Task::ready(()), _trash: Task::ready(()), _enter: enter }
	}

	/// The id of the file being renamed.
	pub(crate) fn renaming(&self) -> Option<&SharedString> {
		self.renaming.as_ref().map(|(id, _)| id)
	}

	/// The space of the file being renamed.
	pub(crate) fn renaming_in(&self) -> Option<&SharedString> {
		self.renaming.as_ref().map(|(_, file)| &file.space)
	}

	pub(crate) fn copy_name(&self, name: String, cx: &mut App) {
		copy_with_notice(&self.frame, name, "Copied name".into(), cx);
	}

	/// Copies `file`, the file's name or its path in the linked folder, as code to paste into a chat.
	pub(crate) fn mention(&self, file: &str, cx: &mut App) {
		let mention = format!("`{}`", file.replace('`', ""));
		let said = format!("Copied {mention} to mention in chat").into();
		copy_with_notice(&self.frame, mention, said, cx);
	}

	/// Copies where the file is on this computer.
	pub(crate) fn copy_path(&self, space: &str, file_id: &str, cx: &mut App) {
		match self.app.as_ref().and_then(|app| space_file_place(app, space, file_id)) {
			Some((path, _)) => copy_with_notice(&self.frame, path, "Copied path".into(), cx),
			None => tell(&self.frame, NOT_FOUND.into(), true, cx),
		}
	}

	pub(crate) fn show(&self, space: &str, file_id: &str, cx: &mut App) {
		let shown = self.app.as_ref().and_then(|app| space_file_place(app, space, file_id)).ok_or_else(|| NOT_FOUND.to_owned()).and_then(|(path, _)| reveal_or_open_path(&path, true));
		if let Err(why) = shown {
			tell(&self.frame, why.into(), true, cx);
		}
	}

	pub(crate) fn start_rename(&mut self, file_id: SharedString, file: LinkedFile, window: &mut Window, cx: &mut Context<Self>) {
		self.name_input.update(cx, |input, cx| {
			input.set_value(file.name.clone(), window, cx);
			input.focus(window, cx);
		});
		self.renaming = Some((file_id, file));
		cx.notify();
	}

	/// Gives the row its name back, and says whether a name was being changed.
	pub(crate) fn cancel_rename(&mut self, cx: &mut Context<Self>) -> bool {
		let was = self.renaming.take().is_some();
		if was {
			cx.notify();
		}
		was
	}

	/// Gives the file the name in the field, in the folder it is in. An empty or unchanged name
	/// changes nothing, and a name no file can have is refused with the field left open.
	pub(crate) fn commit_rename(&mut self, cx: &mut Context<Self>) {
		if self.saving_name {
			return;
		}
		let name = self.name_input.read(cx).value().trim().to_owned();
		// The path below would read a slash as a folder and move the file there.
		let is_new = !name.is_empty() && self.renaming.as_ref().is_some_and(|(_, file)| file.name.as_ref() != name);
		if is_new && let Err(why) = check_name(&name) {
			tell(&self.frame, why.into(), true, cx);
			return;
		}
		let Some((_, file)) = self.renaming.take() else { return };
		cx.notify();
		let Some(app) = self.app.clone().filter(|_| is_new) else { return };
		let to = match file.path.rsplit_once('/') {
			Some((folder, _)) => format!("{folder}/{name}"),
			None => name,
		};
		self.saving_name = true;
		self._rename = bridge::read(cx, "file-rename", move || move_entry_now(&app, &file.space, &file.path, &to), |tools, renamed, cx| {
			tools.saving_name = false;
			if let Err(why) = renamed.and_then(|done| done) {
				tell(&tools.frame, why.into(), true, cx);
			}
		});
	}

	pub(crate) fn ask_trash(&mut self, space: SharedString, file: LeftFileRow, window: &mut Window, cx: &mut Context<Self>) {
		let back = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		let names = self.app.as_ref().map(|app| names_trashed_with(app, &space, &file.id)).unwrap_or_default();
		self.trash = Some(TrashAsk { space, file, names, open: dialog::Open::new(back, window, cx), busy: false, error: None });
		cx.notify();
	}

	pub(crate) fn close_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(ask) = self.trash.as_mut().filter(|ask| !ask.busy) {
			ask.open.close(window, cx);
		}
		cx.notify();
	}

	pub(crate) fn finish_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else {
			self.close_trash(window, cx);
			return;
		};
		let Some(ask) = self.trash.as_mut().filter(|ask| !ask.busy) else { return };
		ask.busy = true;
		ask.error = None;
		let (space, file_id, window) = (ask.space.clone(), ask.file.id.clone(), window.window_handle());
		cx.notify();
		self._trash = bridge::read(cx, "file-trash", move || trash_file_now(&app, &space, &file_id), move |tools, trashed, cx| {
			let Some(ask) = tools.trash.as_mut() else { return };
			ask.busy = false;
			match trashed.and_then(|done| done) {
				// Closed on a later turn, so the focus goes back cleanly.
				Ok(()) => update_later(window, cx.entity(), cx, SpaceFileTools::close_trash),
				Err(why) => ask.error = Some(why.into()),
			}
			cx.notify();
		});
	}
}

/// Says `words` in a notice on the frame, for what no page on screen shows.
pub(super) fn tell(frame: &WeakEntity<Frame>, words: SharedString, error: bool, cx: &mut App) {
	if let Err(gone) = frame.update(cx, |frame, cx| frame.notify_notice(NoticeSpec { space_color: None, words: words.clone(), error, key: None }, cx)) {
		eprintln!("[notice] no window to say \"{words}\" in: {gone}");
	}
}

/// Copies `text` to the clipboard and says `said` in a notice on the frame.
pub(crate) fn copy_with_notice(frame: &WeakEntity<Frame>, text: String, said: SharedString, cx: &mut App) {
	cx.write_to_clipboard(ClipboardItem::new_string(text));
	tell(frame, said, false, cx);
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_trash_question_names_every_file_that_goes_and_how_to_have_it_back() {
		let (title, body) = trash_words("HW 3.pdf", false, &["HW 3.tex".to_owned(), "HW 3.pdf".to_owned()]);
		assert_eq!(title, "Move 2 files to Trash?");
		assert!(body.starts_with("HW 3.tex and HW 3.pdf belong together"), "{body}");

		let (title, copied) = trash_words("Notes.md", false, &["Notes.md".to_owned()]);
		assert_eq!(title, "Move Notes.md to Trash?");
		assert!(copied.ends_with("add it again."), "{copied}");
		assert!(trash_words("Notes.md", true, &["Notes.md".to_owned()]).1.ends_with("You can restore it from Trash later."));
	}
}
