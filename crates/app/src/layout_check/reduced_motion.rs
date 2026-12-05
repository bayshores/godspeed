//! Reduce motion, walked: with the system's Reduce motion on, Home, a space's Progress and the
//! lesson's scripted turn are driven as a learner would, then the shortcuts list is opened and
//! closed, and after each cause the frame drawn with no time passed is already at rest: no control,
//! text or region in it moves or changes size after. A glide or a sliding fill measures on one
//! frame and moves on the next, so the frame read is the second one drawn. Opacities and colors
//! have no bounds to read; they still fade for 100 ms by the motion rule, which `motion`'s own
//! tests hold, and while one fades its element may come or go. Once the fades have ended, nothing
//! comes, goes or moves.

use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Pixels};
use gs_base::clock;

use super::lesson_fixture::{REPLY_STREAM, choice_right};
use super::lesson_views::load_arrival;
use super::progress_views::{FULL, progress_full};
use super::reach::click_in_sight;
use super::screens::{self, Screen};
use super::{HEIGHT, check_frame_rules, open, settle};
use crate::derive::lesson::Verdict;
use crate::kit::ctl;
use crate::look::compose::Width;
use crate::pages::Place;

/// How long after a cause the frame is read again: longer than a frame, and shorter than any two
/// of the script's events are apart.
const LATER: Duration = Duration::from_millis(30);
/// Past the reduced fade, when a swap's new content has come in.
const FADED: Duration = Duration::from_millis(150);

/// Every element with a test id on a frame, and where it is.
type Drawn = Vec<(Vec<ElementId>, Bounds<Pixels>)>;

fn drawn(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Drawn {
	cx.update_window(window, |_, window, cx| {
		window.render_frame(cx);
		window.render_frame(cx);
		window.elements().iter().map(|element| (element.path().to_vec(), element.bounds())).collect()
	})
	.unwrap()
}

/// The elements of the frame now are where they are `LATER`, and with `faded`, no element comes or
/// goes in that time either.
fn still(cx: &mut HeadlessAppContext, window: AnyWindowHandle, faded: bool, after: &str) {
	let now = drawn(cx, window);
	cx.background_executor.advance_clock(LATER);
	cx.run_until_parked();
	let later = drawn(cx, window);
	let moved: Vec<String> = later.iter().filter(|(path, bounds)| now.iter().any(|(was, at)| was == path && at != bounds)).map(|(path, bounds)| format!("{:?} to {bounds:?}", path.last())).collect();
	assert!(moved.is_empty(), "after {after}, {} elements moved: {}", moved.len(), moved.join("; "));
	if faded {
		let changed: Vec<String> = later.iter().filter(|seen| !now.contains(seen)).chain(now.iter().filter(|seen| !later.contains(seen))).map(|(path, _)| format!("{:?}", path.last())).collect();
		assert!(changed.is_empty(), "after {after}, {} elements came or went: {}", changed.len(), changed.join("; "));
	}
}

/// The frame after a cause is at rest, and so is the frame once the reduced fades have ended.
fn at_rest(cx: &mut HeadlessAppContext, window: AnyWindowHandle, after: &str) {
	still(cx, window, false, after);
	cx.background_executor.advance_clock(FADED);
	cx.run_until_parked();
	still(cx, window, true, &format!("{after}, once its fades ended"));
}

fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &str, thing: &str) {
	click_in_sight(cx, window, ctl(page, thing));
	cx.run_until_parked();
}

#[test]
fn under_reduce_motion_each_frame_after_a_cause_is_at_rest() {
	let (mut cx, window, frame) = open(1500., |_| progress_full(clock::now_ms()), Place::Home);
	cx.update(|cx| cx.set_reduce_motion(true));
	settle(&mut cx, window);
	let walk = [
		("week", "dl_quiz4".into()),
		("nav", format!("space-{FULL}")),
		("progress", "now-next".into()),
		("progress", "now-done".into()),
		("progress", "now-undo".into()),
		("progress", "path-show-all".into()),
		("progress", "now-main".into()),
	];
	for (page, thing) in &walk {
		press(&mut cx, window, page, thing);
		at_rest(&mut cx, window, &format!("{page}'s {thing}"));
	}
	assert!(matches!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(_)), "the walk did not reach the lesson");
	let lesson = load_arrival(&mut cx, &frame);
	at_rest(&mut cx, window, "lesson loaded");
	press(&mut cx, window, "head", "sessions");
	at_rest(&mut cx, window, "Sessions sidebar opening on lesson");
	press(&mut cx, window, "head", "sessions");
	at_rest(&mut cx, window, "Sessions sidebar closing on lesson");
	let wrong = (choice_right() + 2) % 4;
	for (page, thing) in [("lesson", "plan".to_owned()), ("lesson", format!("choice-{wrong}")), ("lesson", "sure-3".to_owned())] {
		press(&mut cx, window, page, &thing);
		at_rest(&mut cx, window, &format!("{page}'s {thing}"));
	}
	press(&mut cx, window, "lesson", "submit");
	still(&mut cx, window, false, "Submit answer");
	cx.update(|cx| lesson.update(cx, |page, cx| page.push_fixture_text(REPLY_STREAM, cx)));
	still(&mut cx, window, false, "streamed reply");
	cx.update(|cx| lesson.update(cx, |page, cx| page.apply_fixture_verdict(Verdict::Wrong, Some(1), cx)));
	at_rest(&mut cx, window, "lesson verdict");
	press(&mut cx, window, "nav", "home");
	at_rest(&mut cx, window, "Home in the sidebar");
	// The shortcuts list comes and goes with a fade alone.
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.show_shortcuts(window, cx))).unwrap();
	at_rest(&mut cx, window, "the shortcuts list opening");
	press(&mut cx, window, "shortcuts", "close");
	at_rest(&mut cx, window, "the shortcuts list's close key");
}

/// Opens `screen` with Reduce motion on, checks that no layout rule breaks and no element moves
/// after opening.
fn walk_screen_reduced(screen: &Screen) {
	let width = 1500.;
	let (mut cx, window, frame) = super::open_in(gpui_kit::size(gpui_kit::px(width), gpui_kit::px(HEIGHT)), screen.data, screen.place.clone());
	cx.update(|cx| cx.set_reduce_motion(true));
	(screen.prepare)(&mut cx, window, &frame);
	if !screen.lesson {
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	}
	still(&mut cx, window, !screen.animating, screen.name);
	let breaches = check_frame_rules(&mut cx, window, Width::of(gpui_kit::px(width)), false);
	assert!(breaches.is_empty(), "reduced motion on {}:\n{}", screen.name, breaches.join("\n"));
}

#[test]
fn under_reduce_motion_every_screen_in_the_list_is_at_rest_and_breaks_no_rule() {
	for screen in screens::all() {
		walk_screen_reduced(&screen);
	}
}
