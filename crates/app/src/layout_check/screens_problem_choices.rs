//! An open problem with choices, whole beside the conversation: in the right column's Plan tab, or
//! with no right column over the chat from the plan bar's Open. The conversation keeps its room.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, SharedString, px, size};
use gs_base::clock;

use super::lesson_fixture::CHAT_ID;
use super::lesson_views::{load_arrival, play_for};
use super::pixels::contrast_span;
use super::reach::{click_in_sight, show_open_problem};
use super::{HEIGHT, WIDTHS, check_problem_shown, frames_asked_at_rest, open_in, resize, settle, tab_to, views};
use crate::derive::lesson_box::BoxAction;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::pages::Place;
use crate::pages::lesson::{Asking, Block, LessonPage, Waits};
use crate::records::lesson_sheets::{OpenProblem, ProblemChoices, VisualFigure};

const WELL: &str = r#"<svg width="420" height="220" viewBox="0 0 420 220" xmlns="http://www.w3.org/2000/svg"><title>Potential well</title><line x1="40" y1="20" x2="40" y2="200" stroke="var(--soft)" stroke-width="1.5"/><line x1="40" y1="110" x2="380" y2="110" stroke="var(--soft)" stroke-width="1.5"/><path d="M70,60 Q200,260 330,60" fill="none" stroke="var(--accent)" stroke-width="2"/><text x="340" y="130" font-size="16" fill="var(--ink)">u</text></svg>"#;

/// A figure over four choices, as tall as the one a learner could not read the teacher's words under.
pub(super) fn spin_problem() -> OpenProblem {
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
		test: None,
	}
}

pub(super) struct Opened {
	pub(super) cx: HeadlessAppContext,
	pub(super) window: AnyWindowHandle,
	page: Entity<LessonPage>,
	class: Width,
}

impl Opened {
	pub(super) fn at((width, class): (f32, Width), height: f32) -> Opened {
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

	/// Presses `key` with the keys where they are.
	fn key(&mut self, key: &str) {
		self.cx.update_window(self.window, |_, window, cx| window.press(key, cx)).unwrap();
		self.rest();
	}

	fn picks(&mut self) -> Vec<usize> {
		self.cx.update(|cx| self.page.read(cx).homework.problem_picked.clone())
	}

	fn rest(&mut self) {
		play_for(&mut self.cx, self.window, 400);
		settle(&mut self.cx, self.window);
	}

	fn send(&mut self) {
		self.cx.update(|cx| self.page.update(cx, |page, cx| page.press(BoxAction::Send, cx)));
		self.rest();
	}

	/// The frame keeps every layout rule, asks for no frame at rest, and is pictured as `state`.
	fn check(&mut self, state: &str) {
		let width = self.cx.update_window(self.window, |_, window, _| f32::from(window.viewport_size().width)).unwrap();
		headless::save_picture(&mut self.cx, self.window, &format!("problem-choices-{state}-{width}"));
		let breaches = check_problem_shown(&mut self.cx, self.window, self.class);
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

impl Opened {
	/// Puts away the problem shown over the chat, if it is there.
	fn back_to_chat(&mut self) {
		if self.shows(ctl("problem-focus", "close")) {
			click_in_sight(&mut self.cx, self.window, ctl("problem-focus", "close"));
			self.rest();
		}
	}
}

#[test]
fn a_problem_with_choices_stands_beside_the_conversation_at_every_width() {
	for at in WIDTHS {
		let mut lesson = Opened::at(at, HEIGHT);
		let sheet = lesson.high(crate::kit::reg_fills("lesson:sheet", "reaches the room's foot, where its writing row sits"));
		let reading = lesson.high(column());
		assert!(reading >= 0.5 * sheet, "the conversation has {reading} of the sheet's {sheet} at {}", at.0);
		show_open_problem(&mut lesson.cx, lesson.window);
		assert!(lesson.shows(choices()), "the problem's choices are out of reach at {}", at.0);
		lesson.check("new");
		lesson.press("problem-choice-1");
		lesson.check("picked");
		lesson.back_to_chat();
		assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "the chat asks frames at rest once the problem is put away at {}", at.0);
		lesson.send();
		assert_eq!(lesson.last_plate().as_deref(), Some("I picked B."));
	}
}

#[test]
fn a_number_key_picks_a_choice_of_the_problem_in_the_right_column() {
	let mut lesson = Opened::at(WIDTHS[2], HEIGHT);
	assert!(lesson.shows(choices()), "the right column does not show the problem");
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("3", cx)).unwrap();
	lesson.rest();
	assert_eq!(lesson.cx.update(|cx| lesson.page.read(cx).homework.problem_picked.clone()), [2], "3 did not pick the third choice");
}

#[test]
fn space_after_an_arrow_picks_the_problems_choice_walked_to_and_enter_sends_it() {
	let mut lesson = Opened::at(WIDTHS[2], HEIGHT);
	tab_to(&mut lesson.cx, lesson.window, &ctl("lesson", "problem-choice-0"));
	lesson.key("down");
	lesson.key("space");
	assert_eq!(lesson.picks(), [1], "Space did not pick the choice the arrow walked to");
	lesson.key("enter");
	assert_eq!(lesson.last_plate().as_deref(), Some("I picked B."));
}

/// The view over the chat has the keys itself, and no control in it does, so Space and Enter are the choices'.
#[test]
fn space_and_enter_reach_the_choices_of_the_problem_shown_over_the_chat() {
	let mut lesson = Opened::at(WIDTHS[0], HEIGHT);
	show_open_problem(&mut lesson.cx, lesson.window);
	assert!(lesson.cx.update(|cx| lesson.page.read(cx).has_open_modal()), "Open did not show the problem over the chat");
	lesson.key("down");
	lesson.key("down");
	lesson.key("space");
	assert_eq!(lesson.picks(), [1], "Space did not pick the choice the arrows walked to");
	lesson.key("enter");
	assert_eq!(lesson.last_plate().as_deref(), Some("I picked B."));
}

/// Over the chat, the problem still takes the page's choice keys: a number picks.
#[test]
fn a_number_key_picks_a_choice_of_the_problem_shown_over_the_chat() {
	let mut lesson = Opened::at(WIDTHS[0], HEIGHT);
	show_open_problem(&mut lesson.cx, lesson.window);
	assert!(lesson.cx.update(|cx| lesson.page.read(cx).has_open_modal()), "Open did not show the problem over the chat");
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("2", cx)).unwrap();
	lesson.rest();
	assert_eq!(lesson.cx.update(|cx| lesson.page.read(cx).homework.problem_picked.clone()), [1], "2 did not pick the second choice over the chat");
}

/// A window widened while the problem shows over the chat draws it once: the Plan tab holds no
/// second copy, so no id is drawn twice.
#[test]
fn a_problem_shown_over_the_chat_is_drawn_once_when_the_window_widens() {
	let mut lesson = Opened::at(WIDTHS[0], HEIGHT);
	show_open_problem(&mut lesson.cx, lesson.window);
	resize(&mut lesson.cx, lesson.window, size(px(WIDTHS[2].0), px(HEIGHT)));
	lesson.rest();
	let drawn = lesson.cx.update_window(lesson.window, |_, window, _| window.find_all(reg("lesson:problem-statement")).len()).unwrap();
	assert_eq!(drawn, 1, "the problem is drawn {drawn} times once the window widened");
	assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "the widened window asks frames at rest");
}

/// A question waiting under the problem shown over the chat takes no key from it: a number picks
/// neither the hidden question's choice nor the problem's.
#[test]
fn a_question_under_the_problem_shown_over_the_chat_takes_no_key() {
	let mut lesson = Opened::at(WIDTHS[0], HEIGHT);
	show_open_problem(&mut lesson.cx, lesson.window);
	let question = Waits::Asking(Box::new(Asking::new(super::lesson_fixture::choice_question())));
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_fixture_waits(question, cx)));
	lesson.rest();
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("2", cx)).unwrap();
	lesson.rest();
	let (picked, chosen) = lesson.cx.update(|cx| {
		let page = lesson.page.read(cx);
		(page.homework.problem_picked.clone(), if let Waits::Asking(asking) = &page.waits { asking.picked } else { None })
	});
	assert_eq!((picked, chosen), (Vec::new(), None), "a key reached a choice hidden under the problem");
}

/// When the problem ends while it shows over the chat, the view closes and gives the keys back.
#[test]
fn the_problem_over_the_chat_closes_when_the_problem_ends() {
	let mut lesson = Opened::at(WIDTHS[0], HEIGHT);
	show_open_problem(&mut lesson.cx, lesson.window);
	assert!(lesson.cx.update(|cx| lesson.page.read(cx).has_open_modal()), "Open did not show the problem over the chat");
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_fixture_open_problem(None, cx)));
	lesson.rest();
	assert!(!lesson.cx.update(|cx| lesson.page.read(cx).has_open_modal()), "the view stayed open with its problem gone");
	assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "the chat asks frames at rest once the problem is gone");
}

#[test]
fn a_problem_with_choices_opens_whole_over_a_short_window() {
	let mut lesson = Opened::at((720., Width::Narrow), 560.);
	// The plan bar holds Open beside the running plan's Map, all kept by the rules.
	for key in ["problem-open", "plan-map-open"] {
		assert!(lesson.shows(ctl("lesson", key)), "the plan bar lacks {key} with a problem open and a plan running");
	}
	assert!(!lesson.shows(ctl("lesson", "end-plan")), "the narrow plan bar should not show End plan");
	// The two keys stand side by side, so they share their height, their side room and their tone.
	let picture = headless::picture(&mut lesson.cx, lesson.window, "problem-bar-keys");
	let mut look = |key: &str, words: &str| {
		let words = ElementId::Name(format!("txt:lesson:{words}").into());
		let (key, words) = lesson.cx.update_window(lesson.window, |_, window, _| (window.find(ctl("lesson", key)).bounds(), window.find(words).bounds())).unwrap();
		let (contrast, ..) = contrast_span(&picture, words).expect("the key's words");
		(f32::from(key.size.height), f32::from(key.right() - words.right()), contrast)
	};
	let (open, map) = (look("problem-open", "problem-open"), look("plan-map-open", "plan-map-label"));
	assert!((open.0 - map.0).abs() < 0.5 && (open.1 - map.1).abs() < 0.5, "Open and Plan map differ in height or side room: {open:?} against {map:?}");
	assert!((open.2 / map.2 - 1.).abs() < 0.2, "Open's words are not as bright as Plan map's: {open:?} against {map:?}");
	lesson.check("short");
	show_open_problem(&mut lesson.cx, lesson.window);
	assert!(lesson.shows(choices()), "Open did not show the choices in a short window");
	lesson.check("short-open");
}
