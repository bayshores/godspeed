//! Random presses: a dice-led learner in a hidden window on real services and a stand-in agent.
//! Each seed opens the seeded app somewhere and presses, types, scrolls, drags and resizes; after
//! each step the window must be at rest and keep the layout rules of what it shows.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, Point, SharedString, point, px, size};
use gs_base::clock;
use gs_json::{Json, json};
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_services::spaces::add_copied_file;
use gs_services::turns::{abort_turn, is_turn_running};
use gs_services::turns::turn_work::live_turn_work;

use super::looks_sweep::layout_breaches;
use super::rules::Found;
use super::screens_journey::{Seeded, open_live, seed_backend_on, seed_other_graph};
use super::{frames_asked_at_rest, resize, settle};
use crate::frame::Frame;
use crate::headless;
use crate::look::compose::Width;
use crate::pages::{Place, SpacePage};

/// A small dice: the same seed gives the same throws.
struct Dice(u64);

impl Dice {
	fn throw(&mut self, sides: usize) -> usize {
		self.0 ^= self.0 << 13;
		self.0 ^= self.0 >> 7;
		self.0 ^= self.0 << 17;
		usize::try_from(self.0 % sides.max(1) as u64).unwrap()
	}

	fn one<'a, T>(&mut self, of: &'a [T]) -> &'a T {
		&of[self.throw(of.len())]
	}
}

const KEYS: [&str; 36] = [
	"escape", "escape", "escape", "enter", "enter", "tab", "tab", "tab", "shift-tab", "space", "up", "down", "left", "right", "home", "end", "pagedown", "pageup", "backspace", "f2", "1", "2", "3",
	"secondary-,", "secondary-shift-f", "secondary-g", "secondary-n", "secondary-b", "secondary-t", "secondary-f", "?", "secondary-[", "secondary-]", "secondary-a", "secondary-z", "shift-enter",
];
const WORDS: [&str; 10] = [
	"eigen",
	"x^2 + 3x = 4",
	"what is a matrix?",
	"日本語のノート",
	"👩🏽‍🔬 lab",
	"a_very_long_word_without_any_place_to_break_the_line_at_all_that_goes_on_and_on",
	"/help",
	"@about",
	"2 + 2 =",
	"مرحبا",
];
const WIDTHS: [f32; 7] = [720., 900., 1100., 1280., 1500., 1800., 2200.];
const HEIGHTS: [f32; 4] = [600., 760., 960., 1300.];
/// Steps a silent teacher stays at work: while one works, nothing can hold the window to its rest.
const STEPS_AT_WORK: usize = 5;

fn quiz(id: usize) -> Json {
	let options = json!([{ "label": "At $2$, the **leash's** length.", "value": "A" }, { "label": "At 4.", "value": "B" }, { "label": "I would need the matrix.", "value": "C" }]);
	json!({ "type": "check", "question": format!("Question {id}: where does the penalty $\\lambda$ put the weight?"), "options": options, "explanation": "It is $8/2 = 4$.", "correctAnswer": "B" })
}

/// One turn the teacher plays.
fn turn(dice: &mut Dice, id: usize) -> Vec<FakeStep> {
	let words = |text: &str| FakeStep::Text(text.to_owned());
	let call = |name: &str, args: Json| FakeStep::Tool { name: name.to_owned(), args };
	match dice.throw(9) {
		0 => vec![words("Short answer.")],
		1 => vec![words("# A heading\n\nSome **bold** words, a formula $\\int_0^1 x^2 dx = \\frac{1}{3}$ and a table:\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n1. one\n2. two\n\n```python\nprint('hi')\n```\n")],
		2 => vec![words("Let me ask."), call("quiz", quiz(id))],
		3 => vec![FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "ls -la /tmp" }) }, words("Done.")],
		4 => vec![words("I started and then"), FakeStep::Fail("The agent stopped with an error.".to_owned())],
		5 => vec![words("Half a reply, then nothing"), FakeStep::Silence],
		6 => vec![FakeStep::Quit],
		7 => vec![
			words("One question for you."),
			call("ask_user_question", json!({ "questions": [{ "question": "Which part first?", "header": "Part", "multiSelect": false, "options": [{ "label": "Matrices", "description": "Start with them" }, { "label": "Vectors", "description": "Start there" }] }] })),
		],
		_ => vec![FakeStep::OwnTool { name: "Read".to_owned(), input: json!({ "file_path": "/tmp/a.txt" }) }, words(&"A long line of words that goes on. ".repeat(60))],
	}
}

/// A second space with a graph, files and two deadlines, a talk chat with a rich reply, and a
/// lesson whose question waits: their ids.
fn seed_more(seeded: &Seeded) -> (String, String, String) {
	let stores = &seeded.app.stores;
	let id = |made: &Json| made["id"].str_or_empty().to_owned();
	let other = id(&stores.spaces.create_space(&json!({ "name": "Spanish and a very long name of a space that never ends" })).unwrap());
	seed_other_graph(&seeded.app, &other);
	add_copied_file(&seeded.app, &other, "Lecture 1.md", b"# Verbs\n\nSer and estar both mean *to be*.\n\n| ser | estar |\n|---|---|\n| soy | estoy |\n").unwrap();
	add_copied_file(&seeded.app, &seeded.space_id, "Homework 3.md", b"1. Find the eigenvalues.\n2. Show that the trace is their sum.\n").unwrap();
	for (name, kind, date) in [("Oral exam", "exam", "2099-01-10"), ("Essay", "homework", "2020-01-10")] {
		stores.spaces.add_deadline(&other, &json!({ "name": name, "kind": kind, "date": date })).unwrap();
	}
	let words = |role: &str, id: &str, text: &str| json!({ "role": role, "id": id, "content": [{ "type": "text", "text": text }], "timestamp": clock::now_ms() });
	let talk = id(&stores.chats.create_chat("What is a verb", Some("study"), Some(&other), None, &[]).unwrap());
	let rich = "Two verbs mean **to be**:\n\n- *ser* for what a thing is\n- *estar* for how it is\n\n$$x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}$$\n\n| ser | estar |\n|---|---|\n| soy | estoy |\n\n```rust\nfn main() {}\n```\n\nSee [the site](https://example.com).";
	stores.chats.save_messages(&talk, &[words("user", "m_1", "What is the difference?"), words("assistant", "m_2", rich), words("user", "m_3", "ok"), words("assistant", "m_4", &"A longer reply. ".repeat(120))]).unwrap();
	let lesson = id(&stores.chats.create_chat("Eigenvalues", Some("study"), Some(&seeded.space_id), Some(&seeded.deadline_id), &[]).unwrap());
	let asked = json!({ "role": "assistant", "id": "m_2", "content": [{ "type": "text", "text": "One question." }, { "type": "toolCall", "id": "q_open", "name": "quiz", "arguments": quiz(0) }], "timestamp": clock::now_ms() });
	stores.chats.save_messages(&lesson, &[words("user", "m_1", "Teach me eigenvalues"), asked]).unwrap();
	(other, talk, lesson)
}

struct Run {
	app: Arc<gs_services::App>,
	cx: HeadlessAppContext,
	window: AnyWindowHandle,
	frame: Entity<Frame>,
	dice: Dice,
	steps: Vec<String>,
	breaches: BTreeMap<String, String>,
	seed: u64,
}

/// `name` with its numbers and long ids left out, to count the same kind once.
fn kind(name: &str) -> String {
	let mut kept = String::new();
	for part in name.split_inclusive(|c: char| !c.is_ascii_alphanumeric()) {
		if part.chars().any(|c| c.is_ascii_digit()) {
			kept.push('#');
			kept.extend(part.chars().last().filter(|c| !c.is_ascii_alphanumeric()));
		} else {
			kept.push_str(part);
		}
	}
	kept
}

impl Run {
	fn say(&mut self, step: String) {
		eprintln!("STEP seed {} #{} {step}", self.seed, self.steps.len());
		self.steps.push(step);
	}

	fn found(&mut self) -> Vec<Found> {
		self.cx.update_window(self.window, |_, window, _| Found::all(&window.elements())).unwrap()
	}

	/// A place inside a control the pointer can reach, with the control's name.
	fn target(&mut self) -> Option<(String, Point<Pixels>)> {
		let viewport = self.cx.update_window(self.window, |_, window, _| window.viewport_size()).unwrap();
		let found = self.found();
		// The dialog on top keeps presses from the controls under it.
		let dialog = found.iter().rfind(|each| each.region_base().starts_with("reg:dialog:"));
		let reachable: Vec<_> = found
			.iter()
			.filter(|each| dialog.is_none_or(|dialog| each.inside(dialog)))
			.filter_map(|each| {
				let (name, answers) = each.pressable()?;
				let seen = answers.intersect(&gpui_kit::Bounds::new(point(px(0.), px(0.)), viewport));
				(seen.size.width > px(3.) && seen.size.height > px(3.)).then_some((name.to_owned(), seen))
			})
			.collect();
		if reachable.is_empty() {
			return None;
		}
		let (name, seen) = self.dice.one(&reachable).clone();
		let share = |dice: &mut Dice| 0.1 + 0.8 * (dice.throw(100) as f32 / 100.);
		let at = point(seen.left() + seen.size.width * share(&mut self.dice), seen.top() + seen.size.height * share(&mut self.dice));
		Some((name, at))
	}

	fn press(&mut self, at: Point<Pixels>, times: usize) {
		self.cx.update_window(self.window, |_, window, cx| {
			for click_count in 1..=times {
				for event in [
					PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, click_count, modifiers: Modifiers::default(), first_mouse: false }),
					PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, click_count, modifiers: Modifiers::default() }),
				] {
					window.dispatch_event(event, cx);
					window.render_frame(cx);
				}
			}
		})
		.unwrap();
	}

	fn step(&mut self) {
		match self.dice.throw(100) {
			0..62 => {
				let Some((name, at)) = self.target() else { return };
				self.cx.update_window(self.window, |_, window, cx| window.pointer_move(at, None, cx)).unwrap();
				settle(&mut self.cx, self.window);
				self.say(format!("press {name} at {:.0},{:.0}", f32::from(at.x), f32::from(at.y)));
				self.press(at, 1);
				self.rest();
			}
			62..67 => {
				let Some((name, at)) = self.target() else { return };
				self.say(format!("double-press {name}"));
				self.press(at, 2);
				self.rest();
			}
			67..70 => {
				let viewport = self.cx.update_window(self.window, |_, window, _| window.viewport_size()).unwrap();
				let at = point(viewport.width * (self.dice.throw(100) as f32 / 100.), viewport.height * (self.dice.throw(100) as f32 / 100.));
				self.say(format!("press the place {:.0},{:.0}", f32::from(at.x), f32::from(at.y)));
				self.press(at, 1);
				self.rest();
			}
			70..82 => {
				let key = *self.dice.one(&KEYS);
				self.say(format!("key {key}"));
				self.cx.update_window(self.window, |_, window, cx| window.press(key, cx)).unwrap();
				self.rest();
			}
			82..90 => {
				let words = *self.dice.one(&WORDS);
				self.say(format!("type {words}"));
				self.cx.update_window(self.window, |_, window, cx| window.input(words, cx)).unwrap();
				self.rest();
			}
			90..95 => {
				let Some((name, at)) = self.target() else { return };
				let up = *self.dice.one(&[-900., -200., 200., 900.]);
				self.say(format!("wheel {up} over {name}"));
				super::scroll_glides::wheel(&mut self.cx, self.window, at, up);
				self.rest();
			}
			95..97 => {
				let to = (*self.dice.one(&WIDTHS), *self.dice.one(&HEIGHTS));
				self.say(format!("resize {to:?}"));
				resize(&mut self.cx, self.window, size(px(to.0), px(to.1)));
				self.rest();
			}
			97..99 => {
				let (Some((name, from)), Some((onto, to))) = (self.target(), self.target()) else { return };
				self.say(format!("drag {name} onto {onto}"));
				self.cx.update_window(self.window, |_, window, cx| {
					window.pointer_move(from, None, cx);
					window.pointer_down(from, MouseButton::Left, cx);
					window.pointer_move(point((from.x + to.x) / 2., (from.y + to.y) / 2.), Some(MouseButton::Left), cx);
					window.pointer_move(to, Some(MouseButton::Left), cx);
					window.pointer_up(to, MouseButton::Left, cx);
				})
				.unwrap();
				self.rest();
			}
			_ => {
				let seconds = *self.dice.one(&[2, 10, 70, 700]);
				self.say(format!("wait {seconds} s"));
				self.cx.background_executor.advance_clock(Duration::from_secs(seconds));
				self.rest();
			}
		}
	}

	/// The chats whose teacher works on a reply, which the window shows with a mark that turns. One
	/// that waits for the learner's permission does not.
	fn at_work(&self) -> Vec<String> {
		let chats = self.app.stores.chats.list_chats();
		let ids = chats.iter().filter_map(|chat| chat["id"].as_str());
		ids.filter(|id| is_turn_running(&self.app, id) && live_turn_work(&self.app, id).approvals.is_empty()).map(str::to_owned).collect()
	}

	fn working(&self) -> bool {
		!self.at_work().is_empty()
	}

	/// Stops the teachers at work, as the learner does with one that fell silent.
	fn stop_teachers(&mut self) {
		self.say("stop the teacher".to_owned());
		for chat in self.at_work() {
			abort_turn(&self.app, &chat);
		}
		self.rest();
	}

	/// Lets the services answer and every move end, then reads the screen. A window that still
	/// asks for frames gets more time, since a read may be slow on a busy computer.
	fn rest(&mut self) {
		let mut asked = 0;
		for round in 0..60 {
			self.cx.run_until_parked();
			std::thread::sleep(Duration::from_millis(4));
			settle(&mut self.cx, self.window);
			asked = frames_asked_at_rest(&mut self.cx, self.window);
			if round >= 2 && (asked == 0 || self.working()) {
				break;
			}
		}
		let mut wrong: Vec<String> = Vec::new();
		if asked > 0 && !self.working() {
			wrong.push(format!("asks {asked} frames at rest"));
		}
		let found = self.found();
		let width = self.cx.update_window(self.window, |_, window, _| window.viewport_size().width).unwrap();
		// A sidebar that peeks lies over a page as wide as the window.
		let page_width = self.cx.update_window(self.window, |_, window, cx| self.frame.read(cx).page_width(window, cx)).unwrap();
		let layout = layout_breaches(&mut self.cx, self.window, found, Width::of(width));
		wrong.extend(layout.into_iter().filter(|breach| page_width != width || !breach.starts_with("rule 5,")));
		let at = self.steps.len();
		if !wrong.is_empty() {
			headless::save_picture(&mut self.cx, self.window, &format!("random-{}-{at}", self.seed));
		}
		// One fault often shows as many lines.
		for breach in wrong.into_iter().take(3) {
			let place = self.cx.update(|cx| format!("{:?}", self.frame.read(cx).place()));
			let last = self.steps.last().cloned().unwrap_or_default();
			let kind = kind(&breach);
			if !self.breaches.contains_key(&kind) {
				eprintln!("BREACH seed {} step {at} after [{last}] width {width:?} on {place}: {breach}", self.seed);
				self.breaches.insert(kind, breach);
			}
		}
	}
}

fn run(seed: u64, steps: usize) -> BTreeSet<String> {
	let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
	for _ in 0..8 {
		dice.throw(2);
	}
	let agent = FakeAgent::new((0..60).map(|id| turn(&mut dice, id)).collect());
	let seeded = seed_backend_on(&agent);
	let (other, talk, lesson) = seed_more(&seeded);
	let space: SharedString = seeded.space_id.clone().into();
	let places = [
		Place::Space { id: space.clone(), page: SpacePage::Progress },
		Place::Space { id: space.clone(), page: SpacePage::Graph },
		Place::Deadline(seeded.deadline_id.clone().into()),
		Place::Space { id: other.into(), page: SpacePage::Progress },
		Place::SavedLesson(seeded.chat_id.clone().into()),
		Place::SavedLesson(talk.into()),
		Place::SavedLesson(lesson.into()),
		Place::Settings,
		Place::NewSpace,
	];
	let place = dice.one(&places).clone();
	let width = *dice.one(&WIDTHS);
	let (cx, window, frame) = open_live(seeded.app.clone(), width, place.clone());
	let mut run = Run { app: seeded.app.clone(), cx, window, frame, dice, steps: Vec::new(), breaches: BTreeMap::new(), seed };
	run.say(format!("open {place:?} {width} wide"));
	for _ in 0..5 {
		run.cx.run_until_parked();
		std::thread::sleep(Duration::from_millis(20));
		settle(&mut run.cx, run.window);
	}
	run.rest();
	let mut at_work = 0;
	for _ in 0..steps {
		run.step();
		at_work = if run.working() { at_work + 1 } else { 0 };
		if at_work == STEPS_AT_WORK {
			run.stop_teachers();
		}
	}
	run.breaches.into_keys().collect()
}

#[test]
fn random_presses_keep_the_window_at_rest_and_its_layout_whole() {
	let asked = |name: &str, usual: u64| std::env::var(name).ok().and_then(|text| text.parse().ok()).unwrap_or(usual);
	let breaches = run(asked("GS_SEED", 1), usize::try_from(asked("GS_STEPS", 60)).unwrap());
	assert!(breaches.is_empty(), "{}", breaches.into_iter().collect::<Vec<_>>().join("\n"));
}
