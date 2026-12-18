//! The top bar's tab row: across window widths and space counts nothing overlaps or leaves the
//! window and every tab is shown or in "N more"; the lit glass glides frame by frame; tiles travel
//! without jumps when tabs fold, also when the teacher's key grows to "Needs you"; and the bar's
//! screens pass the layout gate and the keyboard.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, point, px, size};
use gs_base::clock;
use gs_json::json;

use super::lesson_fixture::{self, CHAT_ID};
use super::rules::{self, Found};
use super::{FRAME, HEIGHT, check_frame_rules, click_and_settle, frames_asked_at_rest, open, settle, tab_to, views};
use crate::derive::activity::TalkSummary;
use crate::frame::Frame;
use crate::headless;
use crate::kit::bar_tile::PAD_X;
use crate::kit::{ctl, popup, reg};
use crate::look::compose::Width;
use crate::look::derive_theme::luminance;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::activity::ActivitySnapshot;
use crate::records::feed::Snapshot;
use crate::records::progress::SpaceProgress;
use crate::records::spaces::Space;

const NAMES: [&str; 6] = [
	"Introduction to probability and statistical inference",
	"Spanish",
	"Linear algebra",
	"Organic chemistry with laboratory",
	"Art",
	"History of the early modern Mediterranean world",
];

/// A space's id: the first three are the ones the data's deadlines name.
fn space_id(at: usize) -> String {
	["spc_prob", "spc_span", "spc_lin"].get(at).map_or_else(|| format!("spc_{at}"), |id| (*id).to_owned())
}

/// The usual data with `count` spaces, long names among them.
pub(super) fn with_spaces(count: usize, now: i64) -> Snapshot {
	let mut snap = views::with_data(now);
	let list: Vec<Space> = (0..count).map(|at| Space::from_summary(&json!({ "id": space_id(at), "name": NAMES[at % NAMES.len()], "color": at % 8 }))).collect();
	snap.progress = list.iter().map(|space| (space.id.clone(), Read::Ready(SpaceProgress::default()))).collect();
	snap.spaces = Read::Ready(list);
	snap
}

fn space(at: usize) -> Place {
	Place::Space { id: space_id(at).into(), page: SpacePage::Progress }
}

/// Resizes the window to `width` and lets it settle.
pub(super) fn resize(cx: &mut HeadlessAppContext, window: AnyWindowHandle, width: f32) {
	resize_now(cx, window, width);
	settle(cx, window);
}

/// Resizes the window to `width`, with no frame drawn yet.
pub(super) fn resize_now(cx: &mut HeadlessAppContext, window: AnyWindowHandle, width: f32) {
	super::resize(cx, window, size(px(width), px(HEIGHT)));
}

pub(super) fn found(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<Found> {
	cx.update_window(window, |_, window, _| Found::all(&window.elements())).unwrap()
}

/// A tab's key: a space's, never a space's `⋮`.
fn is_tab(name: &str) -> bool {
	name.starts_with("ctl:nav:space-") && !name.starts_with("ctl:nav:space-more-")
}

/// How many tabs "N more" holds, read from its menu's rows; none without it.
fn folded(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> usize {
	if cx.update_window(window, |_, window, _| window.try_find(ctl("nav", "more-spaces")).is_none()).unwrap() {
		return 0;
	}
	click_and_settle(cx, window, ctl("nav", "more-spaces"));
	let rows = found(cx, window).iter().filter(|el| el.name.starts_with("ctl:menu:open-")).count();
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(cx, window);
	rows
}

/// Every 20 points from 720 to 1500 and 2200, with the first and last space open.
fn sweep(count: usize) {
	let now = clock::now_ms();
	let mut breaches = Vec::new();
	for (place, open_tab) in [(space(0), format!("ctl:nav:space-{}", space_id(0))), (space(count - 1), format!("ctl:nav:space-{}", space_id(count - 1)))] {
		let (mut cx, window, _) = open(720., move |_| with_spaces(count, now), place.clone());
		for width in (720..=1500).step_by(20).chain([2200]) {
			resize(&mut cx, window, width as f32);
			let viewport = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
			let bar = rules::within(found(&mut cx, window), "reg:top-bar");
			let at = format!("{count} spaces, {place:?}, {width} pt");
			let rules_broken = [rules::inside_the_window(&bar, viewport), rules::not_covered(&bar), rules::tabs_in_row(&bar)].concat();
			breaches.extend(rules_broken.into_iter().map(|breach| format!("{at}: {breach}")));
			if !bar.iter().any(|el| el.name == open_tab) {
				breaches.push(format!("{at}: the open tab {open_tab} is not shown"));
			}
			for key in bar.iter().filter(|el| el.name.starts_with("ctl:")) {
				let square = ["ctl:nav:add-space", "ctl:head:sidebar", "ctl:head:right-col"].contains(&key.name.as_str());
				let (w, h) = (f32::from(key.bounds.size.width), f32::from(key.bounds.size.height));
				if (h - 36.).abs() > 0.5 || (square && (w - 36.).abs() > 0.5) {
					breaches.push(format!("{at}: {} is {w:.1} by {h:.1}, not a 36 point {}", key.name, if square { "square tile" } else { "high key" }));
				}
			}
			let shown = bar.iter().filter(|el| is_tab(&el.name)).count();
			let hidden = folded(&mut cx, window);
			if shown + hidden != count {
				breaches.push(format!("{at}: {shown} tabs shown and {hidden} in N more, not {count}"));
			}
		}
	}
	assert!(breaches.is_empty(), "{}", breaches.join("\n"));
}

#[test]
fn the_tab_row_holds_at_every_width_with_one_space() {
	sweep(1);
}

#[test]
fn the_tab_row_holds_at_every_width_with_three_spaces() {
	sweep(3);
}

#[test]
fn the_tab_row_holds_at_every_width_with_six_spaces() {
	sweep(6);
}

#[test]
fn the_tab_row_holds_at_every_width_with_twelve_spaces() {
	sweep(12);
}

pub(super) fn bounds_named(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) -> Option<Bounds<Pixels>> {
	cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(name.to_owned().into())).map(|el| el.bounds())).unwrap()
}

/// How many bright pixels the words in `name` draw: more in Medium than in Regular.
fn ink(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str, shot: &str) -> usize {
	let bounds = bounds_named(cx, window, name).unwrap_or_else(|| panic!("{name} is drawn"));
	let picture = headless::picture(cx, window, shot);
	let (x0, y0) = ((f32::from(bounds.left()) * picture.scale) as u32, (f32::from(bounds.top()) * picture.scale) as u32);
	let (x1, y1) = ((f32::from(bounds.right()) * picture.scale) as u32, (f32::from(bounds.bottom()) * picture.scale) as u32);
	let mut bright = 0;
	for y in y0..y1.min(picture.image.height()) {
		for x in x0..x1.min(picture.image.width()) {
			let p = picture.image.get_pixel(x, y).0;
			if luminance([f64::from(p[0]) / 255., f64::from(p[1]) / 255., f64::from(p[2]) / 255.]) > 0.6 {
				bright += 1;
			}
		}
	}
	bright
}

pub(super) fn next_frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.background_executor.advance_clock(FRAME);
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
}

/// Opens space `to`'s tab from `from`, with `count` spaces in a window `width` wide, and films the
/// lit glass at 120 frames a second.
fn lit_glide(count: usize, width: f32, from: Place, to: usize, slug: &str) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open(width, move |_| with_spaces(count, now), from);
	settle(&mut cx, window);
	let name = format!("cut:nav:space-{}", space_id(to));
	let name = name.as_str();
	let regular = ink(&mut cx, window, name, &format!("tab-row-glide-{slug}-before"));
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(space(to), cx)));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let first = ink(&mut cx, window, name, &format!("tab-row-glide-{slug}-first"));
	let mut spans = vec![bounds_named(&mut cx, window, "top-bar:lit-glide")];
	// 0.6 s at 120 frames a second.
	for _ in 0..72 {
		next_frame(&mut cx, window);
		spans.push(bounds_named(&mut cx, window, "top-bar:lit-glide"));
	}
	let tab = bounds_named(&mut cx, window, &format!("tab-tile:space:{}", space_id(to))).expect("the opened tab is drawn");
	let rest = ink(&mut cx, window, name, &format!("tab-row-glide-{slug}-rest"));
	let moving: Vec<Bounds<Pixels>> = spans.iter().flatten().copied().collect();
	assert!(!moving.is_empty(), "the lit glass never glided");
	assert!(moving.windows(2).all(|w| w[1].left() >= w[0].left() - px(0.01) && w[1].right() >= w[0].right() - px(0.01)), "an edge of the lit glass turned back");
	assert!(moving.iter().all(|span| span.left() <= tab.left() + px(0.5) && span.right() <= tab.right() + px(0.5)), "the lit glass passed its tab");
	assert!(spans.last().is_some_and(Option::is_none), "the lit glass still glides after 0.6 s");
	// The page's own move may still run; once it ends, nothing asks for frames.
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the bar asks frames at rest after the glide");
	assert!(first as f32 > regular as f32 * 1.05, "the clicked name is not Medium on the click's own frame ({regular} then {first} bright pixels)");
	assert!((first as f32 - rest as f32).abs() <= rest as f32 * 0.1, "the clicked name changed weight after its first frame ({first} then {rest} bright pixels)");
}

#[test]
fn the_lit_glass_glides_one_way_never_past_its_tab_and_rests_within_six_tenths_of_a_second() {
	lit_glide(3, 1440., space(0), 2, "first");
}

/// From the open space just before it, short and with no days, whose `⋮` leaves on the way and
/// moves the tab, the lit glass aims at where the tab comes to rest, so it never passes it and
/// turns back.
#[test]
fn from_the_space_before_it_the_lit_glass_glides_one_way_too() {
	lit_glide(6, 2200., space(4), 5, "space");
}

#[test]
fn under_reduce_motion_the_lit_glass_is_on_its_tab_on_the_first_frame() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open(1440., move |_| with_spaces(3, now), space(0));
	cx.update(|cx| cx.set_reduce_motion(true));
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(space(2), cx)));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	assert!(bounds_named(&mut cx, window, "top-bar:lit-glide").is_none(), "the lit glass glides under Reduce Motion");
	assert!(bounds_named(&mut cx, window, "tab-tile:space:spc_lin").is_some(), "the opened tab is drawn");
}

/// Each tab row tile's key and the span it is drawn over, in the row's order.
pub(super) fn tiles(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<(String, Bounds<Pixels>)> {
	let mut tiles: Vec<(String, Bounds<Pixels>)> = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.filter_map(|el| match el.path().last() {
					Some(ElementId::Name(name)) if name.starts_with("tab-shown:") => Some((name.to_string(), el.bounds())),
					_ => None,
				})
				.collect()
		})
		.unwrap();
	tiles.sort_by(|a, b| a.1.left().partial_cmp(&b.1.left()).unwrap_or(std::cmp::Ordering::Equal));
	tiles
}

/// Each tile whose laid-out box is not where it is drawn. A tile's end is cut against its laid-out
/// box (the cut shares the tile's layout), so the two must agree on every frame of a move, or
/// the cut would clip the tile's glass or words. Layout rounds each tile to a whole point, which
/// leaves up to a point and a half between them at rest; a cut that missed the move would be off
/// by the whole move.
fn misplaced_tiles(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<String> {
	let shown = tiles(cx, window);
	let laid: Vec<(String, Bounds<Pixels>)> = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.filter_map(|el| match el.path().last() {
					Some(ElementId::Name(name)) => name.strip_prefix("tab-tile:").map(|key| (key.to_owned(), el.bounds())),
					_ => None,
				})
				.collect()
		})
		.unwrap();
	let mut misses = Vec::new();
	for (key, span) in shown.iter().filter(|(_, span)| span.size.width > px(0.5)) {
		let key = key.trim_start_matches("tab-shown:");
		let Some((_, bounds)) = laid.iter().find(|(name, _)| name == key) else {
			misses.push(format!("{key} is drawn but not laid out"));
			continue;
		};
		if (f32::from(bounds.left()) - f32::from(span.left())).abs() > 2. {
			misses.push(format!("{key} is drawn from {:.1} but laid out from {:.1}, so its cut is misplaced", f32::from(span.left()), f32::from(bounds.left())));
		}
	}
	misses
}

/// Each tile drawn past the row's end, over the bar's keys.
fn past_the_row(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<String> {
	let Some(row) = found(cx, window).into_iter().find(|el| rules::region_base(&el.name) == "reg:tab-row").map(|el| el.bounds) else { return vec!["the tab row is not drawn".to_owned()] };
	tiles(cx, window)
		.into_iter()
		.filter(|(_, span)| span.size.width > px(0.5) && span.right() > row.right() + px(0.5))
		.map(|(key, span)| format!("{key} ends at {:.1}, past the row's end at {:.1}", f32::from(span.right()), f32::from(row.right())))
		.collect()
}

/// Films the row frame by frame while `change` rearranges it, and names every frame where two
/// tiles are drawn over each other, a tile laid out away from where it is drawn, a tile that
/// jumps, or a row that still moves at rest.
fn film_travel(cx: &mut HeadlessAppContext, window: AnyWindowHandle, change: impl FnOnce(&mut HeadlessAppContext)) -> Vec<String> {
	film(cx, window, change, misplaced_tiles)
}

/// As `film_travel`, and names every frame where a tile is drawn over the bar's keys too.
fn film_travel_within_the_row(cx: &mut HeadlessAppContext, window: AnyWindowHandle, change: impl FnOnce(&mut HeadlessAppContext)) -> Vec<String> {
	film(cx, window, change, |cx, window| [misplaced_tiles(cx, window), past_the_row(cx, window)].concat())
}

fn film(cx: &mut HeadlessAppContext, window: AnyWindowHandle, change: impl FnOnce(&mut HeadlessAppContext), each_frame: fn(&mut HeadlessAppContext, AnyWindowHandle) -> Vec<String>) -> Vec<String> {
	let before = tiles(cx, window);
	change(cx);
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let mut frames = vec![tiles(cx, window)];
	let mut breaches: Vec<String> = each_frame(cx, window).into_iter().map(|miss| format!("frame 0: {miss}")).collect();
	for at in 1..=72 {
		next_frame(cx, window);
		frames.push(tiles(cx, window));
		breaches.extend(each_frame(cx, window).into_iter().map(|miss| format!("frame {at}: {miss}")));
	}
	settle(cx, window);
	let after = tiles(cx, window);

	for (at, shown) in frames.iter().enumerate() {
		// A tile still wholly under the next one draws nothing, so it covers nothing.
		let drawn: Vec<&(String, Bounds<Pixels>)> = shown.iter().filter(|(_, bounds)| bounds.size.width > px(0.5)).collect();
		for pair in drawn.windows(2) {
			if pair[0].1.right() > pair[1].1.left() + px(0.5) {
				breaches.push(format!("frame {at}: {} ({:.1} to {:.1}) overlaps {} ({:.1} to {:.1})", pair[0].0, f32::from(pair[0].1.left()), f32::from(pair[0].1.right()), pair[1].0, f32::from(pair[1].1.left()), f32::from(pair[1].1.right())));
			}
		}
	}
	let left_of = |shown: &[(String, Bounds<Pixels>)], key: &str| shown.iter().find(|(name, _)| name == key).map(|(_, b)| f32::from(b.left()));
	for (key, start) in &before {
		let (Some(first), Some(end)) = (left_of(&frames[0], key), left_of(&after, key)) else { continue };
		let start = f32::from(start.left());
		if (first - start).abs() > 1. {
			breaches.push(format!("{key} jumped from {start:.1} to {first:.1} on the first frame"));
		}
		let trip = (end - start).abs();
		for (at, pair) in frames.windows(2).enumerate() {
			if let (Some(a), Some(b)) = (left_of(&pair[0], key), left_of(&pair[1], key))
				&& (b - a).abs() > trip * 0.12 + 1.
			{
				breaches.push(format!("{key} jumped {:.1} of a {trip:.1} trip at frame {}", (b - a).abs(), at + 1));
			}
		}
	}
	if frames_asked_at_rest(cx, window) > 0 {
		breaches.push("the bar asks frames once its tiles arrived".to_owned());
	}
	breaches
}

#[test]
fn tiles_travel_to_their_new_places_without_a_jump_or_an_overlap() {
	let now = clock::now_ms();
	let mut breaches = Vec::new();

	// The last space is folded; opening it brings it into the row and folds another.
	let (mut cx, window, frame) = open(1060., move |_| with_spaces(6, now), Place::Settings);
	settle(&mut cx, window);
	assert!(folded(&mut cx, window) > 0, "six spaces fold at 1060");
	let go = |place: Place| move |cx: &mut HeadlessAppContext| cx.update(|cx| frame.update(cx, |frame, cx| frame.go(place, cx)));
	breaches.extend(film_travel(&mut cx, window, go(space(5))).into_iter().map(|breach| format!("opening a folded space: {breach}")));

	// Opening a space wider than the open one it replaces moves the tiles after it.
	let (mut cx, window, frame) = open(1100., move |_| with_spaces(6, now), space(1));
	settle(&mut cx, window);
	let go = |place: Place| move |cx: &mut HeadlessAppContext| cx.update(|cx| frame.update(cx, |frame, cx| frame.go(place, cx)));
	breaches.extend(film_travel(&mut cx, window, go(space(3))).into_iter().map(|breach| format!("opening a wider space: {breach}")));

	// Widening the window across a fold point brings a tab out of "N more".
	let (mut cx, window, _) = open(1060., move |_| with_spaces(6, now), Place::Settings);
	settle(&mut cx, window);
	let folded_before = folded(&mut cx, window);
	breaches.extend(
		film_travel(&mut cx, window, |cx| resize_now(cx, window, 1500.))
		.into_iter()
		.map(|breach| format!("widening across a fold point: {breach}")),
	);
	assert!(folded(&mut cx, window) < folded_before, "widening to 1500 brought a tab out of N more");

	// Leaving a chat in no space takes its name away from before the tabs, so the row's edge moves
	// left; each tile travels from where it was on screen.
	let (mut cx, window, frame) = open(1100., move |_| views::with_data(now), Place::SavedLesson("chat_loose".into()));
	settle(&mut cx, window);
	let go = |place: Place| move |cx: &mut HeadlessAppContext| cx.update(|cx| frame.update(cx, |frame, cx| frame.go(place, cx)));
	breaches.extend(film_travel(&mut cx, window, go(space(1))).into_iter().map(|breach| format!("leaving a chat in no space: {breach}")));

	assert!(breaches.is_empty(), "{}", breaches.join("\n"));
}

/// A width at which going to the second space folds a tab into "N more" while that space's tab grows
/// its `⋮`, from a chat in no space or from the first space.
const FOLDS_AT: f32 = 890.;

/// While the row moves, the end of a tile that lies under the next tile is cut away, and the span
/// the row marks as drawn (`tab-shown:<key>`, which the layout rules read) is where its paint
/// ends: the tile's glass shows just inside the span, and the bar shows bare just past it, before
/// the next tile drawn, "N more" or a tab riding out, as it does just past "N more". No part of the
/// tile lies outside the span on its other sides, where the cut still paints.
#[test]
fn a_tiles_cut_end_is_not_drawn_past_its_marked_span() {
	let (mut cx, window, frame) = open(FOLDS_AT, |_| views::with_data(clock::now_ms()), Place::SavedLesson("chat_loose".into()));
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(space(1), cx)));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let mut cut = None;
	for _ in 0..72 {
		next_frame(&mut cx, window);
		let parts = ["tab-shown:space:spc_span", "tab-tile:space:spc_span", "tab-shown:more"].map(|name| bounds_named(&mut cx, window, name));
		if let [Some(span), Some(tile), Some(more)] = parts
			&& f32::from(tile.right() - span.right()) > 6.
		{
			cut = Some((span, tile, more));
			break;
		}
	}
	let (span, tile, more) = cut.expect("the row cut more than 6 points off the opened tab's end on some frame");
	let picture = headless::picture(&mut cx, window, "tab-row-cut-end");
	// Above the words and the `⋮`, where only the tile's glass is drawn.
	let y = tile.top() + px(6.);
	let level = |x: Pixels| {
		let at = |v: Pixels, most: u32| ((f32::from(v) * picture.scale).round() as u32).min(most - 1);
		let [r, g, b, _] = picture.image.get_pixel(at(x, picture.image.width()), at(y, picture.image.height())).0;
		(i32::from(r) + i32::from(g) + i32::from(b)) / 3
	};
	// The nearest tile drawn after the tab.
	let next = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.iter()
				.filter(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with("tab-shown:")))
				.map(|el| el.bounds().left())
				.filter(|left| *left >= span.right())
				.fold(more.left(), Pixels::min)
		})
		.unwrap();
	// The bare bar just past "N more", before the tile after it.
	let (inside, past, bare) = (level(span.right() - px(3.)), level((span.right() + next) / 2.), level(more.right() + px(2.)));
	let hidden = f32::from(tile.right() - span.right());
	assert!(inside - bare > 10, "the tab's glass is not drawn up to its marked span ({inside} just inside, the bare bar {bare}; {hidden:.1} points cut)");
	assert!((past - bare).abs() <= 4, "the tab is drawn past its marked span ({past} just past it, the bare bar {bare}; {hidden:.1} points cut)");
	// The cut keeps 8 points of room around the tile's other sides, which the span does not: a part
	// of the tile there would be drawn where the layout rules, reading the span, do not see it.
	let outside: Vec<String> = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.iter()
				.filter(|el| el.path().iter().any(|id| matches!(id, ElementId::Name(name) if name.as_ref() == "tab-tile:space:spc_span")))
				.filter_map(|el| {
					let Some(ElementId::Name(name)) = el.path().last() else { return None };
					let part = ["ctl:", "txt:", "cut:", "reg:"].iter().any(|kind| name.starts_with(kind));
					let at = el.bounds();
					(part && (at.left() < span.left() - px(0.5) || at.top() < span.top() - px(0.5) || at.bottom() > span.bottom() + px(0.5)))
						.then(|| format!("{name} at x {} to {}, y {} to {}", f32::from(at.left()), f32::from(at.right()), f32::from(at.top()), f32::from(at.bottom())))
				})
				.collect()
		})
		.unwrap();
	assert!(outside.is_empty(), "a part of the cut tab lies outside its marked span on the left, top or bottom (span x {} to {}, y {} to {}): {outside:?}", f32::from(span.left()), f32::from(span.right()), f32::from(span.top()), f32::from(span.bottom()));
}

/// While the open tab's `⋮` grows, the end the row cuts away takes no press: where it lies under the
/// bare bar, a press opens nothing, since only the cut keeps it off the `⋮` there. "N more" travels
/// with the tiles before it as they grow, so it never lies over the tab.
#[test]
fn a_press_on_the_hidden_end_of_a_growing_tab_opens_nothing_and_n_more_never_covers_it() {
	let now = clock::now_ms();
	let (mut pressed, mut covered) = (Vec::new(), Vec::new());
	for (from, name) in [(Place::SavedLesson("chat_loose".into()), "a chat in no space"), (space(0), "Probability")] {
		let (mut cx, window, frame) = open(FOLDS_AT, move |_| views::with_data(now), from);
		settle(&mut cx, window);
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(space(1), cx)));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let (tile_name, dots_name) = (format!("tab-tile:space:{}", space_id(1)), format!("ctl:nav:space-more-{}", space_id(1)));
		let mut cut = None;
		for at in 1..=72 {
			next_frame(&mut cx, window);
			let parts = [format!("tab-shown:space:{}", space_id(1)), tile_name.clone(), dots_name.clone(), "ctl:nav:more-spaces".to_owned()].map(|name| bounds_named(&mut cx, window, &name));
			if let [Some(span), Some(tile), Some(dots), Some(more)] = parts {
				if more.left() < tile.right() - px(0.5) {
					covered.push(format!("from {name}, frame {at}: \"N more\" from x {:.1} lies over the tab, which ends at x {:.1}", f32::from(more.left()), f32::from(tile.right())));
				}
				// The `⋮` in the tile's cut-away end, under the bare bar.
				let hidden = dots.intersect(&tile);
				let bare = Bounds::from_corners(point(span.right().max(hidden.left()), hidden.top()), point(more.left().min(hidden.right()), hidden.bottom()));
				if bare.size.width >= px(2.) && bare.size.height >= px(2.) {
					let edges = format!("span x to {:.1}, tile x to {:.1}, `⋮` x {:.1} to {:.1}, \"N more\" x from {:.1}", f32::from(span.right()), f32::from(tile.right()), f32::from(dots.left()), f32::from(dots.right()), f32::from(more.left()));
					cut = Some((tile, bare, edges));
					break;
				}
			}
		}
		let Some((tile, bare, edges)) = cut else { continue };
		let opened = |cx: &mut HeadlessAppContext| cx.update(|cx| (popup::is_open("more-spaces-menu", cx), popup::is_open(&format!("space-more:{}", space_id(1)), cx)));
		cx.update_window(window, |_, window, cx| window.click_at(ElementId::Name(tile_name.clone().into()), bare.center() - tile.origin, cx)).unwrap();
		let on_bare = opened(&mut cx);
		assert_eq!(on_bare, (false, false), "from {name}, a press at x {:.1}, on the bare bar over the tab's cut-away `⋮` ({edges}), opened (\"N more\"'s menu, the tab's menu) = {on_bare:?}", f32::from(bare.center().x));
		pressed.push(name);
	}
	assert!(covered.is_empty(), "{}", covered.join("\n"));
	assert!(pressed.contains(&"a chat in no space"), "the tab's `⋮` never lay in its cut-away end under the bare bar; pressed from {pressed:?}");
}

/// The teacher's key and its words while the teacher waits on the learner: its width and whether
/// "Needs you" shows whole inside it.
pub(super) fn teacher_key_now(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> (f32, bool) {
	let key = bounds_named(cx, window, "ctl:nav:teacher").expect("the teacher's key is drawn");
	let words = bounds_named(cx, window, "txt:nav:needs-you");
	// The key's clip ends a tile's padding after the words, so words past that are cut off.
	let room_end = f32::from(key.right()) - PAD_X + 0.5;
	(f32::from(key.size.width), words.is_some_and(|words| words.left() >= key.left() && f32::from(words.right()) <= room_end))
}

/// A chat of the teacher's that waits on the learner's answer.
pub(super) fn waiting_chat() -> ActivitySnapshot {
	let talk = TalkSummary { id: "talk_wait".into(), title: "Plan Spanish midterm review".into(), running: true, answered: false, failed: false, in_terminal: false };
	ActivitySnapshot { talks: vec![talk], waiting_talks: vec!["talk_wait".into()], ..ActivitySnapshot::default() }
}

pub(super) fn wait_on_the_learner(frame: &Entity<Frame>, waits: bool) -> impl FnOnce(&mut HeadlessAppContext) {
	let frame = frame.clone();
	move |cx| {
		let snapshot = if waits { waiting_chat() } else { ActivitySnapshot::default() };
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(snapshot, Vec::new(), Vec::new(), Vec::new(), cx)));
	}
}

/// On a space's page at 720, the key grown to "Needs you" with its sheet shut asks for no frame once
/// it rests.
#[test]
fn at_720_on_a_space_page_needs_you_rests_with_its_sheet_shut() {
	let (mut cx, window, frame) = open(720., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	wait_on_the_learner(&frame, true)(&mut cx);
	settle(&mut cx, window);
	let (width, whole) = teacher_key_now(&mut cx, window);
	assert!(width > 100. && whole, "the teacher's key did not grow to hold \"Needs you\" whole ({width:.1} wide)");
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("sheet:teacher")).is_none()).unwrap(), "the teacher's sheet opened by itself");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the frame still asks for frames at rest");
}

/// "Needs you" grows into the row without a crossing and gives its room back. At 800 a tab folds
/// for it; at 720 the tab that folded last left it the room.
#[test]
fn the_tabs_make_room_for_needs_you_without_crossing_and_take_it_back() {
	let now = clock::now_ms();
	for (w, folds) in [(720., false), (800., true)] {
		let (mut cx, window, frame) = open(w, move |_| with_spaces(6, now), Place::Settings);
		settle(&mut cx, window);
		let folded_before = folded(&mut cx, window);
		assert_eq!(teacher_key_now(&mut cx, window), (36., false), "the teacher's key is its icon while nothing waits");

		let mut breaches: Vec<String> = film_travel_within_the_row(&mut cx, window, wait_on_the_learner(&frame, true)).into_iter().map(|breach| format!("growing: {breach}")).collect();
		let (width, whole) = teacher_key_now(&mut cx, window);
		assert!(width > 100. && whole, "the teacher's key did not grow to hold \"Needs you\" whole at {w} ({width:.1} wide)");
		let viewport = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
		let bar = rules::within(found(&mut cx, window), "reg:top-bar");
		breaches.extend([rules::inside_the_window(&bar, viewport), rules::not_covered(&bar), rules::tabs_in_row(&bar)].concat());
		breaches.extend(check_frame_rules(&mut cx, window, Width::of(px(w))));
		headless::save_picture(&mut cx, window, &format!("top-bar-needs-you-{w}"));
		let (shown, folded_now) = (bar.iter().filter(|el| is_tab(&el.name)).count(), folded(&mut cx, window));
		assert_eq!(shown + folded_now, 6, "{shown} tabs shown and {folded_now} in N more with the key grown at {w}");
		assert_eq!(folded_now > folded_before, folds, "at {w}, {folded_before} tabs were folded before \"Needs you\" and {folded_now} after");

		breaches.extend(film_travel_within_the_row(&mut cx, window, wait_on_the_learner(&frame, false)).into_iter().map(|breach| format!("shrinking: {breach}")));
		assert_eq!(teacher_key_now(&mut cx, window), (36., false), "the teacher's key did not go back to its icon");
		assert_eq!(folded(&mut cx, window), folded_before, "the folded tabs did not come back once nothing waits");
		assert!(breaches.is_empty(), "at {w}:\n{}", breaches.join("\n"));
	}

	// Under Reduce Motion the key holds its words on the first frame.
	let (mut cx, window, frame) = open(720., move |_| with_spaces(6, now), Place::Settings);
	cx.update(|cx| cx.set_reduce_motion(true));
	settle(&mut cx, window);
	wait_on_the_learner(&frame, true)(&mut cx);
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let (width, whole) = teacher_key_now(&mut cx, window);
	assert!(width > 100. && whole, "under Reduce Motion the key is {width:.1} wide on the first frame");
}

#[test]
fn the_bars_screens_pass_the_layout_gate() {
	let now = clock::now_ms();
	let mut breaches = Vec::new();
	let mut gate = |cx: &mut HeadlessAppContext, window: AnyWindowHandle, width: f32, what: &str| {
		breaches.extend(check_frame_rules(cx, window, Width::of(px(width))).into_iter().map(|breach| format!("{what}: {breach}")));
	};
	// An open menu hangs over the page on purpose: it is checked as a pop-up, against its bar and key.
	let mut menu_breaches = Vec::new();
	let mut hangs = |cx: &mut HeadlessAppContext, window: AnyWindowHandle, what: &str| {
		let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
		let broken = [rules::hanging(&found, viewport), rules::key_in_sight(&found), rules::inside_the_window(&found, viewport)].concat();
		menu_breaches.extend(broken.into_iter().map(|breach| format!("{what}: {breach}")));
	};
	for width in [720., 860., 1100., 1440.] {
		let (mut cx, window, _) = open(width, move |_| with_spaces(6, now), space(0));
		settle(&mut cx, window);
		gate(&mut cx, window, width, &format!("{width} pt"));
		if cx.update_window(window, |_, window, _| window.try_find(ctl("nav", "more-spaces")).is_some()).unwrap() {
			click_and_settle(&mut cx, window, ctl("nav", "more-spaces"));
			hangs(&mut cx, window, &format!("{width} pt, N more open"));
			cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
			settle(&mut cx, window);
		}
		click_and_settle(&mut cx, window, ctl("nav", &format!("space-more-{}", space_id(0))));
		hangs(&mut cx, window, &format!("{width} pt, the tab's menu open"));
	}
	// A chat with Find open below 860 puts its words on a line above the tabs.
	let (mut cx, window, frame) = open(800., move |_| with_spaces(6, now), Place::SavedLesson(CHAT_ID.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| page.update(cx, |page, cx| page.apply_record(lesson_fixture::arrival_record(), false, cx)));
	cx.update_window(window, |_, window, cx| {
		page.update(cx, |page, cx| page.toggle_find(window, cx));
		frame.update(cx, |frame, cx| frame.take_keys(window, cx));
	})
	.unwrap();
	settle(&mut cx, window);
	let bar_h = bounds_named(&mut cx, window, "reg:top-bar").map(|b| f32::from(b.size.height));
	assert!(bar_h.is_some_and(|h| h > 90.), "the chat's bar with Find open at 800 is not two lines ({bar_h:?})");
	// The chat's page takes the window's whole width at 800.
	breaches.extend(check_frame_rules(&mut cx, window, Width::of(px(800.))).into_iter().map(|breach| format!("two-line bar: {breach}")));
	breaches.extend(menu_breaches);
	assert!(breaches.is_empty(), "{}", breaches.join("\n"));

	// The two-line bar's tabs are compact: on a chat with Find open at 800, no tab shows its tags.
	let (mut cx, window, frame) = open(800., move |_| with_spaces(3, now), Place::SavedLesson(CHAT_ID.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| page.update(cx, |page, cx| page.apply_record(lesson_fixture::arrival_record(), false, cx)));
	cx.update_window(window, |_, window, cx| {
		page.update(cx, |page, cx| page.toggle_find(window, cx));
		frame.update(cx, |frame, cx| frame.take_keys(window, cx));
	})
	.unwrap();
	settle(&mut cx, window);
	let bar_h = bounds_named(&mut cx, window, "reg:top-bar").map(|b| f32::from(b.size.height));
	assert!(bar_h.is_some_and(|h| h > 90.), "the chat's bar with Find open at 800 is not two lines ({bar_h:?})");
	let tags: Vec<String> = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.filter_map(|el| match el.path().last() {
					Some(ElementId::Name(name)) if name.starts_with("txt:nav:work-") || name.starts_with("txt:nav:days-") => Some(name.to_string()),
					_ => None,
				})
				.collect()
		})
		.unwrap();
	assert!(tags.is_empty(), "the two-line bar draws tab tags: {tags:?}");
}

/// The days left, as the open space's tab says them: its tag, and its name for screen readers.
fn days_of(cx: &mut HeadlessAppContext, frame: &gpui_kit::Entity<crate::frame::Frame>, at: usize) -> String {
	cx.update(|cx| {
		let data = frame.read(cx).feed().read(cx).data();
		let open = data.deadlines.ready().map(|lists| lists.open.clone()).unwrap_or_default();
		crate::derive::time_left::nearest_days(&open, clock::now_ms()).get(space_id(at).as_str()).map(|days| days.words.to_string()).expect("the space has a deadline")
	})
}

fn tab_width(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: usize) -> f32 {
	bounds_named(cx, window, &format!("tab-tile:space:{}", space_id(at))).map_or(0., |b| f32::from(b.size.width))
}

/// The open space's tab hides its days only while its page says the nearest deadline in large
/// words: the tag fades and the tab's width glides; another page brings them back the same way.
/// Other tabs keep theirs, and the tab's name for screen readers always says them.
#[test]
fn the_open_tab_hides_its_days_while_its_page_says_the_deadline() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open(1440., move |_| with_spaces(3, now), Place::Settings);
	settle(&mut cx, window);
	let tag = |cx: &mut HeadlessAppContext, at: usize| bounds_named(cx, window, &format!("txt:nav:days-{}", space_id(at))).is_some();
	assert!(tag(&mut cx, 0) && tag(&mut cx, 2), "the spaces' tabs show their days");
	let wide = tab_width(&mut cx, window, 0);
	let next_left = |cx: &mut HeadlessAppContext| bounds_named(cx, window, &format!("tab-tile:space:{}", space_id(1))).map_or(0., |b| f32::from(b.left()));
	let next_from = next_left(&mut cx);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(space(0), cx)));
	let (mut widths, mut lefts) = (Vec::new(), Vec::new());
	for _ in 0..72 {
		next_frame(&mut cx, window);
		widths.push(tab_width(&mut cx, window, 0));
		lefts.push(next_left(&mut cx));
	}
	settle(&mut cx, window);
	assert!(!tag(&mut cx, 0), "the open tab shows its days beside a page that says them");
	assert!(tag(&mut cx, 2), "a tab that is not open lost its days");
	let label = cx.update_window(window, |_, window, _| window.find(ctl("nav", &format!("space-{}", space_id(0)))).label().map(ToOwned::to_owned)).unwrap();
	let days = days_of(&mut cx, &frame, 0);
	assert!(label.as_deref().is_some_and(|label| label.contains(&days)), "the open tab's name for screen readers lost {days:?}: {label:?}");
	let narrow = tab_width(&mut cx, window, 0);
	let between = widths.iter().filter(|w| **w < wide - 1. && **w > narrow + 1.).count();
	assert!(between >= 3, "the open tab's width jumped from {wide} to {narrow} instead of gliding: {widths:?}");
	assert!(widths.windows(2).all(|w| w[1] <= w[0] + 0.5), "the open tab's width turned back on its way: {widths:?}");
	// The tab after it glides with it in one move, never a jump.
	let next_to = next_left(&mut cx);
	let gliding = lefts.iter().filter(|x| **x < next_from - 1. && **x > next_to + 1.).count();
	assert!(next_to < next_from - 1. && gliding >= 3, "the next tab jumped from {next_from} to {next_to} instead of gliding: {lefts:?}");
	assert!(lefts.windows(2).all(|x| x[1] <= x[0] + 0.5), "the next tab turned back on its way: {lefts:?}");
	let lit = bounds_named(&mut cx, window, &format!("tab-tile:space:{}", space_id(0))).expect("the open tab is drawn");
	assert!(bounds_named(&mut cx, window, "top-bar:lit-glide").is_none() && (f32::from(lit.size.width) - narrow).abs() < 0.5, "the lit glass is not on the tab's new width");

	// The space's Graph and its chats do not say the days in large words: the tag comes back.
	for place in [Place::Space { id: space_id(0).into(), page: SpacePage::Graph }, Place::SavedLesson("chat_trees".into())] {
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(place.clone(), cx)));
		settle(&mut cx, window);
		assert!(tag(&mut cx, 0), "the open tab did not show its days again on {place:?}");
	}

	// Under Reduce Motion the tag goes at once.
	cx.update(|cx| cx.set_reduce_motion(true));
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(space(0), cx)));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	assert!(!tag(&mut cx, 0) && (tab_width(&mut cx, window, 0) - narrow).abs() < 0.5, "under Reduce Motion the days did not go at once");
}

#[test]
fn the_keyboard_reaches_every_tile_of_the_bar() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open(1100., move |_| with_spaces(6, now), space(0));
	settle(&mut cx, window);
	let keys: Vec<ElementId> = rules::within(found(&mut cx, window), "reg:top-bar")
		.into_iter()
		.filter(|el| el.name.starts_with("ctl:nav:") || el.name.starts_with("ctl:head:"))
		.map(|el| ElementId::Name(el.name.into()))
		.collect();
	assert!(keys.len() >= 6, "the bar shows its tiles: {keys:?}");
	for key in &keys {
		tab_to(&mut cx, window, key);
	}
}

#[test]
fn a_right_click_on_a_tab_that_is_not_open_opens_its_menu_and_moves_no_tile() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open(1440., move |_| with_spaces(3, now), Place::Settings);
	settle(&mut cx, window);
	let before = tiles(&mut cx, window);
	let tab = ctl("nav", &format!("space-{}", space_id(1)));
	cx.update_window(window, |_, window, cx| window.right_click(tab, cx)).unwrap();
	settle(&mut cx, window);
	let menu = cx.update_window(window, |_, window, _| window.try_find(ctl("menu", "edit-space")).is_some()).unwrap();
	assert!(menu, "the right-click opened the tab's menu");
	assert_eq!(tiles(&mut cx, window), before, "no tile moved or grew");
}

#[test]
fn space_icons_show_on_tabs_when_set_and_hold_layout() {
	let now = clock::now_ms();
	let snapshot = move || {
		let mut snap = views::with_data(now);
		let list = vec![
			Space::from_summary(&json!({ "id": "spc_prob", "name": "Probability", "icon": "sigma", "color": 1 })),
			Space::from_summary(&json!({ "id": "spc_span", "name": "Spanish", "icon": "languages", "color": 2 })),
			Space::from_summary(&json!({ "id": "spc_lin", "name": "New space", "color": 3 })),
		];
		snap.progress = list.iter().map(|space| (space.id.clone(), Read::Ready(SpaceProgress::default()))).collect();
		snap.spaces = Read::Ready(list);
		snap
	};
	let (mut cx, window, _) = open(1440., move |_| snapshot(), space(0));
	settle(&mut cx, window);

	let picture = headless::picture(&mut cx, window, "tab-row-space-icons");
	for (id, has_icon) in [("spc_prob", true), ("spc_span", true), ("spc_lin", false)] {
		let tab = bounds_named(&mut cx, window, &format!("ctl:nav:space-{id}")).expect("space tab is drawn");
		let words = bounds_named(&mut cx, window, &format!("cut:nav:space-{id}")).expect("space tab words are drawn");
		let offset = f32::from(words.left() - tab.left());
		let want = if has_icon { PAD_X + 15. + 8. } else { PAD_X };
		assert!((offset - want).abs() <= 1., "{id}: words left offset was {offset:.1}, want {want:.1}");
		if has_icon {
			let x0 = ((f32::from(tab.left()) + PAD_X) * picture.scale) as u32;
			let x1 = ((f32::from(tab.left()) + PAD_X + 15.) * picture.scale) as u32;
			let y0 = (f32::from(tab.top()) * picture.scale) as u32;
			let y1 = (f32::from(tab.bottom()) * picture.scale) as u32;
			let mut bright = 0;
			for y in y0..y1.min(picture.image.height()) {
				for x in x0..x1.min(picture.image.width()) {
					let p = picture.image.get_pixel(x, y).0;
					if luminance([f64::from(p[0]) / 255., f64::from(p[1]) / 255., f64::from(p[2]) / 255.]) > 0.6 {
						bright += 1;
					}
				}
			}
			assert!(bright > 10, "{id}: expected rendered icon pixels in tab leading slot, found {bright}");
		}
	}

	for width in [1440., 960., 720.] {
		resize(&mut cx, window, width);
		let viewport = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
		let bar = rules::within(found(&mut cx, window), "reg:top-bar");
		let breaches = [rules::inside_the_window(&bar, viewport), rules::not_covered(&bar), rules::tabs_in_row(&bar)].concat();
		assert!(breaches.is_empty(), "at {width} pt: {}", breaches.join("\n"));
	}
}

