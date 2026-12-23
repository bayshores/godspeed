//! What godspeed takes up by itself. Lessons whose last stretch never reached the graph are
//! extracted: at start (queued runs do not survive a restart), when the graph is turned back on and
//! when a closed space is reopened. At start, lessons left with new answers also queue their notes.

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
	match app.stores.settings.effective_settings() {
		Ok(settings) if settings["graph"]["enabled"].truthy() => {}
		Ok(_) => return,
		Err(err) => {
			eprintln!("[catch-up] failed: {err}");
			return;
		}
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

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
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
}
