//! The chat's Find, in the whole window: opening it keeps the view where it was, it looks through
//! every word the chat writes (the learner's messages and the checks too), glides to each place it
//! finds on the lesson's own column, shows each (a folded check's card opens for a place its line
//! cuts off), counts again as blocks come without moving the learner's place, and Esc closes it
//! after a sidebar lying over the page and before Esc stops a reply. Frames are the ones the window
//! asks for, and every third is kept as a picture (`find-<what>-<frame>`) to be watched.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, Focusable as _, HeadlessAppContext, MouseMoveEvent, Pixels, PlatformInput, ScrollHandle, point, px, size};
use gs_base::clock;
use gs_json::json;

use super::hover_contrast::PANEL_WORDS_FLOOR;
use super::lesson_fixture::{CHAT_ID, SPACE, answered_choice, choice_question, plain_chat_record};
use super::lesson_views::{load_arrival, play_for, type_in};
use super::pixels::contrast_span;
use super::reach::click_in_sight;
use super::screens_lesson_layout::printed_homework_problem;
use super::screens_one_window::one_window_snapshot;
use super::scroll_glides::{down, wheel};
use super::screens_tab_row::{bounds_named, bright_in};
use super::scroll_glides_lesson::chat;
use super::{WIDE, open, open_in, settle, sidebar_shown, step_asked, views};
use crate::derive::lesson::Verdict;
use crate::headless::{self, Picture};
use crate::kit::ctl;
use crate::kit::lesson::review::from_earlier_row;
use crate::look::ActiveLook as _;
use crate::look::derive_theme::luminance;
use crate::pages::Place;
use crate::pages::lesson::{AnsweredBlock, Block, LessonPage};
use crate::records::lesson::{LessonLoad, LessonRecord, PendingQuestion};
use crate::records::lesson_items::{AnsweredRecord, RecordItem};
use crate::records::lesson_sheets::{PosedProblem, ProblemChoices};
use crate::writing::TypedMath;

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
	LessonLoad { record: Some(record), model: None, effort: None, extras: Default::default(), work: Default::default(), failure: None, running: false }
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

/// The check in turn is drawn below the chat, so Find leaves it out. Once it is answered and the
/// record brings its card, Find counts the card's words with the others.
#[test]
fn find_counts_the_card_of_a_check_once_it_is_answered() {
	const ASKED: &str = "Does a zebra crossing have a base rate?";
	let (mut cx, window, frame) = open(WIDE, |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	let teacher = RecordItem::Teacher("The zebra test is rare, and so is the disease.".into());
	let mut asked = load(vec![teacher.clone()]);
	if let Some(record) = &mut asked.record {
		record.pending = Some(PendingQuestion { tool_call_id: "q_zebra".into(), question: ASKED.into(), ..choice_question() });
	}
	cx.update(|cx| page.update(cx, |page, cx| page.apply_load(asked, cx)));
	settle(&mut cx, window);
	find(&mut cx, window, &page, "zebra");
	assert_eq!(found(&mut cx, &page), (vec![(0, 0)], Some((0, 0))), "Find did not find only the teacher's zebra");
	let card = RecordItem::Answered(AnsweredRecord { question: ASKED.into(), ..answered_choice("q_zebra") });
	cx.update(|cx| page.update(cx, |page, cx| page.apply_load(load(vec![teacher, card]), cx)));
	settle(&mut cx, window);
	assert_eq!(found(&mut cx, &page), (vec![(0, 0), (1, 0)], Some((0, 0))), "Find did not count the card of the check just answered");
}

/// The open problem is drawn beside the chat, so Find leaves it out. Once it closes, its words and
/// its choices are in the chat and are counted by its block, which is where the open one was.
#[test]
fn find_counts_a_problems_words_and_choices_once_it_closes() {
	let (mut cx, window, frame) = open(WIDE, |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	let chat = |closed: bool| {
		let choices = ProblemChoices { labels: vec!["A zebra".into(), "$x$ zebras".into(), "The zebra test".into()], multi_select: false };
		let posed = PosedProblem { tool_call_id: "p_zebra".into(), statement: "Which zebra is rare?".into(), piece: None, choices: Some(choices), figure: None, closed };
		load(vec![RecordItem::Problem(Box::new(posed)), RecordItem::Teacher("The zebra test is rare.".into())])
	};
	cx.update(|cx| page.update(cx, |page, cx| page.apply_load(chat(false), cx)));
	settle(&mut cx, window);
	find(&mut cx, window, &page, "zebra");
	assert_eq!(found(&mut cx, &page).0, vec![(1, 0)], "Find counted the problem that is still open");
	cx.update(|cx| page.update(cx, |page, cx| page.apply_load(chat(true), cx)));
	settle(&mut cx, window);
	assert_eq!(found(&mut cx, &page), (vec![(0, 0), (0, 1), (0, 2), (1, 0)], Some((1, 0))), "Find did not count the closed problem's written words, or left its place");
}

/// A closed problem from a printed page has its words in the chat until that page's picture is here,
/// so Find counts them until then.
#[test]
fn find_counts_a_printed_problems_words_until_its_picture_is_here() {
	let (mut cx, window, frame) = open(WIDE, |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	let piece = printed_homework_problem().piece;
	let picture = piece.as_ref().and_then(|piece| piece.bytes.clone());
	let posed = PosedProblem { tool_call_id: "p_page".into(), statement: "Which zebra is rare?".into(), piece, choices: None, figure: None, closed: true };
	cx.update(|cx| page.update(cx, |page, cx| page.apply_load(load(vec![RecordItem::Problem(Box::new(posed))]), cx)));
	settle(&mut cx, window);
	find(&mut cx, window, &page, "zebra");
	assert_eq!(found(&mut cx, &page).0, vec![(0, 0)], "Find did not count the words the chat shows");
	cx.update(|cx| page.update(cx, |page, cx| page.set_closed_picture("p_page".into(), picture.unwrap(), cx)));
	settle(&mut cx, window);
	assert!(found(&mut cx, &page).0.is_empty(), "Find counts words that the page's picture took the place of");
}

/// Opens the chat's Find and types `word` into its field.
fn find(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>, word: &str) {
	cx.update_window(window, |_, window, cx| page.update(cx, |page, cx| page.toggle_find(window, cx))).unwrap();
	cx.update_window(window, |_, window, cx| window.input(word, cx)).unwrap();
	cx.run_until_parked();
}

/// Every place Find counts, as `(block, place in its words)`, and the one it is at.
type Found = (Vec<(usize, usize)>, Option<(usize, usize)>);

fn found(cx: &mut HeadlessAppContext, page: &Entity<LessonPage>) -> Found {
	cx.update(|cx| page.read(cx).find.as_ref().map(|find| (find.places.clone(), find.at.and_then(|at| find.places.get(at).copied()))).unwrap_or_default())
}

/// A reply that streams in while Find is open is counted again as it comes, but the learner's place
/// is kept: Find stays on the same place, the chat keeps following its end, and the view never
/// glides up to a place.
#[test]
fn a_streaming_reply_counts_again_without_moving_find_or_the_view() {
	let (mut cx, window, page, column) = long_chat(false);
	let reply = cx.update(|cx| {
		page.update(cx, |page, cx| {
			let text = page.new_streaming_passage("The okapi stands still in the shade. ", cx);
			Rc::make_mut(&mut page.blocks).push(Block::Passage { label: None, text: text.clone() });
			cx.notify();
			text
		})
	});
	settle(&mut cx, window);
	let last = cx.update(|cx| page.read(cx).blocks.len() - 1);
	find(&mut cx, window, &page, "okapi");
	assert_eq!(found(&mut cx, &page).0, vec![(PASSAGE_AT, 0), (last, 0)], "Find did not find both okapis");
	asked_frames(&mut cx, window, &column, "find-stream-first", 240);
	// The learner goes on to the reply's okapi, then back to the chat's end with the Latest key.
	cx.update(|cx| page.update(cx, |page, cx| page.find_step(true, cx)));
	asked_frames(&mut cx, window, &column, "find-stream-step", 240);
	cx.update(|cx| page.update(cx, |page, cx| page.set_scrolled_up(false, cx)));
	settle(&mut cx, window);
	assert_eq!(found(&mut cx, &page).1, Some((last, 0)), "Find is not at the reply's okapi");
	let following = |cx: &mut HeadlessAppContext| cx.update(|cx| page.read(cx).following);
	assert!(following(&mut cx), "the chat does not follow its end after the Latest key");
	let mut frames = vec![(down(&column), true, found(&mut cx, &page).1)];
	for piece in ["Then it walks on. ", "Another okapi comes to the water, ", "and the first okapi lets it drink.\n\nThe end of the reply."] {
		cx.update(|cx| reply.update(cx, |reply, cx| reply.push(piece, cx)));
		for frame in 0..40 {
			if !step_asked(&mut cx, window) {
				break;
			}
			if frame % 3 == 0 {
				headless::save_picture(&mut cx, window, &format!("find-stream-{}-{frame:03}", frames.len()));
			}
			frames.push((down(&column), following(&mut cx), found(&mut cx, &page).1));
		}
	}
	assert_eq!(found(&mut cx, &page).0, vec![(PASSAGE_AT, 0), (last, 0), (last, 1), (last, 2)], "Find did not count the okapis the reply brought");
	for (at, pair) in frames.windows(2).enumerate() {
		let ((was, ..), (now, follows, place)) = (pair[0], pair[1]);
		assert!(follows, "frame {at}: the chat stopped following its end as the reply streamed: {frames:?}");
		assert_eq!(place, Some((last, 0)), "frame {at}: Find left the learner's place as the reply streamed: {frames:?}");
		assert!(now >= was - 0.5, "frame {at}: the view went up as the reply streamed: {frames:?}");
	}
}

/// A message the learner sends while Find is open is counted on the press, before the record
/// brings it back.
#[test]
fn find_counts_a_message_the_learner_sends_at_once() {
	let (mut cx, window, frame) = open(WIDE, |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	settle(&mut cx, window);
	find(&mut cx, window, &page, "quagga");
	assert!(found(&mut cx, &page).0.is_empty(), "the chat already names a quagga");
	type_in(&mut cx, window, &page, "Is a quagga a kind of zebra?");
	cx.update_window(window, |_, window, cx| window.press("enter", cx)).unwrap();
	let plate = cx.update(|cx| page.read(cx).blocks.iter().rposition(|block| matches!(block, Block::Plate(..))));
	assert!(plate.is_some(), "the message was not sent");
	assert_eq!(found(&mut cx, &page).0, vec![(plate.unwrap_or_default(), 0)], "Find did not count the message as it was sent");
	settle(&mut cx, window);
	headless::save_picture(&mut cx, window, "find-sent-message");
}

/// The word Find is at reads on Find's stronger tone wherever it stands: in the teacher's words, in
/// the learner's message and in a folded card, whose question is in the quiet ink.
#[test]
fn the_word_find_is_at_reads_on_its_tone_in_a_passage_a_message_and_a_card() {
	let (mut cx, window, page, column) = long_chat(false);
	let first = cx.update(|cx| {
		page.update(cx, |page, cx| {
			let text = page.new_passage("wombat", cx);
			let blocks = Rc::make_mut(&mut page.blocks);
			let first = blocks.len();
			blocks.push(Block::Passage { label: None, text });
			blocks.push(Block::Plate("wombat".into(), Vec::new()));
			blocks.push(Block::Answered(card("wombat")));
			let row = from_earlier_row(&json!({ "topic": "Marsupials", "quiz": { "question": "wombat" }, "answer": { "correct": true } }));
			blocks.push(Block::FromEarlier { id: "rv_wombat".into(), asked: "q_wombat".into(), row: Box::new(row) });
			cx.notify();
			first
		})
	});
	settle(&mut cx, window);
	find(&mut cx, window, &page, "wombat");
	assert_eq!(found(&mut cx, &page).0, (first..first + 4).map(|at| (at, 0)).collect::<Vec<_>>(), "Find did not find the four wombats");
	let (message, check, earlier) = (first + 1, first + 2, first + 3);
	let drawn_as = [("txt:reading:prose".to_owned(), first), (format!("txt:lesson:plate-{message}"), message), (format!("cut:lesson:answered-{check}-q"), check), (format!("reg:lesson:question-{earlier}"), earlier)];
	for (name, at) in drawn_as {
		asked_frames(&mut cx, window, &column, &format!("find-reads-{at}"), 240);
		settle(&mut cx, window);
		assert_eq!(found(&mut cx, &page).1, Some((at, 0)), "Find is not at {name}");
		let picture = headless::picture(&mut cx, window, &format!("find-reads-{at}-rest"));
		// The passage is the last of the chat's, so the lowest.
		let words = cx
			.update_window(window, |_, window, _| {
				let drawn = window.elements().iter().filter(|el| matches!(el.path().last(), Some(ElementId::Name(id)) if *id == name)).map(|el| el.bounds()).collect::<Vec<_>>();
				drawn.into_iter().max_by(|a, b| f32::from(a.top()).total_cmp(&f32::from(b.top())))
			})
			.unwrap()
			.unwrap_or_else(|| panic!("{name} is not drawn"));
		// The start of the word, inside Find's tone.
		let start = Bounds { origin: words.origin + point(px(1.), px(4.)), size: size(px(28.), px(16.)) };
		let (ratio, ink, tone) = contrast_span(&picture, start).unwrap();
		assert!(ratio >= PANEL_WORDS_FLOOR, "{name}: the found word reads at {ratio:.2} to 1, {ink:?} on {tone:?}");
		cx.update(|cx| page.update(cx, |page, cx| page.find_step(true, cx)));
	}
}

/// A question with an italic word is drawn on its answered card, not written with its stars, so
/// Find leaves it out. The answer the learner typed shows its stars, so Find counts it.
#[test]
fn an_answered_card_draws_italics_and_find_counts_only_what_it_writes() {
	let (mut cx, window, page, column) = long_chat(false);
	let first = cx.update(|cx| {
		page.update(cx, |page, cx| {
			let blocks = Rc::make_mut(&mut page.blocks);
			let first = blocks.len();
			blocks.push(Block::Answered(card("Which wombat is *not* awake?")));
			let typed = TypedMath::new("because the *wombat* digs".into());
			blocks.push(Block::Answered(AnsweredBlock { answer_text: None, typed_answer: Some(typed), ..card("Why is it awake?") }));
			cx.notify();
			first
		})
	});
	settle(&mut cx, window);
	find(&mut cx, window, &page, "wombat");
	assert_eq!(found(&mut cx, &page).0, [(first + 1, 0)], "Find counts other words than the cards write");
	asked_frames(&mut cx, window, &column, "find-italics", 240);
	settle(&mut cx, window);
	let mut writes_question = |at: usize| bounds_named(&mut cx, window, &format!("cut:lesson:answered-{at}-q")).is_some();
	assert!(writes_question(first + 1), "the second card's question is not in view");
	assert!(!writes_question(first), "the first card writes its question with its stars");
}

/// A right answer's card asking `question`.
fn card(question: &str) -> AnsweredBlock {
	AnsweredBlock {
		tool_call_id: "tc_long".into(),
		question: question.to_owned().into(),
		details: None,
		options: vec!["The base rate".into(), "The test".into()],
		answer_text: Some("The base rate".into()),
		typed_answer: None,
		dont_know: false,
		verdict: Some(Verdict::Right),
		right_text: Some("The base rate".into()),
		typed_right: None,
		thinking: None,
		files: Vec::new(),
		more: None,
	}
}

/// Where a check with a long question sits in the chat, by its block.
const CARD_AT: usize = 20;

/// A check's question too long for its folded line, whose last word is cut off.
const LONG_QUESTION: &str = "Which of these explains why a test that is right ninety nine times in a hundred still raises more false alarms than true finds, when the illness is as rare as a quagga?";

/// Going to a place that a folded check's line cuts off opens the card, so the place shows. A
/// place the line shows leaves the card folded.
#[test]
fn going_to_a_place_a_folded_cards_line_cuts_off_opens_the_card() {
	for (word, opens) in [("quagga", true), ("which of these", false)] {
		let (mut cx, window, page, column) = long_chat(false);
		cx.update(|cx| {
			page.update(cx, |page, cx| {
				Rc::make_mut(&mut page.blocks).insert(CARD_AT, Block::Answered(card(LONG_QUESTION)));
				cx.notify();
			});
		});
		settle(&mut cx, window);
		settle(&mut cx, window);
		let shows = |cx: &mut HeadlessAppContext, kind: &str| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(format!("{kind}:lesson:answered-{CARD_AT}-q").into())).map(|words| words.bounds())).unwrap();
		find(&mut cx, window, &page, word);
		assert_eq!(found(&mut cx, &page).0, vec![(CARD_AT, 0)], "Find did not find {word:?} once, in the card");
		let name = format!("find-card-{}", if opens { "opens" } else { "stays" });
		asked_frames(&mut cx, window, &column, &name, 240);
		settle(&mut cx, window);
		headless::save_picture(&mut cx, window, &format!("{name}-rest"));
		let view = column.bounds();
		if opens {
			let words = shows(&mut cx, "txt");
			assert!(words.is_some() && shows(&mut cx, "cut").is_none(), "going to {word:?}, past the folded line's cut, did not open the card");
			assert!(words.is_some_and(|words| words.top() >= view.top() && words.bottom() <= view.bottom()), "the opened card's question is not wholly in view: {words:?} in {view:?}");
			// The badge stands beside the question's first line, not at the middle of them all.
			let badge = bounds_named(&mut cx, window, &format!("txt:lesson:answered-{CARD_AT}-verdict"));
			let line = cx.update(|cx| cx.look().tokens.type_.talk.line);
			assert!(words.zip(badge).is_some_and(|(words, badge)| words.size.height > 1.5 * line && (badge.center().y - words.top() - line / 2.).abs() < px(1.)), "the badge {badge:?} is not beside the first line of the question {words:?}");
		} else {
			assert!(shows(&mut cx, "cut").is_some(), "going to {word:?}, which the folded line shows, opened the card");
		}
		// Once Find has gone there, the learner's own fold is kept.
		if opens {
			click_in_sight(&mut cx, window, ctl("lesson", &format!("answered-toggle-{CARD_AT}")));
			settle(&mut cx, window);
			assert!(shows(&mut cx, "cut").is_some(), "the card opened again after the learner folded it");
		}
	}
}

/// Counting again never opens a folded card: only the learner going to a place does. Find is at a
/// word in the learner's message, the record then brings the chat without that message, and the
/// place Find stays on is the word a folded card's line cuts off. The card stays folded.
#[test]
fn counting_again_opens_no_folded_card() {
	let (mut cx, window, frame) = open(WIDE, |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	let card = RecordItem::Answered(AnsweredRecord {
		tool_call_id: "tc_long".into(),
		question: LONG_QUESTION.into(),
		details: None,
		options: vec!["The base rate".into(), "The test".into()],
		is_choice: true,
		is_code: false,
		given_text: Some("The base rate".into()),
		own_words: None,
		dont_know: false,
		verdict: Some(Verdict::Right),
		right_text: Some("The base rate".into()),
		thinking: None,
		files: Vec::new(),
		more: None,
	});
	let message = RecordItem::Learner("Is a quagga a kind of zebra?".into(), Vec::new());
	cx.update(|cx| page.update(cx, |page, cx| page.apply_load(load(vec![message, card.clone()]), cx)));
	settle(&mut cx, window);
	find(&mut cx, window, &page, "quagga");
	assert_eq!(found(&mut cx, &page), (vec![(0, 0), (1, 0)], Some((0, 0))), "Find is not at the message's quagga");
	settle(&mut cx, window);
	cx.update(|cx| page.update(cx, |page, cx| page.apply_load(load(vec![card]), cx)));
	settle(&mut cx, window);
	headless::save_picture(&mut cx, window, "find-recount-card");
	assert_eq!(found(&mut cx, &page), (vec![(0, 0)], Some((0, 0))), "Find did not stay on the place after the message");
	let shows = |cx: &mut HeadlessAppContext, kind: &str| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(format!("{kind}:lesson:answered-0-q").into())).is_some()).unwrap();
	assert!(shows(&mut cx, "cut") && !shows(&mut cx, "txt"), "counting again opened the folded card");
}

/// Replacing a targeted folded card at index 0 with a different folded card before the first card
/// paints never opens the replacement card. Also, a folded card whose question contains inline
/// math is left out by Find (`shown_words`), so `cuts_off` only ever measures plain text drawn as
/// written.
#[test]
fn replacing_a_targeted_card_at_the_same_index_opens_no_other_card() {
	let (mut cx, window, frame) = open(WIDE, |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	let make_card = |id: &str, question: &str| {
		RecordItem::Answered(AnsweredRecord {
			tool_call_id: id.into(),
			question: question.into(),
			details: None,
			options: vec!["The base rate".into(), "The test".into()],
			is_choice: true,
			is_code: false,
			given_text: Some("The base rate".into()),
			own_words: None,
			dont_know: false,
			verdict: Some(Verdict::Right),
			right_text: Some("The base rate".into()),
			thinking: None,
			files: Vec::new(),
			more: None,
		})
	};
	let card_a = make_card("tc_a", LONG_QUESTION);
	let card_b = make_card("tc_b", LONG_QUESTION);
	let math_card = make_card("tc_math", "For $\\alpha \\le \\beta$, why does a quagga stay folded?");
	cx.update(|cx| page.update(cx, |page, cx| page.apply_load(load(vec![card_a, card_b.clone(), math_card.clone()]), cx)));
	settle(&mut cx, window);
	// Open Find targeting card_a at (0, 0), and before settling replace the list so card_b shifts
	// into index 0. math_card is skipped by Find because its question has inline math.
	find(&mut cx, window, &page, "quagga");
	assert_eq!(found(&mut cx, &page), (vec![(0, 0), (1, 0)], Some((0, 0))), "Find should match only the two plain cards");
	cx.update(|cx| page.update(cx, |page, cx| page.apply_load(load(vec![card_b, math_card]), cx)));
	settle(&mut cx, window);
	assert_eq!(found(&mut cx, &page), (vec![(0, 0)], Some((0, 0))), "Find stayed on index 0 after card_a was removed");
	let shows = |cx: &mut HeadlessAppContext, kind: &str| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(format!("{kind}:lesson:answered-0-q").into())).is_some()).unwrap();
	assert!(shows(&mut cx, "cut") && !shows(&mut cx, "txt"), "shifting another card into index 0 opened the replacement card");
}

/// Esc with Find open and the learner typing in the composer closes Find, and the composer keeps
/// its caret.
#[test]
fn esc_closes_find_and_the_composer_keeps_its_caret() {
	let (mut cx, window, frame) = open(WIDE, |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	settle(&mut cx, window);
	find(&mut cx, window, &page, "rule");
	type_in(&mut cx, window, &page, "A thought");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert!(cx.update(|cx| page.read(cx).find.is_none()), "Esc did not close Find");
	let typing = cx.update_window(window, |_, window, cx| page.read(cx).writing.read(cx).input().read(cx).focus_handle(cx).is_focused(window)).unwrap();
	assert!(typing, "Esc took the caret out of the composer as it closed Find");
}

/// In a window too narrow for the sidebar beside the chat, Esc closes the sidebar lying over the
/// page before the chat's Find under it, and the next Esc closes Find.
#[test]
fn esc_closes_the_sidebar_over_the_page_before_find() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(720.), px(900.)), move |_| one_window_snapshot(now, 0, false, false), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	play_for(&mut cx, window, 400);
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	settle(&mut cx, window);
	find(&mut cx, window, &page, "rule");
	if !sidebar_shown(&mut cx, window) {
		click_in_sight(&mut cx, window, ctl("head", "sidebar"));
		settle(&mut cx, window);
	}
	assert!(sidebar_shown(&mut cx, window), "the sidebar did not open over the chat");
	let finding = |cx: &mut HeadlessAppContext| cx.update(|cx| page.read(cx).find.is_some());
	let escape = |cx: &mut HeadlessAppContext| {
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		cx.background_executor.advance_clock(Duration::from_secs(1));
		settle(cx, window);
	};
	escape(&mut cx);
	assert!(!sidebar_shown(&mut cx, window), "the first Esc did not close the sidebar over the page");
	assert!(finding(&mut cx), "the first Esc closed Find under the sidebar");
	escape(&mut cx);
	assert!(!finding(&mut cx), "the next Esc did not close Find");
}

/// A reply of 50 paragraphs of seven sentences, whose last paragraph names "paragraph 49" seven times.
fn long_reply() -> String {
	(0..50).map(|paragraph| (0..7).map(|sentence| format!("Sentence {sentence} of paragraph {paragraph} adds some more words about the sum. ")).collect::<String>() + "\n\n").collect()
}

/// The chat of `chat` with that long reply as its second block, and the view at the chat's top.
fn long_reply_at_top() -> (HeadlessAppContext, AnyWindowHandle, Entity<LessonPage>, ScrollHandle) {
	let (mut cx, window, page, column) = chat(700., false);
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			let text = page.new_passage(&long_reply(), cx);
			Rc::make_mut(&mut page.blocks).insert(1, Block::Passage { label: None, text });
			cx.notify();
		});
	});
	settle(&mut cx, window);
	wheel(&mut cx, window, column.bounds().center(), f32::from(column.max_offset().y) + 1000.);
	cx.background_executor.advance_clock(Duration::from_secs(2));
	settle(&mut cx, window);
	assert!(down(&column) < 0.5, "the chat did not go to its top: {}", down(&column));
	(cx, window, page, column)
}

/// Find glides the lesson's own column down a long reply to a place far below the fold: put a
/// screen short of it at once, it glides the rest on the Zen spring, never jumping or turning back,
/// and the window asks for no frame once it rests.
#[test]
fn find_glides_the_chat_down_a_long_reply_to_a_place_far_below() {
	let (mut cx, window, page, column) = long_reply_at_top();
	find(&mut cx, window, &page, "paragraph 49");
	assert_eq!(found(&mut cx, &page).0.len(), 7, "Find did not find the last paragraph's seven places");
	let places = asked_frames(&mut cx, window, &column, "find-reply", 240);
	assert!(places.len() < 240, "the window still asks for frames once the chat rests");
	let end = *places.last().expect("the chat did not move");
	assert!(end > 4000., "the chat stayed near the top, at {end}");
	let moving: Vec<f32> = places.iter().copied().skip_while(|place| *place < 0.5).collect();
	let screen = f32::from(column.bounds().size.height);
	assert!(end - moving[0] <= screen, "the glide began more than a screen short: {places:?}");
	let steps: Vec<f32> = moving.windows(2).map(|pair| pair[1] - pair[0]).collect();
	assert!(steps.iter().all(|step| (-0.5..=0.07 * screen + 0.5).contains(step)), "the chat jumped or turned back on its way: {places:?}");
	assert!(steps.iter().filter(|step| **step > 0.5).count() >= 10, "the chat moved in few frames: {places:?}");
}

/// The learner's wheel while Find glides keeps the learner's place, whether the frames after it come
/// on time or late, as on a busy machine.
#[test]
fn a_wheel_while_find_glides_keeps_the_learners_place() {
	for late in [Duration::ZERO, Duration::from_millis(150)] {
		let (mut cx, window, page, column) = long_reply_at_top();
		find(&mut cx, window, &page, "paragraph 49");
		for _ in 0..10 {
			if down(&column) > 1000. {
				break;
			}
			step_asked(&mut cx, window);
		}
		let before = down(&column);
		wheel(&mut cx, window, column.bounds().center(), 60.);
		let left = down(&column);
		assert!(before > 1000. && left < before - 50., "the chat is not where the wheel left it: {before}, then {left}");
		cx.background_executor.advance_clock(late);
		let after = asked_frames(&mut cx, window, &column, "find-reply-taken", 60);
		assert!(after.iter().all(|place| (place - left).abs() < 0.01), "Find pulled the chat back from the learner (frames {late:?} late): {left}, then {after:?}");
	}
}

/// Find's keys in the bar, by name, and its count.
const FIND_KEYS: [&str; 3] = ["ctl:head:find-before", "ctl:head:find-after", "ctl:head:find-close"];
const FIND_COUNT: &str = "txt:head:found";

/// Find in the bar on the frames the window asks for: on each, where its field starts and how much
/// of each part shows (its `ink` as a share of its ink open); and each part that showed bright
/// pixels while the keys' room cut it.
struct BarFilm {
	frames: Vec<(Option<f32>, Vec<f32>)>,
	cut: Vec<String>,
}

/// How much a part draws in `bounds` of `picture`: how far its pixels stand lighter than the most
/// common light there, its ground, so a fill under the pointer does not count as a part shown.
pub(super) fn ink(picture: &Picture, bounds: Bounds<Pixels>) -> f32 {
	let to_pixel = |at: Pixels| (f32::from(at) * picture.scale) as u32;
	let (right, bottom) = (to_pixel(bounds.right()).min(picture.image.width()), to_pixel(bounds.bottom()).min(picture.image.height()));
	let mut lights: Vec<f32> = (to_pixel(bounds.top())..bottom)
		.flat_map(|y| (to_pixel(bounds.left())..right).map(move |x| (x, y)))
		.map(|(x, y)| {
			let [r, g, b, _] = picture.image.get_pixel(x, y).0;
			luminance([f64::from(r) / 255., f64::from(g) / 255., f64::from(b) / 255.]) as f32
		})
		.collect();
	let mut sorted = lights.clone();
	sorted.sort_by(f32::total_cmp);
	let ground = sorted.get(sorted.len() / 2).copied().unwrap_or_default();
	lights.iter_mut().map(|light| (*light - ground - 0.02).max(0.)).sum()
}

/// Each of `parts`, by name, where it rests open, with its `ink` in `open`.
fn bar_parts(cx: &mut HeadlessAppContext, window: AnyWindowHandle, names: &[&str], open: &Picture) -> Vec<(String, Bounds<Pixels>, f32)> {
	names
		.iter()
		.map(|name| {
			let bounds = bounds_named(cx, window, name).unwrap_or_else(|| panic!("open Find has no {name}"));
			let drawn = ink(open, bounds);
			assert!(drawn > 1., "{name} draws nothing open");
			((*name).to_owned(), bounds, drawn)
		})
		.collect()
}

/// Moves the pointer off the bar, so no key there is lit under it.
pub(super) fn pointer_away(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: point(px(40.), px(400.)), ..Default::default() }), cx)).unwrap();
}

/// Films Find in the bar after a click on its key `act`.
fn film_find_bar(cx: &mut HeadlessAppContext, window: AnyWindowHandle, (name, act): (&str, &str), parts: &[(String, Bounds<Pixels>, f32)]) -> BarFilm {
	click_in_sight(cx, window, ctl("head", act));
	pointer_away(cx, window);
	let mut film = BarFilm { frames: Vec::new(), cut: Vec::new() };
	for frame in 0..120 {
		if !step_asked(cx, window) {
			break;
		}
		if frame % 3 == 0 {
			headless::save_picture(cx, window, &format!("{name}-{frame:03}"));
		}
		let field = bounds_named(cx, window, "ctl:head:find-field");
		let picture = headless::capture(cx, window);
		// The field's bright edge crosses the places its keys rest in, where no key shows yet.
		let shown = |bounds: Bounds<Pixels>, open: f32| if field.is_some_and(|field| field.intersects(&bounds)) { 0. } else { ink(&picture, bounds) / open };
		film.frames.push((field.map(|field| f32::from(field.left())), parts.iter().map(|(_, bounds, open)| shown(*bounds, *open)).collect()));
		let Some(room) = bounds_named(cx, window, "reg:clip:bar-find-tail") else { continue };
		for (part, bounds, _) in parts {
			let cut = f32::from(room.left() - bounds.left()).max(f32::from(bounds.right() - room.right()));
			let seen = bounds.intersect(&room);
			if cut > 4. && seen.size.width > px(0.) && bright_in(&picture, seen) > 0 {
				film.cut.push(format!("frame {frame}: {part} shows while its room cuts it by {cut:.1} points"));
			}
		}
	}
	film
}

/// Whether `starts` move in one glide: all one way, and the speed rises to one top and falls from
/// it, never stopping on the way to set off again. Bounds come in half points, so a step may differ
/// from the spring's by that much.
fn one_glide(starts: &[f32]) -> bool {
	let (Some(first), Some(end)) = (starts.first(), starts.last()) else { return false };
	let way = (end - first).signum();
	let speeds: Vec<f32> = starts.windows(2).map(|pair| (pair[1] - pair[0]) * way).collect();
	let top = speeds.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(at, _)| at);
	let rising = speeds[..=top].windows(2).all(|pair| pair[1] >= pair[0] - 0.75);
	let falling = speeds[top..].windows(2).all(|pair| pair[1] <= pair[0] + 0.75);
	way != 0. && speeds.iter().all(|speed| *speed >= -0.5) && rising && falling
}

/// What is wrong with one way of Find in the bar: its field's start not moving in one glide, one
/// part showing more than half of itself while another shows almost nothing, or a part cut. The
/// parts show on the half of the way nearer the open field (`opening` or not); on the other half
/// the key's own word comes and goes in their place.
fn bar_film_faults(film: &BarFilm, parts: &[(String, Bounds<Pixels>, f32)], opening: bool) -> Vec<String> {
	let way = if opening { "opening" } else { "closing" };
	let mut faults = Vec::new();
	let starts: Vec<f32> = film.frames.iter().filter_map(|(start, _)| *start).collect();
	if !one_glide(&starts) {
		faults.push(format!("{way}, the field's start did not move in one glide: {starts:?}"));
	}
	let (first, last) = (starts.first().copied().unwrap_or_default(), starts.last().copied().unwrap_or_default());
	for (frame, (start, shown)) in film.frames.iter().enumerate() {
		let Some(gone) = start.map(|start| (start - first) / (last - first)) else { continue };
		let (most, least) = shown.iter().fold((0_f32, 1_f32), |(most, least), share| (most.max(*share), least.min(*share)));
		if (gone >= 0.5) == opening && most >= 0.5 && least <= 0.1 {
			let names: Vec<&str> = parts.iter().map(|(name, ..)| name.as_str()).collect();
			faults.push(format!("{way}, frame {frame}: the parts show one without another: {names:?} show {shown:?}"));
		}
	}
	faults.extend(film.cut.iter().map(|cut| format!("{way}, {cut}")));
	faults
}

/// Find in the bar comes and goes as one piece. On the frames the window asks for, the field's
/// start moves in one glide as it opens and one as it closes, never stopping to set off again, its
/// keys and its count show together, coming and going, and none shows while its room cuts it.
#[test]
fn find_in_the_bar_opens_and_closes_as_one_piece() {
	let (mut cx, window, frame) = open(WIDE, |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	settle(&mut cx, window);
	let rest = |cx: &mut HeadlessAppContext| {
		cx.background_executor.advance_clock(Duration::from_secs(1));
		settle(cx, window);
	};
	// Opened once at rest, for its keys as they rest, then closed.
	click_in_sight(&mut cx, window, ctl("head", "find"));
	pointer_away(&mut cx, window);
	rest(&mut cx);
	let open_picture = headless::picture(&mut cx, window, "find-bar-open");
	let keys = bar_parts(&mut cx, window, &FIND_KEYS, &open_picture);
	click_in_sight(&mut cx, window, ctl("head", "find-close"));
	rest(&mut cx);
	let opening = film_find_bar(&mut cx, window, ("find-bar-opens", "find"), &keys);
	rest(&mut cx);
	// With a word, the count shows beside the field and goes with the rest.
	cx.update_window(window, |_, window, cx| window.input("rule", cx)).unwrap();
	cx.run_until_parked();
	rest(&mut cx);
	assert!(cx.update(|cx| page.read(cx).find.is_some()), "Find did not open");
	let with_count: Vec<&str> = FIND_KEYS.iter().copied().chain([FIND_COUNT]).collect();
	let counted = headless::picture(&mut cx, window, "find-bar-counted");
	let parts = bar_parts(&mut cx, window, &with_count, &counted);
	let closing = film_find_bar(&mut cx, window, ("find-bar-closes", "find-close"), &parts);
	let mut faults = bar_film_faults(&opening, &keys, true);
	faults.extend(bar_film_faults(&closing, &parts, false));
	assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// Closing, Find in the bar fades out where it stands before its room starts to shut: on no frame
/// its room asks for, with a typed word and with the empty field's hint, does the field's text or
/// the count show more than a tenth of itself while the room is narrower than at rest. Frames near
/// the end, where the key's own word comes back in the field's place, are not judged for the field.
#[test]
fn find_in_the_bar_fades_before_its_room_shuts() {
	let (mut cx, window, frame) = open(WIDE, |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	load_arrival(&mut cx, &frame);
	settle(&mut cx, window);
	let rest = |cx: &mut HeadlessAppContext| {
		cx.background_executor.advance_clock(Duration::from_secs(1));
		settle(cx, window);
	};
	let key_w = bounds_named(&mut cx, window, "ctl:head:find").map_or(0., |key| f32::from(key.size.width));
	let room_named = "reg:clip:bar-word:head:find";
	let mut faults = Vec::new();
	for word in [None, Some("rule")] {
		click_in_sight(&mut cx, window, ctl("head", "find"));
		pointer_away(&mut cx, window);
		rest(&mut cx);
		if let Some(word) = word {
			cx.update_window(window, |_, window, cx| window.input(word, cx)).unwrap();
			cx.run_until_parked();
			rest(&mut cx);
		}
		let flow = word.map_or("the empty field".to_owned(), |word| format!("with {word:?} typed"));
		// The field's text, inside its padding.
		let text_in = |well: Bounds<Pixels>| Bounds { origin: point(well.left() + px(12.), well.top() + px(4.)), size: size(well.size.width - px(24.), well.size.height - px(8.)) };
		let picture = headless::capture(&mut cx, window);
		let well = bounds_named(&mut cx, window, "ctl:head:find-field").expect("open Find has a field");
		let text_open = ink(&picture, text_in(well));
		let count_open = bounds_named(&mut cx, window, FIND_COUNT).map(|count| ink(&picture, count));
		let room_open = bounds_named(&mut cx, window, room_named).map_or(0., |room| f32::from(room.size.width));
		assert!(text_open > 1. && key_w > 0. && room_open > key_w, "{flow}: open Find shows no text in its field, or has no room");
		assert_eq!(count_open.is_some(), word.is_some(), "{flow}: the count shows only with a word");
		click_in_sight(&mut cx, window, ctl("head", "find-close"));
		pointer_away(&mut cx, window);
		let mut judged = 0;
		for at in 0..120 {
			if !step_asked(&mut cx, window) {
				break;
			}
			let Some(room) = bounds_named(&mut cx, window, room_named) else { continue };
			let room_w = f32::from(room.size.width);
			if room_w > room_open - 0.5 {
				continue;
			}
			judged += 1;
			let picture = headless::capture(&mut cx, window);
			let field = bounds_named(&mut cx, window, "ctl:head:find-field").filter(|well| f32::from(well.size.width) >= key_w + 28. && room_w >= key_w + (room_open - key_w) / 2.);
			if let Some(well) = field {
				let shows = ink(&picture, text_in(well).intersect(&room)) / text_open;
				if shows > 0.1 {
					faults.push(format!("{flow}, frame {at}: the field's text shows {shows:.2} of itself with its room cut to {room_w:.1} of {room_open:.1} points"));
				}
			}
			if let (Some(open), Some(count)) = (count_open, bounds_named(&mut cx, window, FIND_COUNT)) {
				let shows = ink(&picture, count.intersect(&room)) / open;
				if shows > 0.1 {
					faults.push(format!("{flow}, frame {at}: the count shows {shows:.2} of itself with its room cut to {room_w:.1} of {room_open:.1} points"));
				}
			}
		}
		assert!(judged > 4, "{flow}: Find's room shut over only {judged} frames, so nothing was checked");
		rest(&mut cx);
	}
	assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults.join("\n"));
}
