//! The scrolls a chat makes by itself, in the whole window: the Latest key handing the chat to its
//! follow, a glide back to an answer, and Find showing a place. Each moves over many frames, is
//! there at once under Reduce Motion, gives way at once to the learner, and builds the blocks where
//! the view will be before it moves there. Every third frame is kept as a picture
//! (`scroll-<what>-<frame>`) to be watched.

use std::rc::Rc;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, ScrollHandle, SharedString, px, size};
use gs_base::clock;

use super::lesson_fixture::CHAT_ID;
use super::lesson_views::load_arrival;
use super::reach::click_in_sight;
use super::screens_lesson_layout::answered_lesson;
use super::scroll_glides::{bounds, down, film, glided, next_frame, wheel, zen_step};
use super::{HEIGHT, frames_asked_at_rest, open_in, resize, settle, step_asked, views};
use crate::headless;
use crate::kit::ctl;
use crate::motion::scroll;
use crate::pages::Place;
use crate::pages::lesson::{Block, LessonPage};

pub(super) const LATEST: &str = "jump-end";

pub(super) fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

/// A chat of 32 blocks in a window `height` tall, at its end and following it.
pub(super) fn chat(height: f32, reduce: bool) -> (HeadlessAppContext, AnyWindowHandle, Entity<LessonPage>, ScrollHandle) {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(height)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	cx.update(|cx| cx.set_reduce_motion(reduce));
	let page = load_arrival(&mut cx, &frame);
	answered_lesson(&mut cx, &page);
	settle(&mut cx, window);
	settle(&mut cx, window);
	let column = cx.update(|cx| page.read(cx).column.clone());
	(cx, window, page, column)
}

/// The chat of `chat`, scrolled up `screens` screens by the learner's wheel and at rest again, with
/// the Latest key showing.
pub(super) fn scrolled_up_chat(height: f32, reduce: bool, screens: f32) -> (HeadlessAppContext, AnyWindowHandle, Entity<LessonPage>, ScrollHandle) {
	let (mut cx, window, page, column) = chat(height, reduce);
	let screen = f32::from(column.bounds().size.height);
	assert!(f32::from(column.max_offset().y) > screens * screen + 50., "the chat is too short to scroll up {screens} screens");
	wheel(&mut cx, window, column.bounds().center(), screens * screen);
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("lesson", LATEST)), "the Latest key did not come");
	(cx, window, page, column)
}

/// Adds a passage saying `words` at the chat's end, as a reply that goes on does.
fn grow(cx: &mut HeadlessAppContext, page: &Entity<LessonPage>, words: &str) {
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			let text = page.new_passage(words, cx);
			let mut blocks = page.blocks.as_ref().clone();
			blocks.push(Block::Passage { label: None, text });
			page.blocks = Rc::new(blocks);
			cx.notify();
		});
	});
}

/// The Latest key a little way up the chat: the chat follows the conversation again at once, and
/// its follow carries it down over many frames, easing in, never turning back or stopping short,
/// to rest at the end the chat has once the key's room has shut, with the key gone.
#[test]
fn the_latest_key_hands_the_chat_to_its_follow_which_eases_into_the_end() {
	let (mut cx, window, page, column) = scrolled_up_chat(HEIGHT, false, 0.6);
	let from = down(&column);
	click_in_sight(&mut cx, window, ctl("lesson", LATEST));
	assert!(cx.update(|cx| page.read(cx).following), "the chat does not follow the conversation as the key is pressed");
	let places = film(&mut cx, window, "scroll-latest", |_| down(&column));
	settle(&mut cx, window);
	let end = f32::from(column.max_offset().y);
	let to = glided("the chat on its way to its end", from, &places, zen_step(end - from));
	assert!((to - end).abs() < 0.5, "the chat rests at {to}, not at its end {end}: {places:?}");
	let steps: Vec<f32> = std::iter::once(from).chain(places.iter().copied()).collect::<Vec<_>>().windows(2).map(|pair| pair[1] - pair[0]).collect();
	for pair in steps.windows(2) {
		assert!(pair[0] <= 1. || pair[1] >= 0.6 * pair[0], "the chat stopped short on its way in ({} then {}): {places:?}", pair[0], pair[1]);
	}
	assert!(!shows(&mut cx, window, ctl("lesson", LATEST)), "the Latest key did not go");
	assert!(cx.update(|cx| page.read(cx).following), "the chat does not follow the conversation at its end");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the chat asks for frames at rest");
}

/// The Latest key a screen or more up the chat, and under Reduce Motion from any place, puts the
/// chat at once where it rests: as the follow does, at the end the chat has once the key's room has
/// shut.
#[test]
fn the_latest_key_far_up_or_under_reduce_motion_puts_the_chat_at_its_end_at_once() {
	for (reduce, screens) in [(false, 2.), (true, 0.6)] {
		let (mut cx, window, page, column) = scrolled_up_chat(HEIGHT, reduce, screens);
		click_in_sight(&mut cx, window, ctl("lesson", LATEST));
		let places = film(&mut cx, window, if reduce { "scroll-latest-reduced" } else { "scroll-latest-far" }, |_| down(&column));
		settle(&mut cx, window);
		let end = f32::from(column.max_offset().y);
		assert!(places.iter().all(|place| (place - end).abs() < 0.5), "the chat was not at its end {end} at once (reduce {reduce}, {screens} screens up): {places:?}");
		assert!(cx.update(|cx| page.read(cx).following), "the chat does not follow again (reduce {reduce})");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the chat asks for frames at rest (reduce {reduce})");
	}
}

/// The Latest key pressed while the reply still grows: the chat follows the conversation again and
/// keeps up with the growing end, so it rests at the live end, still following, with no Latest key.
#[test]
fn the_latest_key_while_the_reply_grows_follows_the_live_end() {
	let (mut cx, window, page, column) = scrolled_up_chat(HEIGHT, false, 0.6);
	click_in_sight(&mut cx, window, ctl("lesson", LATEST));
	for frame in 0..72 {
		if frame % 6 == 0 {
			grow(&mut cx, &page, &format!("More of the reply, part {frame}: the posterior moves again as each new test result comes in, and the base rate still matters."));
		}
		next_frame(&mut cx, window);
		if frame % 6 == 0 {
			headless::save_picture(&mut cx, window, &format!("scroll-latest-growing-{frame:03}"));
		}
	}
	settle(&mut cx, window);
	assert!(cx.update(|cx| page.read(cx).following), "the chat stopped following the reply it was sent to");
	assert!(!shows(&mut cx, window, ctl("lesson", LATEST)), "the Latest key came back");
	let (at, end) = (down(&column), f32::from(column.max_offset().y));
	assert!((at - end).abs() < 0.5, "the chat rests at {at}, short of the live end {end}");
}

/// The learner's wheel, or the scrollbar, while the follow carries the chat to its end takes the
/// chat over at once: it stays where the learner left it, does not follow, and offers the Latest key
/// again.
#[test]
fn the_learner_on_the_way_to_the_end_takes_the_chat_over() {
	for by_wheel in [true, false] {
		let (mut cx, window, page, column) = scrolled_up_chat(HEIGHT, false, 0.6);
		click_in_sight(&mut cx, window, ctl("lesson", LATEST));
		for _ in 0..4 {
			next_frame(&mut cx, window);
		}
		if by_wheel {
			wheel(&mut cx, window, column.bounds().center(), 80.);
		} else {
			// The scrollbar moves the view through its handle, as this does.
			scroll::place(&column, px(down(&column) - 300.));
		}
		let left = down(&column);
		let after = film(&mut cx, window, if by_wheel { "scroll-latest-wheel" } else { "scroll-latest-bar" }, |_| down(&column));
		assert!(after.iter().all(|place| (place - left).abs() < 0.01), "the chat was pulled away from the learner's place {left} (wheel {by_wheel}): {after:?}");
		assert!(!cx.update(|cx| page.read(cx).following), "the chat follows the conversation though the learner moved it up (wheel {by_wheel})");
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, ctl("lesson", LATEST)), "the Latest key did not come back (wheel {by_wheel})");
	}
}

/// Going back to an answer far up a long chat (a done step's answer, as the Plan tab does): the
/// chat is put a screen short of its card at once, then glides to it on the Zen spring, so the card
/// rests at the chat's top. Under Reduce Motion it is there at once.
#[test]
fn going_back_to_an_answer_glides_the_chat_to_its_card() {
	for reduce in [false, true] {
		let (mut cx, window, page, column) = chat(HEIGHT, reduce);
		let (from, screen) = (down(&column), f32::from(column.bounds().size.height));
		cx.update(|cx| page.update(cx, |page, cx| page.reveal_answer(SharedString::from("tc_3"), cx)));
		let places = film(&mut cx, window, if reduce { "scroll-answer-reduced" } else { "scroll-answer" }, |_| down(&column));
		let card = bounds(&mut cx, window, ctl("lesson", "answered-toggle-7"));
		let top = column.bounds().top();
		assert!(card.top() >= top && card.top() < top + px(80.), "the answer's card is not at the chat's top: {:?}, the chat's top {top:?}", card.top());
		let first = places.iter().position(|place| (place - from).abs() > 0.01).expect("the chat did not move");
		let to = places[places.len() - 1];
		assert!(first <= 1, "the chat waited {first} frames to move: {places:?}");
		if reduce {
			assert!(places[first..].iter().all(|place| (place - to).abs() < 0.01), "under Reduce Motion the chat glided: {places:?}");
		} else {
			assert!(places[first] - to <= screen + 1. && places[first] - to > screen / 2., "the chat did not start a screen short of the answer ({screen}): {places:?}");
			glided("the chat on its way to the answer", places[first], &places[first + 1..], zen_step(screen));
		}
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the chat asks for frames at rest (reduce {reduce})");
	}
}

/// The Latest key pressed while the chat still glides back to an answer: the chat turns toward its
/// end on the frame the press draws or the next one the window asks for, does not glide on up to
/// the answer first, and rests at its end, following it.
#[test]
fn the_latest_key_right_after_going_back_to_an_answer_moves_at_once() {
	let (mut cx, window, page, column) = chat(HEIGHT, false);
	cx.update(|cx| page.update(cx, |page, cx| page.reveal_answer(SharedString::from("tc_3"), cx)));
	let seen = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", LATEST)).is_some_and(|key| key.visible())).unwrap();
	let mut shown = false;
	for _ in 0..40 {
		next_frame(&mut cx, window);
		if seen(&mut cx) {
			shown = true;
			break;
		}
	}
	assert!(shown, "the Latest key did not come as the chat went back to the answer");
	// The key's room opens and then it fades in, about a fifth of a second, before it is pressed.
	for _ in 0..24 {
		next_frame(&mut cx, window);
	}
	assert!(cx.update(|cx| page.read(cx).moves.glide.gliding()), "the chat was no longer on its way to the answer as the key came");
	let at_press = down(&column);
	click_in_sight(&mut cx, window, ctl("lesson", LATEST));
	assert!(cx.update(|cx| page.read(cx).following), "the press did not reach the Latest key");
	let mut places = vec![down(&column)];
	for frame in 0..6 {
		step_asked(&mut cx, window);
		headless::save_picture(&mut cx, window, &format!("scroll-latest-after-answer-{frame:03}"));
		places.push(down(&column));
	}
	assert!(places[..2].iter().any(|place| place - at_press > 0.5), "the chat did not turn toward its end at once: {at_press}, then {places:?}");
	assert!(places.windows(2).all(|pair| pair[1] >= pair[0] - 0.01), "the chat went on up toward the answer after the press: {at_press}, then {places:?}");
	settle(&mut cx, window);
	let (at, end) = (down(&column), f32::from(column.max_offset().y));
	assert!((at - end).abs() < 0.5 && cx.update(|cx| page.read(cx).following), "the chat did not come to rest at its end, following it: at {at}, the end {end}");
}

/// Where each passage of the chat is drawn, down the chat.
fn passages(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<Bounds<Pixels>> {
	let mut drawn: Vec<Bounds<Pixels>> = cx
		.update_window(window, |_, window, _| {
			window.elements().iter().filter(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name == "txt:reading:prose")).map(|el| el.bounds()).collect()
		})
		.unwrap();
	drawn.sort_by(|a, b| f32::from(a.top()).total_cmp(&f32::from(b.top())));
	drawn
}

/// Find, in a chat that follows its end, for a place just above the view: the chat stops following
/// at once and glides up the little way to the place, which then shows, and stays there, though no
/// frame of so short a glide moves the chat far.
#[test]
fn find_just_above_the_view_stops_the_follow() {
	const TALLIES: usize = 12;
	let (mut cx, window, page, column) = chat(HEIGHT, false);
	for tally in 1..=TALLIES {
		grow(&mut cx, &page, &format!("Tally {tally:02} of the counts."));
	}
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| page.update(cx, |page, cx| page.toggle_find(window, cx))).unwrap();
	settle(&mut cx, window);
	assert!(cx.update(|cx| page.read(cx).following), "the chat does not follow its end");
	let view = column.bounds();
	let drawn = passages(&mut cx, window);
	let tallies = &drawn[drawn.len() - TALLIES..];
	let tally = tallies.iter().rposition(|passage| passage.top() < view.top()).expect("no tally above the view");
	let from = down(&column);
	cx.update_window(window, |_, window, cx| window.input(&format!("Tally {:02}", tally + 1), cx)).unwrap();
	cx.run_until_parked();
	let places = film(&mut cx, window, "scroll-find-near", |_| down(&column));
	settle(&mut cx, window);
	let to = down(&column);
	assert!(from - to > 10. && from - to < 125., "the chat did not glide a short way up to the place: {from}, then {places:?}, at rest {to}");
	assert!(!cx.update(|cx| page.read(cx).following), "the chat still follows its end while Find shows a place");
	let shown = passages(&mut cx, window)[drawn.len() - TALLIES + tally];
	assert!(shown.top() >= view.top() && shown.bottom() <= view.bottom(), "the tally Find showed is out of sight: {shown:?} in {view:?}");
}

/// The tallest stretch of the chat's view, in points, with nothing of a block drawn in it: no
/// words, card or key.
fn emptiest(cx: &mut HeadlessAppContext, window: AnyWindowHandle, column: &ScrollHandle) -> f32 {
	let view = column.bounds();
	let mut drawn: Vec<(f32, f32)> = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.iter()
				.filter_map(|el| match el.path().last() {
					Some(ElementId::Name(name)) if name.starts_with("ctl:lesson:") || name.starts_with("txt:reading:") => {
						let at = el.bounds();
						(at.bottom() > view.top() && at.top() < view.bottom()).then(|| (f32::from(at.top().max(view.top())), f32::from(at.bottom().min(view.bottom()))))
					}
					_ => None,
				})
				.collect()
		})
		.unwrap();
	drawn.sort_by(|a, b| a.0.total_cmp(&b.0));
	let (mut reached, mut most) = (f32::from(view.top()), 0_f32);
	for (top, bottom) in drawn {
		most = most.max(top - reached);
		reached = reached.max(bottom);
	}
	most.max(f32::from(view.bottom()) - reached)
}

/// In a chat too long to build every block, no frame of a far move shows the chat empty: going back
/// to an early answer, Find for an early check, the Latest key three and a half screens up, and the
/// follow's jump to the end as a narrower window rewraps the chat build the blocks where the view
/// is in the very frame it moves there, with motion and under Reduce Motion.
#[test]
fn no_frame_of_a_far_move_in_a_long_chat_is_empty() {
	for reduce in [false, true] {
		for what in ["answer", "find", "latest", "narrower"] {
			let (mut cx, window, page, column) = if what == "latest" { scrolled_up_chat(700., reduce, 3.5) } else { chat(700., reduce) };
			if what == "narrower" {
				// Start at full reading width (sidebar closed) with a last reply so long that narrowing
				// to 960 rewraps it by more than a full screen: a reply is built whole.
				super::hide_sidebar(&mut cx, window);
				let steps: Vec<String> = (0..40).map(|i| format!("Extra derivation {i}: A thorough worked derivation explaining why conditional probability shifts under new evidence across repeated observations.")).collect();
				grow(&mut cx, &page, &steps.join("\n\n"));
				settle(&mut cx, window);
				settle(&mut cx, window);
			}
			let from = down(&column);
			match what {
				"answer" => cx.update(|cx| page.update(cx, |page, cx| page.reveal_answer(SharedString::from("tc_3"), cx))),
				"find" => {
					cx.update_window(window, |_, window, cx| page.update(cx, |page, cx| page.toggle_find(window, cx))).unwrap();
					cx.update_window(window, |_, window, cx| window.input("Check question 2?", cx)).unwrap();
					cx.run_until_parked();
				}
				"latest" => click_in_sight(&mut cx, window, ctl("lesson", LATEST)),
				// Narrower than the chat's column and the right column side by side, so the chat narrows.
				_ => resize(&mut cx, window, size(px(960.), px(700.))),
			}
			// The window draws as the press ends, so that draw counts too.
			let mut gaps = vec![emptiest(&mut cx, window, &column)];
			for frame in 0..90 {
				next_frame(&mut cx, window);
				gaps.push(emptiest(&mut cx, window, &column));
				if frame % 3 == 0 {
					headless::save_picture(&mut cx, window, &format!("scroll-built-{what}-{}-{frame:03}", if reduce { "reduced" } else { "moving" }));
				}
			}
			let moved = (down(&column) - from).abs();
			assert!(moved > f32::from(column.bounds().size.height), "{what} did not move the chat far (reduce {reduce}): {moved}");
			assert!(gaps.iter().all(|gap| *gap < 160.), "{what} (reduce {reduce}) showed the chat empty over a stretch: {gaps:?}");
		}
	}
}
