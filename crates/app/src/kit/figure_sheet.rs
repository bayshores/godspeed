//! The inset a picture lies in in the reading column: a diagram, a figure the teacher drew or a
//! printed page. Its keys stand in a bar above the picture, always shown, so none lies on it.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Hsla, MouseButton, SharedString, TestSupportExt as _, div, px};

use super::keys::{Key, KeyKind};
use super::sheet::inset;
use super::words::{Role, Words};
use super::{ctl, reg};

/// A key on a figure's bar, `ctl:<page>:<thing>`: an icon and its words in `tone`.
pub(crate) fn figure_key(page: &str, thing: &str, icon: IconName, words: impl Into<SharedString>, tone: Hsla) -> Key {
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::OnRaised)
		.aria_label(words.clone())
		.small()
		.min_h(px(30.))
		.px(px(8.))
		.gap(px(5.))
		.child(Icon::new(icon).size(px(13.)).text_color(tone))
		.child(Words::new(words, Role::Ui, tone).named(page, thing))
}

/// The sheet `reg:<region>` with `keys` right-aligned in a bar above `picture`, which is centered.
pub(crate) fn figure_sheet(region: &str, keys: Vec<AnyElement>, picture: impl IntoElement, cx: &App) -> AnyElement {
	// A press on the bar is the bar's own, so a picture that opens on a click does not take it too.
	let bar = h_flex().w_full().justify_end().gap(px(6.)).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).children(keys);
	inset(cx)
		.id(reg(region))
		.w_full()
		.flex()
		.flex_col()
		.p(px(14.))
		.gap(px(8.))
		.child(bar)
		.child(div().w_full().flex().justify_center().child(picture))
		.test_support()
		.into_any_element()
}
