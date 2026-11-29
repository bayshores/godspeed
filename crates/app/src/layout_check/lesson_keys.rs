//! The lesson's keys, pressed as a learner would: each one changes the lesson as it says, plays
//! the scripted teacher, leads to the page it names, or leaves the lesson where it is.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, ScrollDelta, point, px, size};
use gs_base::clock;

use super::lesson_views::{QUIET, SPACE, is_end, play_for, type_in, when};
use super::reach::click_in_sight;
use super::{open, settle, views};
use crate::derive::lesson::Verdict;
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::lesson::{Answer, Block, LessonPage, NextKey, Waits};
use crate::pages::lesson_state::TRY_ASKING;
use crate::pages::{Place, SpacePage};
use crate::trial::recorded::CHOICE;
use crate::trial::teacher::{DENIED, Turn, search_step};

const WIDE: f32 = 1500.;

struct Opened {
	cx: HeadlessAppContext,
	window: AnyWindowHandle,
	frame: Entity<Frame>,
	page: Entity<LessonPage>,
}

impl Opened {
	fn at(width: f32) -> Opened {
		let (mut cx, window, frame) = open(width, |_| views::with_data(clock::now_ms()), Place::Lesson(Some(SPACE.into())));
		play_for(&mut cx, window, 400);
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		Opened { cx, window, frame, page }
	}

	fn press_on(&mut self, page: &str, thing: &str) {
		click_in_sight(&mut self.cx, self.window, ctl(page, thing));
		settle(&mut self.cx, self.window);
		self.cx.run_until_parked();
	}

	fn press(&mut self, thing: &str) {
		self.press_on("lesson", thing);
	}

	fn place(&mut self) -> Place {
		self.cx.update(|cx| self.frame.read(cx).place())
	}

	fn read<T>(&mut self, see: impl FnOnce(&LessonPage) -> T) -> T {
		self.cx.update(|cx| see(self.page.read(cx)))
	}

	fn play(&mut self, ms: u64) {
		play_for(&mut self.cx, self.window, ms);
	}

	fn busy(&mut self) -> bool {
		self.read(LessonPage::busy)
	}

	fn plates(&mut self) -> Vec<String> {
		self.read(|page| page.blocks.iter().filter_map(|block| if let Block::Plate(words) = block { Some(words.to_string()) } else { None }).collect())
	}

	fn sent(&mut self) -> Option<Answer> {
		self.read(|page| match &page.waits {
			Waits::Asking(asking) => asking.sent.as_ref().map(|(answer, _)| answer.clone()),
			Waits::Nothing(_) => None,
		})
	}

	/// Plays the first question, right, until the typed one waits; then types a wrong fraction and
	/// sends it, until the request to search shows.
	fn play_to_allow(&mut self) {
		self.press(&format!("choice-{}", CHOICE.right));
		self.press("submit");
		self.play(7200);
		type_in(&mut self.cx, self.window, &self.page, "\\frac{1}{3}");
		self.press("submit");
		self.play(1200);
	}
}

#[test]
fn the_heads_keys_go_where_they_say_and_find_steps_through_the_text() {
	let mut lesson = Opened::at(WIDE);
	lesson.press_on("head", "space");
	assert_eq!(lesson.place(), Place::Space { id: SPACE.into(), page: SpacePage::Progress }, "the space's name did not open its Progress");
	let mut lesson = Opened::at(WIDE);
	lesson.press_on("head", "more");
	assert!(matches!(lesson.place(), Place::Lesson(_)), "the lesson's menu is not built yet, so More leaves the lesson open");
	let mut lesson = Opened::at(WIDE);
	lesson.press_on("head", "find");
	lesson.cx.update_window(lesson.window, |_, window, cx| window.input("positive", cx)).unwrap();
	lesson.cx.run_until_parked();
	let found = lesson.read(|page| page.find.as_ref().map(|find| (find.places.len(), find.at)));
	assert!(matches!(found, Some((count, Some(0))) if count > 2), "find marked {found:?}");
	headless::picture(&mut lesson.cx, lesson.window, "c-lesson-keys-find");
	lesson.press_on("head", "find-after");
	assert_eq!(lesson.read(|page| page.find.as_ref().and_then(|find| find.at)), Some(1));
	lesson.press_on("head", "find-before");
	assert_eq!(lesson.read(|page| page.find.as_ref().and_then(|find| find.at)), Some(0));
	lesson.press_on("head", "find-close");
	assert!(lesson.read(|page| page.find.is_none()), "the close key left find open");
}

impl Opened {
	fn shows(&mut self, id: ElementId) -> bool {
		self.cx.update_window(self.window, |_, window, _| window.try_find(id).is_some_and(|found| found.visible())).unwrap()
	}

	fn bounds(&mut self, id: ElementId) -> Bounds<Pixels> {
		self.cx.update_window(self.window, |_, window, _| window.find(id).bounds()).unwrap()
	}

	/// The share of the printed page's pixels that are near white, in a picture named `name`.
	fn paper(&mut self, name: &str) -> f32 {
		let figure = self.bounds(reg("lesson:figure"));
		let shown = Bounds::new(figure.origin, size(figure.size.width, figure.size.width * (640. / 1200.)));
		let picture = headless::picture(&mut self.cx, self.window, name);
		let all = f32::from(shown.size.width) * f32::from(shown.size.height) * picture.scale * picture.scale;
		1. - headless::differing(&picture, shown, image::Rgba([255, 255, 255, 255]), 40) as f32 / all
	}
}

#[test]
fn the_plan_unfolds_and_the_page_shows_as_printed_and_back() {
	let mut lesson = Opened::at(WIDE);
	lesson.press("plan");
	assert!(lesson.shows(ElementId::Name("txt:lesson:plan-3".into())), "the plan did not unfold to name every step");
	let ink = lesson.paper("c-lesson-keys-ink");
	lesson.press("as-printed");
	let printed = lesson.paper("c-lesson-keys-plan-printed");
	assert!(ink < 0.1 && printed > 0.6, "near white: {ink} in the look's ink, {printed} as printed");
	lesson.press("as-printed");
	lesson.press("plan");
	assert!(lesson.paper("c-lesson-keys-ink-again") < 0.1, "the page went back to the look's ink");
	assert!(!lesson.shows(ElementId::Name("txt:lesson:plan-3".into())) && lesson.shows(ElementId::Name("cut:lesson:plan-current".into())), "the plan folded back to its row");
}

#[test]
fn a_choice_is_picked_rated_and_sent_and_its_verdict_marks_the_record_and_lights_the_plan() {
	let mut lesson = Opened::at(WIDE);
	let wrong = (CHOICE.right + 2) % CHOICE.choices.len();
	lesson.press(&format!("choice-{wrong}"));
	lesson.press("sure-3");
	let picked = lesson.read(|page| match &page.waits {
		Waits::Asking(asking) => (asking.picked, asking.sure),
		Waits::Nothing(_) => (None, None),
	});
	assert_eq!(picked, (Some(wrong), Some(3)));
	lesson.press("plan");
	// The strip of the second step's cell left of its name, where its fill shows.
	let name = lesson.bounds(ElementId::Name("txt:lesson:plan-1".into()));
	let strip = Bounds::new(point(name.left() - px(6.), name.top()), size(px(4.), name.size.height));
	let lit_tone = lesson.cx.update(|cx| headless::pixel_of(cx.look().tokens.surface.selected));
	let unlit = lesson.cx.update(|cx| headless::pixel_of(cx.look().tokens.surface.page));
	let at_rest = headless::picture(&mut lesson.cx, lesson.window, "c-lesson-keys-plan-unlit");
	assert_eq!(headless::differing(&at_rest, strip, unlit, 12), 0, "the cell has no fill before its step is done");
	lesson.press("submit");
	assert_eq!(lesson.sent(), Some(Answer::Picked(wrong)));
	assert!(lesson.busy(), "the teacher did not start on the answer");
	for _ in 0..80 {
		if lesson.read(|page| page.lit.is_some()) {
			break;
		}
		lesson.play(100);
	}
	// Past the light's way in, inside its hold.
	lesson.play(300);
	let lit = headless::picture(&mut lesson.cx, lesson.window, "c-lesson-keys-plan-lit");
	assert_eq!(headless::differing(&lit, strip, lit_tone, 12), 0, "the done step's cell has its fill");
	let (record, lit, done) = lesson.read(|page| (page.blocks.iter().find_map(|block| if let Block::Answered { verdict, .. } = block { *verdict } else { None }), page.lit.map(|(step, _)| step), page.done));
	assert_eq!((record, lit, done), (Some(Verdict::Wrong), Some(1), 2), "the verdict, the lit step and the steps done");
}

#[test]
fn the_stuck_keys_send_their_lines_and_stop_ends_the_turn() {
	let mut lesson = Opened::at(WIDE);
	lesson.press("hint");
	assert_eq!(lesson.plates(), ["Give me a hint"]);
	assert!(lesson.busy(), "the hint was not sent");
	lesson.press("stop");
	assert!(!lesson.busy(), "Stop did not end the turn");
	lesson.press("simpler");
	assert_eq!(lesson.plates(), ["Give me a hint", "Explain it simpler"]);
	lesson.press("stop");
	lesson.press("dont-know");
	assert_eq!(lesson.sent(), Some(Answer::DontKnow));
}

#[test]
fn words_sent_while_the_teacher_works_steer_it_and_stop_takes_the_answer_back() {
	let mut lesson = Opened::at(WIDE);
	lesson.press(&format!("choice-{}", CHOICE.right));
	lesson.press("submit");
	type_in(&mut lesson.cx, lesson.window, &lesson.page, "Use the table");
	lesson.press("send");
	assert!(lesson.read(|page| page.steps.iter().any(|step| step.as_ref() == "Read your note")), "the note did not steer the teacher");
	lesson.press("stop");
	assert_eq!(lesson.sent(), None, "after Stop the question did not wait again");
	assert!(!lesson.busy());
}

#[test]
fn the_allow_card_lets_the_search_go_ahead_or_not() {
	for (key, step) in [("allow", search_step().to_string()), ("deny", DENIED.to_owned())] {
		let mut lesson = Opened::at(WIDE);
		lesson.play_to_allow();
		assert!(lesson.read(|page| page.work.as_ref().is_some_and(|work| work.allow)), "no Allow card waits");
		lesson.press(key);
		assert!(lesson.read(|page| page.steps.iter().any(|said| said.as_ref() == step)), "{key} did not add its step");
		lesson.play(6200);
		assert!(lesson.read(|page| matches!(page.waits, Waits::Nothing(Some(NextKey::Continue)))), "after {key} the turn did not end on Continue");
	}
}

#[test]
fn continue_plays_the_last_step_try_asking_asks_and_done_for_today_goes_home() {
	let mut lesson = Opened::at(WIDE);
	lesson.play_to_allow();
	lesson.press("allow");
	lesson.play(6200);
	lesson.press("try-0");
	assert_eq!(lesson.plates().last().map(String::as_str), Some("Draw it"));
	lesson.play(4000);
	type_in(&mut lesson.cx, lesson.window, &lesson.page, "Why does the base rate matter?");
	lesson.press("ask");
	assert_eq!(lesson.plates().last().map(String::as_str), Some("Why does the base rate matter?"));
	lesson.play(4000);
	lesson.press("next");
	assert!(lesson.busy(), "Continue did not start the last step");
	lesson.play(4200);
	assert_eq!(lesson.read(|page| page.done), 4);
	headless::picture(&mut lesson.cx, lesson.window, "c-lesson-keys-end");
	lesson.press("next");
	assert_eq!(lesson.place(), Place::Home, "Done for today did not go Home");
}

#[test]
fn each_try_asking_line_is_sent_as_if_typed() {
	let mut lesson = Opened::at(WIDE);
	lesson.play_to_allow();
	lesson.press("allow");
	lesson.play(6200);
	for (at, line) in TRY_ASKING.iter().enumerate() {
		lesson.press(&format!("try-{at}"));
		assert_eq!(lesson.plates().last().map(String::as_str), Some(*line));
		lesson.press("stop");
	}
}

#[test]
fn stop_before_the_first_step_is_written_offers_start_again() {
	let mut lesson = Opened::at(WIDE);
	lesson.cx.update(|cx| lesson.frame.update(cx, |frame, cx| frame.study_topic(Some(SPACE.into()), cx)));
	lesson.play(300);
	lesson.press("stop");
	assert!(lesson.read(|page| matches!(page.waits, Waits::Nothing(Some(NextKey::StartAgain)))), "Stop did not offer Start again");
	lesson.press("next");
	assert!(lesson.busy(), "Start again did not begin the first step again");
}

#[test]
fn the_docked_turn_folds_to_its_well_and_opens_again() {
	let mut lesson = Opened::at(720.);
	assert!(lesson.shows(ctl("lesson", "choice-0")), "the open card shows the question's choices");
	lesson.press("fold");
	assert!(!lesson.shows(ctl("lesson", "choice-0")), "the folded card still draws the question");
	assert!(lesson.shows(ctl("lesson", "fold")), "the folded card has its well and key");
	headless::picture(&mut lesson.cx, lesson.window, "c-lesson-keys-folded-720");
	lesson.press("fold");
	assert!(lesson.shows(ctl("lesson", "choice-0")), "the card opened again");
}

impl Opened {
	/// Scrolls the column to its top, as the learner does, and clicks step one's first source mark.
	/// Step one names its source twice, so the first mark is clicked where it is drawn.
	fn open_source(&mut self) -> Place {
		self.cx
			.update_window(self.window, |_, window, cx| {
				window.scroll(reg("scroll:lesson:column"), ScrollDelta::Pixels(point(px(0.), px(20_000.))), cx);
				window.render_frame(cx);
				window.render_frame(cx);
			})
			.unwrap();
		let at = self.cx.update_window(self.window, |_, window, _| window.find_all(("source-mark", 1_usize)).first().map(|mark| mark.bounds().center())).unwrap();
		let at = at.expect("step one draws a source mark");
		self.cx.update_window(self.window, |_, window, cx| window.drag(at, at, cx)).unwrap();
		self.cx.run_until_parked();
		self.place()
	}
}

#[test]
fn a_source_mark_leads_to_the_files_page_of_the_lessons_space() {
	let source = Place::Space { id: SPACE.into(), page: SpacePage::Files };
	let mut lesson = Opened::at(WIDE);
	assert_eq!(lesson.open_source(), source, "the mark of the step made whole did not open its file's page");
	// A typed topic's first step is written piece by piece.
	let mut lesson = Opened::at(WIDE);
	lesson.cx.update(|cx| lesson.frame.update(cx, |frame, cx| frame.study_topic(Some(SPACE.into()), cx)));
	lesson.play(when(Turn::First, is_end) + QUIET);
	assert_eq!(lesson.open_source(), source, "the mark of the streamed step did not open its file's page");
}
