//! The shortcuts list, which `?` and the app menu's "Keyboard shortcuts" open as a dialog: every key
//! of the app's one list that this system has, grouped as today's list groups them, "Everywhere"
//! then "In a lesson". Each row is the action's words with its keys at the right, one keycap per
//! key ("1-9" is one key). The groups stand side by side where the card has room, one under the
//! other where it has not.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, ScrollHandle, TestSupportExt as _, Window, div, px};

use super::keymap::{ACTIONS, Scope};
use super::keys;
use super::reg;
use super::scroll_edges::{SCROLL_GUTTER, with_panel_fades};
use super::words::{Role, Words};
use crate::look::ActiveLook as _;

/// Its name in test ids.
pub(crate) const NAME: &str = "shortcuts";
pub(crate) const TITLE: &str = "Keyboard shortcuts";
/// How wide its card is at most, as today's wide dialog.
pub(crate) const WIDTH: f32 = 720.;
/// The room two groups side by side need.
const TWO_COLUMNS: f32 = 600.;

/// The groups under the dialog's title, in a card `width` wide.
pub(crate) fn body(width: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let scroll = window.use_keyed_state("shortcuts:scroll", cx, |_, _| ScrollHandle::new()).read(cx).clone();
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let group = |scope: Scope| {
		let rows = ACTIONS.iter().filter(|action| action.scope == scope && action.here()).map(|action| {
			let caps = keys::cap_names(action.id).into_iter().enumerate().map(|(at, name)| keys::cap(name, bar.ink, NAME, &format!("{}-key-{at}", action.id)));
			h_flex().min_h(px(32.)).py(px(6.)).gap(px(16.)).child(div().flex_1().min_w_0().child(Words::new(action.label, Role::Ui, bar.ink).named(NAME, action.id).wraps())).child(h_flex().flex_none().gap(px(6.)).children(caps))
		});
		let head = scope.title();
		v_flex().flex_1().min_w_0().child(div().pb(px(4.)).child(Words::new(head, Role::Section, bar.muted).named(NAME, &head.to_lowercase().replace(' ', "-")))).children(rows)
	};
	let groups = Scope::ALL.map(group);
	// The card's padding is inside `width`.
	let room = width - tokens.dialog.padding * 2.;
	let columns = if room >= px(TWO_COLUMNS) { h_flex().items_start().gap(px(40.)).children(groups) } else { v_flex().gap(px(20.)).children(groups) };
	let list = div().id(reg("scroll:shortcuts")).w_full().flex_shrink_1().min_h_0().overflow_y_scroll().track_scroll(&scroll).child(columns).test_support();
	with_panel_fades(list, &scroll).mr(px(-SCROLL_GUTTER)).into_any_element()
}
