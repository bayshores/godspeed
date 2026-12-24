//! End-to-end live lesson integration tests driving real `gs_services` turns through `Frame` and
//! `LessonPage` using `gs_runtime::fake::FakeAgent` (zero real agent spawned): lesson creation,
//! live streaming into `TeacherText`, quiz answer submission, tool approval (Allow/Deny),
//! mid-turn steering, Stop, retry after turn failure, `files_lesson`, `deadline_lesson`, and
//! `lesson_left` on exit.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, HeadlessAppContext, px, size};
use gs_base::config::Paths;
use gs_base::ids;
use gs_core::messages::input_events::{ChatInput, TurnInput};
use gs_core::session::tool_activity::ToolCategory;
use gs_json::json;
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_services::app::agent_folder::set_folder_agent;
use gs_services::app::agents::use_runtime;
use gs_services::app::window_page::window_page;
use gs_services::turns::learner_sent::SentFrom;
use gs_services::turns::{StreamToolCall, TurnStartOutcome, TurnStreamEvent, handle_chat_input, is_turn_running};

use super::lesson_views::type_in;
use super::reach::click_in_sight;
use super::{HEIGHT, check_frame_rules, settle};
use crate::frame::Frame;
use crate::headless;
use crate::kit::ctl;
use crate::look::compose::Width;
use crate::pages::{Place, SpacePage};
use crate::pages::lesson::{Block, LessonPage, Waits};
use crate::records::feed::tests::RUNTIME;
use crate::records::lesson_questions::build_choice_answer;

struct LiveHarness {
	root: PathBuf,
	app: Arc<gs_services::App>,
	cx: HeadlessAppContext,
	window: AnyWindowHandle,
	frame: Entity<Frame>,
}

impl Drop for LiveHarness {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.root);
	}
}

impl LiveHarness {
	fn open(turns: Vec<Vec<FakeStep>>) -> Self {
		let made = std::env::temp_dir().join(format!("gs-live-lesson-{}", ids::uuid()));
		for folder in ["data", "home", "tmp"] {
			std::fs::create_dir_all(made.join(folder)).unwrap();
		}
		let root = std::fs::canonicalize(&made).unwrap();
		LazyLock::force(&RUNTIME);
		let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		let agent = FakeAgent::new(turns);
		let runtime = agent.runtime();
		set_folder_agent(&app, runtime.agent()).unwrap();
		use_runtime(&app, runtime);
		let mut cx = headless::context();
		cx.allow_parking();
		let app_for_frame = app.clone();
		let (window, frame) = headless::open(&mut cx, size(px(1500.), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::new(app_for_frame, window, cx)));
		settle(&mut cx, window);
		Self { root, app, cx, window, frame }
	}

	fn until(&mut self, what: &str, check: impl Fn(&mut HeadlessAppContext, &Entity<Frame>) -> bool) {
		for _ in 0..400 {
			self.cx.background_executor.advance_clock(Duration::from_millis(20));
			self.cx.run_until_parked();
			let _ = self.cx.update_window(self.window, |_, window, cx| window.render_frame(cx));
			if check(&mut self.cx, &self.frame) {
				settle(&mut self.cx, self.window);
				return;
			}
			std::thread::sleep(Duration::from_millis(15));
		}
		panic!("waited 6 s for {what}");
	}

	fn press(&mut self, page: &str, thing: &str) {
		click_in_sight(&mut self.cx, self.window, ctl(page, thing));
		self.cx.run_until_parked();
		settle(&mut self.cx, self.window);
	}
}

fn plan_step() -> FakeStep {
	FakeStep::Tool {
		name: "plan_init".to_owned(),
		args: json!({ "mermaid": "graph TD\n  first[First step] --> second[Second step]" }),
	}
}

fn quiz_step() -> FakeStep {
	FakeStep::Tool {
		name: "quiz".to_owned(),
		args: json!({
			"type": "predict",
			"nodeId": "first",
			"question": "What is $x$ when $2x = 8$?",
			"options": [{ "label": "4", "value": "4" }, { "label": "6", "value": "6" }],
			"correctAnswer": "4",
			"explanation": "Divide both sides by 2."
		}),
	}
}

#[test]
fn a_new_lesson_is_named_while_its_first_reply_is_written() {
	let mut h = LiveHarness::open(vec![vec![FakeStep::Silence]]);
	let space = h.app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.study_topic(Some(space.into()), "Linear equations".to_owned(), cx)));
	h.until("the lesson to open with its first reply running", |cx, frame| {
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().read(cx);
			matches!(frame.read(cx).place(), Place::SavedLesson(_)) && lesson.busy() && lesson.title.as_ref() != "Lesson"
		})
	});
	assert_eq!(h.cx.update(|cx| h.frame.read(cx).lesson().read(cx).title.clone()), "Linear equations");
}

#[test]
pub(super) fn live_lesson_turn_stream_approvals_stop_and_exit_work_end_to_end() {
	let turns = vec![
		// Turn 1: plan + streamed math text + quiz.
		vec![plan_step(), FakeStep::Text("To solve $2x = 8$, divide both sides by 2.".to_owned()), quiz_step()],
		// Turn 2: after learner answers, runs a tool step + asks Bash approval + finishes.
		vec![
			FakeStep::OwnTool { name: "Read".to_owned(), input: json!({ "file_path": "notes.md" }) },
			FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "ls notes" }) },
			FakeStep::Text("Right! Dividing both sides by 2 gives $x = 4$.".to_owned()),
		],
		// Turn 3: holds silently so mid-turn steer and Stop can be exercised live.
		vec![FakeStep::Silence],
		// Turn 4: fails with a transient error (no fresh-session retry), then Turn 5 recovers when
		// the learner clicks Try again.
		vec![FakeStep::Fail("Temporary teacher disconnect.".to_owned())],
		vec![FakeStep::Text("Back online and ready to continue.".to_owned())],
		// Turns for deadline_lesson and files_lesson checks at the end.
		vec![FakeStep::Text("Let's prepare for Midterm 1.".to_owned())],
		vec![FakeStep::Text("Opening Practice.pdf now.".to_owned())],
	];

	let mut h = LiveHarness::open(turns);
	let space = h.app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap();
	let space_id = space["id"].str_or_empty().to_owned();

	// 1. Create a real lesson from the space's study box -> streams text -> settles with quiz waiting.
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.study_topic(Some(space_id.clone().into()), "Linear equations".to_owned(), cx)));
	h.until("lesson to open and settle with quiz", |cx, frame| {
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().read(cx);
			matches!(frame.read(cx).place(), Place::SavedLesson(_))
				&& !lesson.busy()
				&& !lesson.blocks.is_empty()
				&& !lesson.plan_steps.is_empty()
				&& matches!(lesson.waits, Waits::Asking(_))
		})
	});
	let chat_id = h.cx.update(|cx| match frame_place(cx, &h.frame) {
		Place::SavedLesson(id) => id,
		other => panic!("expected SavedLesson, got {other:?}"),
	});
	assert_eq!(window_page(&h.app).map(|p| p.path), Some(format!("/chat/{chat_id}")));
	let breaches = check_frame_rules(&mut h.cx, h.window, Width::Wide);
	assert!(breaches.is_empty(), "live lesson layout breaches:\n{}", breaches.join("\n"));

	// 2. Answer the quiz -> wait for real Bash approval card -> click Allow -> turn settles.
	h.press("lesson", "choice-0");
	h.press("lesson", "answer");
	h.until("real approval card to appear", |cx, frame| cx.update(|cx| frame.read(cx).lesson().read(cx).has_approval()));
	let subject = h.cx.update(|cx| h.frame.read(cx).lesson().read(cx).work.as_ref().and_then(|w| w.approvals.first()).map(|a| a.subject_text().to_owned()));
	assert_eq!(subject.as_deref(), Some("ls notes"), "live Bash approval should keep its subject");
	h.press("lesson", "allow");
	assert!(!h.cx.update(|cx| h.frame.read(cx).lesson().read(cx).has_approval()), "Allow did not clear the approval card");
	h.until("post-approval turn to settle", |cx, frame| {
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().read(cx);
			!lesson.busy() && lesson.blocks.len() >= 3
		})
	});
	assert!(!is_turn_running(&h.app, &chat_id));

	// 3. Send a question into the silent turn -> steer mid-turn -> click Stop -> turn aborts.
	let app = h.app.clone();
	let lesson_entity = h.cx.update(|cx| h.frame.read(cx).lesson().clone());
	type_in(&mut h.cx, h.window, &lesson_entity, "Can you check another example?");
	h.press("lesson", "send");
	h.until("silent turn to be running", |_, _| is_turn_running(&app, &chat_id));
	type_in(&mut h.cx, h.window, &lesson_entity, "Focus on fractions");
	h.press("lesson", "send");
	h.until("steer step recorded", |cx, frame| cx.update(|cx| frame.read(cx).lesson().read(cx).steps.iter().any(|s| s.as_ref() == "Read your note")));
	h.press("lesson", "stop");
	h.until("stopped turn to clear", |_, _| !is_turn_running(&app, &chat_id));

	// 4. Send a message into the failing turn -> error banner shows -> click Try again -> recovers.
	type_in(&mut h.cx, h.window, &lesson_entity, "Try the next step");
	h.press("lesson", "send");
	h.until("turn failure banner to appear", |cx, frame| cx.update(|cx| frame.read(cx).lesson().read(cx).failure.is_some() && !frame.read(cx).lesson().read(cx).busy()));
	h.press("lesson", "retry");
	h.until("retry turn to settle cleanly", |cx, frame| {
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().read(cx);
			!lesson.busy() && lesson.failure.is_none()
		})
	});

	// 5. Navigate away from the lesson -> window page updates (calling lesson_left in services).
	// The lesson is all its space lists, so the space's tab keeps it; the Progress menu item, which
	// names the space's page, leaves it.
	h.press("nav", &format!("space-{space_id}"));
	assert_eq!(h.cx.update(|cx| frame_place(cx, &h.frame)), Place::SavedLesson(chat_id.clone()), "the tab of a space that lists one chat left that chat");
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.go_space_page(SpacePage::Progress, cx)));
	h.until("window page to be the space's page", |_, _| window_page(&app).is_some_and(|p| p.path == "/space" && p.space_id.as_deref() == Some(space_id.as_str())));

	// 6. Verify deadline_lesson and files_lesson entry points create real lessons via Frame.
	let deadline = h.app.stores.spaces.add_deadline(&space_id, &json!({ "name": "Midterm 1", "kind": "exam", "date": "2099-02-01" })).unwrap();
	let deadline_id = deadline["id"].str_or_empty().to_owned();
	h.app
		.stores
		.spaces
		.save_files(&space_id, vec![json!({ "id": "f_quiz", "origin": "copied", "name": "Practice.pdf", "path": "Practice.pdf", "kind": "info", "contentFp": "x", "status": "ready", "addedAt": "t" })], &[])
		.unwrap();
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.start_deadline_lesson(space_id.clone().into(), deadline_id.into(), false, cx)));
	h.until("deadline lesson to open", |cx, frame| cx.update(|cx| matches!(frame.read(cx).place(), Place::SavedLesson(_))));
	let dl_chat = h.cx.update(|cx| match frame_place(cx, &h.frame) {
		Place::SavedLesson(id) => id,
		other => panic!("expected SavedLesson, got {other:?}"),
	});
	assert_ne!(dl_chat, chat_id);
	h.until("the deadline lesson's pick to be saved", |cx, frame| opening_pick(cx, frame, &app, &dl_chat).is_some());
	let told = opening_pick(&mut h.cx, &h.frame, &app, &dl_chat);
	assert!(told.as_deref().is_some_and(|told| told.starts_with("[IDEA] The learner pressed Study, on the deadline \"Midterm 1\".")), "{told:?}");

	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.start_files_lesson(Some(space_id.into()), vec!["f_quiz".to_owned()], None, cx)));
	h.until("files lesson to open", |cx, frame| {
		cx.update(|cx| matches!(frame.read(cx).place(), Place::SavedLesson(ref id) if *id != dl_chat))
	});
	let file_chat = h.cx.update(|cx| match frame_place(cx, &h.frame) {
		Place::SavedLesson(id) => id,
		other => panic!("expected SavedLesson, got {other:?}"),
	});
	h.until("the files lesson's pick to be saved", |cx, frame| opening_pick(cx, frame, &app, &file_chat).is_some());
	let told = opening_pick(&mut h.cx, &h.frame, &app, &file_chat);
	assert!(told.as_deref().is_some_and(|told| told.starts_with("[IDEA] The learner pressed Study, on the file \"Practice.pdf\".")), "{told:?}");
}

/// What the teacher was told a new lesson's key started, once saved and shown. A key's start never
/// writes a line in the learner's name, in the record or on the page.
fn opening_pick(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, app: &gs_services::App, chat_id: &str) -> Option<String> {
	let messages = app.stores.chats.get_chat(chat_id)?["messages"].items().to_vec();
	let told = messages.iter().find(|m| m["customType"].as_str() == Some("idea")).map(|m| m["content"].str_or_empty().to_owned())?;
	let plates = cx.update(|cx| {
		let lesson = frame.read(cx).lesson().read(cx);
		(lesson.chat_id.as_deref() == Some(chat_id)).then(|| lesson.blocks.iter().filter(|block| matches!(block, Block::Plate(..))).count())
	})?;
	assert!(!messages.iter().any(|m| m["role"].as_str() == Some("user")), "a key's start writes no line in the learner's name");
	assert_eq!(plates, 0, "a key's start shows no line in the learner's name");
	Some(told)
}

fn frame_place(cx: &gpui_kit::App, frame: &Entity<Frame>) -> Place {
	frame.read(cx).place()
}

fn assert_above(h: &mut LiveHarness, upper: gpui_kit::ElementId, lower: gpui_kit::ElementId, label: &str) {
	let (up_b, low_b) = h.cx.update_window(h.window, |_, window, _| (window.try_find(upper).expect("upper").bounds(), window.try_find(lower).expect("lower").bounds())).unwrap();
	assert!(up_b.bottom() <= low_b.top() + px(1.), "{label}: {up_b:?} must sit above {low_b:?}");
}

#[test]
fn answered_check_stays_above_streaming_reply_and_latest_never_flashes() {
	let quiz_2 = FakeStep::Tool {
		name: "quiz".to_owned(),
		args: json!({
			"type": "predict",
			"nodeId": "second",
			"question": "Now what is $x$ when $3x = 12$?",
			"options": [{ "label": "4", "value": "4" }, { "label": "5", "value": "5" }],
			"correctAnswer": "4",
			"explanation": "Divide both sides by 3."
		}),
	};
	let turns = vec![
		vec![plan_step(), FakeStep::Text("To solve $2x = 8$, divide both sides by 2. Notice that the same step works for any linear equation of the form $ax = b$.".to_owned()), quiz_step()],
		vec![
			FakeStep::Text("**Right!** Dividing both sides by 2 gives $x = 4$, using `x = 8 / 2`.\n\n> [!IMPORTANT] Always substitute back: $2(4) = 8$ confirms the answer.".to_owned()),
			FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "echo ok" }) },
			quiz_2,
		],
	];
	let mut h = LiveHarness::open(turns);
	let space_id = h.app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.study_topic(Some(space_id.into()), "Linear equations".to_owned(), cx)));
	h.until("lesson to open and settle with first quiz", |cx, frame| {
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().read(cx);
			!lesson.busy() && matches!(lesson.waits, Waits::Asking(_))
		})
	});

	let scrolled_up_flashed = std::cell::Cell::new(false);
	h.press("lesson", "choice-0");
	h.press("lesson", "answer");
	h.until("approval card and streaming reply passage after submit", |cx, frame| {
		cx.update(|cx| {
			let lesson = frame_lesson(cx, frame).read(cx);
			if lesson.homework.scrolled_up {
				scrolled_up_flashed.set(true);
			}
			let has_reply = lesson.live_blocks_start.is_some_and(|s| lesson.blocks[s..].iter().any(|b| matches!(b, Block::Passage { .. })));
			lesson.has_approval() && has_reply
		})
	});
	let (check_id, reply_idx) = h.cx.update(|cx| {
		let lesson = frame_lesson(cx, &h.frame).read(cx);
		let check_id = match &lesson.waits {
			Waits::Asking(a) => a.question.tool_call_id.clone(),
			Waits::Nothing(_) => panic!("expected active check to still be held in Waits::Asking during streaming"),
		};
		let start = lesson.live_blocks_start.expect("expected live_blocks_start while streaming reply");
		let reply_idx = (start..lesson.blocks.len()).find(|&i| matches!(&lesson.blocks[i], Block::Passage { .. })).expect("expected streaming reply passage");
		(check_id, reply_idx)
	});
	let check_el = gpui_kit::ElementId::Name(format!("glide:check:{check_id}").into());
	assert_above(&mut h, check_el.clone(), crate::kit::reg(&format!("lesson:passage-{reply_idx}")), "active check above streaming reply");
	headless::save_picture(&mut h.cx, h.window, "ui-polish-answered-above-stream");

	h.press("lesson", "allow");
	let settled_id = check_id.clone();
	h.until("turn 2 to settle with next quiz", |cx, frame| {
		cx.update(|cx| {
			let lesson = frame_lesson(cx, frame).read(cx);
			if lesson.homework.scrolled_up {
				scrolled_up_flashed.set(true);
			}
			!lesson.busy() && matches!(&lesson.waits, Waits::Asking(a) if a.question.tool_call_id != settled_id)
		})
	});
	assert!(!scrolled_up_flashed.get(), "scrolled_up (`Latest` button) flashed during submit -> stream -> settle -> next check");
	let (answered_idx, reply_settled_idx) = h.cx.update(|cx| {
		let lesson = frame_lesson(cx, &h.frame).read(cx);
		let a_idx = lesson.blocks.iter().position(|b| matches!(b, Block::Answered(done) if done.tool_call_id == check_id)).expect("collapsed answered block missing");
		let r_idx = (a_idx + 1..lesson.blocks.len()).find(|&i| matches!(&lesson.blocks[i], Block::Passage { .. })).expect("settled reply passage missing after answered block");
		(a_idx, r_idx)
	});
	assert!(answered_idx < reply_settled_idx);
	assert_above(&mut h, check_el, crate::kit::reg(&format!("lesson:passage-{reply_settled_idx}")), "collapsed answered card above settled reply");
}

/// A reply that writes `words` and then waits on an approval, so it keeps running.
fn held_reply(words: &str) -> Vec<FakeStep> {
	vec![FakeStep::Text(words.to_owned()), FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "echo ok" }) }]
}

/// Opens a new lesson in a new space, whose first turn starts, and gives its chat.
fn open_lesson(h: &mut LiveHarness) -> String {
	let space = h.app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
	h.cx.update(|cx| h.frame.update(cx, |frame, cx| frame.study_topic(Some(space.into()), "Linear equations".to_owned(), cx)));
	h.until("the lesson to open", |cx, frame| cx.update(|cx| matches!(frame_place(cx, frame), Place::SavedLesson(_))));
	h.cx.update(|cx| match frame_place(cx, &h.frame) {
		Place::SavedLesson(id) => id.to_string(),
		other => panic!("expected SavedLesson, got {other:?}"),
	})
}

/// Sends `input` to the chat as one of its terminals does, past the window.
fn send_from_terminal(app: &Arc<gs_services::App>, chat_id: &str, input: ChatInput) {
	let took = RUNTIME.block_on(handle_chat_input(app, chat_id, TurnInput::Chat(input), Some(SentFrom::Terminal(1))));
	assert_eq!(took, TurnStartOutcome::Accepted);
}

/// Where the learner's `words` stand in the column, once for each time they show.
fn plates_of(lesson: &LessonPage, words: &str) -> Vec<usize> {
	(0..lesson.blocks.len()).filter(|&at| matches!(&lesson.blocks[at], Block::Plate(shown, _) if shown.as_ref() == words)).collect()
}

fn looking_at_the_space() -> StreamToolCall {
	StreamToolCall {
		call_id: "call_look".into(),
		tool_name: "read_space".into(),
		category: ToolCategory::Space,
		running_label: "Looking at Math".into(),
		settled_label: "Checked Math".into(),
		input_preview: None,
		input_is_code: false,
		copy_text: None,
	}
}

/// A reply the agent took back leaves the page with its message, and the next words stand below
/// the row that came between.
#[test]
fn a_reply_the_agent_takes_back_leaves_no_empty_passage() {
	let mut h = LiveHarness::open(vec![held_reply("Lists.")]);
	open_lesson(&mut h);
	h.until("the reply to wait on its approval", |cx, frame| cx.update(|cx| reply_is_held(frame_lesson(cx, frame).read(cx))));
	h.cx.update(|cx| {
		frame_lesson(cx, &h.frame).update(cx, |lesson, cx| {
			let start = lesson.live_blocks_start.expect("the reply still runs");
			let written = |lesson: &LessonPage| lesson.blocks[start..].iter().filter(|block| matches!(block, Block::Passage { .. })).count();
			lesson.handle_stream_event(TurnStreamEvent::MessageEnd("Lists.".to_owned()), cx);
			assert_eq!(written(lesson), 1);
			lesson.handle_stream_event(TurnStreamEvent::MessageUpdate("Groups.".to_owned()), cx);
			assert_eq!(written(lesson), 2);
			lesson.handle_stream_event(TurnStreamEvent::MessageEnd(String::new()), cx);
			assert_eq!(written(lesson), 1, "the words that were taken back still show");
			lesson.handle_stream_event(TurnStreamEvent::ToolStart(looking_at_the_space()), cx);
			lesson.handle_stream_event(TurnStreamEvent::MessageUpdate("Sets.".to_owned()), cx);
			assert_eq!(written(lesson), 2);
			assert!(matches!(lesson.blocks[lesson.blocks.len() - 2..], [Block::ToolGroup(_), Block::Passage { .. }]), "the next words are not below the row");
		});
	});
}

/// Whether the running reply has written a passage and waits on its approval.
fn reply_is_held(lesson: &LessonPage) -> bool {
	lesson.has_approval() && lesson.live_blocks_start.is_some_and(|start| lesson.blocks[start..].iter().any(|block| matches!(block, Block::Passage { .. })))
}

/// The learner's `words` show once, above the reply that still runs.
fn assert_shown_once_above_the_reply(h: &mut LiveHarness, words: &str) {
	h.cx.update(|cx| {
		let lesson = frame_lesson(cx, &h.frame).read(cx);
		let start = lesson.live_blocks_start.expect("the reply still runs");
		let plates = plates_of(lesson, words);
		assert!(plates.len() == 1 && plates[0] < start, "{words:?} shows at {plates:?}, and the running reply starts at {start}");
	});
}

/// What the learner sends from a terminal shows in the window while its reply still runs: an
/// answer closes the waiting question, and a message shows above the reply.
#[test]
fn what_a_terminal_sends_shows_in_the_window_while_the_reply_runs() {
	const WORDS: &str = "And when it is negative?";
	let mut h = LiveHarness::open(vec![vec![plan_step(), quiz_step()], held_reply("Right, $x = 4$."), held_reply("The same step works.")]);
	let app = h.app.clone();
	let chat_id = open_lesson(&mut h);
	h.until("the first quiz", |cx, frame| {
		cx.update(|cx| {
			let lesson = frame_lesson(cx, frame).read(cx);
			!lesson.busy() && matches!(lesson.waits, Waits::Asking(_))
		})
	});
	let (call_id, answer) = h.cx.update(|cx| {
		let Waits::Asking(asking) = &frame_lesson(cx, &h.frame).read(cx).waits else { panic!("the quiz does not wait") };
		let right: Vec<usize> = asking.question.choices().iter().position(|choice| choice.value.as_ref() == "4").into_iter().collect();
		(asking.question.tool_call_id.to_string(), build_choice_answer(&asking.question, &right, false, None, "", None).0)
	});
	send_from_terminal(&app, &chat_id, ChatInput::Answer { tool_call_id: call_id.clone(), answer });
	h.until("the terminal's answer above its running reply", |cx, frame| {
		cx.update(|cx| {
			let lesson = frame_lesson(cx, frame).read(cx);
			let answered = lesson.blocks.iter().any(|block| matches!(block, Block::Answered(done) if done.tool_call_id.as_ref() == call_id.as_str()));
			reply_is_held(lesson) && answered && !matches!(lesson.waits, Waits::Asking(_))
		})
	});
	assert!(is_turn_running(&app, &chat_id));
	h.press("lesson", "allow");
	h.until("the answer's reply to end", |cx, frame| !is_turn_running(&app, &chat_id) && cx.update(|cx| !frame_lesson(cx, frame).read(cx).busy()));

	send_from_terminal(&app, &chat_id, ChatInput::Text { text: WORDS.to_owned(), attachments: None, about: None });
	h.until("the terminal's message above its running reply", |cx, frame| {
		cx.update(|cx| {
			let lesson = frame_lesson(cx, frame).read(cx);
			reply_is_held(lesson) && !plates_of(lesson, WORDS).is_empty()
		})
	});
	assert!(is_turn_running(&app, &chat_id));
	assert_shown_once_above_the_reply(&mut h, WORDS);
}

/// A message sent right after Stop outlives the read that the stopped turn's end makes, and shows
/// once while its own reply runs.
#[test]
fn a_message_sent_right_after_stop_stays_while_its_reply_runs() {
	const WORDS: &str = "Start with fractions";
	let mut h = LiveHarness::open(vec![vec![FakeStep::Silence], held_reply("Fractions it is.")]);
	let app = h.app.clone();
	let chat_id = open_lesson(&mut h);
	h.until("the first reply to run", |cx, frame| is_turn_running(&app, &chat_id) && cx.update(|cx| frame_lesson(cx, frame).read(cx).busy()));
	let lesson = h.cx.update(|cx| frame_lesson(cx, &h.frame));
	h.press("lesson", "stop");
	type_in(&mut h.cx, h.window, &lesson, WORDS);
	h.press("lesson", "send");
	h.until("the message above its running reply", |cx, frame| {
		cx.update(|cx| {
			let lesson = frame_lesson(cx, frame).read(cx);
			reply_is_held(lesson) && !plates_of(lesson, WORDS).is_empty()
		})
	});
	assert!(is_turn_running(&app, &chat_id));
	assert_shown_once_above_the_reply(&mut h, WORDS);
}

fn frame_lesson(cx: &gpui_kit::App, frame: &Entity<Frame>) -> Entity<crate::pages::lesson::LessonPage> {
	frame.read(cx).lesson().clone()
}
