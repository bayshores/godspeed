//! Wraps an active Lesson (`Place::SavedLesson`) with the unified Study hub's collapsible
//! `Sessions` sidebar (`ctl:head:sessions`):
//! - Auto-collapsed on arrival so the 3-column open-book Lesson keeps 100% width
//! - Animates smoothly using `moves().pop` (`160 ms` enter / `110 ms` leave), respecting reduced motion
//! - Docked beside the Lesson when the Lesson keeps `>= 480 px`, otherwise takes the page room
//!   cleanly (matching narrow Activity and Document panels per `docs/ui-rules.md`).

use std::time::Duration;

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use super::ask::{SIDE_STANDARD, SIDE_WIDE};
use super::ask_chats::chats_column;
use super::lesson::{lesson, lesson_beside_sessions};
use crate::kit::reg_fills;
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::motion::Travel;
use crate::pages::ask::AskModel;
use crate::pages::lesson::LessonModel;

/// Minimum width the open-book Lesson must keep when the Sessions sidebar is docked beside it.
const LESSON_MIN_BESIDE: f32 = 480.;
/// Exact card-to-card gap between the Sessions sheet and the Lesson sheet (`docs/ui-rules.md`).
const DOCK_GAP: f32 = 24.;
/// Room width past which the docked rail expands to 340 pt while still giving a two-sheet lesson
/// spread at least 480 pt per sheet.
const RAIL_WIDE_AT: f32 = 1500.;

/// Renders the active Lesson with its optional collapsible Sessions sidebar.
pub(crate) fn study_lesson(
	lesson_model: &LessonModel,
	sessions_model: Option<&AskModel>,
	active_id: &SharedString,
	room: Room,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let Some(sessions) = sessions_model else {
		return lesson(lesson_model, room, window, cx);
	};
	let sidebar_state = sessions.ask.read(cx).lesson_sidebar_state();
	if !sidebar_state.open && sidebar_state.changed.is_none() {
		return lesson(lesson_model, room, window, cx);
	}
	let pop = cx.look().moves.pop;
	let progress = match sidebar_state.changed {
		Some(at) if sidebar_state.open => at.at(pop.enter, Duration::ZERO, Travel::Place, window, cx),
		Some(at) => 1. - at.at(pop.leave, Duration::ZERO, Travel::Place, window, cx),
		None => if sidebar_state.open { 1. } else { 0. },
	};
	if !sidebar_state.open && progress <= 0.001 {
		sessions.ask.update(cx, |page, _| page.clear_closed_sidebar());
		return lesson(lesson_model, room, window, cx);
	}

	let side_pad = cx.look().tokens.space.page_side.at(room.width);
	let side_w = if room.size.width >= px(RAIL_WIDE_AT) { px(SIDE_WIDE) } else { px(SIDE_STANDARD) };
	let docked = room.size.width >= side_w + side_pad + px(DOCK_GAP + LESSON_MIN_BESIDE);
	let region_id = reg_fills(&format!("study-lesson:{}", room.width.name()), "fills the page area while the Sessions sidebar sits beside or over the lesson");
	if !docked {
		let panel = chats_column(sessions, None, Some(active_id), true, window, cx);
		return div()
			.id(region_id)
			.size_full()
			.px(side_pad)
			.pt(px(20.))
			.pb(px(18.))
			.opacity(progress.clamp(0., 1.))
			.child(panel)
			.test_support()
			.into_any_element();
	}

	let shown_w = (side_w + side_pad) * progress.clamp(0., 1.);
	let sidebar = chats_column(sessions, Some(side_w), Some(active_id), false, window, cx);
	let rail = div()
		.flex_none()
		.w(shown_w)
		.h_full()
		.overflow_hidden()
		.opacity(progress.clamp(0., 1.))
		.child(div().w(side_w + side_pad).h_full().pl(side_pad).pt(px(20.)).pb(px(18.)).child(sidebar));

	let mut inner_size = room.size;
	inner_size.width = (room.size.width - shown_w).max(px(LESSON_MIN_BESIDE));
	let lesson_el = lesson_beside_sessions(lesson_model, Room::of(inner_size), px(DOCK_GAP), window, cx);
	h_flex()
		.id(region_id)
		.size_full()
		.min_w_0()
		.child(rail)
		.child(div().flex_1().min_w_0().h_full().child(lesson_el))
		.test_support()
		.into_any_element()
}
