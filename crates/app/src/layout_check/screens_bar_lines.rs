//! The top bar's two forms. Where one line cannot hold a page's own words, the open tab's whole name
//! with its crumb and the teacher's key reading "Needs you", the words go on a line above the tabs;
//! elsewhere the bar is one line, the same whatever the teacher is doing. Between the two each part
//! moves along one axis at a time: it never jumps and never crosses another, and a bar a few points
//! from its limit keeps its form. A page change takes the new page's form on its first frame, and
//! moves no part of the bar in one frame.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, Entity, HeadlessAppContext, Pixels, px};
use gs_base::clock;

use super::rules::{self, Found};
use super::screens_deadlines::prepare_deadline_detail;
use super::screens_graph::large_space_graph_fixture;
use super::screens_one_window::{PROB, SPAN, one_window_snapshot};
use super::screens_tab_row::{bounds_named, bright_in, found, next_frame, resize, resize_now, teacher_key_now, tiles, wait_on_the_learner, with_spaces};
use super::{frames_asked_at_rest, open, settle};
use crate::derive::bar_lines::DEAD_BAND;
use crate::frame::Frame;
use crate::headless;
use crate::kit::space_sidebar::{bounds, docks};
use crate::kit::dialog;
use crate::kit::words::{Role, bar_width_of};
use crate::look::ActiveLook as _;
use crate::os::menus::{ZoomIn, ZoomOut};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;

/// The widths the bar's two forms are checked at.
const WIDTHS: [f32; 7] = [640., 719., 720., 860., 1100., 1440., 2200.];
/// A window wide enough that one line shows every tab of these pages.
const WIDEST: f32 = 2200.;

fn space_page(id: &str) -> Place {
	Place::Space { id: id.into(), page: SpacePage::Progress }
}

fn bar(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<Found> {
	rules::within(found(cx, window), "reg:top-bar")
}

/// The bar's height, and its one-line and two-line heights in the look.
fn heights(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> (f32, f32, f32) {
	let shown = found(cx, window).into_iter().find(|el| el.name == "reg:top-bar").map_or(0., |el| f32::from(el.bounds.size.height));
	let (one, two) = cx.update(|cx| {
		let size = &cx.look().tokens.size;
		(f32::from(size.bar_h), f32::from(size.bar_h_narrow))
	});
	(shown, one, two)
}

fn is_two_lines(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> bool {
	let (shown, _, two) = heights(cx, window);
	(shown - two).abs() < 0.5
}

/// The width at which the bar, at rest on one line at 1000 points, goes to two lines as the window
/// narrows: ten points at a time, then a point at a time. One line holds a point wider.
pub(super) fn narrows_to_two_lines_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> f32 {
	narrows_to_two_lines_from(cx, window, 1000.)
}

/// The width at which the bar, starting on one line at `start`, goes to two lines as the window
/// narrows: ten points at a time, then a point at a time. One line holds a point wider.
fn narrows_to_two_lines_from(cx: &mut HeadlessAppContext, window: AnyWindowHandle, start: f32) -> f32 {
	let mut held = start;
	resize(cx, window, held);
	assert!(!is_two_lines(cx, window), "the bar is two lines at {held}");
	while held > 600. {
		resize(cx, window, held - 10.);
		if is_two_lines(cx, window) {
			break;
		}
		held -= 10.;
	}
	// Back on one line, wider than where it shows every tab, then down a point at a time.
	resize(cx, window, WIDEST);
	let mut width = held;
	loop {
		resize(cx, window, width);
		if is_two_lines(cx, window) {
			return width;
		}
		assert!(width > held - 10., "the bar stays one line under {held}, where it was two lines");
		width -= 1.;
	}
}

/// The width at which the bar, on two lines from `at`, goes back to one as the window widens, to a
/// point between `at` and the widest window. Each try starts again on two lines at `at`.
fn widens_to_one_line_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: f32) -> f32 {
	let (mut two, mut one) = (at, WIDEST);
	while one - two > 1. {
		let width = ((two + one) / 2.).floor();
		resize(cx, window, at);
		resize(cx, window, width);
		if is_two_lines(cx, window) {
			two = width;
		} else {
			one = width;
		}
	}
	one
}

/// A page the sweep opens: its name in the pictures, its place, and its open tab's space and that
/// space's name.
struct Swept {
	name: &'static str,
	place: Place,
	space: &'static str,
	space_name: &'static str,
}

fn swept() -> [Swept; 4] {
	[
		Swept { name: "space-no-folder", place: space_page(SPAN), space: SPAN, space_name: "Spanish" },
		Swept { name: "space", place: space_page(PROB), space: PROB, space_name: "Probability" },
		Swept { name: "chat", place: Place::SavedLesson("chat_bayes".into()), space: PROB, space_name: "Probability" },
		Swept { name: "deadline", place: Place::Deadline(DEADLINE.into()), space: PROB, space_name: "Probability" },
	]
}

/// The deadline the sweep opens, which has its page's details only once the test hands them over.
const DEADLINE: &str = "dl_mid";

#[test]
fn a_page_puts_its_words_above_the_tabs_where_one_line_cannot_hold_them_at_every_width() {
	let now = clock::now_ms();
	let mut breaches = Vec::new();
	for page in swept() {
		let mut forms = Vec::new();
		for needs_you in [false, true] {
			let mut two_at = Vec::new();
			let (mut cx, window, frame) = open(WIDTHS[0], move |_| one_window_snapshot(now, 0, false, false), page.place.clone());
			if page.place == Place::Deadline(DEADLINE.into()) {
				prepare_deadline_detail(&mut cx, window, &frame);
			}
			wait_on_the_learner(&frame, needs_you)(&mut cx);
			settle(&mut cx, window);
			for width in WIDTHS {
				resize(&mut cx, window, width);
				if [640., 720., 1100., 1440., 2200.].contains(&width) {
					headless::save_picture(&mut cx, window, &format!("bar-lines-{}-{width}{}", page.name, if needs_you { "-needs-you" } else { "" }));
				}
				let at = format!("{}, teacher {}, {width} pt", page.name, if needs_you { "waiting" } else { "idle" });
				let viewport = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
				let shown = bar(&mut cx, window);
				let broken = [rules::inside_the_window(&shown, viewport), rules::not_covered(&shown), rules::tabs_in_row(&shown)].concat();
				breaches.extend(broken.into_iter().map(|breach| format!("{at}: {breach}")));
				let (height, one, two) = heights(&mut cx, window);
				let is_two = (height - two).abs() < 0.5;
				if !is_two && (height - one).abs() > 0.5 {
					breaches.push(format!("{at}: the bar is {height:.1} tall, neither {one:.1} nor {two:.1}"));
				}
				if is_two && width >= 1440. {
					breaches.push(format!("{at}: two lines where one line holds every page"));
				}
				if is_two && two_at.last() == Some(&false) {
					breaches.push(format!("{at}: two lines, wider than a width where one line held"));
				}
				two_at.push(is_two);
				let name = format!("cut:nav:space-{}", page.space);
				let whole = cx.update_window(window, |_, window, cx| bar_width_of(page.space_name, Role::Ui, true, window, cx)).unwrap();
				match shown.iter().find(|el| el.name == name) {
					None => breaches.push(format!("{at}: the open tab's name {name} is not shown")),
					Some(el) if f32::from(el.bounds.size.width) < f32::from(whole) - 0.5 => {
						breaches.push(format!("{at}: the open tab's name is {:.1} wide, not whole ({:.1})", f32::from(el.bounds.size.width), f32::from(whole)));
					}
					Some(_) => {}
				}
				if page.space == SPAN && !shown.iter().any(|el| el.name == "ctl:head:add-folder") {
					breaches.push(format!("{at}: Add a folder is not shown"));
				}
				if needs_you && !teacher_key_now(&mut cx, window).1 {
					breaches.push(format!("{at}: the teacher's key does not show Needs you whole"));
				}
				let asked = frames_asked_at_rest(&mut cx, window);
				if asked > 0 {
					breaches.push(format!("{at}: asks {asked} frames at rest"));
				}
			}
			forms.push(two_at);
		}
		if forms[0] != forms[1] {
			breaches.push(format!("{}: two lines at {:?} with the teacher idle, at {:?} with it waiting", page.name, two_line_widths(&forms[0]), two_line_widths(&forms[1])));
		}
	}
	assert!(breaches.is_empty(), "{}", breaches.join("\n"));
}

fn two_line_widths(forms: &[bool]) -> Vec<f32> {
	WIDTHS.iter().zip(forms).filter(|(_, two)| **two).map(|(width, _)| *width).collect()
}

/// The bar's controls outside the tab row, and the tab row as one box, each with its box.
fn parts(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<(String, Bounds<Pixels>)> {
	let in_row = rules::names(&rules::within(bar(cx, window), "reg:tab-row"));
	bar(cx, window)
		.into_iter()
		.filter(|el| (el.name.starts_with("ctl:") && !in_row.contains(&el.name)) || rules::region_base(&el.name) == "reg:tab-row")
		.map(|el| (rules::region_base(&el.name).to_owned(), el.bounds))
		.collect()
}

/// Films the bar frame by frame while the window crosses a line to `width`, and names every
/// frame where two of its parts overlap, a part that jumps, a bar that did not move between its
/// heights, or one that still asks frames once it arrived.
fn film_the_switch(cx: &mut HeadlessAppContext, window: AnyWindowHandle, width: f32) -> Vec<String> {
	let before = parts(cx, window);
	resize_now(cx, window, width);
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let mut frames = vec![parts(cx, window)];
	let mut heights_seen = vec![heights(cx, window)];
	for _ in 1..=72 {
		next_frame(cx, window);
		frames.push(parts(cx, window));
		heights_seen.push(heights(cx, window));
	}
	settle(cx, window);
	let after = parts(cx, window);
	let mut breaches = Vec::new();
	for (at, shown) in frames.iter().enumerate() {
		for (i, (a, a_box)) in shown.iter().enumerate() {
			for (b, b_box) in &shown[i + 1..] {
				let overlap = a_box.intersect(b_box);
				if overlap.size.width > px(0.5) && overlap.size.height > px(0.5) {
					breaches.push(format!("frame {at}: {a} overlaps {b}"));
				}
			}
		}
	}
	let place = |shown: &[(String, Bounds<Pixels>)], name: &str| shown.iter().find(|(n, _)| n == name).map(|(_, b)| (f32::from(b.left()), f32::from(b.top())));
	let apart = |a: (f32, f32), b: (f32, f32)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
	for (name, start) in &before {
		let start = (f32::from(start.left()), f32::from(start.top()));
		let (Some(first), Some(end)) = (place(&frames[0], name), place(&after, name)) else { continue };
		if apart(first, start) > 1.5 {
			breaches.push(format!("{name} jumped from {start:?} to {first:?} on the first frame"));
		}
		let trip = apart(start, end);
		for (at, pair) in frames.windows(2).enumerate() {
			if let (Some(a), Some(b)) = (place(&pair[0], name), place(&pair[1], name))
				&& apart(a, b) > trip * 0.12 + 1.5
			{
				breaches.push(format!("{name} jumped {:.1} of a {trip:.1} trip at frame {}", apart(a, b), at + 1));
			}
		}
	}
	if !heights_seen.iter().any(|(shown, one, two)| shown > &(one + 1.) && shown < &(two - 1.)) {
		breaches.push("the bar changed height without passing between its two heights".to_owned());
	}
	if frames_asked_at_rest(cx, window) > 0 {
		breaches.push("the bar asks frames once it arrived".to_owned());
	}
	breaches
}

#[test]
fn the_bar_moves_between_its_forms_without_a_jump_or_a_crossing() {
	let now = clock::now_ms();
	for (name, place) in [("space-no-folder", space_page(SPAN)), ("chat", Place::SavedLesson("chat_bayes".into()))] {
		for needs_you in [false, true] {
			let (mut cx, window, frame) = open(1000., move |_| one_window_snapshot(now, 0, false, false), place.clone());
			wait_on_the_learner(&frame, needs_you)(&mut cx);
			settle(&mut cx, window);
			let at = narrows_to_two_lines_at(&mut cx, window);
			// One line again, wider than where it shows every tab, then a point wider than the switch.
			resize(&mut cx, window, WIDEST);
			resize(&mut cx, window, at + 1.);
			assert!(!is_two_lines(&mut cx, window), "{name}: two lines at {}, where one line held on the way down", at + 1.);
			let to_two = film_the_switch(&mut cx, window, at);
			assert!(to_two.is_empty(), "{name} to two lines at {at}, teacher waiting {needs_you}:\n{}", to_two.join("\n"));
			assert!(is_two_lines(&mut cx, window), "{name}: one line at {at}, where it was two lines on the way down");
			// Widening, the bar keeps its two lines past the dead band, until one line shows every tab
			// two lines show; there it goes back to one.
			let back = widens_to_one_line_at(&mut cx, window, at);
			assert!(back > at + DEAD_BAND, "{name}: back to one line at {back}, inside the dead band");
			resize(&mut cx, window, at);
			resize(&mut cx, window, back - 1.);
			assert!(is_two_lines(&mut cx, window), "{name}: one line at {}, a point under where it went back", back - 1.);
			let to_one = film_the_switch(&mut cx, window, back);
			assert!(to_one.is_empty(), "{name} to one line at {back}, teacher waiting {needs_you}:\n{}", to_one.join("\n"));
			assert!(!is_two_lines(&mut cx, window), "{name}: two lines at {back}, where it went back to one");
		}
	}
}

/// The tab row's left edge.
fn row_left(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> f32 {
	found(cx, window).into_iter().find(|el| rules::region_base(&el.name) == "reg:tab-row").map_or(0., |el| f32::from(el.bounds.left()))
}

/// Each tab and its left edge from the row's left edge.
fn in_row(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<(String, f32)> {
	let left = row_left(cx, window);
	tiles(cx, window).into_iter().map(|(name, span)| (name, f32::from(span.left()) - left)).collect()
}

/// Films the bar frame by frame while the window crosses a line to `width`. Names every frame where
/// a tab of `kept` is more than a point from its place in the row, a tab overlaps a key of the bar
/// outside the row, or the gliding lit glass is off every tab; and gives the largest distance seen.
fn film_tabs(cx: &mut HeadlessAppContext, window: AnyWindowHandle, width: f32, kept: &[(String, f32)]) -> (Vec<String>, f32) {
	resize_now(cx, window, width);
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let (mut breaches, mut most) = (Vec::new(), 0_f32);
	for at in 0..=72 {
		if at > 0 {
			next_frame(cx, window);
		}
		let left = row_left(cx, window);
		let tabs = tiles(cx, window);
		for (name, place) in kept {
			let Some((_, span)) = tabs.iter().find(|(tab, _)| tab == name) else {
				breaches.push(format!("frame {at}: {name} is not drawn"));
				continue;
			};
			let off = (f32::from(span.left()) - left - place).abs();
			most = most.max(off);
			if off > 1. {
				breaches.push(format!("frame {at}: {name} is {off:.1} points from its place in the row"));
			}
		}
		for (other, other_box) in parts(cx, window).iter().filter(|(name, _)| name != "reg:tab-row") {
			for (name, span) in &tabs {
				let overlap = span.intersect(other_box);
				if overlap.size.width > px(0.5) && overlap.size.height > px(0.5) {
					breaches.push(format!("frame {at}: {name} overlaps {other}"));
				}
			}
		}
		if let Some(glide) = bounds_named(cx, window, "top-bar:lit-glide")
			&& !tabs.iter().any(|(_, span)| (f32::from(span.left()) - f32::from(glide.left())).abs() <= 1.)
		{
			breaches.push(format!("frame {at}: the gliding lit glass at x {} is off every tab", f32::from(glide.left())));
		}
	}
	settle(cx, window);
	(breaches, most)
}

/// Between the bar's forms the tabs ride with the row: the row's line slides, and each tab keeps
/// its place in the row, overlaps no key of the bar and keeps the lit glass on it. With one space
/// the row holds the same tabs in both forms, so a tab's place in the row never changes.
#[test]
fn the_tabs_ride_with_the_row_between_the_bars_forms() {
	let now = clock::now_ms();
	for (name, place) in [("space", space_page(PROB)), ("chat", Place::SavedLesson("chat_bayes".into()))] {
		let (mut cx, window, _) = open(1000., move |_| with_spaces(1, now), place);
		settle(&mut cx, window);
		let at = narrows_to_two_lines_at(&mut cx, window);
		let two = in_row(&mut cx, window);
		resize(&mut cx, window, at + 1. + DEAD_BAND);
		let one = in_row(&mut cx, window);
		// A tab whose place in the row both forms share; a tab the row lays out anew travels.
		let kept: Vec<(String, f32)> = one.iter().filter(|(tab, place)| two.iter().any(|(other, at)| other == tab && (at - place).abs() < 0.5)).cloned().collect();
		assert!(kept.iter().any(|(_, place)| place.abs() < 0.5), "{name}: no tab keeps its place in the row in both forms: one line {one:?}, two lines {two:?}");
		for (form, width) in [("to two lines", at), ("to one line", at + 1. + DEAD_BAND)] {
			let (breaches, most) = film_tabs(&mut cx, window, width, &kept);
			assert!(breaches.is_empty(), "{name} {form}: a tab was up to {most:.1} points from its place in the row; {} breaches, first: {:?}", breaches.len(), &breaches[..breaches.len().min(10)]);
		}
	}
}

#[test]
fn under_reduce_motion_the_bar_is_in_its_new_form_on_the_first_frame() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open(1000., move |_| one_window_snapshot(now, 0, false, false), space_page(SPAN));
	cx.update(|cx| cx.set_reduce_motion(true));
	settle(&mut cx, window);
	resize_now(&mut cx, window, 640.);
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let (height, _, two) = heights(&mut cx, window);
	assert!((height - two).abs() < 0.5, "under Reduce Motion the bar is {height} tall on the first frame, not two lines");
}

/// A bar that went to two lines keeps them as the window widens while one line would fold tabs;
/// opening another space's page there takes the form one line would, and so does a new window.
#[test]
fn a_two_line_bar_waits_for_the_tabs_until_another_page_opens() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open(1100., move |_| with_spaces(5, now), space_page(PROB));
	settle(&mut cx, window);
	assert!(!is_two_lines(&mut cx, window), "a new window at 1100 takes one line, as one line would");
	resize(&mut cx, window, 640.);
	assert!(is_two_lines(&mut cx, window), "two lines at 640");
	resize(&mut cx, window, 1100.);
	assert!(is_two_lines(&mut cx, window), "widened back to 1100, the bar keeps two lines while one line would fold tabs");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(space_page(SPAN), cx)));
	settle(&mut cx, window);
	assert!(!is_two_lines(&mut cx, window), "another space's page at 1100 takes one line, as one line would");
}

/// Changing Text size measures the bar's groups at the new size before choosing its form: zooming
/// out from two lines (1.1 to 1.0) where 1.0 holds one line moves to one line in a single change of
/// height, and zooming in (1.0 to 1.1) while two lines wait for the tabs never moves toward one.
#[test]
fn changing_text_size_chooses_from_the_new_sizes_widths() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open(1100., move |_| with_spaces(5, now), space_page(PROB));
	// A larger text size takes the sidebar from beside the page, which gives the bar room.
	super::shut_sidebar(&mut cx, window);
	let at_10 = narrows_to_two_lines_from(&mut cx, window, 1440.);
	cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(ZoomIn), cx)).unwrap();
	settle(&mut cx, window);
	resize(&mut cx, window, WIDEST);
	let at_11 = narrows_to_two_lines_from(&mut cx, window, 1440.);
	assert!(at_11 > at_10, "text size 1.1 needs more room than 1.0 ({at_11} vs {at_10})");
	assert!(is_two_lines(&mut cx, window), "two lines at {at_11} and text size 1.1");

	// Zoom out from 1.1 to 1.0: one line holds at `at_11`, and the bar changes height once.
	cx.update_window(window, |_, window, cx| {
		window.dispatch_action(Box::new(ZoomOut), cx);
		window.render_frame(cx);
	})
	.unwrap();
	let mut frames = vec![heights(&mut cx, window)];
	for _ in 1..=72 {
		next_frame(&mut cx, window);
		frames.push(heights(&mut cx, window));
	}
	settle(&mut cx, window);
	assert!(!is_two_lines(&mut cx, window), "zooming out to 1.0 at {at_11} stayed on two lines");
	let shares: Vec<f32> = frames.iter().map(|(shown, one, two)| ((shown - one) / (two - one)).clamp(0., 1.)).collect();
	assert!(shares[0] > 0.99 && shares.last().copied().unwrap_or(1.) < 0.01, "expected a move from two lines to one: first {:.2}, last {:?}", shares[0], shares.last());
	let crosses = shares.windows(2).filter(|pair| (pair[0] > 0.5) != (pair[1] > 0.5)).count();
	assert_eq!(crosses, 1, "zooming out changed the bar's form {crosses} times: {shares:?}");
	assert!(shares.windows(2).all(|pair| pair[1] <= pair[0] + 0.01), "zooming out turned the bar's height back: {shares:?}");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "zooming out asks frames at rest");

	// Zoom in from 1.0 to 1.1 while two lines wait for the tabs: the bar never moves toward one.
	resize(&mut cx, window, 640.);
	assert!(is_two_lines(&mut cx, window), "two lines at 640");
	resize(&mut cx, window, at_11);
	assert!(is_two_lines(&mut cx, window), "widened to {at_11} at 1.0, two lines wait for the tabs");
	cx.update_window(window, |_, window, cx| {
		window.dispatch_action(Box::new(ZoomIn), cx);
		window.render_frame(cx);
	})
	.unwrap();
	let mut zoom_in = vec![heights(&mut cx, window)];
	for _ in 1..=72 {
		next_frame(&mut cx, window);
		zoom_in.push(heights(&mut cx, window));
	}
	settle(&mut cx, window);
	assert!(
		zoom_in.iter().all(|(shown, _, two)| (shown - two).abs() < 0.5),
		"zooming in moved the bar toward one line: {:?}",
		zoom_in.iter().enumerate().filter(|(_, (shown, _, two))| (shown - two).abs() >= 0.5).collect::<Vec<_>>()
	);
	assert!(is_two_lines(&mut cx, window), "zooming in stayed on two lines");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "zooming in asks frames at rest");
}

/// The three spaces of the one-window data with long real names; Probability with its folder and
/// files, or with `files` false, none.
fn long_named_spaces(now: i64, files: bool) -> Snapshot {
	let mut snap = one_window_snapshot(now, 0, false, false);
	if let Read::Ready(spaces) = &mut snap.spaces {
		for space in spaces.iter_mut() {
			space.name = match space.id.as_ref() {
				PROB => "Introduction to probability and statistical inference",
				SPAN => "Spanish conversation for heritage speakers",
				_ => "Operating systems and systems programming",
			}
			.into();
			if space.id.as_ref() == PROB && !files {
				(space.linked_folder, space.file_count) = (None, 0);
			}
		}
	}
	if let Some(Read::Ready(progress)) = snap.progress.get_mut(PROB)
		&& !files
	{
		(progress.files, progress.space_files) = (0, Vec::new());
	}
	snap
}

/// The height of the form the bar is in or on its way to.
fn form_height(cx: &mut HeadlessAppContext) -> f32 {
	cx.update(|cx| f32::from(dialog::bar_height(cx)))
}

/// The bar's controls outside the tab row, and the tab row as one box, each with the part of it
/// that its clips show; none that shows nothing.
fn shown_parts(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<(String, Bounds<Pixels>)> {
	let in_row = rules::names(&rules::within(bar(cx, window), "reg:tab-row"));
	bar(cx, window)
		.into_iter()
		.filter(|el| (el.name.starts_with("ctl:") && !in_row.contains(&el.name)) || rules::region_base(&el.name) == "reg:tab-row")
		.map(|el| (rules::region_base(&el.name).to_owned(), el.shown()))
		.filter(|(_, shown)| shown.size.width > px(0.5) && shown.size.height > px(0.5))
		.collect()
}

/// How many tabs the row shows.
fn tabs_shown(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> usize {
	tiles(cx, window).iter().filter(|(name, span)| name.starts_with("tab-shown:space:") && span.size.width > px(0.5)).count()
}

/// The bar filmed through a change: its parts on each frame, the visible clipped bounds of each
/// part on each frame, every frame where two of them overlap, and its other breaches.
pub(super) struct Film {
	pub(super) frames: Vec<Vec<(String, Bounds<Pixels>)>>,
	pub(super) shown: Vec<Vec<(String, Bounds<Pixels>)>>,
	pub(super) overlaps: Vec<String>,
	pub(super) breaches: Vec<String>,
}

/// Films the bar frame by frame from what it shows through `act`, saving pictures under `shot`:
/// every frame where two of its parts overlap; and a part that jumps, a tab count that falls and
/// then rises, a first frame once `act` has `arrived` whose form is not the one the bar rests in,
/// and a bar that asks frames once at rest.
pub(super) fn film_the_bar(
	cx: &mut HeadlessAppContext,
	window: AnyWindowHandle,
	act: impl FnOnce(&mut HeadlessAppContext),
	arrived: impl Fn(&mut HeadlessAppContext) -> bool,
	shot: Option<&str>,
) -> Film {
	let before = parts(cx, window);
	act(cx);
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let (mut frames, mut shown, mut tabs, mut first_form) = (Vec::new(), Vec::new(), Vec::new(), None);
	// 0.75 s at 120 frames a second.
	for at in 0..=90 {
		if at > 0 {
			next_frame(cx, window);
		}
		if let Some(slug) = shot
			&& [0, 6, 13, 26, 53].contains(&at)
		{
			headless::save_picture(cx, window, &format!("{slug}-{}ms", at * 25 / 3));
		}
		frames.push(parts(cx, window));
		shown.push(shown_parts(cx, window));
		tabs.push(tabs_shown(cx, window));
		if first_form.is_none() && arrived(cx) {
			first_form = Some(form_height(cx));
		}
	}
	settle(cx, window);
	if let Some(slug) = shot {
		headless::save_picture(cx, window, &format!("{slug}-rest"));
	}
	let after = parts(cx, window);
	let rest_form = form_height(cx);
	let (mut overlaps, mut breaches) = (Vec::new(), Vec::new());
	match first_form {
		None => breaches.push("the change never showed".to_owned()),
		Some(first) if (first - rest_form).abs() > 0.5 => breaches.push(format!("the first frame takes a {first:.0} point bar, which then rests at {rest_form:.0}")),
		Some(_) => {}
	}
	for (at, parts) in shown.iter().enumerate() {
		for (i, (a, a_box)) in parts.iter().enumerate() {
			for (b, b_box) in &parts[i + 1..] {
				let overlap = a_box.intersect(b_box);
				if overlap.size.width > px(0.5) && overlap.size.height > px(0.5) {
					overlaps.push(format!("frame {at}: {a} overlaps {b}"));
				}
			}
		}
	}
	let place = |parts: &[(String, Bounds<Pixels>)], name: &str| parts.iter().find(|(n, _)| n == name).map(|(_, b)| (f32::from(b.left()), f32::from(b.top())));
	let apart = |a: (f32, f32), b: (f32, f32)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
	for (name, start) in &before {
		let start = (f32::from(start.left()), f32::from(start.top()));
		let (Some(first), Some(end)) = (place(&frames[0], name), place(&after, name)) else { continue };
		if apart(first, start) > 1.5 {
			breaches.push(format!("{name} jumped from {start:?} to {first:?} on the first frame"));
		}
		let trip = apart(start, end);
		for (at, pair) in frames.windows(2).enumerate() {
			if let (Some(a), Some(b)) = (place(&pair[0], name), place(&pair[1], name))
				&& apart(a, b) > trip * 0.12 + 1.5
			{
				breaches.push(format!("{name} jumped {:.1} of a {trip:.1} trip at frame {}", apart(a, b), at + 1));
			}
		}
	}
	let mut fell = false;
	for (at, pair) in tabs.windows(2).enumerate() {
		fell |= pair[1] < pair[0];
		if fell && pair[1] > pair[0] {
			breaches.push(format!("the row showed {:?} tabs frame by frame: it fell and rose again at frame {}", tabs, at + 1));
			break;
		}
	}
	if frames_asked_at_rest(cx, window) > 0 {
		breaches.push("the bar asks frames once at rest".to_owned());
	}
	Film { frames, shown, overlaps, breaches }
}

/// A window with three spaces of long names, `files` or none in the open space, `width` wide on the
/// open space's Graph with 538 facts, then on the space's page.
fn open_on_the_space_page(width: f32, files: bool, now: i64) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (mut cx, window, frame) = open(width, move |_| long_named_spaces(now, files), Place::Space { id: PROB.into(), page: SpacePage::Graph });
	cx.update(|cx| {
		let page = frame.read(cx).graph().clone();
		page.update(cx, |page, cx| page.set_fixture(Some(PROB.into()), large_space_graph_fixture(), cx));
	});
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(space_page(PROB), cx)));
	settle(&mut cx, window);
	(cx, window, frame)
}

/// From a space's page to one of its chats and back: a word that comes into the bar or leaves it,
/// Find and the right column's key among them, shows no letters while its room cuts it by more than
/// a sliver, so no half word shows.
#[test]
fn a_word_coming_or_going_shows_no_letters_cut_by_its_room() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_on_the_space_page(1264., true, now);
	let rooms = |cx: &mut HeadlessAppContext| -> Vec<(String, Bounds<Pixels>)> {
		bar(cx, window).into_iter().filter_map(|el| el.name.strip_prefix("reg:clip:bar-word:").map(|key| (key.to_owned(), el.bounds))).collect()
	};
	let width = |room: &Bounds<Pixels>| f32::from(room.size.width);
	let mut whole: std::collections::HashMap<String, f32> = rooms(&mut cx).iter().map(|(key, room)| (key.clone(), width(room))).collect();
	let (mut breaches, mut cut_seen) = (Vec::new(), 0);
	for to in [Place::SavedLesson("chat_bayes".into()), space_page(PROB)] {
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(to.clone(), cx)));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let mut film = Vec::new();
		// 0.5 s at 120 frames a second.
		for at in 0..=60 {
			if at > 0 {
				next_frame(&mut cx, window);
			}
			film.push((rooms(&mut cx), headless::picture(&mut cx, window, "bar-word-cut")));
		}
		settle(&mut cx, window);
		whole.extend(rooms(&mut cx).iter().map(|(key, room)| (key.clone(), width(room))));
		for (at, (shown, picture)) in film.iter().enumerate() {
			for (key, room) in shown {
				let cut = whole.get(key).map_or(0., |full| full - width(room));
				if cut > 4. {
					cut_seen += 1;
					let lit = bright_in(picture, *room);
					if lit > 0 {
						breaches.push(format!("to {to:?}, frame {at}: {key} lights {lit} pixels cut {cut:.1} points short"));
					}
				}
			}
		}
	}
	assert!(cut_seen > 0, "no word came into the bar or left it, so the check saw nothing");
	assert!(breaches.is_empty(), "a word showed letters cut by its room:\n{}", breaches.join("\n"));
}

/// Halfway between the widths where the space's page and `other` go to two lines, so one of them
/// is one line there and the other two. With files, the space's page and its Graph share the same
/// bar words, so this pairs the space's page with a chat; without files, with its Graph.
fn between_the_pages_forms(files: bool, now: i64) -> f32 {
	let (mut cx, window, frame) = open_on_the_space_page(1000., files, now);
	let on_space = narrows_to_two_lines_at(&mut cx, window);
	resize(&mut cx, window, 1000.);
	let other = if files { Place::SavedLesson("chat_bayes".into()) } else { Place::Space { id: PROB.into(), page: SpacePage::Graph } };
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(other, cx)));
	settle(&mut cx, window);
	let on_other = narrows_to_two_lines_at(&mut cx, window);
	assert!((on_space - on_other).abs() > 2. * DEAD_BAND, "the space's page goes to two lines at {on_space} and the other page at {on_other}, too close to film a change of form");
	((on_space + on_other) / 2.).round()
}

/// From a space's page to its Graph and back, and to one of its chats, with three spaces of long
/// names, with files in the space and without, at four widths and where one of the pages is one
/// line and the other two: the bar takes the new page's form on its first frame, and no part of it
/// jumps, overlaps another, or folds a tab that shows again.
#[test]
fn a_page_change_moves_no_bar_part_in_one_frame() {
	let now = clock::now_ms();
	let mut breaches = Vec::new();
	for (has_files, files) in [(true, "with files"), (false, "without files")] {
		for width in [640., 720., 1100., 1264., between_the_pages_forms(has_files, now)] {
			let (mut cx, window, frame) = open_on_the_space_page(width, has_files, now);
			let graph = Place::Space { id: PROB.into(), page: SpacePage::Graph };
			for (name, slug, to) in [("space to Graph", "space-graph", graph), ("Graph to space", "graph-space", space_page(PROB)), ("space to chat", "space-chat", Place::SavedLesson("chat_bayes".into()))] {
				let shot = (has_files && ![640., 1100.].contains(&width)).then(|| format!("page-change-{slug}-{width}"));
				let go = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.update(cx, |frame, cx| frame.go(to.clone(), cx)));
				let film = film_the_bar(&mut cx, window, go, |cx| cx.update(|cx| frame.read(cx).place()) == to, shot.as_deref());
				breaches.extend(film.overlaps.into_iter().chain(film.breaches).map(|breach| format!("{name}, {files}, {width} pt: {breach}")));
			}
		}
	}
	let shown: Vec<&String> = breaches.iter().take(40).collect();
	assert!(breaches.is_empty(), "a page change moved a bar part in one frame, {} times; the first {}:\n{}", breaches.len(), shown.len(), shown.iter().map(|b| b.as_str()).collect::<Vec<_>>().join("\n"));
}

/// The space tabs start right of the sidebar beside the page, so it steps aside before the bar
/// would need two lines: from the widest window down, at the usual text size and two steps larger,
/// the bar is never two lines while the sidebar stands beside the page.
#[test]
fn the_bar_keeps_one_line_while_the_sidebar_stands_beside_the_page() {
	let now = clock::now_ms();
	for steps in 0..3 {
		let (mut cx, window, _) = open(1100., move |_| with_spaces(5, now), space_page(PROB));
		for _ in 0..steps {
			cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(ZoomIn), cx)).unwrap();
		}
		settle(&mut cx, window);
		let mut two = Vec::new();
		let mut width = WIDEST;
		while width >= 900. {
			resize(&mut cx, window, width);
			let beside = cx.update_window(window, |_, window, cx| super::reach::region_bounds(window, "reg:sidebar").is_some() && docks(width, bounds(cx).initial, cx.look().tokens.bar_grow())).unwrap();
			if beside && is_two_lines(&mut cx, window) {
				two.push(width);
			}
			width -= 10.;
		}
		assert!(two.is_empty(), "the bar is two lines beside the sidebar at {two:?}, with the text {steps} steps larger");
	}
}


/// In a chat, Find opening in the bar takes it to two lines: the tabs drop straight down and reach
/// left, the bar changes form once, and the row never shows fewer tabs or tags than it rests with,
/// folds none into "N more", and cuts no tile by its moving room. Measured on the frames the window
/// asks for.
#[test]
fn find_opening_in_a_chat_drops_the_tabs_whole() {
	use gpui_kit::test::TestQueryExt as _;

	use super::screens_chat_first_shots::open_space_chat;
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1100., 600., now, None);
	assert!(!is_two_lines(&mut cx, window), "the chat's bar starts on one line at 1100 points");
	let laid = |cx: &mut HeadlessAppContext| -> Vec<(String, f32, f32)> {
		let laid: Vec<(String, Bounds<Pixels>)> = cx
			.update_window(window, |_, window, _| {
				window
					.elements()
					.into_iter()
					.filter_map(|el| match el.path().last() {
						Some(gpui_kit::ElementId::Name(name)) => name.strip_prefix("tab-tile:").map(|key| (key.to_owned(), el.bounds())),
						_ => None,
					})
					.collect()
			})
			.unwrap();
		tiles(cx, window)
			.into_iter()
			.filter(|(_, span)| span.size.width > px(0.5))
			.map(|(name, span)| {
				let key = name.trim_start_matches("tab-shown:").to_owned();
				let full = laid.iter().find(|(laid, _)| *laid == key).map_or(f32::from(span.size.width), |(_, bounds)| f32::from(bounds.size.width));
				(key, f32::from(span.size.width), full)
			})
			.collect()
	};
	// Find opens with words the chat does not hold, as it does when it keeps the last ones looked for,
	// so its count and steps stand beside the field.
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update_window(window, |_, window, cx| {
		page.update(cx, |page, cx| page.toggle_find(window, cx));
		if let Some(find) = &page.read(cx).find {
			let field = find.field.clone();
			field.update(cx, |input, cx| input.set_value("Round 7", window, cx));
		}
		frame.update(cx, |frame, cx| frame.take_keys(window, cx));
	})
	.unwrap();
	let mut film = Vec::new();
	for _ in 0..240 {
		if !super::step_asked(&mut cx, window) {
			break;
		}
		film.push((laid(&mut cx), form_height(&mut cx)));
	}
	settle(&mut cx, window);
	let rest = laid(&mut cx);
	assert!(is_two_lines(&mut cx, window), "Find takes the chat's bar to two lines at 1100 points; the bar holds {:?}", found(&mut cx, window).into_iter().filter(|el| f32::from(el.bounds.top()) < 100.).map(|el| (el.name, f32::from(el.bounds.size.width))).collect::<Vec<_>>());
	let mut breaches = Vec::new();
	let forms: Vec<f32> = film.iter().map(|(_, form)| *form).collect();
	if forms.windows(2).filter(|pair| (pair[0] - pair[1]).abs() > 0.5).count() > 0 {
		breaches.push(format!("the bar changed form more than once: {forms:?}"));
	}
	for (at, (shown, _)) in film.iter().enumerate() {
		for (key, rest_width, _) in &rest {
			match shown.iter().find(|(shown, _, _)| shown == key) {
				None => breaches.push(format!("frame {at}: {key} is not shown, which the row rests with")),
				Some((_, width, full)) if full - width > 4. => breaches.push(format!("frame {at}: {key} is cut to {width:.1} of {full:.1} points")),
				_ => {}
			}
			let _ = rest_width;
		}
		for (key, width, _) in shown {
			if !rest.iter().any(|(rest, _, _)| rest == key) {
				breaches.push(format!("frame {at}: {key} shows {width:.1} points, which the row does not rest with"));
			}
		}
	}
	assert!(!film.is_empty(), "opening Find asked no frames");
	assert!(breaches.is_empty(), "{} frames; at rest {rest:?}:\n{}", film.len(), breaches.join("\n"));
}
