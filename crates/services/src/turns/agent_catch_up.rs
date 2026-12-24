//! What godspeed takes up by itself. Lessons whose last stretch never reached the graph are
//! extracted: at start (queued runs do not survive a restart), when the graph is turned back on and
//! when a closed space is reopened. One whose read failed is read again after a wait. At start,
//! lessons left with new answers also queue their notes.

use std::collections::HashSet;
use std::sync::Arc;

use gs_base::{clock, time};
use gs_core::contracts::chat::extracts_facts;

use super::turn_service::{LEFTOVER_IDLE_MS, extract_when_idle, is_busy, run_extraction, uncovered_tokens};
use crate::App;

/// Extracts what each lesson of an open space has left, or only those of `only_space`: now when it
/// already sits idle, else once it has. `runs.claim` keeps a lesson to one run at a time. A failure
/// is logged: the start, the setting or the space that asked is done either way.
pub(crate) fn catch_up_lessons(app: &Arc<App>, only_space: Option<&str>) {
	if !graph_is_on(app) {
		return;
	}
	let now = clock::now_ms();
	let closed: HashSet<String> = app.stores.spaces.list_spaces().iter().filter(|c| c["closed"].truthy()).filter_map(|c| c["id"].as_str().map(str::to_owned)).collect();
	let chats = only_space.map_or_else(|| app.stores.chats.list_chats(), |id| app.stores.chats.list_space_chats(id));
	for summary in chats {
		let Some(id) = summary["id"].as_str() else { continue };
		let Some(record) = app.stores.chats.get_chat(id) else { continue };
		let space_id = record["spaceId"].as_str().filter(|c| !c.is_empty());
		if !extracts_facts(&record) || space_id.is_some_and(|c| closed.contains(c)) {
			continue;
		}
		let scope = record["spaceId"].as_str();
		// A turn that began while the graph was off asks for no extraction when it ends.
		if is_busy(app, id) {
			extract_when_idle(app, id, scope, LEFTOVER_IDLE_MS);
			continue;
		}
		let uncovered = match uncovered_tokens(app, id, scope) {
			Ok(tokens) => tokens,
			Err(err) => {
				eprintln!("[catch-up] lesson {id} skipped: {err}");
				continue;
			}
		};
		if uncovered == 0.0 {
			continue;
		}
		let idle_for = time::parse_date(record["updatedAt"].str_or_empty()).map(|at| now - at);
		match idle_for {
			Some(idle) if idle < LEFTOVER_IDLE_MS => extract_when_idle(app, id, scope, quiet_left(idle)),
			// NaN compares false in the TS, so an unreadable time extracts now.
			_ => run_extraction(app, id),
		}
	}
}

/// Reads again the lessons whose last read failed and whose wait is over at `now_ms`, each only what
/// it has left. While the graph is off or its space closed, a lesson keeps waiting. So does one with
/// a reply on its way, or one already waiting to sit idle, which is read then. A lesson that is gone
/// or teaches no facts is dropped.
pub(crate) fn retry_failed_reads(app: &Arc<App>, now_ms: i64) {
	let due = app.graph.failed_reads.lock().due(now_ms);
	if due.is_empty() || !graph_is_on(app) {
		return;
	}
	for id in due {
		let Some(record) = app.stores.chats.get_chat(&id).filter(extracts_facts) else {
			app.graph.failed_reads.lock().forget(&id);
			continue;
		};
		let closed = record["spaceId"].as_str().and_then(|space_id| app.stores.spaces.get_space(space_id)).is_some_and(|space| space["closed"].truthy());
		let waits = app.turns.leftover_timers.lock().contains_key(&id);
		if !closed && !waits && !is_busy(app, &id) {
			run_extraction(app, &id);
		}
	}
}

/// Whether the graph is on. Settings that cannot be read are logged and count as off.
fn graph_is_on(app: &App) -> bool {
	match app.stores.settings.effective_settings() {
		Ok(settings) => settings["graph"]["enabled"].truthy(),
		Err(err) => {
			eprintln!("[catch-up] failed: {err}");
			false
		}
	}
}

/// `catch_up_lessons` on a blocking thread: it opens every lesson, and the save that asked for it
/// answers the window first.
pub(crate) fn catch_up_lessons_later(app: &Arc<App>, only_space: Option<&str>) {
	let (app, only_space) = (app.clone(), only_space.map(str::to_owned));
	gs_base::tasks::spawn_blocking("catch-up", move || catch_up_lessons(&app, only_space.as_deref()));
}

/// How much of the quiet time is left for a lesson last used `idle` ms ago. A time in the future
/// (the computer's clock was set back since) counts as just now.
fn quiet_left(idle: i64) -> i64 {
	LEFTOVER_IDLE_MS - idle.max(0)
}

/// At start (the server's, or the app's shown window).
pub fn catch_up(app: &Arc<App>) {
	catch_up_lessons(app, None);
	crate::vault::catch_up(app);
}

#[cfg(test)]
pub(crate) mod tests {
	use gs_core::session::turn_cause::TurnCause;
	use gs_json::json;
	use gs_runtime::fake::{FakeAgent, FakeStep};

	use super::*;
	use crate::app::agents::use_runtime;
	use crate::app::put_settings_section;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::graph::extraction_runs::runs;
	use crate::graph::retries::{FIRST_RETRY_MS, MOST_RETRY_MS};
	use crate::spaces::move_chat_to_space;
	use crate::turns::active_turns::begin_turn;

	/// A lesson, in `space_id` or in none, just taught something the graph has not seen.
	pub(crate) fn taught_lesson(app: &App, space_id: Option<&str>) -> String {
		let id = app.stores.chats.create_chat("t", None, space_id, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let taught = "A limit is the value a function approaches. ".repeat(20);
		let said = json!({ "id": "msg_a", "role": "assistant", "content": [{ "type": "text", "text": taught }], "stopReason": "stop", "timestamp": 1 });
		app.stores.chats.save_messages(&id, &[said]).unwrap();
		id
	}

	/// Whether the lesson is read into the graph once it sits idle.
	pub(crate) fn waits_to_be_read(app: &App, chat_id: &str) -> bool {
		app.turns.leftover_timers.lock().contains_key(chat_id)
	}

	/// Waits until a catch-up that runs beside the test has handed the lesson out.
	pub(crate) async fn handed_out(app: &App, chat_id: &str) {
		let waits = async {
			while !waits_to_be_read(app, chat_id) {
				tokio::task::yield_now().await;
			}
		};
		clock::within(4_000, waits).await.expect("what the lesson taught reaches the graph");
	}

	#[tokio::test]
	async fn a_lesson_with_text_the_graph_has_not_seen_is_handed_out_each_time() {
		let root = scratch_dir("catch-up");
		let app = test_app(&root);
		let id = taught_lesson(&app, None);
		let handed = || {
			app.turns.leftover_timers.lock().clear();
			catch_up_lessons(&app, None);
			waits_to_be_read(&app, &id)
		};
		assert!(handed(), "the start hands the lesson out");
		assert!(handed(), "and so does the next call, in case the first run failed");
	}

	#[tokio::test]
	async fn a_lesson_with_a_reply_on_its_way_is_read_once_it_sits_idle() {
		let root = scratch_dir("catch-up-running");
		let app = test_app(&root);
		let id = app.stores.chats.create_chat("t", None, None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		catch_up_lessons(&app, None);
		assert!(!waits_to_be_read(&app, &id), "nothing was taught yet");
		let _turn = begin_turn(&app, &id, TurnCause::Message).unwrap();
		catch_up_lessons(&app, None);
		assert!(waits_to_be_read(&app, &id), "what this reply teaches would stay unread");
	}

	#[tokio::test]
	async fn a_catch_up_for_one_space_leaves_every_other_lesson() {
		let root = scratch_dir("catch-up-one-space");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let (inside, outside) = (taught_lesson(&app, Some(&space_id)), taught_lesson(&app, None));
		catch_up_lessons(&app, Some(&space_id));
		assert_eq!((waits_to_be_read(&app, &inside), waits_to_be_read(&app, &outside)), (true, false));
	}

	#[test]
	fn a_lesson_never_waits_longer_than_the_quiet_time() {
		assert_eq!(quiet_left(60_000), LEFTOVER_IDLE_MS - 60_000);
		assert_eq!(quiet_left(-24 * 60 * 60_000), LEFTOVER_IDLE_MS, "the clock was set back a day after the lesson");
	}

	#[tokio::test]
	async fn one_corrupt_space_graph_does_not_stop_later_lessons_from_catching_up() {
		let root = scratch_dir("catch-up-corrupt");
		let app = test_app(&root);
		let bad_space = app.stores.spaces.create_space(&json!({ "name": "Bad" })).unwrap()["id"].str_or_empty().to_owned();
		taught_lesson(&app, Some(&bad_space));
		let ok_chat = taught_lesson(&app, None);
		// Corrupt the bad space's graph JSON so reading its uncovered tokens fails.
		let graph_path = app.paths.data.join("spaces").join(&bad_space).join("graph.json");
		std::fs::create_dir_all(graph_path.parent().unwrap()).unwrap();
		gs_base::fsx::write_text_atomic(&graph_path, "{broken json").unwrap();
		catch_up_lessons(&app, None);
		assert!(waits_to_be_read(&app, &ok_chat), "healthy lesson still catches up");
	}

	fn space(app: &App, name: &str) -> String {
		app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].str_or_empty().to_owned()
	}

	fn fails() -> Vec<FakeStep> {
		vec![FakeStep::Fail("The model is down.".to_owned())]
	}

	/// The extractor's turn that submits what a `taught_lesson` taught.
	fn submits() -> Vec<FakeStep> {
		let fact = json!({ "id": "p1", "name": "Limit", "statement": "A limit is the value a function approaches.", "messageId": "msg_a" });
		vec![FakeStep::Tool { name: "submit_findings".to_owned(), args: json!({ "propositions": [fact], "chains": [], "reteaches": [] }) }]
	}

	/// How often the agent was asked to read.
	fn times_asked(agent: &FakeAgent) -> usize {
		agent.sent().iter().filter(|m| m["type"].as_str() == Some("send")).count()
	}

	/// Waits until the agent was asked `times` times in all and the lesson's read is over.
	async fn read_ended(app: &App, agent: &FakeAgent, chat_id: &str, times: usize) {
		let ended = async {
			while times_asked(agent) < times || runs(app).in_flight(chat_id) {
				clock::sleep(5).await;
			}
		};
		clock::within(4_000, ended).await.expect("the read ends");
	}

	/// Whether the minute check at `now_ms` reads the lesson. A read claims its lesson as soon as
	/// its task runs, and these tests have one thread. The stand-in agent can also be done with it
	/// before the next look, so an agent that was asked counts too.
	async fn reads_again(app: &Arc<App>, agent: &FakeAgent, chat_id: &str, now_ms: i64) -> bool {
		let asked = times_asked(agent);
		retry_failed_reads(app, now_ms);
		for _ in 0..10 {
			if runs(app).in_flight(chat_id) || times_asked(agent) > asked {
				return true;
			}
			tokio::task::yield_now().await;
		}
		false
	}

	#[tokio::test]
	async fn a_failed_read_is_made_again_after_a_wait_that_doubles() {
		let root = scratch_dir("reads-retry");
		let app = test_app(&root);
		let space_id = space(&app, "Algebra");
		let id = taught_lesson(&app, Some(&space_id));
		let agent = FakeAgent::new(vec![fails(), fails(), submits()]);
		use_runtime(&app, agent.runtime());
		let mut before = clock::now_ms();
		run_extraction(&app, &id);
		for (times, wait) in [(1, FIRST_RETRY_MS), (2, 2 * FIRST_RETRY_MS)] {
			read_ended(&app, &agent, &id, times).await;
			assert!(uncovered_tokens(&app, &id, Some(&space_id)).unwrap() > 0.0);
			assert!(!reads_again(&app, &agent, &id, before + wait - 1).await, "the wait is not over");
			before = clock::now_ms();
			assert!(reads_again(&app, &agent, &id, before + wait).await, "nothing reads the lesson that failed");
		}
		read_ended(&app, &agent, &id, 3).await;
		assert_eq!(uncovered_tokens(&app, &id, Some(&space_id)), Ok(0.0));
		assert!(!reads_again(&app, &agent, &id, clock::now_ms() + MOST_RETRY_MS).await, "a read that worked is not made again");
	}

	#[tokio::test]
	async fn a_read_that_was_stopped_is_not_made_again() {
		let root = scratch_dir("reads-stopped");
		let app = test_app(&root);
		let id = taught_lesson(&app, None);
		let agent = FakeAgent::new(vec![vec![FakeStep::Silence]]);
		use_runtime(&app, agent.runtime());
		run_extraction(&app, &id);
		let stopped = async {
			while !runs(&app).abort_extraction(&id) {
				clock::sleep(5).await;
			}
		};
		clock::within(4_000, stopped).await.expect("the read starts");
		read_ended(&app, &agent, &id, 0).await;
		assert!(!reads_again(&app, &agent, &id, clock::now_ms() + MOST_RETRY_MS).await);
	}

	#[tokio::test]
	async fn a_failed_read_waits_for_its_space_its_reply_its_quiet_time_and_the_graph() {
		let root = scratch_dir("reads-retry-waits");
		let app = test_app(&root);
		let space_id = space(&app, "Algebra");
		let id = taught_lesson(&app, Some(&space_id));
		let agent = FakeAgent::new(vec![fails(), fails()]);
		use_runtime(&app, agent.runtime());
		run_extraction(&app, &id);
		read_ended(&app, &agent, &id, 1).await;
		let due = clock::now_ms() + FIRST_RETRY_MS;

		app.stores.spaces.update_space(&space_id, &json!({ "closed": true })).unwrap();
		assert!(!reads_again(&app, &agent, &id, due).await, "its space is closed");
		app.stores.spaces.update_space(&space_id, &json!({ "closed": false })).unwrap();
		let turn = begin_turn(&app, &id, TurnCause::Message).unwrap();
		assert!(!reads_again(&app, &agent, &id, due).await, "a reply is on its way");
		drop(turn);
		extract_when_idle(&app, &id, Some(&space_id), LEFTOVER_IDLE_MS);
		assert!(!reads_again(&app, &agent, &id, due).await, "it is read once it sits idle");
		app.turns.leftover_timers.lock().clear();
		assert!(reads_again(&app, &agent, &id, due).await, "nothing holds it back any more");

		read_ended(&app, &agent, &id, 2).await;
		put_settings_section(&app, "graph", &json!({ "enabled": false })).unwrap();
		let due = clock::now_ms() + 2 * FIRST_RETRY_MS;
		assert!(!reads_again(&app, &agent, &id, due).await, "the graph is off");
		assert_eq!(app.graph.failed_reads.lock().due(due), [id], "it goes on waiting");
	}

	#[tokio::test]
	async fn lessons_due_at_once_are_each_read_once_and_a_deleted_one_is_dropped() {
		let root = scratch_dir("reads-retry-several");
		let app = test_app(&root);
		let [first, second, gone] = ["Algebra", "Sets", "Logic"].map(|name| taught_lesson(&app, Some(&space(&app, name))));
		let agent = FakeAgent::new(vec![fails(), fails(), fails(), submits(), submits()]);
		use_runtime(&app, agent.runtime());
		for id in [&first, &second, &gone] {
			run_extraction(&app, id);
		}
		for id in [&first, &second, &gone] {
			read_ended(&app, &agent, id, 3).await;
		}
		app.stores.chats.delete_chat(&gone).unwrap();
		let due = clock::now_ms() + FIRST_RETRY_MS;
		retry_failed_reads(&app, due);
		assert!(reads_again(&app, &agent, &first, due).await);
		for id in [&first, &second] {
			read_ended(&app, &agent, id, 5).await;
		}
		assert_eq!(times_asked(&agent), 5, "a second check in the same minute asks nothing more");
		assert!(app.graph.failed_reads.lock().due(i64::MAX).is_empty());
	}

	#[tokio::test]
	async fn a_moved_lesson_whose_facts_could_not_be_rebuilt_is_read_again() {
		let root = scratch_dir("reads-retry-moved");
		let app = test_app(&root);
		let (from, to) = (space(&app, "Algebra"), space(&app, "Sets"));
		let id = taught_lesson(&app, Some(&from));
		let agent = FakeAgent::new(vec![fails(), submits()]);
		use_runtime(&app, agent.runtime());
		move_chat_to_space(&app, &id, &to).await.unwrap();
		read_ended(&app, &agent, &id, 1).await;
		assert!(reads_again(&app, &agent, &id, clock::now_ms() + FIRST_RETRY_MS).await);
		read_ended(&app, &agent, &id, 2).await;
		assert_eq!(uncovered_tokens(&app, &id, Some(&to)), Ok(0.0), "its facts are in the space it moved to");
	}
}
