//! The wake pipeline on a fresh data folder. Tests run on tokio's single-thread runtime,
//! unless they ask for another, so a spawned pump only moves while the test awaits.

use std::collections::HashSet;
use std::sync::Arc;

use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_base::{clock, fsx};
use gs_core::messages::native_messages::{dangling_question_of, open_question_held};
use gs_core::session::jobs::build_subagent_steer;
use gs_core::session::problem_testing::{ProblemTest, TestEnd, TestRun, new_test_passed_marker};
use gs_core::session::turn_cause::TurnCause;
use gs_engine::turn::events::AgentEvent;
use gs_engine::turn::session_turn::{SessionTurn, SessionTurnSpec};
use gs_engine::turn::tool_host::ToolHost;
use gs_engine::turn::ui_stream::{TurnHandle, TurnSpec, run_pi_turn};
use gs_json::{Json, json, stringify_pretty};
use parking_lot::Mutex;

use super::lifecycle::SWEEP_THROTTLE_MS;
use super::pump::{GRACE_MS, POLL_MS};
use super::wake::{held_by, queue_steer, steer_id};
use super::*;
use crate::App;
use crate::turns::TurnStartOutcome;
use crate::app::test_support::{scratch_dir, test_app};
use crate::turns::active_turns::{StartingTurn, begin_turn, finish_turn_logged, is_turn_running, live_agent};
use crate::turns::approvals::answer_approval;
use crate::turns::chat_handler::IN_NO_SPACE;
use crate::turns::learner_sent::SentFrom;
use crate::turns::stand_in::{bash, lesson, text};

const CHAT: &str = "chat_jobtest1_00000001";

fn write_chat(app: &App, id: &str, messages: Vec<Json>) {
	std::fs::create_dir_all(&app.paths.chats).unwrap();
	// In a space, since a chat in no space takes nothing.
	let record = json!({ "id": id, "title": "Test", "createdAt": "2030-01-01T00:00:00.000Z", "updatedAt": "2030-01-01T00:00:00.000Z", "messages": messages, "kind": "study", "spaceId": "spc_jobs", "version": 1 });
	fsx::write_text_atomic(&app.paths.chats.join(format!("{id}.json")), &stringify_pretty(&record, "\t")).unwrap();
}

fn write_job(app: &App, id: &str, fields: Json) {
	let dir = app.paths.data.join("jobs");
	std::fs::create_dir_all(&dir).unwrap();
	let mut job = json!({ "id": id, "kind": "research", "chatId": CHAT, "toolCallId": format!("call_{id}"), "status": "running", "activity": "researching", "createdAt": "2030-01-01T00:00:00.000Z", "updatedAt": "2030-01-01T00:00:00.000Z" });
	for (key, value) in fields.as_obj().unwrap().iter() {
		job.as_obj_mut().unwrap().insert(key.clone(), value.clone());
	}
	fsx::write_text_atomic(&dir.join(format!("{id}.json")), &stringify_pretty(&job, "\t")).unwrap();
}

/// A finished job whose result still owes its delivery.
fn finished_job(app: &App, id: &str) {
	write_job(app, id, json!({ "status": "done", "activity": "finished", "result": { "brief": "ok", "sources": [] }, "delivery": { "kind": "result", "status": "pending" } }));
}

/// A lesson turn that never runs: what is steered into it waits there.
fn agent(_app: &App) -> Arc<SessionTurn> {
	SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("no agent in this test".to_owned()) })),
		host: ToolHost::new(Vec::new(), Default::default()),
		check_text: Box::new(|text: &str, _| text.to_owned()),
		model: Json::Null,
		used_tool_call_ids: Vec::new(),
		refuse_asks: None,
		allow_asks: None,
		approve: None,
	})
}

fn handle_for(turn: Arc<SessionTurn>) -> TurnHandle {
	run_pi_turn(TurnSpec {
		turn,
		on_error: Box::new(str::to_owned),
		on_settle_error: Box::new(|e| e.to_string()),
		on_settle_failure: Box::new(|_, _| {}),
		on_finish: Box::new(|_| Ok(())),
		update_flush_ms: 100,
		format_tool: None,
	})
}

/// Starts a steerable turn for `chat_id` on `live` through `ActiveTurns` + `wake` (matching `start_turn`).
fn start_live(app: &Arc<App>, chat_id: &str, live: &Arc<SessionTurn>, allow_deferred: bool, wake_ids: Option<&HashSet<String>>) -> StartingTurn {
	let guard = begin_turn(app, chat_id, TurnCause::Message).expect("chat idle for start_live");
	prepare_turn_steers(app, chat_id, live, allow_deferred, wake_ids).unwrap();
	guard.attach_handle(handle_for(live.clone()), true);
	hand_off_eligible(app, chat_id, live);
	guard
}

fn steer_for(app: &App, job_id: &str) -> Json {
	let job = app.stores.jobs.get_job(job_id).unwrap();
	build_subagent_steer(&job, &job["result"])
}

/// Each queued marker: (id, waking, deferred, handed to `to`).
fn queued(app: &App, to: Option<&Arc<SessionTurn>>) -> Vec<(String, bool, bool, bool)> {
	let wake = app.jobs.wake.lock();
	wake.queue(CHAT).iter().map(|e| (steer_id(&e.steer).to_owned(), e.waking, e.deferred, to.is_some_and(|a| held_by(&e.handed_to, a)))).collect()
}

fn delivery_status(app: &App, job_id: &str) -> String {
	app.stores.jobs.get_job(job_id).unwrap()["delivery"]["status"].str_or_empty().to_owned()
}

/// A wake turn that saves every steer into the record like the chat handler when it answers
/// `Accepted`, and answers `outcome`. Gives each wake's steers.
fn saving_runner(app: &Arc<App>, outcome: TurnStartOutcome) -> Arc<Mutex<Vec<Vec<Json>>>> {
	let calls = Arc::new(Mutex::new(Vec::new()));
	let seen = calls.clone();
	let weak = Arc::downgrade(app);
	fake_wake_turns(
		app,
		Arc::new(move |chat_id, steers| {
			seen.lock().push(steers.clone());
			let app = weak.upgrade().unwrap();
			let outcome = outcome.clone();
			Box::pin(async move {
				if outcome == TurnStartOutcome::Accepted {
					let mut messages = app.stores.chats.get_chat(&chat_id).unwrap()["messages"].as_arr().unwrap().clone();
					messages.extend(steers);
					write_chat(&app, &chat_id, messages.clone());
					note_steers_durable(&app, &chat_id, &messages);
				}
				outcome
			})
		}),
	);
	calls
}

#[tokio::test]
async fn registration_hands_pending_markers_to_the_live_agent_but_not_probe_handoffs() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	write_chat(&app, CHAT, Vec::new());
	finished_job(&app, "job_a");
	queue_steer(&app, CHAT, json!({ "id": "handoff_1", "role": "custom", "customType": "probe-handoff", "details": { "chatId": CHAT } }));
	let live = agent(&app);
	let first_guard = start_live(&app, CHAT, &live, true, None);
	assert_eq!(queued(&app, Some(&live)), [("handoff_1".into(), false, false, false), ("steer_job_a".into(), false, false, true)]);
	// Calling hand_off_eligible again for the same agent hands nothing twice; a new turn takes it again.
	hand_off_eligible(&app, CHAT, &live);
	assert_eq!(queued(&app, Some(&live)), [("handoff_1".into(), false, false, false), ("steer_job_a".into(), false, false, true)]);
	drop(first_guard);
	let next = agent(&app);
	let _next_guard = start_live(&app, CHAT, &next, true, None);
	assert_eq!(queued(&app, Some(&next)), [("handoff_1".into(), false, false, false), ("steer_job_a".into(), false, false, true)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_marker_that_comes_in_the_moment_a_reply_ends_waits_for_the_wake_turn() {
	let fx = lesson("jobs-reply-ends", None, vec![vec![bash(), text("Sets group things.")], vec![text("The research is in.")]]);
	fx.say("Teach me sets").await;
	let id = fx.approval().await;
	let job = fx.app.stores.jobs.create_job(&gs_store::jobs::CreateJobInit { kind: "research", chat_id: &fx.chat_id, tool_call_id: "c_j1", activity: None, input: None }).unwrap();
	let job_id = job["id"].str_or_empty().to_owned();
	let done = json!({ "status": "done", "result": { "brief": "ok", "sources": [] }, "delivery": { "kind": "result", "status": "pending" } });
	fx.app.stores.jobs.update_job(&job_id, &done).unwrap();
	let marker = steer_for(&fx.app, &job_id);
	let live = live_agent(&fx.app, &fx.chat_id).expect("the turn runs");
	let handed = Arc::new(Mutex::new(None));
	let (app, chat_id, agent, seen) = (fx.app.clone(), fx.chat_id.clone(), Arc::downgrade(&live), handed.clone());
	live.subscribe(Arc::new(move |event| {
		if matches!(event, AgentEvent::MessageEnd(message) if message["stopReason"].as_str() == Some("stop")) {
			queue_steer(&app, &chat_id, marker.clone());
			hand_off_eligible(&app, &chat_id, &agent.upgrade().unwrap());
			*seen.lock() = Some(app.jobs.wake.lock().queue(&chat_id).iter().any(|e| e.handed_to.is_some()));
		}
	}));
	assert!(answer_approval(&fx.app, &fx.chat_id, &id, true, None, None));
	for _ in 0..500 {
		if fx.replies().len() == 2 {
			break;
		}
		clock::sleep(10).await;
	}
	assert_eq!(*handed.lock(), Some(false), "the ended reply takes no marker");
	assert_eq!(fx.replies(), ["Sets group things.", "The research is in."], "one wake turn delivers it");
	assert_eq!(delivery_status(&fx.app, &job_id), "delivered");
}

#[tokio::test]
async fn settlement_acknowledges_delivered_markers_and_returns_stranded_ones() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	write_chat(&app, CHAT, Vec::new());
	finished_job(&app, "job_a");
	finished_job(&app, "job_b");
	let live = agent(&app);
	let guard = start_live(&app, CHAT, &live, true, None);
	drop(guard);
	let delivered = steer_for(&app, "job_a");
	settle_steers(&app, CHAT, &[delivered], true, Some(&live));
	assert_eq!(delivery_status(&app, "job_a"), "delivered");
	assert_eq!(delivery_status(&app, "job_b"), "pending");
	// Stranded in a failed run: back to pending, deferred until a learner run.
	assert_eq!(queued(&app, Some(&live)), [("steer_job_b".into(), false, true, false)]);
}

#[tokio::test]
async fn settlement_of_another_agent_leaves_a_marker_handed_elsewhere() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	write_chat(&app, CHAT, Vec::new());
	finished_job(&app, "job_a");
	let live = agent(&app);
	let _guard = start_live(&app, CHAT, &live, true, None);
	settle_steers(&app, CHAT, &[], false, Some(&agent(&app)));
	assert_eq!(queued(&app, Some(&live)), [("steer_job_a".into(), false, false, true)]);
	settle_steers(&app, CHAT, &[], false, None);
	assert_eq!(queued(&app, Some(&live)), [("steer_job_a".into(), false, false, false)]);
}

#[tokio::test]
async fn a_turn_that_ends_saves_the_learner_steers_it_left_out() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	write_chat(&app, CHAT, Vec::new());
	let message = json!({ "id": "msg_steer", "role": "user", "content": "wait" });
	assert!(!steer_live_chat(&app, CHAT, message.clone(), SentFrom::Window), "no live turn");
	let first = agent(&app);
	let first_guard = start_live(&app, CHAT, &first, true, None);
	assert!(steer_live_chat(&app, CHAT, message.clone(), SentFrom::Window));
	drop(first_guard);
	assert_eq!(app.stores.chats.get_chat(CHAT).unwrap()["messages"], json!([message]));
	assert!(!app.jobs.wake.lock().user_steers.contains_key(CHAT));

	// One the turn saved itself is not saved again.
	let second = agent(&app);
	let second_guard = start_live(&app, CHAT, &second, true, None);
	assert!(steer_live_chat(&app, CHAT, message.clone(), SentFrom::Window));
	drop(second_guard);
	assert_eq!(app.stores.chats.get_chat(CHAT).unwrap()["messages"], json!([message]));
}

#[tokio::test]
async fn learner_steers_that_could_not_be_saved_go_to_the_next_turn() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	// A chat with no file cannot take them.
	let first = agent(&app);
	let first_guard = start_live(&app, CHAT, &first, true, None);
	assert!(steer_live_chat(&app, CHAT, json!({ "id": "msg_steer", "role": "user", "content": "wait" }), SentFrom::Window));
	drop(first_guard);
	let handed = |a: &Arc<SessionTurn>| app.jobs.wake.lock().user_steers[CHAT].iter().map(|e| held_by(&e.handed_to, a)).collect::<Vec<_>>();
	assert_eq!(handed(&first), [false]);

	write_chat(&app, CHAT, Vec::new());
	let second = agent(&app);
	let second_guard = start_live(&app, CHAT, &second, true, None);
	assert_eq!(handed(&second), [true]);
	drop(second_guard);
	assert_eq!(app.stores.chats.get_chat(CHAT).unwrap()["messages"][0]["id"], json!("msg_steer"));
}

#[tokio::test]
async fn discarding_a_chat_drops_its_obligations() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	write_chat(&app, CHAT, Vec::new());
	finished_job(&app, "job_a");
	let live = agent(&app);
	let _guard = start_live(&app, CHAT, &live, true, None);
	steer_live_chat(&app, CHAT, json!({ "id": "msg_steer", "role": "user", "content": "x" }), SentFrom::Window);
	discard_chat_deliveries(&app, CHAT);
	let wake = app.jobs.wake.lock();
	assert!(!wake.queues.contains_key(CHAT) && !wake.user_steers.contains_key(CHAT));
}

#[tokio::test]
async fn a_live_turn_takes_markers_without_a_wake() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	write_chat(&app, CHAT, Vec::new());
	finished_job(&app, "job_a");
	let calls = saving_runner(&app, TurnStartOutcome::Accepted);
	let live = agent(&app);
	let guard = begin_turn(&app, CHAT, TurnCause::Message).unwrap();
	guard.attach_handle(handle_for(live.clone()), true);
	deliver_job_result(&app, steer_for(&app, "job_a"));
	clock::sleep(50).await;
	assert_eq!(queued(&app, Some(&live)), [("steer_job_a".into(), false, false, true)]);
	assert!(calls.lock().is_empty());
	assert!(!app.jobs.wake.lock().pumping.contains(CHAT));
	drop(guard);
}

#[tokio::test]
async fn an_idle_chat_gets_one_wake_turn_carrying_every_marker() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	write_chat(&app, CHAT, Vec::new());
	finished_job(&app, "job_a");
	finished_job(&app, "job_b");
	let calls = saving_runner(&app, TurnStartOutcome::Accepted);
	deliver_job_result(&app, steer_for(&app, "job_a"));
	deliver_job_result(&app, steer_for(&app, "job_b"));
	deliver_job_result(&app, steer_for(&app, "job_b"));
	clock::sleep(GRACE_MS + 300).await;
	let calls = calls.lock().clone();
	assert_eq!(calls.len(), 1);
	let ids: Vec<&str> = calls[0].iter().map(steer_id).collect();
	assert_eq!(ids, ["steer_job_a", "steer_job_b"]);
	assert!(queued(&app, None).is_empty());
	assert_eq!((delivery_status(&app, "job_a"), delivery_status(&app, "job_b")), ("delivered".into(), "delivered".into()));
	assert!(app.stores.jobs.get_job("job_a").unwrap()["deliveredAt"].as_str().is_some(), "deliveredAt recorded on delivery");
	assert!(app.stores.jobs.get_job("job_b").unwrap()["deliveredAt"].as_str().is_some(), "deliveredAt recorded on delivery");
}

#[tokio::test]
async fn a_refused_wake_defers_job_markers_and_drops_handoffs() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	write_chat(&app, CHAT, Vec::new());
	finished_job(&app, "job_a");
	let calls = saving_runner(&app, TurnStartOutcome::Refused("could not start".to_owned()));
	deliver_job_result(&app, steer_for(&app, "job_a"));
	clock::sleep(GRACE_MS + 300).await;
	assert_eq!(calls.lock().len(), 1);
	assert_eq!(queued(&app, None), [("steer_job_a".into(), false, true, false)]);

	deliver_job_result(&app, json!({ "id": "handoff_1", "role": "custom", "customType": "probe-handoff", "details": { "chatId": CHAT } }));
	clock::sleep(GRACE_MS + 300).await;
	assert_eq!(calls.lock().len(), 2, "the deferred job marker waits; the handoff wakes alone");
	assert_eq!(calls.lock()[1].iter().map(steer_id).collect::<Vec<_>>(), ["handoff_1"]);
	assert_eq!(queued(&app, None), [("steer_job_a".into(), false, true, false)]);
	// A learner run frees the deferred marker and takes it.
	let live = agent(&app);
	let _guard = start_live(&app, CHAT, &live, true, None);
	assert_eq!(queued(&app, Some(&live)), [("steer_job_a".into(), false, false, true)]);
}

#[tokio::test]
async fn the_wake_turn_owns_its_cargo_until_settlement() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	write_chat(&app, CHAT, Vec::new());
	finished_job(&app, "job_a");
	let wake_agent = agent(&app);
	let seen = wake_agent.clone();
	let weak = Arc::downgrade(&app);
	// Like the handler: the wake's turn begins, prepares cargo ids, attaches its handle, and starts.
	fake_wake_turns(
		&app,
		Arc::new(move |chat_id, steers| {
			let app = weak.upgrade().unwrap();
			let ids = steers.iter().map(|s| steer_id(s).to_owned()).collect();
			let guard = start_live(&app, &chat_id, &seen, false, Some(&ids));
			guard.mark_started();
			Box::pin(async { TurnStartOutcome::Accepted })
		}),
	);
	deliver_job_result(&app, steer_for(&app, "job_a"));
	clock::sleep(GRACE_MS + 300).await;
	assert_eq!(queued(&app, Some(&wake_agent)), [("steer_job_a".into(), true, false, false)], "waking cargo is never steered into its own run");
	// The run failed before saving it: finishing releases the live agent and the marker waits, deferred.
	finish_turn_logged(&app, CHAT, None);
	settle_steers(&app, CHAT, &[], true, Some(&wake_agent));
	assert_eq!(queued(&app, None), [("steer_job_a".into(), false, true, false)]);
}

#[tokio::test]
async fn aborting_a_running_job_queues_its_notice() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	write_chat(&app, CHAT, Vec::new());
	write_job(&app, "job_a", json!({}));
	assert_eq!(abort_job(&app, "job_a").unwrap(), Ok(()));
	assert!(app.stores.jobs.get_job("job_a").unwrap()["finishedAt"].as_str().is_some(), "finishedAt recorded on abort");
	let wake = app.jobs.wake.lock();
	let entry = &wake.queue(CHAT)[0];
	assert_eq!((steer_id(&entry.steer), entry.steer["customType"].as_str()), ("steer_job_a", Some("subagent-abort")));
	drop(wake);
	assert_eq!(abort_job(&app, "job_a").unwrap(), Err(AbortRefusal::NotRunning));
	assert_eq!(abort_job(&app, "job_none").unwrap(), Err(AbortRefusal::NotFound));
}

#[tokio::test]
async fn an_abort_that_lands_as_the_job_finishes_leaves_the_result_alone() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	write_chat(&app, CHAT, Vec::new());
	write_job(&app, "job_a", json!({}));
	// A cached job needs no lock, so the abort's first read passes and it waits at its update.
	assert!(app.stores.jobs.get_job("job_a").is_some());
	// The abort has checked the job and waits for its lock while the finish writes.
	let held = app.locks.lock(LockKey::AppFile("jobs/job_a.json"));
	let aborting = app.clone();
	let abort = gs_base::tasks::spawn_blocking("test", move || abort_job(&aborting, "job_a").unwrap());
	std::thread::sleep(std::time::Duration::from_millis(100));
	app.stores.jobs.update_job("job_a", &json!({ "status": "done", "result": { "brief": "ok", "sources": [] } })).unwrap();
	drop(held);
	assert_eq!(abort.await.unwrap(), Err(AbortRefusal::NotRunning));
	assert_eq!(app.stores.jobs.get_job("job_a").unwrap()["status"].as_str(), Some("done"));
	assert!(queued(&app, None).is_empty());
}

#[tokio::test]
async fn recovery_reruns_orphans_at_most_every_30_seconds() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	write_chat(&app, CHAT, Vec::new());
	write_job(&app, "job_orphan", json!({}));
	write_job(&app, "job_live", json!({}));
	write_job(&app, "job_lessonless", json!({ "chatId": "chat_gone0000_00000000" }));
	app.jobs.aborts.register_job_abort("job_live", gs_engine::turn::abort::Abort::new());
	let respawned = Arc::new(Mutex::new(Vec::new()));
	let seen = respawned.clone();
	fake_respawn(&app, Arc::new(move |id| seen.lock().push(id)));
	list_all_jobs(&app);
	assert_eq!(*respawned.lock(), ["job_orphan"]);
	assert_eq!(app.stores.jobs.get_job("job_orphan").unwrap()["activity"], json!("recovering: re-running"));
	assert_eq!(app.stores.jobs.get_job("job_lessonless").unwrap()["activity"], json!("researching"));
	app.jobs.wake.lock().last_sweep_at -= SWEEP_THROTTLE_MS;
	list_all_jobs(&app);
	assert_eq!(*respawned.lock(), ["job_orphan", "job_orphan"]);
}

/// A finished demo whose marker still owes its delivery.
fn finished_demo(app: &App, id: &str) {
	write_job(app, id, json!({ "kind": "demo", "status": "done", "activity": "finished", "result": { "title": "T", "html": "<p/>", "tested": true, "notes": "n" }, "delivery": { "kind": "result", "status": "pending" } }));
}

/// The teacher's quiz, the learner's side question around it, and the side reply that sent a
/// demo job.
fn side_question_record() -> Vec<Json> {
	vec![
		json!({ "id": "msg_q", "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "question": "Which?" } }] }),
		json!({ "id": "msg_s", "role": "user", "content": "Can you draw it?", "side": true }),
		json!({ "id": "msg_r", "role": "assistant", "content": [{ "type": "toolCall", "id": "call_job_d", "name": "demo", "arguments": { "title": "T", "brief": "b" } }] }),
		json!({ "id": "msg_a", "role": "toolResult", "toolCallId": "call_job_d", "toolName": "demo", "isError": false }),
	]
}

fn ids_on_disk(app: &App) -> Vec<String> {
	app.stores.chats.get_chat(CHAT).unwrap()["messages"].items().iter().map(|m| m["id"].str_or_empty().to_owned()).collect()
}

#[tokio::test]
async fn a_marker_of_no_job_whose_wake_turn_does_not_start_is_dropped_and_the_chat_looks_again() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	write_chat(&app, CHAT, vec![]);
	let calls = saving_runner(&app, TurnStartOutcome::Refused("could not start".to_owned()));
	let mut events = app.events.subscribe();
	let test = ProblemTest { file: "add.py".to_owned(), command: "python3 test_add.py".to_owned() };
	let passed = TestRun { end: TestEnd::Passed, ms: 10, output: String::new() };
	deliver_job_result(&app, new_test_passed_marker(CHAT, "p1", &test, &passed, None));
	clock::sleep(GRACE_MS + 300).await;
	assert_eq!(calls.lock().len(), 1);
	assert!(queued(&app, None).is_empty(), "nothing keeps a marker of no job for a later try");
	let kinds: Vec<EventKind> = std::iter::from_fn(|| events.try_recv().ok()).map(|e| e.kind).collect();
	assert!(kinds.contains(&EventKind::RecordChanged), "a terminal that waited for the teacher's words gives the line back");
}

#[tokio::test]
async fn a_demo_made_while_a_side_question_holds_the_question_shows_at_once_with_no_turn() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	write_chat(&app, CHAT, side_question_record());
	finished_demo(&app, "job_d");
	let calls = saving_runner(&app, TurnStartOutcome::Accepted);
	let mut events = app.events.subscribe();
	deliver_job_result(&app, steer_for(&app, "job_d"));
	clock::sleep(POLL_MS).await;
	assert_eq!(ids_on_disk(&app), ["msg_q", "msg_s", "msg_r", "msg_a", "steer_job_d"], "stored at once");
	let kinds: Vec<EventKind> = std::iter::from_fn(|| events.try_recv().ok()).map(|e| e.kind).collect();
	assert!(kinds.contains(&EventKind::RecordChanged), "the window reads it again");
	assert!(calls.lock().is_empty() && !is_turn_running(&app, CHAT), "no teacher turn");
	assert_eq!(delivery_status(&app, "job_d"), "delivered");
	assert!(queued(&app, None).is_empty() && !app.jobs.wake.lock().pumping.contains(CHAT));
	// After a reload the demo is there and the same question is still open.
	let reloaded = test_app(&root);
	let record = reloaded.stores.chats.get_chat(CHAT).unwrap();
	assert_eq!(record["messages"].items()[4]["details"]["result"]["html"], json!("<p/>"));
	assert_eq!(dangling_question_of(record["messages"].items()).unwrap().tool_call_id, "q1");
	assert!(open_question_held(record["messages"].items()), "another side question still finds it held");
}

#[tokio::test]
async fn a_demo_waits_for_a_running_side_turn_and_then_shows_with_no_turn() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	write_chat(&app, CHAT, side_question_record());
	finished_demo(&app, "job_d");
	let calls = saving_runner(&app, TurnStartOutcome::Accepted);
	let guard = begin_turn(&app, CHAT, TurnCause::Message).unwrap();
	deliver_job_result(&app, steer_for(&app, "job_d"));
	clock::sleep(POLL_MS + 100).await;
	assert_eq!(ids_on_disk(&app).len(), 4, "nothing is written beside a running turn");
	drop(guard);
	clock::sleep(POLL_MS + 100).await;
	assert_eq!(ids_on_disk(&app).last().map(String::as_str), Some("steer_job_d"));
	assert!(calls.lock().is_empty());
}

#[tokio::test]
async fn a_question_open_with_no_side_question_still_holds_a_demo_for_the_answer() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	let both = json!({ "id": "msg_q", "role": "assistant", "content": [
		{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "question": "Which?" } },
		{ "type": "toolCall", "id": "call_job_d", "name": "demo", "arguments": { "title": "T", "brief": "b" } },
	] });
	write_chat(&app, CHAT, vec![both, side_question_record().remove(3)]);
	finished_demo(&app, "job_d");
	let calls = saving_runner(&app, TurnStartOutcome::Accepted);
	deliver_job_result(&app, steer_for(&app, "job_d"));
	clock::sleep(GRACE_MS + 300).await;
	assert_eq!(ids_on_disk(&app).len(), 2, "the answer must follow its call");
	assert!(calls.lock().is_empty());
	assert_eq!(queued(&app, None), [("steer_job_d".into(), false, false, false)]);
}

#[tokio::test]
async fn a_demo_made_with_no_question_open_rides_one_wake_turn_as_before() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	let mut record = side_question_record();
	record.push(json!({ "id": "msg_ans", "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "isError": false }));
	write_chat(&app, CHAT, record);
	finished_demo(&app, "job_d");
	let calls = saving_runner(&app, TurnStartOutcome::Accepted);
	deliver_job_result(&app, steer_for(&app, "job_d"));
	clock::sleep(GRACE_MS + 300).await;
	let calls = calls.lock().clone();
	assert_eq!(calls.len(), 1);
	assert_eq!(calls[0].iter().map(steer_id).collect::<Vec<_>>(), ["steer_job_d"]);
	assert_eq!(delivery_status(&app, "job_d"), "delivered");
}

#[tokio::test]
async fn a_demo_shows_at_once_and_a_research_brief_wakes_while_question_is_side_held() {
	let root = scratch_dir("jobs");
	let app = test_app(&root);
	write_chat(&app, CHAT, side_question_record());
	write_job(&app, "job_d", json!({ "kind": "demo", "status": "done", "activity": "finished", "result": { "title": "Slider", "html": "<p>x</p>", "notes": "n" }, "delivery": { "kind": "result", "status": "pending" } }));
	finished_job(&app, "job_r");
	let calls = saving_runner(&app, TurnStartOutcome::Accepted);
	deliver_job_result(&app, steer_for(&app, "job_r"));
	deliver_job_result(&app, steer_for(&app, "job_d"));
	clock::sleep(GRACE_MS + POLL_MS + 250).await;
	assert_eq!(ids_on_disk(&app), ["msg_q", "msg_s", "msg_r", "msg_a", "steer_job_d", "steer_job_r"]);
	assert_eq!(calls.lock().len(), 1, "demo flushed first, then research woke once");
	assert_eq!((delivery_status(&app, "job_d"), delivery_status(&app, "job_r")), ("delivered".into(), "delivered".into()));
	assert!(queued(&app, None).is_empty());
	assert_eq!(dangling_question_of(app.stores.chats.get_chat(CHAT).unwrap()["messages"].items()).unwrap().tool_call_id, "q1");
}

/// A chat in no space takes nothing: a finished demo waits and the pump parks instead of polling,
/// then moving the chat into a space shows the waiting demo.
#[tokio::test]
async fn a_demo_waits_while_its_chat_is_in_no_space() {
	let root = scratch_dir("jobs-no-space");
	let app = test_app(&root);
	write_chat(&app, CHAT, side_question_record());
	app.stores.chats.set_chat_space(CHAT, None, &[]).unwrap();
	write_job(&app, "job_d", json!({ "kind": "demo", "status": "done", "activity": "finished", "result": { "title": "Slider", "html": "<p>x</p>", "notes": "n" }, "delivery": { "kind": "result", "status": "pending" } }));
	saving_runner(&app, TurnStartOutcome::ForLearner(IN_NO_SPACE.to_owned()));
	deliver_job_result(&app, steer_for(&app, "job_d"));
	clock::sleep(GRACE_MS + POLL_MS + 250).await;
	assert_eq!(ids_on_disk(&app), ["msg_q", "msg_s", "msg_r", "msg_a"], "a demo was written into a chat in no space");
	assert_ne!(delivery_status(&app, "job_d"), "delivered");
	assert!(!app.jobs.wake.lock().pumping.contains(CHAT), "the pump kept polling a read-only chat");

	let space = app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap();
	crate::spaces::move_chat_to_space(&app, CHAT, space["id"].as_str().unwrap()).await.unwrap();
	clock::sleep(POLL_MS).await;
	let after = ids_on_disk(&app);
	assert_eq!(after.last().map(String::as_str), Some("steer_job_d"), "moving into a space did not show the waiting demo: {after:?}");
	assert_eq!(delivery_status(&app, "job_d"), "delivered");
	assert!(queued(&app, None).is_empty() && !app.jobs.wake.lock().pumping.contains(CHAT));
}

/// Moving a read-only chat into a space while its pump is still in `pumping` on its way to parking
/// records a repump so the exiting pump restarts and delivers the waiting demo instead of stranding
/// it.
#[tokio::test]
async fn resume_while_parking_pump_is_still_in_pumping_restarts_and_delivers() {
	let root = scratch_dir("jobs-repump-race");
	let app = test_app(&root);
	write_chat(&app, CHAT, side_question_record());
	app.stores.chats.set_chat_space(CHAT, None, &[]).unwrap();
	write_job(&app, "job_d", json!({ "kind": "demo", "status": "done", "activity": "finished", "result": { "title": "Slider", "html": "<p>x</p>", "notes": "n" }, "delivery": { "kind": "result", "status": "pending" } }));
	saving_runner(&app, TurnStartOutcome::Accepted);

	// Hold `CHAT` in `pumping` to simulate `run_pump` having seen `read_only` and being about to
	// exit with `parked = true`, while `deliver_job_result` queued the demo.
	app.jobs.wake.lock().pumping.insert(CHAT.to_owned());
	super::wake::queue_steer(&app, CHAT, steer_for(&app, "job_d"));
	// Without a repump request, parking leaves it parked.
	assert!(!super::pump::finish_pump(&app, CHAT, true));

	// Re-enter the window: `move_chat_to_space` -> `resume_moved_chat` -> `pump` arrives while the
	// old pump still holds `CHAT` in `pumping`.
	app.jobs.wake.lock().pumping.insert(CHAT.to_owned());
	let space = app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap();
	crate::spaces::move_chat_to_space(&app, CHAT, space["id"].as_str().unwrap()).await.unwrap();
	assert!(app.jobs.wake.lock().repump.contains(CHAT), "resume_moved_chat did not record a repump while pumping was held");

	assert!(super::pump::finish_pump(&app, CHAT, true), "parking pump did not restart for a pending repump");
	super::pump::pump(&app, CHAT.to_owned());
	clock::sleep(POLL_MS).await;
	let after = ids_on_disk(&app);
	assert_eq!(after.last().map(String::as_str), Some("steer_job_d"), "repump after move did not show the waiting demo: {after:?}");
	assert_eq!(delivery_status(&app, "job_d"), "delivered");
	let wake = app.jobs.wake.lock();
	assert!(wake.queue(CHAT).is_empty() && !wake.pumping.contains(CHAT) && !wake.repump.contains(CHAT));
}

#[tokio::test]
async fn a_finished_pdf_brief_delivers_as_a_side_turn_and_keeps_the_open_quiz() {
	use gs_core::messages::input_events::{ChatInput, TurnInput};
	use gs_runtime::fake::{FakeAgent, FakeStep};

	use crate::app::agent_folder::set_folder_agent;
	use crate::app::agents::use_runtime;
	use crate::turns::chat_handler::handle_chat_input;

	let root = scratch_dir("jobs-pdf-side");
	let app = test_app(&root);
	let agent = FakeAgent::new(vec![
		vec![
			FakeStep::Tool { name: "quiz".to_owned(), args: json!({ "type": "check", "nodeId": "n1", "question": "Second quiz?" }) },
			FakeStep::Text("The study guide on p. 29 uses 24 leading spaces.".to_owned()),
		],
		vec![FakeStep::Text("Got the second PDF brief too.".to_owned())],
	]);
	let rt = agent.runtime();
	set_folder_agent(&app, rt.agent()).unwrap();
	use_runtime(&app, rt);

	write_chat(&app, CHAT, vec![
		json!({ "id": "msg_q", "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "question": "First quiz?" } }] }),
		json!({ "id": "msg_s", "role": "user", "content": "/Users/a/CSE29 Guide.pdf", "side": true }),
		json!({ "id": "msg_r", "role": "assistant", "content": [{ "type": "toolCall", "id": "call_pdf", "name": "pdf", "arguments": { "path": "/Users/a/CSE29 Guide.pdf", "question": "PS5?" } }] }),
		json!({ "id": "msg_a", "role": "toolResult", "toolCallId": "call_pdf", "toolName": "pdf", "isError": false }),
		json!({ "id": "msg_t", "role": "assistant", "content": [{ "type": "text", "text": "Reading the guide." }] }),
	]);
	// A turn runs only in a chat in a space.
	let space = app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap();
	app.stores.chats.set_chat_space(CHAT, space["id"].as_str(), &[]).unwrap();
	write_job(&app, "job_pdf", json!({
		"kind": "pdf",
		"input": { "path": "/Users/a/CSE29 Guide.pdf", "question": "PS5?" },
		"status": "done",
		"activity": "finished",
		"result": { "path": "/Users/a/CSE29 Guide.pdf", "question": "PS5?", "brief": "24 spaces (p. 29)." },
		"delivery": { "kind": "result", "status": "pending" },
	}));

	deliver_job_result(&app, steer_for(&app, "job_pdf"));
	for _ in 0..100 {
		if delivery_status(&app, "job_pdf") == "delivered" && !is_turn_running(&app, CHAT) {
			break;
		}
		clock::sleep(30).await;
	}
	assert_eq!(delivery_status(&app, "job_pdf"), "delivered");
	let record = app.stores.chats.get_chat(CHAT).unwrap();
	let msgs = record["messages"].items();
	assert!(msgs.iter().any(|m| m["id"].as_str() == Some("steer_job_pdf")), "pdf steer landed in transcript");
	assert!(msgs.iter().any(|m| m["role"].as_str() == Some("toolResult") && m["toolName"].as_str() == Some("quiz") && m["isError"].truthy()), "second quiz refused on side wake");
	assert_eq!(dangling_question_of(msgs).unwrap().tool_call_id, "q1", "original quiz stays open");

	// A follow-up side question also picks up a pending brief on disk and delivers it cleanly.
	write_job(&app, "job_pdf_2", json!({
		"kind": "pdf",
		"input": { "path": "/Users/a/PA5 Spec.pdf", "question": "Limits?" },
		"status": "done",
		"activity": "finished",
		"result": { "path": "/Users/a/PA5 Spec.pdf", "question": "Limits?", "brief": "Max 100000 (p. 2)." },
		"delivery": { "kind": "result", "status": "pending" },
	}));
	let reply = handle_chat_input(&app, CHAT, TurnInput::Chat(ChatInput::Side { text: "verdict?".to_owned(), attachments: None }), Some(SentFrom::Window)).await;
	assert_eq!(reply, TurnStartOutcome::Accepted);
	for _ in 0..100 {
		if !is_turn_running(&app, CHAT) {
			break;
		}
		clock::sleep(30).await;
	}
	assert_eq!(delivery_status(&app, "job_pdf_2"), "delivered", "follow-up side turn delivered pending brief");
	let record = app.stores.chats.get_chat(CHAT).unwrap();
	let msgs = record["messages"].items();
	assert!(msgs.iter().any(|m| m["id"].as_str() == Some("steer_job_pdf_2")));
	assert_eq!(dangling_question_of(msgs).unwrap().tool_call_id, "q1", "original quiz still open after side turn");
}

#[tokio::test]
async fn hand_off_skips_unregistered_or_replaced_agent_so_briefs_never_orphan() {
	let root = scratch_dir("jobs-toctou");
	let app = test_app(&root);
	write_chat(&app, CHAT, Vec::new());
	finished_job(&app, "job_a");
	let stale = agent(&app);
	let stale_guard = start_live(&app, CHAT, &stale, true, None);
	drop(stale_guard);
	settle_steers(&app, CHAT, &[], false, Some(&stale));
	// Park a learner steer too so we confirm both queues ignore a stale agent.
	park_steers(&app, CHAT, vec![json!({ "id": "msg_steer", "role": "user", "content": "wait" })]);

	// Simulates pump reading `live_agent` right before settlement ended `stale`.
	hand_off_eligible(&app, CHAT, &stale);
	assert_eq!(queued(&app, Some(&stale)), [("steer_job_a".into(), false, false, false)], "unregistered agent must not take job steer");
	assert!(!held_by(&app.jobs.wake.lock().user_steers[CHAT][0].handed_to, &stale), "unregistered agent must not take learner steer");

	// Replacing with a newer live agent also stops the stale agent from taking steers.
	let newer = agent(&app);
	let newer_guard = begin_turn(&app, CHAT, TurnCause::Message).unwrap();
	newer_guard.attach_handle(handle_for(newer), true);
	hand_off_eligible(&app, CHAT, &stale);
	assert_eq!(queued(&app, Some(&stale)), [("steer_job_a".into(), false, false, false)]);
	drop(newer_guard);

	// Because the brief was never handed to the dead agent, the idle wake delivers it cleanly.
	let calls = saving_runner(&app, TurnStartOutcome::Accepted);
	deliver_job_result(&app, steer_for(&app, "job_a"));
	clock::sleep(GRACE_MS + 300).await;
	assert_eq!(calls.lock().len(), 1);
	assert_eq!(delivery_status(&app, "job_a"), "delivered");
	assert!(queued(&app, None).is_empty());
}
