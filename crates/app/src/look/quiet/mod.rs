//! Quiet: the glass look, glass parts over the fog and its darkness, no lines anywhere.

mod ask_setup;
mod deadline_detail;
mod frame;
mod graph;
mod lesson;
mod bar_find;
mod lesson_head;
mod menu_row;
mod mock;
mod new_space;
mod plugin_tab;
mod progress;
mod settings;
mod tokens;
mod top_bar;

use gpui_kit::prelude::*;
use gpui_kit::{App, Div, IntoElement, Pixels, div};

use crate::look::ActiveLook as _;

#[cfg(target_os = "macos")]
pub(crate) use self::frame::traffic_lights;
pub(crate) use self::ask_setup::setup_foot;
pub(crate) use self::deadline_detail::{DeadlineDetailModel, deadline_detail};
pub(crate) use self::frame::{frame, window_background};
pub(crate) use self::lesson::{chat_least, chat_widest, lesson, lesson_middle_sheet};
pub(crate) use self::mock::mock;
pub(crate) use self::new_space::{NewSpaceModel, new_space};
pub(crate) use self::plugin_tab::{PluginTabModel, plugin_tab};
pub(crate) use self::progress::{open_right_file, progress, progress_overlays, space_right_deadlines_body, space_right_file_data};
pub(crate) use self::settings::{SettingsModel, settings};
pub(crate) use self::tokens::{MARKS_FLOOR, SPOT_SHARE, TILE_WHITE, WORDS_FLOOR, glass_looks, moves, tokens, words_on};
pub(crate) use self::top_bar::window_keys;
#[cfg(all(test, target_os = "macos"))]
pub(crate) use self::tokens::words;

/// A sparse page's `group` in `column`: the column's free height splits around the group, so its
/// top sits at the look's share of it, and neither part is under `least`.
fn sparse(column: Div, group: impl IntoElement, least: Pixels, cx: &App) -> Div {
	let share = cx.look().tokens.space.sparse_top;
	let grow = |share: f32| {
		let mut spacer = div().w_full().min_h(least);
		spacer.style().flex_grow = Some(share);
		spacer
	};
	column.child(grow(share)).child(group).child(grow(1. - share))
}
