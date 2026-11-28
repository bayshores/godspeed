//! The error line: what could not be read, in the page's words, over a "Try again" key that reads
//! it again. It stands where the part that failed would be.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Window, px};

use super::keys;
use super::words::{Role, Words};
use crate::look::ActiveLook as _;

/// `words` named `txt:<page>:<thing>`, and its key `ctl:<page>:<thing>-retry`.
pub(crate) fn error_line(page: &str, thing: &str, words: &'static str, retry: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	v_flex()
		.items_center()
		.gap(px(12.))
		.child(Words::new(words, Role::Body, tokens.text.two).named(page, thing))
		.child(keys::plain(page, &format!("{thing}-retry"), "Try again", cx).on_click(move |_, window, cx| retry(window, cx)))
		.into_any_element()
}
