//! The top bar's tiles: every key the bar holds is a glass tile of the bar's tile height, made
//! here, apart from the parts drawn on the open tab's lit glass. A tile keeps the window draggable
//! around it and opens its tip under the bar.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, SharedString, TestSupportExt as _, Window, div, px};

use super::glass;
use super::{clipping, ctl};
use super::keys::{Key, KeyKind};
use super::words::{Role, Words, bar_width_of};
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;

/// Between two tiles.
pub(crate) const GAP: f32 = 4.;
/// A tile's room left and right of what it holds.
pub(crate) const PAD_X: f32 = 14.;
/// Between the things one tile holds: a tab's name and its tags, a word and its key cap.
pub(crate) const INSIDE_GAP: f32 = 8.;
/// An icon on a square tile.
pub(crate) const ICON: f32 = 18.;

/// A part of a tile on its way in or out, as a tab's tag or a word's key cap, by its `name`: it and
/// the gap before it take `open` of their `room`, and it shows `fade` of itself; whole, it takes its
/// own width. The box clips the part on purpose while it is on its way.
pub(crate) fn sharing(part: impl IntoElement, name: &str, room: f32, (open, fade): (f32, f32)) -> AnyElement {
	let el = clipping(div(), &format!("bar-share:{name}")).flex_none();
	let el = if open < 1. { el.ml(px(-INSIDE_GAP * (1. - open))).w(px(room * open)) } else { el };
	let el = if fade < 1. { el.opacity(fade) } else { el };
	el.child(part).test_support().into_any_element()
}

/// A bare tile, for a caller that fills it.
pub(crate) fn tile(page: &str, thing: &str, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl(page, thing), KeyKind::BarTile).h(tokens.size.bar_tile_h()).px(px(PAD_X)).gap(px(INSIDE_GAP)).corner(tokens.radius.key)
}

/// A bare tile that takes no click or focus, for a tile riding out of the row.
pub(crate) fn still(cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	let glass = Glass { radius: tokens.radius.key, ..tokens.glass.tile };
	div().relative().flex().items_center().flex_none().h(tokens.size.bar_tile_h()).px(px(PAD_X)).gap(px(INSIDE_GAP)).child(glass::backdrop(glass))
}

/// A tile with words: a page's action, Noise, Menu.
pub(crate) fn words(page: &str, thing: &str, label: impl Into<SharedString>, cx: &App) -> Key {
	let ink = cx.look().tokens.bar.ink;
	tile(page, thing, cx).child(Words::new(label, Role::Ui, ink).fixed().named(page, thing))
}

/// How wide a tile with words is at rest.
pub(crate) fn words_width(label: &str, window: &Window, cx: &App) -> f32 {
	2. * PAD_X + f32::from(bar_width_of(label, Role::Ui, false, window, cx))
}

/// A square tile with an icon, which its tip names.
pub(crate) fn icon(page: &str, thing: &str, icon: IconName, tip: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	tile(page, thing, cx).w(tokens.size.bar_tile_h()).px(px(0.)).justify_center().tip(tip).child(Icon::new(icon).size(px(ICON)).text_color(tokens.bar.ink))
}
