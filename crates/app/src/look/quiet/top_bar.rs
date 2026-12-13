//! Top Bar (`reg:top-bar`): 48 high (`48..=56` with Text size) and no fill of its own; everything
//! in it is a glass tile 36 high, 4 apart. On the Mac the window buttons sit in their housing at
//! the left; then the tabs, "N more" and "+"; the drag band's free room; and the bar's keys, ending
//! 16 from the right, with the window's own keys after them on Windows and Linux. The open tab is
//! the one lit thing. Where one line cannot hold them, a page's own words go on a line above the
//! tabs (`lines.rs`), and the bar moves between its two forms rather than jumping. Crowded, the
//! tabs shorten their names, then take their compact look, before any folds (`crowded.rs`).

mod crowded;
mod cut;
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

use crate::derive::bar_look::WIDE_FROM;
use crate::frame::window::drags;
use crate::kit::bar_tile::GAP;
use crate::kit::dialog;
use crate::kit::one_window::TWO_COL_AT;
use crate::kit::popup::{self, Bar};
use crate::kit::reg;
use crate::look::ActiveLook as _;
use crate::look::compose::{FrameParts, Head};
use crate::motion::{self, Travel};
use crate::motion::moment::Moment;
use crate::pages::activity::Doing;
use crate::pages::{Place, SpacePage};
use grow::Grow;
use housing::traffic_gutter;
use lines::{Beside, Fold, Group, Lines, Measures};
use menus::{app_menu, left_column_toggle, noise_word, page_actions, right_column_toggle, search_key, teacher_key, zoom_word};
use row::{BarForm, RowBeside};
use tabs::{TabLook, active_crumb, crumb_least, tabs};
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
			_ => None,
		},
	}
}

/// Keys right-side top-bar actions by action-set kind (not space/lesson IDs) so switching between
/// spaces or lessons with the same actions keeps them continuously visible at full opacity.
fn action_fade_key(parts: &FrameParts) -> SharedString {
	match &parts.head {
		Head::NewSpace | Head::Lesson { space: None, .. } => "no-space".into(),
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
	// The page's words keep their compact look under this width, however crowded the tabs are; their
	// room travels between the two looks. On a chat in a space, the right column's toggle travels in
	// and out across `TWO_COL_AT` on the same glide so the words beside it never jump.
	let words_look = if viewport < px(WIDE_FROM) { 0. } else { 1. };
	let words_wide = motion::to("top-bar:words-room", words_look, cx.look().moves.glide, Travel::Place, window, cx);
	let spaced_lesson = matches!(parts.head, Head::Lesson { space: Some(_), .. });
	let two_col_look = if viewport < px(TWO_COL_AT) { 0. } else { 1. };
	let two_col = motion::to("top-bar:two-col", two_col_look, cx.look().moves.glide, Travel::Place, window, cx);
	let (row_h, narrow_h) = {
		let tokens = &cx.look().tokens;
		(tokens.size.bar_h, tokens.size.bar_h_narrow)
	};

	let action_op = fade_on_change("actions", action_fade_key(parts), window, cx);
	let crumb_op = fade_on_change("crumb", crumb_fade_key(parts), window, cx);
	let grow = grow::teacher_key_width(parts.doing == Doing::NeedsYou, window, cx);
	let words_still = (words_wide - words_look).abs() < 1e-3 && (!spaced_lesson || (two_col - two_col_look).abs() < 1e-3);
	let measures = lines::measures((parts.place.clone(), viewport < px(WIDE_FROM), parts.has_right_column, parts.text_size.to_bits()), words_still, window, cx);
	let left_toggle = left_column_toggle(parts, cx);
	let right_toggle = right_column_toggle(parts, if spaced_lesson { two_col } else { 0. }, cx);
	let window_buttons = window_keys(window, cx);
	// The bar's keys end 16 from the right, or 4 before the window's own keys.
	let end_pad = px(if window_buttons.is_none() { RIGHT_PAD } else { GAP });
	let beside = Beside { teacher: grow::needs_you_width(window, cx), square: f32::from(cx.look().tokens.size.bar_tile_h()), end_pad: f32::from(end_pad) };
	let (nav, lines) = nav_tabs(parts, (measures, &beside), crumb_op, grow, window, cx);
	let actions = page_actions(parts, words_wide, window, cx).map(|el| div().flex_none().flex().items_center().opacity(action_op).child(el));
	let zoom = zoom_word(parts, window, cx);
	let noise = noise_word(parts, window, cx);
	let search = search_key(parts, window, cx);
	let teacher = lines.measured(Group::Teacher, teacher_key(parts, grow.shown, window, cx));
	let menu = app_menu(parts, window, cx);
	let two_lines = lines.two();
	dialog::set_top_bar(true, two_lines, cx);
	// The page's words with the column toggles.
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

/// The open spaces as tabs, the open one lit, with "N more" and "+", laid out for the room the
/// teacher's key leaves once it has grown, in the wide look while it shows every tab with every
/// name at its least (`crowded.rs`); and the bar's form chosen for this frame. A chat in no space
/// has no tab: its crumb stands before the tabs.
fn nav_tabs(parts: &FrameParts, (measures, beside): (Measures, &Beside), crumb_op: f32, grow: Grow, window: &mut Window, cx: &mut App) -> (AnyElement, Lines) {
	let open_space = active_space_id(parts).filter(|id| parts.spaces.iter().any(|space| space.id.as_ref() == *id));
	let lesson_head = matches!(parts.head, Head::Lesson { .. });
	let loose_crumb = lesson_head && active_space_id(parts).is_none() && matches!(parts.place, Place::SavedLesson(_));
	let viewport = window.viewport_size().width;
	// A chat in no space is drawn as on a narrow window at every width, so its crumb always shows.
	let show_lesson_crumb = loose_crumb || viewport < px(TWO_COL_AT);
	let space_crumb = open_space.is_some()
		&& match &parts.head {
			Head::Lesson { .. } => show_lesson_crumb,
			Head::Deadline(_) | Head::Mock { .. } => true,
			_ => false,
		};
	let session_crumb = show_lesson_crumb && lesson_head && (loose_crumb || open_space.is_some());
	let looks = [true, false].map(|compact| TabLook { compact, session_crumb });
	let [compact_tabs, wide_tabs] = looks.map(|look| tabs(parts, open_space, space_crumb, look, window, cx));
	let fill = row::fill((&compact_tabs, looks[0]), (&wide_tabs, looks[1]), window, cx);
	let has_crumb = space_crumb || loose_crumb;
	let crumb_min = if has_crumb { crumb_least(parts, (show_lesson_crumb, space_crumb), window, cx) } else { 0. };
	// The least the row takes is in the compact look, which the bar takes before a tab folds.
	let row_least = row::least(&compact_tabs, if loose_crumb { 0. } else { crumb_min }, window, cx);
	// The crumb as drawn on the frame before, which the tabs' room is counted after.
	let before = if loose_crumb { crowded::drawn_crumb(window, cx).map_or(0., |drawn| drawn + GAP) } else { 0. };
	let fold = Fold { least: if loose_crumb { row_least + crumb_min + GAP } else { row_least }, fill, before };
	// Choose the bar's form first so the tabs' look reads this frame's room, not the frame before.
	let lines = measures.lines(beside, &fold, f32::from(viewport), window, cx);
	let form = match (lines.settled(), lines.two()) {
		(true, _) => BarForm::Settled,
		(false, false) => BarForm::ToOne,
		(false, true) => BarForm::ToTwo,
	};
	let wide = crowded::wide(fold.fill.wide.0, loose_crumb, (&lines, beside), f32::from(viewport), window, cx);
	let look = looks[usize::from(wide)];
	// The crumb's room travels between the two looks, so what stands after it moves there.
	let toward = motion::to("top-bar:crumb-room", if wide { 1. } else { 0. }, cx.look().moves.glide, Travel::Place, window, cx);
	// The teacher's key: the room it will still take as it grows, and the room past that the bar
	// keeps for it to read "Needs you", plus what a chat's crumb before the row can still grow into.
	let crumb_to_come = if loose_crumb && wide { crowded::crumb_to_come(toward) } else { 0. };
	let key = (grow.still_to_come(), beside.teacher - grow.shown.max(grow.target) + crumb_to_come);
	let crumb = has_crumb.then(|| active_crumb(parts, cx.look().tokens.bar.ink, crumb_op, (toward, show_lesson_crumb, space_crumb), window, cx)).flatten();
	let tabs = if wide { wide_tabs } else { compact_tabs };
	if !loose_crumb {
		let beside = RowBeside { crumb: crumb.map(IntoElement::into_any_element), before: None, key };
		return (row::tab_row(parts, tabs, beside, look, form, window, cx), lines);
	}
	// What the crumb shows, so the tiles travel when it changes and ride the row's edge while it only
	// grows or shrinks.
	let crumb_shows = match &parts.head {
		Head::Lesson { lesson, .. } => {
			let page = lesson.read(cx);
			Some((page.title().clone(), page.panels.rename.is_some()))
		}
		_ => None,
	};
	let row = row::tab_row(parts, tabs, RowBeside { crumb: None, before: crumb_shows, key }, look, form, window, cx);
	// The row lays its tiles out by hand, so it keeps its least room here and the crumb gives way.
	let row = h_flex().flex_1().min_w(px(row_least)).h_full().child(row);
	let crumb = crumb.map(|crumb| crowded::measured_crumb(crumb, toward, window, cx));
	(h_flex().flex_1().min_w_0().h_full().items_center().gap(px(GAP)).children(crumb).child(row).into_any_element(), lines)
}

/// A width `wide` of the way from what it is on the compact bar to what it is on the wide one.
pub(super) fn between_looks(on_compact: f32, on_wide: f32, wide: f32) -> f32 {
	on_compact + (on_wide - on_compact) * wide
}
