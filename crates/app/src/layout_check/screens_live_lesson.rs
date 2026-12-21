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
use gs_json::json;
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_services::app::agent_folder::set_folder_agent;
use gs_services::app::agents::use_runtime;
use gs_services::app::window_page::window_page;
use gs_services::turns::is_turn_running;

use super::lesson_views::type_in;
use super::reach::click_in_sight;
use super::{HEIGHT, check_frame_rules, settle};
use crate::frame::Frame;
use crate::headless;
use crate::kit::ctl;
use crate::look::compose::Width;
use crate::pages::{Place, SpacePage};
use crate::pages::lesson::{Block, Waits};
use crate::records::feed::tests::RUNTIME;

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

fn poll_until_watch(h: &mut LiveHarness, scrolled_up_flashed: &mut bool, stop: impl Fn(&gpui_kit::App, &Entity<Frame>) -> bool) {
	for _ in 0..400 {
		h.cx.background_executor.advance_clock(Duration::from_millis(20));
		h.cx.run_until_parked();
		let _ = h.cx.update_window(h.window, |_, window, cx| window.render_frame(cx));
		let (done, flashed) = h.cx.update(|cx| (stop(cx, &h.frame), frame_lesson(cx, &h.frame).read(cx).homework.scrolled_up));
		*scrolled_up_flashed |= flashed;
		if done {
			settle(&mut h.cx, h.window);
			return;
		}
		std::thread::sleep(Duration::from_millis(15));
	}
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

	let mut scrolled_up_flashed = false;
	h.press("lesson", "choice-0");
	h.press("lesson", "answer");
	poll_until_watch(&mut h, &mut scrolled_up_flashed, |cx, frame| {
		let lesson = frame_lesson(cx, frame).read(cx);
		let has_reply = lesson.live_blocks_start.is_some_and(|s| lesson.blocks[s..].iter().any(|b| matches!(b, Block::Passage { .. })));
		lesson.has_approval() && has_reply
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
	poll_until_watch(&mut h, &mut scrolled_up_flashed, |cx, frame| {
		let lesson = frame_lesson(cx, frame).read(cx);
		!lesson.busy() && matches!(&lesson.waits, Waits::Asking(a) if a.question.tool_call_id != settled_id)
	});
	assert!(!scrolled_up_flashed, "scrolled_up (`Latest` button) flashed during submit -> stream -> settle -> next check");
	let (answered_idx, reply_settled_idx) = h.cx.update(|cx| {
		let lesson = frame_lesson(cx, &h.frame).read(cx);
		let a_idx = lesson.blocks.iter().position(|b| matches!(b, Block::Answered(done) if done.tool_call_id == check_id)).expect("collapsed answered block missing");
		let r_idx = (a_idx + 1..lesson.blocks.len()).find(|&i| matches!(&lesson.blocks[i], Block::Passage { .. })).expect("settled reply passage missing after answered block");
		(a_idx, r_idx)
	});
	assert!(answered_idx < reply_settled_idx);
	assert_above(&mut h, check_el, crate::kit::reg(&format!("lesson:passage-{reply_settled_idx}")), "collapsed answered card above settled reply");
}

fn frame_lesson(cx: &gpui_kit::App, frame: &Entity<Frame>) -> Entity<crate::pages::lesson::LessonPage> {
	frame.read(cx).lesson().clone()
}
