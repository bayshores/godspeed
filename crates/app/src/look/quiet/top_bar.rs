//! Top Bar (`reg:top-bar`): 48 high (`48..=56` with Text size) and no fill of its own; everything
//! in it is a glass tile 36 high, 4 apart. On the Mac the window buttons sit in their housing at
//! the left; then the tabs, "N more" and "+"; the drag band's free room; and the bar's keys, ending
//! 16 from the right, with the window's own keys after them on Windows and Linux. The open tab is
//! the one lit thing. Where one line cannot hold them, a page's own words go on a line above the
//! tabs (`lines.rs`), and the bar moves between its two forms rather than jumping.

mod grow;
mod housing;
mod lines;
mod lit;
mod menus;
mod row;
mod tabs;
mod window_keys;

use std::time::Duration;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, SharedString, TestSupportExt as _, Window, div, px};

use crate::frame::window::drags;
use crate::kit::bar_tile::GAP;
use crate::kit::dialog;
use crate::kit::one_window::TWO_COL_AT;
use crate::kit::popup::{self, Bar};
use crate::kit::reg;
use crate::look::ActiveLook as _;
use crate::look::compose::{FrameParts, Head};
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::pages::activity::Doing;
use crate::pages::{Place, SpacePage};
use grow::Grow;
use housing::traffic_gutter;
use lines::{Group, OneLine};
use menus::{app_menu, left_column_toggle, noise_word, page_actions, right_column_toggle, search_key, teacher_key, zoom_word};
use tabs::{TabLook, active_crumb, tabs};
use window_keys::window_keys;

/// From the bar's right edge to its last key.
const RIGHT_PAD: f32 = 16.;

/// Below this width the tabs and the page's words take their compact look.
const COMPACT_AT: f32 = 1080.;

/// Tracks the last seen key and when it changed so bar actions and crumb animate.
struct KeyClock {
	key: SharedString,
	changed: Option<Moment>,
}

/// Minimum opacity on frame 0 when the top bar's action set or crumb changes so controls never
/// blank out completely during route switches.
const ACTION_FADE_FLOOR: f32 = 0.72;

fn fade_on_change(slot_id: &str, key: SharedString, window: &mut Window, cx: &mut App) -> f32 {
	let clock = window.use_keyed_state(ElementId::Name(format!("bar-fade:{slot_id}").into()), cx, |_, _| KeyClock { key: key.clone(), changed: None });
	if clock.read(cx).key != key {
		clock.update(cx, |state, cx| {
			state.key = key;
			state.changed = Some(Moment::now(cx));
		});
	}
	match clock.read(cx).changed {
		Some(at) => {
			let t = at.at(cx.look().moves.arrive, Duration::ZERO, Travel::Tone, window, cx);
			ACTION_FADE_FLOOR + (1. - ACTION_FADE_FLOOR) * t
		}
		None => 1.,
	}
}

fn active_space_id(parts: &FrameParts) -> Option<&str> {
	match &parts.place {
		Place::Space { id, .. } | Place::Plugin { space: id, .. } | Place::Mock { space: id, .. } => Some(id.as_ref()),
		_ => match &parts.head {
			Head::Lesson { space: Some(s), .. } => Some(s.id.as_ref()),
			Head::Mock { space: Some(s), .. } => Some(s.id.as_ref()),
			Head::Deadline(info) => info.space.as_ref().map(|s| s.id.as_ref()),
			_ => None,
		},
	}
}

/// Keys right-side top-bar actions by action-set kind (not space/lesson IDs) so switching between
/// spaces or lessons with the same actions keeps them continuously visible at full opacity.
fn action_fade_key(parts: &FrameParts) -> SharedString {
	match &parts.head {
		Head::Home | Head::Lesson { space: None, .. } => "home".into(),
		Head::Space { page: Some(SpacePage::Progress), .. } | Head::Lesson { space: Some(_), .. } => "space-progress".into(),
		Head::Space { page: Some(SpacePage::Graph), .. } => "space-graph".into(),
		Head::Space { .. } => "space-other".into(),
		Head::Mock { .. } => "mock".into(),
		Head::Deadline(_) => "deadline".into(),
		Head::Named => "named".into(),
	}
}

fn crumb_fade_key(parts: &FrameParts) -> SharedString {
	match &parts.place {
		Place::SavedLesson(id) => format!("lesson:{id}").into(),
		Place::Deadline(id) => format!("deadline:{id}").into(),
		Place::Mock { space, mock } => format!("mock:{space}:{mock}").into(),
		_ => "none".into(),
	}
}

/// A row of the bar's keys, 4 apart.
fn keys_row() -> gpui_kit::Div {
	h_flex().flex_none().items_center().gap(px(GAP))
}

/// Draws the Top Bar: one line, or two where one line cannot hold it, and the frames between the
/// two (`lines.rs`).
pub(super) fn top_bar(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let viewport = window.viewport_size().width;
	let compact = viewport < px(COMPACT_AT);
	let (row_h, narrow_h, square) = {
		let tokens = &cx.look().tokens;
		(tokens.size.bar_h, tokens.size.bar_h_narrow, tokens.size.bar_tile_h())
	};

	let action_op = fade_on_change("actions", action_fade_key(parts), window, cx);
	let crumb_op = fade_on_change("crumb", crumb_fade_key(parts), window, cx);
	let grow = grow::teacher_key_width(parts.doing == Doing::NeedsYou, window, cx);
	let measures = lines::measures((parts.place.clone(), compact), window, cx);
	let left_toggle = left_column_toggle(parts, cx);
	let (nav, tabs_least) = nav_tabs(parts, (compact, crumb_op), grow, window, cx);
	let actions = page_actions(parts, compact, window, cx).map(|el| div().flex_none().flex().items_center().opacity(action_op).child(el));
	let zoom = zoom_word(parts, window, cx);
	let right_toggle = right_column_toggle(parts, cx);
	let noise = noise_word(parts, window, cx);
	let search = search_key(parts, window, cx);
	let teacher = measures.measured(Group::Teacher, teacher_key(parts, grow.shown, window, cx));
	let menu = app_menu(parts, window, cx);
	let window_buttons = window_keys(window, cx);
	// The bar's keys end 16 from the right, or 4 before the window's own keys.
	let end_pad = px(if window_buttons.is_none() { RIGHT_PAD } else { GAP });
	let holds = OneLine {
		tabs: tabs_least,
		teacher: grow::needs_you_width(window, cx),
		right_toggle: if right_toggle.is_some() { f32::from(square) } else { 0. },
		end_pad: f32::from(end_pad),
	};
	let lines = measures.lines(&holds, f32::from(viewport), window, cx);
	let two_lines = lines.two();
	dialog::set_top_bar(true, two_lines, cx);
	// The page's words with the column toggles; the right column's toggle is on the one line only.
	let right_toggle = right_toggle.filter(|_| !two_lines);
	let words = (left_toggle.is_some() || actions.is_some() || right_toggle.is_some()).then(|| keys_row().children(left_toggle).children(actions).children(right_toggle).into_any_element());
	let keys = keys_row().children(noise).child(search).child(teacher).child(menu).into_any_element();
	if !lines.settled() {
		let parts = lines::Parts { nav, zoom, words, keys, window_buttons };
		return lines::between(&lines, parts, (row_h, narrow_h), end_pad, window, cx);
	}
	let words = words.map(|words| lines.measured(Group::Words, words));
	let zoom = zoom.map(|zoom| lines.measured(Group::Zoom, zoom));
	let keys = lines.measured(Group::Keys, keys);
	let window_buttons = window_buttons.map(|buttons| lines.measured(Group::Window, buttons));

	if two_lines {
		// Each line is a bar of its own to the pop-ups, so a page word's menu hangs from its line
		// and covers the tabs while it is open. Keep `window_buttons` outside the drag band so
		// Windows hit-testing sees their Min/Max/Close areas first.
		let (upper, lower) = (popup::bar_span(Bar::TopUpper, window, cx), popup::bar_span(Bar::TopLower, window, cx));
		let upper_band = drags(h_flex())
			.flex_1()
			.min_w_0()
			.h_full()
			.pr(end_pad)
			.items_center()
			.child(traffic_gutter(cx))
			.child(div().flex_1().min_w(px(GAP)).h_full())
			.children(words);
		let line_one = h_flex()
			.id(reg(Bar::TopUpper.name()))
			.w_full()
			.h(row_h)
			.items_center()
			.child(upper_band)
			.children(window_buttons)
			.on_prepaint(move |bounds, _, _| upper.set(Some((bounds.top(), bounds.bottom()))))
			.test_support();
		let line_two = drags(h_flex())
			.id(reg(Bar::TopLower.name()))
			.w_full()
			.h(row_h)
			.px(px(RIGHT_PAD))
			.gap(px(GAP))
			.items_center()
			.child(nav)
			.child(keys_row().children(zoom).child(keys))
			.on_prepaint(move |bounds, _, _| lower.set(Some((bounds.top(), bounds.bottom()))))
			.test_support();
		return v_flex().id(reg(Bar::Top.name())).w_full().h(narrow_h).flex_none().child(line_one).child(line_two).test_support().into_any_element();
	}

	let span = popup::bar_span(Bar::Top, window, cx);
	let band = drags(h_flex())
		.flex_1()
		.min_w_0()
		.h_full()
		.pr(end_pad)
		.gap(px(GAP))
		.items_center()
		.child(traffic_gutter(cx))
		.child(nav)
		// The size word comes and goes first in the row, so no other key moves with it.
		.child(keys_row().children(zoom).children(words).child(keys));
	h_flex()
		.id(reg(Bar::Top.name()))
		.w_full()
		.h(row_h)
		.flex_none()
		.items_center()
		.child(band)
		.children(window_buttons)
		.on_prepaint(move |bounds, _, _| span.set(Some((bounds.top(), bounds.bottom()))))
		.test_support()
		.into_any_element()
}

/// Home and the open spaces as tabs, the open one lit, with "N more" and "+", laid out for the room
/// the teacher's key leaves once it has grown; and the least room they take with the open tab's
/// name whole.
fn nav_tabs(parts: &FrameParts, (compact, crumb_op): (bool, f32), grow: Grow, window: &mut Window, cx: &mut App) -> (AnyElement, f32) {
	let show_lesson_crumb = window.viewport_size().width < px(TWO_COL_AT);
	let open_space = active_space_id(parts).filter(|id| parts.spaces.iter().any(|space| space.id.as_ref() == *id));
	let unspaced_lesson = active_space_id(parts).is_none() && matches!(parts.place, Place::SavedLesson(_));
	let home_open = parts.place == Place::Home || unspaced_lesson;
	let lesson_head = matches!(parts.head, Head::Lesson { .. });
	let home_crumb = unspaced_lesson && show_lesson_crumb && lesson_head;
	let space_crumb = open_space.is_some()
		&& match &parts.head {
			Head::Lesson { .. } => show_lesson_crumb,
			Head::Deadline(_) | Head::Mock { .. } => true,
			_ => false,
		};
	let session_crumb = show_lesson_crumb && lesson_head && (home_crumb || open_space.is_some());
	let look = TabLook { compact, session_crumb };
	let crumb = (space_crumb || home_crumb).then(|| active_crumb(parts, cx.look().tokens.bar.ink, crumb_op, (compact, show_lesson_crumb), window, cx)).flatten();
	let (crumb, crumb_least) = crumb.map_or((None, 0.), |(crumb, least)| (Some(crumb), least));
	let tabs = tabs(parts, (open_space, home_open), (space_crumb, home_crumb), look);
	let least = row::least(&tabs, look, crumb_least, window, cx);
	(row::tab_row(parts, tabs, (crumb, grow.still_to_come()), look, window, cx), least)
}
