//! Quiet: a near-black window with one rounded panel inset in it, a sidebar on the window's own
//! tone, no lines anywhere.

mod ask;
mod ask_chats;
mod ask_dialogs;
mod ask_ideas;
mod ask_setup;
mod cheat_sheet;
mod deadline_detail;
mod deadlines;
mod files;
mod frame;
mod graph;
mod home;
mod home_next_card;
mod home_change_date;
mod home_next_outline;
mod home_sparse;
mod lesson;
mod bar_find;
mod lesson_head;
mod menu_row;
mod mock;
mod plugin_tab;
mod progress;
mod progress_continue;
mod progress_dialogs;
mod progress_lessons;
mod progress_now;
mod progress_side;
mod settings;
mod strip;
mod study_lesson;
mod tokens;
mod top_bar;

use gpui_kit::prelude::*;
use gpui_kit::{App, Div, IntoElement, Pixels, div};

use crate::look::ActiveLook as _;

#[cfg(target_os = "macos")]
pub(crate) use self::frame::traffic_lights;
pub(crate) use self::ask::ask;
pub(crate) use self::ask_dialogs::study_modals;
#[cfg(all(test, target_os = "macos"))]
pub(crate) use self::ask::ideas_scroll;
pub(crate) use self::cheat_sheet::cheat_sheet;
pub(crate) use self::deadline_detail::{DeadlineDetailModel, deadline_detail};
pub(crate) use self::deadlines::{DeadlinesModel, deadlines};
pub(crate) use self::files::{FilesModel, files};
pub(crate) use self::frame::frame;
pub(crate) use self::graph::graph;
pub(crate) use self::home::home;
pub(crate) use self::mock::mock;
pub(crate) use self::plugin_tab::{PluginTabModel, plugin_tab};
pub(crate) use self::progress::progress;
pub(crate) use self::settings::{SettingsModel, settings};
pub(crate) use self::study_lesson::study_lesson;
pub(crate) use self::tokens::{moves, tokens};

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
