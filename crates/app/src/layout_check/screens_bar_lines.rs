//! The top bar's two forms. Where one line cannot hold a page's own words, the open tab's whole name
//! with its crumb and the teacher's key reading "Needs you", the words go on a line above the tabs;
//! elsewhere the bar is one line, the same whatever the teacher is doing. Between the two each part
//! moves along one axis at a time: it never jumps and never crosses another, and a bar a few points
//! from its limit keeps its form.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, HeadlessAppContext, Pixels, px};
use gs_base::clock;

use super::rules::{self, Found};
use super::screens_deadlines::prepare_deadline_detail;
use super::screens_one_window::{PROB, SPAN, one_window_snapshot};
use super::screens_tab_row::{found, next_frame, resize, resize_now, teacher_key_now, wait_on_the_learner};
use super::{frames_asked_at_rest, open, settle};
use crate::derive::bar_lines::DEAD_BAND;
use crate::headless;
use crate::kit::words::{Role, bar_width_of};
use crate::look::ActiveLook as _;
use crate::pages::{Place, SpacePage};

/// The widths the bar's two forms are checked at.
const WIDTHS: [f32; 7] = [640., 719., 720., 860., 1100., 1440., 2200.];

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
	let mut held = 1000.;
	resize(cx, window, held);
	assert!(!is_two_lines(cx, window), "the bar is two lines at {held}");
	while held > 600. {
		resize(cx, window, held - 10.);
		if is_two_lines(cx, window) {
			break;
		}
		held -= 10.;
	}
	// Back on one line, with room past the dead band, then down a point at a time.
	resize(cx, window, held + 2. * DEAD_BAND);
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
					headless::picture(&mut cx, window, &format!("bar-lines-{}-{width}{}", page.name, if needs_you { "-needs-you" } else { "" }));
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
			// One line again past the dead band, then a point wider than the switch.
			resize(&mut cx, window, at + 1. + DEAD_BAND);
			resize(&mut cx, window, at + 1.);
			assert!(!is_two_lines(&mut cx, window), "{name}: two lines at {}, where one line held on the way down", at + 1.);
			let to_two = film_the_switch(&mut cx, window, at);
			assert!(to_two.is_empty(), "{name} to two lines at {at}, teacher waiting {needs_you}:\n{}", to_two.join("\n"));
			assert!(is_two_lines(&mut cx, window), "{name}: one line at {at}, where it was two lines on the way down");
			// Inside the dead band the bar keeps its two lines; past it, it goes back to one.
			resize(&mut cx, window, at + DEAD_BAND);
			assert!(is_two_lines(&mut cx, window), "{name}: back to one line at {}, inside the dead band", at + DEAD_BAND);
			let to_one = film_the_switch(&mut cx, window, at + 1. + DEAD_BAND);
			assert!(to_one.is_empty(), "{name} to one line at {}, teacher waiting {needs_you}:\n{}", at + 1. + DEAD_BAND, to_one.join("\n"));
			assert!(!is_two_lines(&mut cx, window), "{name}: two lines at {}, past the dead band", at + 1. + DEAD_BAND);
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
