//! The chat's Find, in the whole window: opening it keeps the view where it was, it looks through
//! every word the chat writes (the learner's messages and the checks too), glides to each place it
//! finds and counts again as the record brings blocks, and Esc closes it before Esc stops a reply. Frames are the ones the window asks for,
//! and every third is kept as a picture (`find-<what>-<frame>`) to be watched.

use std::rc::Rc;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, ScrollHandle};
use gs_base::clock;

use super::lesson_fixture::{CHAT_ID, SPACE, plain_chat_record};
use super::lesson_views::{load_arrival, play_for};
use super::reach::click_in_sight;
use super::scroll_glides::{down, wheel};
use super::scroll_glides_lesson::chat;
use super::{WIDE, open, settle, step_asked, views};
use crate::headless::{self, Picture};
use crate::kit::ctl;
use crate::pages::Place;
use crate::pages::lesson::{Block, LessonPage};
use crate::records::lesson::{LessonLoad, LessonRecord};
use crate::records::lesson_items::RecordItem;

/// Where the learner's message sits in the chat, by its block.
const PLATE_AT: usize = 13;
/// Where a passage with Find's reveal sits in the chat, by its block.
const PASSAGE_AT: usize = 2;

/// The 32-block chat of `chat` in a window 700 tall, with a passage that names an okapi near its
/// start and a message of the learner's about a zebra in its middle, at its end and following it.
fn long_chat(reduce: bool) -> (HeadlessAppContext, AnyWindowHandle, Entity<LessonPage>, ScrollHandle) {
	let (mut cx, window, page, column) = chat(700., reduce);
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			let text = page.new_passage("An okapi has a zebra's stripes on its legs, though it is kin to the giraffe.", cx);
			let blocks = Rc::make_mut(&mut page.blocks);
			blocks.insert(PASSAGE_AT, Block::Passage { label: None, text });
			blocks.insert(PLATE_AT, Block::Plate("Why does the base rate matter so much for a zebra crossing count?".into(), Vec::new()));
			cx.notify();
		});
	});
	settle(&mut cx, window);
	settle(&mut cx, window);
	(cx, window, page, column)
}

/// Plays the frames the window asks for, at most `most`, giving the view's place after each and
/// keeping every third frame as the picture `<name>-<frame>`.
fn asked_frames(cx: &mut HeadlessAppContext, window: AnyWindowHandle, column: &ScrollHandle, name: &str, most: usize) -> Vec<f32> {
	let mut places = Vec::new();
	for frame in 0..most {
		if !step_asked(cx, window) {
			break;
		}
		if frame % 3 == 0 {
			headless::save_picture(cx, window, &format!("{name}-{frame:03}"));
		}
		places.push(down(column));
	}
	places
}

/// Where the chat's passages and checks are drawn in the view, top to bottom.
fn drawn_in_view(cx: &mut HeadlessAppContext, window: AnyWindowHandle, column: &ScrollHandle) -> Vec<f32> {
	let view = column.bounds();
	let mut tops: Vec<f32> = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.iter()
				.filter(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name == "txt:reading:prose" || name.starts_with("ctl:lesson:answered-toggle")))
				.map(|el| el.bounds())
				.filter(|at| at.bottom() > view.top() && at.top() < view.bottom())
				.map(|at| f32::from(at.top()))
				.collect()
		})
		.unwrap();
	tops.sort_by(f32::total_cmp);
	tops
}

/// Opening Find in a long chat the learner scrolled up builds no block it did not build before, so
/// every passage and check in view stays where it was, frame after frame.
#[test]
fn opening_find_keeps_the_view_where_it_was() {
	let (mut cx, window, page, column) = long_chat(false);
	let screen = f32::from(column.bounds().size.height);
	wheel(&mut cx, window, column.bounds().center(), 1.5 * screen);
	settle(&mut cx, window);
	let (from, seen) = (down(&column), drawn_in_view(&mut cx, window, &column));
	assert!(!seen.is_empty(), "nothing of the chat is drawn in view");
	cx.update_window(window, |_, window, cx| page.update(cx, |page, cx| page.toggle_find(window, cx))).unwrap();
	cx.run_until_parked();
	let mut frames = vec![(down(&column), drawn_in_view(&mut cx, window, &column))];
	for frame in 0..40 {
		step_asked(&mut cx, window);
		if frame % 3 == 0 {
			headless::save_picture(&mut cx, window, &format!("find-open-{frame:03}"));
		}
		frames.push((down(&column), drawn_in_view(&mut cx, window, &column)));
	}
	for (at, (place, tops)) in frames.iter().enumerate() {
		assert!((place - from).abs() < 0.5, "frame {at}: the view moved from {from} to {place} as Find opened");
		let kept = tops.len() == seen.len() && tops.iter().zip(&seen).all(|(now, was)| (now - was).abs() < 0.5);
		assert!(kept, "frame {at}: the chat in view moved as Find opened: {seen:?}, then {tops:?}");
	}
}

/// How many pixels in `bounds` differ between two pictures of the same window.
fn changed(one: &Picture, two: &Picture, bounds: Bounds<Pixels>) -> usize {
	let to_pixel = |at: Pixels| (f32::from(at) * one.scale).round() as u32;
	let (left, top) = (to_pixel(bounds.left()), to_pixel(bounds.top()));
	let (right, bottom) = (to_pixel(bounds.right()).min(one.image.width()), to_pixel(bounds.bottom()).min(one.image.height()));
	(top..bottom).flat_map(|y| (left..right).map(move |x| (x, y))).filter(|&(x, y)| one.image.get_pixel(x, y) != two.image.get_pixel(x, y)).count()
}

/// Find for a word only the learner's own message has, one only a check's question has, and one
/// only a passage far up the chat has: each is found once, the chat glides there over frames (at
/// once under Reduce Motion) with the words in view, never shows a stretch of the view empty, and
/// the found place is lit.
#[test]
fn find_looks_through_every_word_the_chat_writes_and_glides_to_it() {
	let words = [("zebra crossing", format!("txt:lesson:plate-{PLATE_AT}")), ("Check question 2?", "cut:lesson:answered-6-q".to_owned()), ("okapi", "txt:reading:prose".to_owned())];
	for reduce in [false, true] {
		for (word, id) in &words {
			let (mut cx, window, page, column) = long_chat(reduce);
			let from = down(&column);
			cx.update_window(window, |_, window, cx| page.update(cx, |page, cx| page.toggle_find(window, cx))).unwrap();
			cx.update_window(window, |_, window, cx| window.input(word, cx)).unwrap();
			cx.run_until_parked();
			let found = cx.update(|cx| page.read(cx).find.as_ref().map(|find| find.places.clone()));
			assert_eq!(found.as_ref().map(Vec::len), Some(1), "Find did not find \"{word}\" once: {found:?}");
			let name = format!("find-{}-{}", word.split(' ').next().unwrap_or("word").to_lowercase(), if reduce { "reduced" } else { "moving" });
			let places = asked_frames(&mut cx, window, &column, &name, 240);
			let to = down(&column);
			assert!(from - to > f32::from(column.bounds().size.height), "Find did not take the chat far up to \"{word}\" (reduce {reduce}): {from}, then {places:?}");
			if reduce {
				let first = places.iter().position(|place| (place - from).abs() > 0.5).expect("the chat did not move");
				assert!(places[first..].iter().all(|place| (place - to).abs() < 0.5), "under Reduce Motion the chat glided to \"{word}\": {places:?}");
			} else {
				assert!(places.len() > 10, "the chat did not glide to \"{word}\": {places:?}");
			}
			// Each of the words named `id` wholly in view: one of them holds the place.
			let view = column.bounds();
			let shown: Vec<Bounds<Pixels>> = cx
				.update_window(window, |_, window, _| {
					window.elements().iter().filter(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.as_ref() == id.as_str())).map(|el| el.bounds()).filter(|at| at.top() >= view.top() && at.bottom() <= view.bottom()).collect()
				})
				.unwrap();
			assert!(!shown.is_empty(), "the words with \"{word}\" are not in view (reduce {reduce})");
			let lit = headless::picture(&mut cx, window, &format!("{name}-lit"));
			cx.update_window(window, |_, window, cx| page.update(cx, |page, cx| page.toggle_find(window, cx))).unwrap();
			settle(&mut cx, window);
			assert!((down(&column) - to).abs() < 0.5 && column.bounds() == view, "closing Find moved the chat");
			let plain = headless::picture(&mut cx, window, &format!("{name}-plain"));
			let lit_pixels: usize = shown.iter().map(|at| changed(&lit, &plain, *at)).sum();
			assert!(lit_pixels > 200, "the place Find found in \"{word}\" is not lit: {lit_pixels} pixels changed as Find closed");
		}
	}
}

/// Esc with the chat's Find open closes Find, whatever has the keyboard; with a reply running, the
/// first Esc closes Find and the reply goes on, and the next one stops the reply.
#[test]
fn esc_closes_find_first_then_stops_the_reply() {
	let (mut cx, window, frame) = open(WIDE, |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	play_for(&mut cx, window, 400);
	let escape = |cx: &mut HeadlessAppContext| {
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(cx, window);
	};
	let find_open = |cx: &mut HeadlessAppContext| cx.update(|cx| page.read(cx).find.is_some());
	let busy = |cx: &mut HeadlessAppContext| cx.update(|cx| page.read(cx).busy());
	cx.update_window(window, |_, window, cx| page.update(cx, |page, cx| page.toggle_find(window, cx))).unwrap();
	settle(&mut cx, window);
	escape(&mut cx);
	assert!(!find_open(&mut cx), "Esc in Find's field did not close Find");
	for (menu, item) in [("lesson", "hint"), ("menu", "lesson-hint")] {
		click_in_sight(&mut cx, window, ctl(menu, item));
		settle(&mut cx, window);
		cx.run_until_parked();
	}
	assert!(busy(&mut cx), "the hint was not sent");
	cx.update_window(window, |_, window, cx| page.update(cx, |page, cx| page.toggle_find(window, cx))).unwrap();
	settle(&mut cx, window);
	escape(&mut cx);
	assert!(!find_open(&mut cx), "the first Esc did not close Find");
	assert!(busy(&mut cx), "the first Esc stopped the reply though Find was open");
	escape(&mut cx);
	assert!(!busy(&mut cx), "the next Esc did not stop the reply");
}

/// The page's load of a chat whose record holds `items`.
fn load(items: Vec<RecordItem>) -> LessonLoad {
	let record = LessonRecord { items, ..plain_chat_record(CHAT_ID, "Bayes' rule", Some(SPACE), false) };
	LessonLoad { record: Some(record), model: None, effort: None, extras: Default::default(), work: Default::default(), failure: None, running: false, reviews: Vec::new() }
}

/// A message the record brings in while Find is open, before the blocks Find already counted, is
/// counted with them, and every place keeps to the block that holds it.
#[test]
fn find_counts_again_when_the_record_brings_a_message() {
	let (mut cx, window, frame) = open(WIDE, |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	let teacher = RecordItem::Teacher("The zebra test is rare, and so is the disease.".into());
	cx.update(|cx| page.update(cx, |page, cx| page.apply_load(load(vec![teacher.clone()]), cx)));
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| page.update(cx, |page, cx| page.toggle_find(window, cx))).unwrap();
	cx.update_window(window, |_, window, cx| window.input("zebra", cx)).unwrap();
	cx.run_until_parked();
	let places = |cx: &mut HeadlessAppContext| cx.update(|cx| page.read(cx).find.as_ref().map(|find| find.places.clone()));
	assert_eq!(places(&mut cx), Some(vec![(0, 0)]), "Find did not find the teacher's zebra");
	let learner = RecordItem::Learner("Is a zebra crossing a base rate?".into(), Vec::new());
	cx.update(|cx| page.update(cx, |page, cx| page.apply_load(load(vec![learner, teacher]), cx)));
	settle(&mut cx, window);
	assert_eq!(places(&mut cx), Some(vec![(0, 0), (1, 0)]), "Find did not count the message the record brought, by its block");
}
