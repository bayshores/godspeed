//! Top Bar (`reg:top-bar`): 48 high (`48..=56` with Text size) and no fill of its own; everything
//! in it is a glass tile 36 high, 4 apart. On the Mac the window buttons sit in their housing at
//! the left; then the tabs, "N more" and "+"; the drag band's free room; and the bar's keys, ending
//! 16 from the right, with the window's own keys after them on Windows and Linux. The open tab is
//! the one lit thing. Below 860 points a crowded page puts its words on a line above the tabs.

mod housing;
mod lit;
mod menus;
mod row;
mod tabs;
mod window_keys;

use std::time::Duration;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use crate::frame::window::drags;
use crate::kit::bar_tile::GAP;
use crate::kit::one_window::TWO_COL_AT;
use crate::kit::popup::{self, Bar};
use crate::kit::reg;
use crate::look::ActiveLook as _;
use crate::look::compose::{BarPage, FrameParts, Head};
use crate::look::tokens::BAR_TWO_LINE_AT;
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::pages::{Place, SpacePage};
use housing::traffic_gutter;
use menus::{app_menu, left_column_toggle, noise_word, page_actions, right_column_toggle, zoom_word};
use tabs::{TabLook, active_crumb, tabs};
use window_keys::window_keys;

/// From the bar's right edge to its last key.
const RIGHT_PAD: f32 = 16.;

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
			Head::CheatSheet { space: Some(s), .. } => Some(s.id.as_ref()),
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
		Head::CheatSheet { .. } => "sheet".into(),
		Head::Named => "named".into(),
	}
}

fn crumb_fade_key(parts: &FrameParts) -> SharedString {
	match &parts.place {
		Place::SavedLesson(id) => format!("lesson:{id}").into(),
		Place::Deadline(id) => format!("deadline:{id}").into(),
		Place::CheatSheet(id) => format!("sheet:{id}").into(),
		Place::Mock { space, mock } => format!("mock:{space}:{mock}").into(),
		_ => "none".into(),
	}
}

/// Whether the top bar wraps onto two lines for `(viewport, head, bar_page)`: single line at
/// `>= BAR_TWO_LINE_AT`, and single line below it unless the active page crowds the bar with
/// multi-word actions (or an open Graph Find field).
pub(crate) fn top_bar_is_two_lines(viewport: Pixels, head: &Head, bar_page: Option<&BarPage>, cx: &App) -> bool {
	if viewport >= px(BAR_TWO_LINE_AT) {
		return false;
	}
	match head {
		Head::Lesson { lesson, plugins, .. } => {
			let state = lesson.read(cx);
			state.find.is_some()
				|| state.panels.has_documents()
				|| state.panels.has_sheets()
				|| plugins.as_ref().is_some_and(|p| p.read(cx).plugins().and_then(|listed| listed.as_ref().ok()).is_some_and(|list| !list.is_empty()))
		}
		Head::CheatSheet { .. } | Head::Mock { .. } | Head::Deadline(_) | Head::Space { page: None, .. } => true,
		Head::Space { page: Some(SpacePage::Graph), .. } | Head::Named => {
			matches!(bar_page, Some(BarPage::Graph(g)) if g.read(cx).find_open)
		}
		_ => false,
	}
}

/// A row of the bar's keys, 4 apart.
fn keys_row() -> gpui_kit::Div {
	h_flex().flex_none().items_center().gap(px(GAP))
}

/// Draws the Top Bar: one line, or two when narrow (`< 860`) and crowded with multi-word page
/// actions.
pub(super) fn top_bar(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let viewport = window.viewport_size().width;
	let narrow = viewport < px(BAR_TWO_LINE_AT);
	let two_lines = parts.top_bar_two_lines;
	let compact = !two_lines && viewport < px(1080.);
	let (row_h, narrow_h) = {
		let tokens = &cx.look().tokens;
		(tokens.size.bar_h, tokens.size.bar_h_narrow)
	};

	let action_op = fade_on_change("actions", action_fade_key(parts), window, cx);
	let crumb_op = fade_on_change("crumb", crumb_fade_key(parts), window, cx);
	let left_toggle = left_column_toggle(parts, cx);
	let nav = nav_tabs(parts, narrow || compact, crumb_op, window, cx);
	let actions = page_actions(parts, narrow || compact, window, cx).map(|el| div().flex_none().flex().items_center().opacity(action_op).child(el));
	let zoom = zoom_word(parts, window, cx);
	let right_toggle = right_column_toggle(parts, cx);
	let noise = noise_word(parts, window, cx);
	let menu = app_menu(parts, window, cx);
	let window_buttons = window_keys(window, cx);
	// The bar's keys end 16 from the right, or 4 before the window's own keys.
	let end_pad = px(if window_buttons.is_none() { RIGHT_PAD } else { GAP });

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
			.child(keys_row().children(left_toggle).children(actions));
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
			.child(keys_row().children(zoom).children(noise).child(menu))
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
		.child(keys_row().children(zoom).children(left_toggle).children(actions).children(right_toggle).children(noise).child(menu));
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

/// Home and the open spaces as tabs, the open one lit, with "N more" and "+".
fn nav_tabs(parts: &FrameParts, compact: bool, crumb_op: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let show_lesson_crumb = window.viewport_size().width < px(TWO_COL_AT);
	let open_space = active_space_id(parts).filter(|id| parts.spaces.iter().any(|space| space.id.as_ref() == *id));
	let unspaced_lesson = active_space_id(parts).is_none() && matches!(parts.place, Place::SavedLesson(_));
	let home_open = parts.place == Place::Home || unspaced_lesson;
	let lesson_head = matches!(parts.head, Head::Lesson { .. });
	let home_crumb = unspaced_lesson && show_lesson_crumb && lesson_head;
	let space_crumb = open_space.is_some()
		&& match &parts.head {
			Head::Lesson { .. } => show_lesson_crumb,
			Head::Deadline(_) | Head::CheatSheet { .. } | Head::Mock { .. } => true,
			_ => false,
		};
	let session_crumb = show_lesson_crumb && lesson_head && (home_crumb || open_space.is_some());
	let look = TabLook { compact, session_crumb };
	let crumb = (space_crumb || home_crumb).then(|| active_crumb(parts, cx.look().tokens.bar.ink, crumb_op, (compact, show_lesson_crumb), window, cx)).flatten();
	row::tab_row(parts, tabs(parts, (open_space, home_open), (space_crumb, home_crumb), look), crumb, look, window, cx)
}
