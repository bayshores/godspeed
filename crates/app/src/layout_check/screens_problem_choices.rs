//! An open problem with choices, pinned over the conversation: whole while it is new, folded once
//! the learner sends something so the teacher's reply has the room, opened again to pick from, and
//! folded again by the pick it sends.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, SharedString, px, size};
use gs_base::clock;

use super::lesson_fixture::CHAT_ID;
use super::lesson_views::{load_arrival, play_for};
use super::reach::click_in_sight;
use super::{HEIGHT, WIDTHS, check_frame_rules, frames_asked_at_rest, open_in, settle, views};
use crate::derive::lesson_box::BoxAction;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::pages::Place;
use crate::pages::lesson::{Block, LessonPage};
use crate::records::lesson_sheets::{OpenProblem, ProblemChoices, VisualFigure};

const WELL: &str = r#"<svg width="420" height="220" viewBox="0 0 420 220" xmlns="http://www.w3.org/2000/svg"><title>Potential well</title><line x1="40" y1="20" x2="40" y2="200" stroke="var(--soft)" stroke-width="1.5"/><line x1="40" y1="110" x2="380" y2="110" stroke="var(--soft)" stroke-width="1.5"/><path d="M70,60 Q200,260 330,60" fill="none" stroke="var(--accent)" stroke-width="2"/><text x="340" y="130" font-size="16" fill="var(--ink)">u</text></svg>"#;

/// A figure over four choices, as tall as the one a learner could not read the teacher's words under.
fn spin_problem() -> OpenProblem {
	OpenProblem {
		tool_call_id: "p_spin".into(),
		number: None,
		statement: SharedString::from(
			"A particle moves in a central force field with $u = 1/r$ and turns back at $u_-$ and $u_+$. It starts at $r(0) = 1$ with angular momentum $L = r^2\\theta' = 3$.\n\nWhat is its spin rate at the start?",
		),
		part: None,
		piece: None,
		choices: Some(ProblemChoices { labels: (1..=4).map(|n| SharedString::from(format!("$\\theta'(0) = {n}$"))).collect(), multi_select: false }),
		figure: Some(VisualFigure { tool_call_id: "p_spin".into(), svg: WELL.into(), failed: None }),
		sent_after_open: false,
		test: None,
	}
}

struct Opened {
	cx: HeadlessAppContext,
	window: AnyWindowHandle,
	page: Entity<LessonPage>,
	class: Width,
}

impl Opened {
	fn at((width, class): (f32, Width), height: f32) -> Opened {
		let (mut cx, window, frame) = open_in(size(px(width), px(height)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = load_arrival(&mut cx, &frame);
		cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(spin_problem()), cx)));
		settle(&mut cx, window);
		Opened { cx, window, page, class }
	}

	fn shows(&mut self, id: ElementId) -> bool {
		self.cx.update_window(self.window, |_, window, _| window.try_find(id).is_some()).unwrap()
	}

	fn high(&mut self, id: ElementId) -> f32 {
		self.cx.update_window(self.window, |_, window, _| f32::from(window.find(id).bounds().size.height)).unwrap()
	}

	fn press(&mut self, control: &str) {
		click_in_sight(&mut self.cx, self.window, ctl("lesson", control));
		self.rest();
	}

	fn rest(&mut self) {
		play_for(&mut self.cx, self.window, 400);
		settle(&mut self.cx, self.window);
	}

	fn send(&mut self) {
		self.cx.update(|cx| self.page.update(cx, |page, cx| page.press(BoxAction::Send, cx)));
		self.rest();
	}

	fn say(&mut self, words: &str) {
		self.cx.update(|cx| self.page.update(cx, |page, cx| page.writing.update(cx, |box_, cx| box_.set_text(words.to_owned(), cx))));
		self.rest();
		self.send();
	}

	/// The teacher's turn is over, as once its reply is written.
	fn reply_done(&mut self) {
		self.cx.update(|cx| self.page.update(cx, |page, cx| page.stop(cx)));
		self.rest();
	}

	/// The frame keeps every layout rule, asks for no frame at rest, and is pictured as `state`.
	fn check(&mut self, state: &str) {
		let width = self.cx.update_window(self.window, |_, window, _| f32::from(window.viewport_size().width)).unwrap();
		headless::save_picture(&mut self.cx, self.window, &format!("problem-choices-{state}-{width}"));
		let breaches = check_frame_rules(&mut self.cx, self.window, self.class);
		assert!(breaches.is_empty(), "a problem with choices, {state}, at {width}:\n{}", breaches.join("\n"));
	}

	fn last_plate(&mut self) -> Option<SharedString> {
		self.cx.update(|cx| self.page.read(cx).blocks.iter().rev().find_map(|block| if let Block::Plate(words, _) = block { Some(words.clone()) } else { None }))
	}
}

fn choices() -> ElementId {
	reg("lesson:problem-choices")
}

fn column() -> ElementId {
	reg("scroll:lesson:column")
}

#[test]
fn a_problem_with_choices_gives_the_room_to_the_reply_once_something_is_sent() {
	for at in WIDTHS {
		let mut lesson = Opened::at(at, HEIGHT);
		assert!(lesson.shows(choices()), "a new problem shows its choices at {}", at.0);
		assert!(lesson.shows(ctl("lesson", "turn-whole")), "a new problem with choices has no Less key at {}", at.0);
		lesson.check("new");
		let before = lesson.high(column());

		lesson.say("What is the spin rate?");
		assert!(!lesson.shows(choices()), "the problem still covers the reply while the teacher writes it at {}", at.0);
		let reading = lesson.high(column());
		let sheet = lesson.high(crate::kit::reg_fills("lesson:sheet", "reaches the room's foot, where its writing row sits"));
		assert!(reading > before && reading >= 0.45 * sheet, "the reply has {reading} of the sheet's {sheet} at {} (it had {before})", at.0);
		lesson.reply_done();
		lesson.check("folded");
		assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "the folded problem asks frames at rest at {}", at.0);

		lesson.press("turn-whole");
		assert!(lesson.shows(choices()), "Whole problem did not open the choices at {}", at.0);
		lesson.press("problem-choice-1");
		assert!(lesson.shows(choices()), "a pick folded the problem before it was sent at {}", at.0);
		lesson.check("picked");
		lesson.send();
		assert_eq!(lesson.last_plate().as_deref(), Some("I picked B."));
		assert!(!lesson.shows(choices()), "sending the pick did not fold the problem at {}", at.0);
	}
}

#[test]
fn a_problem_folded_over_a_pick_says_which_pick_send_takes() {
	let picks = || ElementId::Name("cut:lesson:problem-picks".into());
	for at in WIDTHS {
		let mut lesson = Opened::at(at, HEIGHT);
		lesson.press("problem-choice-2");
		assert!(!lesson.shows(picks()), "the open choices already show the pick");
		lesson.press("turn-whole");
		assert!(!lesson.shows(choices()) && lesson.shows(picks()), "Less hid the pick without naming it at {}", at.0);
		lesson.check("folded-over-a-pick");
	}
}

#[test]
fn a_number_key_opens_a_folded_problem_on_the_choice_it_picks() {
	let mut lesson = Opened::at(WIDTHS[1], HEIGHT);
	lesson.say("What is the spin rate?");
	lesson.reply_done();
	assert!(!lesson.shows(choices()), "the problem did not fold");
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("3", cx)).unwrap();
	lesson.rest();
	assert_eq!(lesson.cx.update(|cx| lesson.page.read(cx).homework.problem_picked.clone()), [2], "3 did not pick the third choice");
	assert!(lesson.shows(choices()), "the pick was made out of sight");
}

#[test]
fn a_folded_problem_shows_the_formula_it_asks_about() {
	for at in WIDTHS {
		let mut lesson = Opened::at(at, HEIGHT);
		let statement = "Find the inverse Laplace transform of\n\n$$F(s)=\\frac{s+5}{s^2+2s+5}.$$".into();
		let problem = OpenProblem { statement, figure: None, sent_after_open: true, ..spin_problem() };
		lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_fixture_open_problem(Some(problem), cx)));
		lesson.rest();
		assert!(!lesson.shows(choices()), "the problem did not fold at {}", at.0);
		lesson.check("folded-formula");
	}
}

#[test]
fn a_problem_with_choices_leaves_the_reply_room_in_a_short_window() {
	let mut lesson = Opened::at((720., Width::Narrow), 560.);
	lesson.check("short-new");
	lesson.say("What is the spin rate?");
	lesson.reply_done();
	lesson.check("short-folded");
	assert!(!lesson.shows(choices()), "the problem still covers the reply in a short window");
}
