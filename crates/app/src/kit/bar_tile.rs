//! The top bar's tiles: every key the bar holds is a glass tile of the bar's tile height, made
//! here, apart from the parts drawn on the open tab's lit glass. A tile keeps the window draggable
//! around it and opens its tip under the bar.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::*;
use gpui_kit::{App, SharedString, px};

use super::ctl;
use super::keys::{Key, KeyKind};
use super::words::{Role, Words};
use crate::look::ActiveLook as _;

/// Between two tiles.
pub(crate) const GAP: f32 = 4.;
/// A tile's room left and right of what it holds.
pub(crate) const PAD_X: f32 = 14.;
/// Between the things one tile holds: a tab's name and its tags, a word and its key cap.
pub(crate) const INSIDE_GAP: f32 = 8.;
/// An icon on a square tile.
pub(crate) const ICON: f32 = 18.;

/// A bare tile, for a caller that fills it.
pub(crate) fn tile(page: &str, thing: &str, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl(page, thing), KeyKind::BarTile).h(tokens.size.bar_tile_h()).px(px(PAD_X)).gap(px(INSIDE_GAP)).corner(tokens.radius.key)
}

/// A tile with words: a page's action, Noise, Menu.
pub(crate) fn words(page: &str, thing: &str, label: impl Into<SharedString>, cx: &App) -> Key {
	let ink = cx.look().tokens.bar.ink;
	tile(page, thing, cx).child(Words::new(label, Role::Ui, ink).fixed().named(page, thing))
}

/// A square tile with an icon, which its tip names.
pub(crate) fn icon(page: &str, thing: &str, icon: IconName, tip: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	tile(page, thing, cx).w(tokens.size.bar_tile_h()).px(px(0.)).justify_center().tip(tip).child(Icon::new(icon).size(px(ICON)).text_color(tokens.bar.ink))
}
