//! The learner's reading place in a long chat, in the whole window: scrolling up into blocks built
//! for the first time, and a window that changes width, keep the words being read where they stand
//! on every frame, while a dragged scrollbar still puts the view exactly where it asks.

use std::collections::BTreeMap;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, ScrollHandle, SharedString, px, size};
use gs_base::clock;

use super::lesson_fixture::{CHAT_ID, SPACE, plain_chat_record};
use super::scroll_glides::{down, next_frame, wheel};
use super::{HEIGHT, hide_sidebar, open_in, resize, settle, views};
use crate::motion::scroll;
use crate::pages::Place;
use crate::pages::lesson::LessonPage;
use crate::records::lesson::LessonRecord;
use crate::records::lesson_items::RecordItem;
use crate::records::lesson_sheets::PosedProblem;

const PASSAGES: usize = 40;
/// A step of the learner's trackpad, in points.
const STEP: f32 = 40.;
/// Steps that go up past several passages the chat has not built before.
const STEPS: usize = 80;

/// Passages about 20 lines long, far taller than an unbuilt passage is guessed to be.
fn passages() -> Vec<RecordItem> {
	let words = "Each new test result moves the chance of the disease again, and the base rate still matters for every one of them. ".repeat(17);
	(0..PASSAGES).map(|at| RecordItem::Teacher(SharedString::from(format!("Passage {at}. {words}")))).collect()
}

fn long_record(items: Vec<RecordItem>) -> LessonRecord {
	LessonRecord { items, ..plain_chat_record(CHAT_ID, "Bayes' rule at length", Some(SPACE), false) }
}

/// A chat of long passages, at rest at its end in a window wide enough for the widest reading column.
fn long_passages() -> (HeadlessAppContext, AnyWindowHandle, ScrollHandle) {
	let (cx, window, _, column) = at_end_of(passages());
	(cx, window, column)
}

fn at_end_of(items: Vec<RecordItem>) -> (HeadlessAppContext, AnyWindowHandle, Entity<LessonPage>, ScrollHandle) {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	hide_sidebar(&mut cx, window);
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.apply_record(long_record(items), false, cx);
			page.following = true;
			cx.notify();
		});
	});
	settle(&mut cx, window);
	settle(&mut cx, window);
	let column = cx.update(|cx| page.read(cx).column.clone());
	assert!((down(&column) - f32::from(column.max_offset().y)).abs() < 0.5, "the chat does not rest at its end");
	(cx, window, page, column)
}

/// The passages in the chat's view, by their place in the chat.
fn in_view(cx: &mut HeadlessAppContext, window: AnyWindowHandle, column: &ScrollHandle) -> BTreeMap<usize, Bounds<Pixels>> {
	let view = column.bounds();
	cx.update_window(window, |_, window, _| {
		window
			.elements()
			.iter()
			.filter_map(|el| match el.path().last() {
				Some(ElementId::Name(name)) => Some((name.strip_prefix("reg:lesson:passage-")?.parse::<usize>().ok()?, el.bounds())),
				_ => None,
			})
			.filter(|(_, at)| at.bottom() > view.top() && at.top() < view.bottom())
			.collect()
	})
	.unwrap()
}

/// Scrolls the chat up with the wheel, `STEP` a frame, checking that each frame moves the passages
/// in view by that step alone.
fn read_upward(cx: &mut HeadlessAppContext, window: AnyWindowHandle, column: &ScrollHandle) {
	let guessed = column.max_offset().y;
	let mut last = in_view(cx, window, column);
	for step in 0..STEPS {
		wheel(cx, window, column.bounds().center(), STEP);
		next_frame(cx, window);
		let now = in_view(cx, window, column);
		let moved: Vec<f32> = now.iter().filter_map(|(at, passage)| Some(f32::from(passage.top() - last.get(at)?.top()))).collect();
		assert!(!moved.is_empty(), "step {step} shows none of the passages the frame before it showed");
		assert!(moved.iter().all(|by| (by - STEP).abs() < 1.), "step {step} moved the passages in view by {moved:?}, not {STEP}");
		last = now;
	}
	assert!(column.max_offset().y - guessed > px(500.), "no passage was built for the first time on the way up");
}

#[test]
fn scrolling_up_into_blocks_not_built_before_moves_the_words_by_the_wheel_alone() {
	let (mut cx, window, column) = long_passages();
	read_upward(&mut cx, window, &column);
}

/// A narrower window rewraps every passage: on each frame the view's top is as far down the passage
/// being read as before, and so it is once the window is wide again.
#[test]
fn a_new_window_width_keeps_the_passage_being_read_at_the_views_top() {
	let (mut cx, window, column) = long_passages();
	read_upward(&mut cx, window, &column);
	let (reading, passage) = in_view(&mut cx, window, &column).pop_first().expect("no passage in view");
	let share = |passage: Bounds<Pixels>| (column.bounds().top() - passage.top()) / passage.size.height;
	let read = share(passage);
	for (width, narrower) in [(720., true), (1440., false)] {
		resize(&mut cx, window, size(px(width), px(HEIGHT)));
		for frame in 0..60 {
			let now = in_view(&mut cx, window, &column).get(&reading).copied();
			let now = now.unwrap_or_else(|| panic!("frame {frame} at {width} does not show passage {reading}"));
			assert!((share(now) - read).abs() < 0.1, "frame {frame} at {width} shows passage {reading} from {} of its way down, not {read}", share(now));
			next_frame(&mut cx, window);
		}
		let rested = in_view(&mut cx, window, &column)[&reading].size.width;
		assert_eq!(rested < passage.size.width - px(10.), narrower, "passage {reading} is {rested:?} wide at {width}, from {:?}", passage.size.width);
	}
}

/// A problem posed above the view gets its card there as it closes: the words being read stand still
/// on every frame.
#[test]
fn a_problem_that_closes_above_the_view_moves_no_word_being_read() {
	const POSED_AT: usize = 4;
	let with_problem = |closed: bool| {
		let mut items = passages();
		let statement = "A right triangle has legs 3 and 4. How long is its hypotenuse?".into();
		items.insert(POSED_AT, RecordItem::Problem(Box::new(PosedProblem { tool_call_id: "p_above".into(), statement, piece: None, choices: None, figure: None, closed })));
		items
	};
	let (mut cx, window, page, column) = at_end_of(with_problem(false));
	read_upward(&mut cx, window, &column);
	let (before, foot) = (in_view(&mut cx, window, &column), column.max_offset().y);
	assert!(before.keys().all(|at| *at > POSED_AT), "the problem is not above the view: {before:?}");
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.apply_record(long_record(with_problem(true)), false, cx);
			cx.notify();
		});
	});
	for frame in 0..30 {
		next_frame(&mut cx, window);
		let now = in_view(&mut cx, window, &column);
		for (at, was) in &before {
			let drawn = now.get(at).unwrap_or_else(|| panic!("frame {frame} no longer shows passage {at}"));
			assert!((drawn.top() - was.top()).abs() < px(1.), "frame {frame} moved passage {at} from {:?} to {:?}", was.top(), drawn.top());
		}
	}
	assert!(column.max_offset().y > foot, "the closed problem took no room above the view");
}

#[test]
fn a_dragged_scrollbar_puts_the_view_exactly_where_it_asks() {
	let (mut cx, window, column) = long_passages();
	// The first step only stops the chat following its end.
	wheel(&mut cx, window, column.bounds().center(), STEP);
	next_frame(&mut cx, window);
	for _ in 0..STEPS {
		// The scrollbar moves the view through its handle, as this does.
		let to = down(&column) - STEP;
		scroll::place(&column, px(to));
		let at = cx
			.update_window(window, |_, window, cx| {
				window.render_frame(cx);
				down(&column)
			})
			.unwrap();
		assert!((at - to).abs() < 0.01, "the view is at {at}, not where the scrollbar put it, {to}");
	}
}
