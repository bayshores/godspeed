//! Top Bar (`reg:top-bar`): 48 high (`48..=56` with Text size) and no fill of its own; everything
//! in it is a glass tile 36 high, 4 apart. On the Mac the window buttons sit in their housing at
//! the left; then the tabs, "N more" and "+"; the drag band's free room; and the bar's keys, ending
//! 16 from the right, with the window's own keys after them on Windows and Linux. The open tab is
//! the one lit thing. Where one line cannot hold them, a page's own words go on a line above the
//! tabs (`lines.rs`), and the bar moves between its two forms rather than jumping. Between two
//! pages the words both have glide and the others fade (`page_words.rs`). Crowded, the tabs
//! shorten their names, then take their compact look, before any folds (`crowded.rs`).

mod crowded;
mod cut;
mod grow;
mod housing;
mod lines;
mod lit;
mod menus;
mod more;
mod page_words;
mod plugins;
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
use crate::kit::one_window::fits_two_columns;
use crate::kit::popup::{self, Bar};
use crate::kit::reg;
use crate::look::ActiveLook as _;
use crate::look::compose::{FrameParts, Head};
use crate::look::moves::Move;
use crate::motion::{self, Travel};
use crate::motion::moment::Moment;
use crate::pages::activity::Doing;
use crate::pages::Place;
use grow::Grow;
use housing::{lead, traffic_gutter};
use lines::{Beside, Fold, Group, Lines, Measures};
use menus::{app_menu, noise_word, page_words, search_key, teacher_key, zoom_word};
pub(super) use menus::sidebar_key;
pub(super) use page_words::BarWord;
pub(super) use plugins::{BarPlugin, plugins_word};
use row::{BarForm, RowBeside};
use tabs::{TabLook, active_crumb, crumb_least, tabs};
pub(crate) use window_keys::window_keys;

/// From the bar's right edge to its last key.
const RIGHT_PAD: f32 = 16.;

/// Tracks the last seen key and when it changed so the crumb and the size word animate.
struct KeyClock {
	key: SharedString,
	changed: Option<Moment>,
}

/// Minimum opacity on frame 0 when the crumb changes so it never blanks out completely during route
/// switches.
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

/// The span of `bar`, one line of the two-line bar, from a clear layer behind its keys. An id on the
/// line itself would be in the path of every key in it, so an open sheet's key would be a new one
/// when the bar changes form, and the sheet undrawn for a frame, without the keyboard after it.
fn line_span(bar: Bar, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
	let span = popup::bar_span(bar, window, cx);
	div().id(reg(bar.name())).absolute().inset_0().on_prepaint(move |bounds, _, _| span.set(Some((bounds.top(), bounds.bottom())))).test_support()
}

/// More than a hand drags a window's edge between two frames: a window this much narrower than on
/// the frame before took its new size in one step, as tiling or leaving full screen does.
const ONE_STEP: f32 = 40.;

/// Whether the window narrowed in one step since the frame before. A window's resize is not an
/// animation, and the tabs' old layout no longer fits it, so the tab row then takes its new layout
/// at once. The bar's form and its words still glide, inside the new width.
fn narrowed_in_one_step(window: &mut Window, cx: &mut App) -> bool {
	let width = f32::from(window.viewport_size().width);
	let was = window.use_keyed_state(ElementId::Name("top-bar:width".into()), cx, |_, _| width);
	let narrowed = *was.read(cx) - width > ONE_STEP;
	was.update(cx, |was, _| *was = width);
	narrowed
}

/// Draws the Top Bar: one line, or two where one line cannot hold it, and the frames between the
/// two (`lines.rs`).
pub(super) fn top_bar(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let viewport = window.viewport_size().width;
	let at_once = narrowed_in_one_step(window, cx);
	// The page's words keep their compact look under this width, however crowded the tabs are; their
	// room travels between the two looks.
	let words_look = if viewport < px(WIDE_FROM) { 0. } else { 1. };
	let words_move = if at_once { Move::NONE } else { cx.look().moves.glide };
	let words_wide = motion::to("top-bar:words-room", words_look, words_move, Travel::Place, window, cx);
	let (row_h, narrow_h) = {
		let tokens = &cx.look().tokens;
		(tokens.size.bar_h, tokens.size.bar_h_narrow)
	};

	let crumb_op = fade_on_change("crumb", crumb_fade_key(parts), window, cx);
	let grow = grow::teacher_key_width(parts.doing == Doing::NeedsYou, window, cx);
	let words_still = (words_wide - words_look).abs() < 1e-3;
	// The page's words with the right column's toggle.
	let words = page_words::gather(page_words(parts, words_wide, window, cx), window, cx);
	let measures = lines::measures(parts.place.clone(), (parts.text_size.to_bits(), words.rest, words_still), window, cx);
	let window_buttons = window_keys(window, cx);
	// The bar's keys end 16 from the right, or 4 before the window's own keys.
	let end_pad = px(if window_buttons.is_none() { RIGHT_PAD } else { GAP });
	let lead = lead(parts, cx);
	let beside = Beside { teacher: grow::needs_you_width(window, cx), square: f32::from(cx.look().tokens.size.bar_tile_h()), end_pad: f32::from(end_pad), lead };
	let (nav, lines) = nav_tabs(parts, (measures, &beside), (crumb_op, at_once), grow, window, cx);
	let zoom = zoom_word(parts, window, cx);
	let noise = noise_word(parts, window, cx);
	let search = search_key(parts, window, cx);
	let teacher = lines.measured(Group::Teacher, teacher_key(parts, grow.shown, window, cx));
	let menu = app_menu(parts, window, cx);
	let two_lines = lines.two();
	dialog::set_top_bar(true, two_lines, cx);
	let (words, words_width) = words.draw(lines.slid(), window, cx);
	let keys = keys_row().children(noise).child(search).child(teacher).child(menu).into_any_element();
	if !lines.settled() {
		let parts = lines::Parts { nav, zoom, words, words_width, keys, window_buttons, lead };
		return lines::between(&lines, parts, (row_h, narrow_h), end_pad, window, cx);
	}
	let zoom = zoom.map(|zoom| lines.measured(Group::Zoom, zoom));
	let keys = lines.measured(Group::Keys, keys);
	let window_buttons = window_buttons.map(|buttons| lines.measured(Group::Window, buttons));

	if two_lines {
		// Each line is a bar of its own to the pop-ups, so a page word's menu hangs from its line
		// and covers the tabs while it is open. Keep `window_buttons` outside the drag band so
		// Windows hit-testing sees their Min/Max/Close areas first.
		let upper_band = drags(h_flex())
			.flex_1()
			.min_w_0()
			.h_full()
			.pr(end_pad)
			.items_center()
			.child(traffic_gutter(lead, cx))
			.child(div().flex_1().min_w(px(GAP)).h_full())
			.children(words);
		let line_one = h_flex().relative().w_full().h(row_h).items_center().child(line_span(Bar::TopUpper, window, cx)).child(upper_band).children(window_buttons);
		let line_two = drags(h_flex())
			.relative()
			.w_full()
			.h(row_h)
			.pl(px(RIGHT_PAD))
			.pr(px(RIGHT_PAD))
			.gap(px(GAP))
			.items_center()
			.child(line_span(Bar::TopLower, window, cx))
			.child(nav)
			.child(keys_row().children(zoom).child(keys));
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
		.child(traffic_gutter(lead, cx))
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
/// has no tab: its crumb stands before the tabs. With `at_once` the row and the crumb's room are in
/// their new layout on this frame.
fn nav_tabs(parts: &FrameParts, (measures, beside): (Measures, &Beside), (crumb_op, at_once): (f32, bool), grow: Grow, window: &mut Window, cx: &mut App) -> (AnyElement, Lines) {
	let open_space = active_space_id(parts).filter(|id| parts.spaces.iter().any(|space| space.id.as_ref() == *id));
	let lesson_head = matches!(parts.head, Head::Lesson { .. });
	let loose_crumb = lesson_head && active_space_id(parts).is_none() && matches!(parts.place, Place::SavedLesson(_));
	let viewport = window.viewport_size().width;
	// A chat in no space is drawn as on a narrow page at every width, so its crumb always shows.
	let show_lesson_crumb = loose_crumb || !fits_two_columns(parts.page_width(window), cx);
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
		(false, false) => BarForm::ToOne(lines.nav_room(beside, f32::from(viewport)).map(|room| (room - before).max(0.))),
		(false, true) => BarForm::ToTwo,
	};
	let wide = crowded::wide(fold.fill.wide.0, loose_crumb, (&lines, beside), f32::from(viewport), window, cx);
	let look = looks[usize::from(wide)];
	// The crumb's room travels between the two looks, so what stands after it moves there.
	let glide = if at_once { Move::NONE } else { cx.look().moves.glide };
	let toward = motion::to("top-bar:crumb-room", if wide { 1. } else { 0. }, glide, Travel::Place, window, cx);
	// The teacher's key: the room it will still take as it grows, and the room past that the bar
	// keeps for it to read "Needs you", plus what a chat's crumb before the row can still grow into.
	let crumb_to_come = if loose_crumb && wide { crowded::crumb_to_come(toward) } else { 0. };
	let key = (grow.still_to_come(), beside.teacher - grow.shown.max(grow.target) + crumb_to_come);
	let crumb = has_crumb.then(|| active_crumb(parts, cx.look().tokens.bar.ink, crumb_op, (toward, show_lesson_crumb, space_crumb), window, cx)).flatten();
	let tabs = if wide { wide_tabs } else { compact_tabs };
	if !loose_crumb {
		let beside = RowBeside { crumb: crumb.map(IntoElement::into_any_element), before: None, key };
		return (row::tab_row(parts, tabs, beside, look, (form, at_once), window, cx), lines);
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
	let row = row::tab_row(parts, tabs, RowBeside { crumb: None, before: crumb_shows, key }, look, (form, at_once), window, cx);
	// The row lays its tiles out by hand, so it keeps its least room here and the crumb gives way.
	let row = h_flex().flex_1().min_w(px(row_least)).h_full().child(row);
	let crumb = crumb.map(|crumb| crowded::measured_crumb(crumb, toward, window, cx));
	(h_flex().flex_1().min_w_0().h_full().items_center().gap(px(GAP)).children(crumb).child(row).into_any_element(), lines)
}

/// A width `wide` of the way from what it is on the compact bar to what it is on the wide one.
pub(super) fn between_looks(on_compact: f32, on_wide: f32, wide: f32) -> f32 {
	on_compact + (on_wide - on_compact) * wide
}
