//! The quiet Copy key beside a command the learner pastes in a terminal.

use gpui_kit::{App, ClipboardItem};

use crate::kit::keys::{self, Key};

/// A quiet key that puts `command` on the clipboard, then tells the page (`copied`), whose flag
/// makes the key read "Copied" (`was_copied`) until the page is left.
pub(crate) fn command_copy_key(page: &str, thing: &str, command: String, was_copied: bool, copied: impl Fn(&mut App) + 'static, cx: &App) -> Key {
	keys::quiet(page, thing, if was_copied { "Copied" } else { "Copy" }, cx).on_click(move |_, _, cx| {
		cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
		copied(cx);
	})
}
