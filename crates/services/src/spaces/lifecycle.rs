//! Creating, editing and deleting a space, and moving a lesson between spaces (spaces.ts).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gs_base::clock;
use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_base::tasks::detach;
use gs_base::time;
use gs_core::contracts::chat::{TALK_CHAT_ID, extracts_facts};
use gs_core::graph::graph_deletion::ChatDeleteMode;
use gs_core::spaces::space_record::{fits_into, is_bare, is_unnamed, is_untouched};
use gs_json::{Json, json};

use super::deadline_requests::cancel_space_requests;
use super::space_card::messages_with_space_card;
use super::files::source_id_for;
use super::pipeline::{enqueue_file, resume_space};
use super::{SpaceFailure, SpaceOutcome, fail, no_space};
use crate::App;
use crate::graph::extraction::extraction;
use crate::graph::extraction_runs::{abort_extraction, extraction_statuses};
use crate::graph::graph::delete_chat_from_graph;
use crate::graph::topics::cancel_topic_grouping;
use crate::mocks::mock_runs::cancel_mock_runs;
use crate::turns::agent_catch_up::catch_up_lessons_later;
use crate::turns::chats::{forget_deleted_chat, quiesce_chat_for_rewrite, rewrite_blocker};
use crate::turns::lesson_problems::stays_with_deadline;
use crate::vault::notes_changed;

/// How long a delete waits for the space's file imports to stop.
const IMPORT_WIND_DOWN_MS: i64 = 10_000;

/// `patch` may hold `name`, `description`, `closed`, `signature` (null clears it), `icon`,
/// `color`, `tint` (a free color, `{ hue, chroma, lightness }` in Oklch; null takes it away, and
/// a `color` alone does too), `rules` (the whole list), `addRules` and `removeRules` (changes to
/// the saved one), `replies` (`Replies`) and `fits` (null takes the offer to move its chat away). A
/// closed space that opens again goes on reading the files it left waiting and what its lessons
/// taught that never reached the graph, and is asked for a topic grouping: one it still owes was
/// skipped while it was closed.
pub fn update_space(app: &Arc<App>, id: &str, patch: &Json) -> SpaceOutcome<Json> {
	let Some(before) = app.stores.spaces.get_space(id) else {
		return no_space();
	};
	let was_unnamed = is_unnamed(&before);
	let space = app.stores.spaces.update_space(id, patch).map_err(SpaceFailure::thrown)?;
	// If `plan_init` ran before the new space was named (by teacher or learner), upgrade any
	// space-duplicate chat title to the plan's first distinct topic.
	if was_unnamed && !is_unnamed(&space) {
		for chat in app.stores.chats.list_space_chats(id) {
			if let Some(chat_id) = chat["id"].as_str()
				&& crate::turns::turn_work::sync_chat_title_from_plan(app, chat_id)
			{
				app.events.emit(EventKind::RecordChanged, json!({ "chatId": chat_id }));
			}
		}
	}
	if before["closed"].truthy() && !space["closed"].truthy() {
		resume_space(app, &space);
		catch_up_lessons_later(app, Some(id));
	}
	if before["closed"].truthy() != space["closed"].truthy() {
		// Notes that wait are told only while their space is open.
		notes_changed(app);
	}
	Ok(space)
}

/// Deletes a space with its lessons, copied files and graph; the ids of the lessons removed.
/// Refused while any of its lessons has a turn or job running; extractions are aborted and waited
/// out. A linked folder on the learner's computer is untouched.
pub async fn delete_space(app: &Arc<App>, id: &str) -> SpaceOutcome<Vec<String>> {
	// On its own task: a request whose client goes away is dropped at its next await, and once the
	// waits have aborted the space's work the delete must still finish.
	let (app, id) = (app.clone(), id.to_owned());
	let run = async move {
		let mut stopped = HashSet::new();
		let deleted = run_delete_space(&app, &id, &mut stopped).await;
		if deleted.is_err() {
			// The space stays, and the reading of its lessons and files was stopped for the delete.
			catch_up_lessons_later(&app, Some(&id));
			for file_id in &stopped {
				enqueue_file(&app, &id, file_id);
			}
		}
		deleted
	};
	gs_base::tasks::spawn("space", run).await.unwrap_or_else(|err| Err(SpaceFailure::thrown(err.to_string())))
}

/// `stopped` is given the ids of the files whose reading it ended.
async fn run_delete_space(app: &Arc<App>, id: &str, stopped: &mut HashSet<String>) -> SpaceOutcome<Vec<String>> {
	let Some(record) = app.stores.spaces.get_space(id) else { return no_space() };
	for lesson in app.stores.chats.list_space_chats(id) {
		if let Some(blocker) = quiesce_chat_for_rewrite(app, lesson["id"].str_or_empty()).await {
			return fail(blocker.code, format!("{}: {}", lesson["title"].str_or_empty(), blocker.error));
		}
	}
	// The space's file imports: abort and wait them out. Aborted again on every pass, since the
	// queue can start the next file during the wait.
	let file_ids: HashMap<String, &str> = record["files"].items().iter().map(|f| f["id"].str_or_empty()).map(|file_id| (source_id_for(id, file_id), file_id)).collect();
	let deadline = clock::now_ms() + IMPORT_WIND_DOWN_MS;
	while extraction_statuses(app).iter().any(|run| run["chatId"].as_str().is_some_and(|c| file_ids.contains_key(c))) {
		for (source_id, file_id) in &file_ids {
			if abort_extraction(app, source_id) {
				stopped.insert((*file_id).to_owned());
			}
		}
		if clock::now_ms() > deadline {
			return fail("extraction_winding_down", "The space's file imports are still stopping. Try again in a moment.");
		}
		clock::sleep(50).await;
	}
	let lesson_ids = {
		// Under the space lock, a stopped grouping run ends (its activity event) after the space
		// is gone, as it does after the TS sync block.
		let _guard = app.locks.lock(LockKey::Space(id));
		// Lessons may have started a turn, or been created in or moved out of the space, during the
		// waits above: read them again and hold each one's lock (a turn begins under it, a move
		// runs under it) through the removal. Taken in id order, as the lock order asks.
		let mut current = app.stores.chats.list_space_chats(id);
		let mut lock_order: Vec<&str> = current.iter().map(|lesson| lesson["id"].str_or_empty()).collect();
		lock_order.sort_unstable();
		let _lessons: Vec<_> = lock_order.into_iter().map(|lesson_id| app.locks.lock(LockKey::Chat(lesson_id))).collect();
		current.retain(|lesson| app.stores.chats.get_chat(lesson["id"].str_or_empty()).is_some_and(|now| now["spaceId"].as_str() == Some(id)));
		for lesson in &current {
			let lesson_id = lesson["id"].str_or_empty();
			if let Some(busy) = rewrite_blocker(app, lesson_id) {
				return fail(busy.code, format!("{}: {}", lesson["title"].str_or_empty(), busy.error));
			}
		}
		app.spaces.cancelled.lock().insert(id.to_owned());
		// The space before its lessons: when its folder can't go, it stays with all its lessons
		// and its files are read as before.
		if let Err(err) = app.stores.spaces.set_space_aside(id) {
			app.spaces.cancelled.lock().remove(id);
			eprintln!("[spaces] {id}: could not delete it: {err}");
			return Err(SpaceFailure::thrown("Couldn't delete this space. If a file of it is open in another program, close it and try again."));
		}
		// Only once the space is gone, so a delete that failed leaves its running work alone.
		cancel_topic_grouping(app, id);
		cancel_mock_runs(app, id);
		cancel_space_requests(app, id);
		finish_space_delete(app, id)
	};
	forget_space(app, id);
	Ok(lesson_ids)
}

/// Ends the delete of a space set aside: its lessons go, then its folder. The folder is the mark
/// `finish_space_deletes` goes by, so it stays while a lesson of the space could not be removed, or
/// a lesson file could not be read and so may be one of its own. The learner sees nothing of it: it
/// only takes room on the disk, and each start tries again. Returns the ids of the lessons removed.
fn finish_space_delete(app: &App, id: &str) -> Vec<String> {
	let mut removed = Vec::new();
	for lesson in app.stores.chats.list_space_chats(id) {
		let lesson_id = lesson["id"].str_or_empty();
		match app.stores.chats.delete_chat(lesson_id) {
			Ok(true) => {
				forget_deleted_chat(app, lesson_id);
				removed.push(lesson_id.to_owned());
			}
			Ok(false) => {}
			Err(err) => eprintln!("[spaces] {id}: could not delete its lesson {lesson_id}: {err}"),
		}
	}
	if !app.stores.chats.space_may_hold_chats(id) {
		app.stores.spaces.remove_set_aside(id);
	}
	removed
}

/// Finishes the space deletes the app was closed in the middle of. Runs at start, before anything
/// reads the lessons: one of a deleted space would be listed, and its text sent to the agent again.
pub fn finish_space_deletes(app: &App) {
	for id in app.stores.spaces.unfinished_deletes() {
		finish_space_delete(app, &id);
	}
}

/// Drops what the services keep in memory of a space whose folder is gone.
fn forget_space(app: &Arc<App>, id: &str) {
	app.stores.graphs.forget_graph_store(id);
	app.search.forget_space_search(id);
	app.spaces.folder_scans.lock().remove(id);
	app.spaces.seen_files.lock().remove(id);
	app.spaces.file_links.lock().remove(id);
	super::folder_watch::sync_folder_watchers(app);
}

/// A new space with no name yet, as the "+" key makes it. Its space card asks the teacher to
/// name it.
pub fn add_new_space(app: &App) -> SpaceOutcome<Json> {
	app.stores.spaces.create_space(&json!({ "unnamed": true })).map_err(SpaceFailure::thrown)
}

/// A new unnamed space with what `first` puts in it, its first chat, made as one:
/// `drop_untouched_spaces` waits, so the space is never removed before its chat is saved. `first`
/// removes no space: the gate it runs under is not taken twice.
pub(crate) fn new_space_with<T>(app: &App, first: impl FnOnce(&Json) -> T) -> SpaceOutcome<T> {
	let _made = app.spaces.new_spaces.lock();
	let space = add_new_space(app)?;
	Ok(first(&space))
}

/// Whether `record` is a new space left as it was made: no name, and nothing in it.
fn is_left_as_made(app: &App, record: &Json) -> bool {
	holds_nothing(app, record, is_untouched)
}

/// Whether the learner loses nothing with the space: its record is as `empty` says, and it holds
/// no chat, no mock and no fact, which stay in the graph after the chat they came from is deleted.
/// Everything the space's folder keeps for the learner is counted here, and so is all that cannot
/// be read, as a space that holds nothing is removed without asking.
fn holds_nothing(app: &App, record: &Json, empty: fn(&Json) -> bool) -> bool {
	let id = record["id"].str_or_empty();
	empty(record) && !app.stores.chats.space_may_hold_chats(id) && !app.stores.mocks.holds_any(id) && !app.stores.graphs.holds_facts(id)
}

/// The ids of the new spaces left as they were made. The window removes them when it moves on,
/// so they are not offered where a learner picks a space to use later.
pub fn untouched_space_ids(app: &App) -> Vec<String> {
	app.stores.spaces.list_space_records().iter().filter(|record| is_left_as_made(app, record)).map(|record| record["id"].str_or_empty().to_owned()).collect()
}

/// Removes each new space left as it was made, but those in `keep`: the one the window shows, and
/// each with files still on their way into it. It waits for a new space being made with its first
/// chat or for a move (`new_spaces`), and a chat is created under the space's lock, so a space is
/// never removed with a chat just born in it. Returns the ids of the spaces removed.
pub fn drop_untouched_spaces(app: &Arc<App>, keep: &[String]) -> Result<Vec<String>, String> {
	let _made = app.spaces.new_spaces.lock();
	let mut removed = Vec::new();
	for id in untouched_space_ids(app) {
		if !keep.contains(&id) && remove_if_empty(app, &id, is_untouched)? {
			removed.push(id);
		}
	}
	Ok(removed)
}

/// Removes the space `id` when it still holds nothing (`holds_nothing`), and says whether it did.
/// Under the space's lock, which a chat is created under and a move runs under.
fn remove_if_empty(app: &Arc<App>, id: &str, empty: fn(&Json) -> bool) -> Result<bool, String> {
	let _space = app.locks.lock(LockKey::Space(id));
	let still = app.stores.spaces.get_space(id).is_some_and(|now| holds_nothing(app, &now, empty));
	if !still {
		return Ok(false);
	}
	cancel_topic_grouping(app, id);
	let removed = app.stores.spaces.delete_space(id)?;
	if removed {
		forget_space(app, id);
	}
	Ok(removed)
}

fn space_of(lesson: &Json) -> Option<&str> {
	lesson["spaceId"].as_str().filter(|c| !c.is_empty())
}

/// Moves a lesson into a space (every chat is in one; a chat in none, an unsorted one, is moved
/// into one to go on): its facts leave the old graph (a fact another lesson or file also produced
/// stays there) and are rebuilt in the new one by extraction over the whole lesson. The lesson's
/// space card follows, and its next turn opens a new session, which reads that card.
pub async fn move_chat_to_space(app: &Arc<App>, chat_id: &str, target: &str) -> SpaceOutcome<()> {
	// On its own task, like a space delete: once the wind-down has aborted the lesson's extraction,
	// the move finishes even if its request goes away.
	let (app, chat_id, target) = (app.clone(), chat_id.to_owned(), target.to_owned());
	gs_base::tasks::spawn("space", async move { run_move(&app, &chat_id, Some(&target)).await.map(drop) }).await.unwrap_or_else(|err| Err(SpaceFailure::thrown(err.to_string())))
}

/// Moves a lesson into a new space nobody has named, and returns that space. The space is made
/// with the move, as `new_space_with` makes one with its chat, and only once the move can run.
pub async fn move_chat_to_new_space(app: &Arc<App>, chat_id: &str) -> SpaceOutcome<Json> {
	let (app, chat_id) = (app.clone(), chat_id.to_owned());
	gs_base::tasks::spawn("space", async move { run_move(&app, &chat_id, None).await }).await.unwrap_or_else(|err| Err(SpaceFailure::thrown(err.to_string())))
}

/// Where a chat went when it moved to the space its new space fits.
#[derive(Debug)]
pub struct MovedToFit {
	/// The space it is in now.
	pub to: String,
	/// The new space it left, when that held nothing else and was removed.
	pub removed: Option<String>,
}

/// Moves a chat into the space the teacher said its new space fits (`fits`, set when the space
/// was named), as `move_chat_to_space` moves one. The new space is removed when the chat leaves
/// it holding nothing but what its naming gave it (`is_bare`), and otherwise no longer says where
/// it fits.
pub async fn move_chat_to_fitting_space(app: &Arc<App>, chat_id: &str) -> SpaceOutcome<MovedToFit> {
	let (app, chat_id) = (app.clone(), chat_id.to_owned());
	gs_base::tasks::spawn("space", async move { run_move_to_fit(&app, &chat_id).await }).await.unwrap_or_else(|err| Err(SpaceFailure::thrown(err.to_string())))
}

/// The space a chat is offered a move to: the open one the teacher said its new space fits. None
/// for a lesson `run_move` would refuse.
pub fn fitting_space(app: &App, chat_id: &str) -> Option<Json> {
	let chat = app.stores.chats.get_chat(chat_id).filter(|chat| !stays_with_deadline(app, chat))?;
	let from = space_of(&chat).and_then(|id| app.stores.spaces.get_space(id))?;
	from["fits"].as_str().and_then(|id| app.stores.spaces.get_space(id)).filter(|target| fits_into(target, &from))
}

async fn run_move_to_fit(app: &Arc<App>, chat_id: &str) -> SpaceOutcome<MovedToFit> {
	let Some(chat) = app.stores.chats.get_chat(chat_id) else { return fail("not_found", "No such lesson") };
	let Some(from) = space_of(&chat).and_then(|id| app.stores.spaces.get_space(id)) else { return no_space() };
	if from.get("fits").is_none() {
		return fail("no_offer", "No space was offered for this chat.");
	}
	if stays_with_deadline(app, &chat) {
		return homework_stays();
	}
	let Some(target) = fitting_space(app, chat_id) else { return fail("space_not_found", "That space was closed or deleted.") };
	let (from_id, to) = (from["id"].str_or_empty(), target["id"].str_or_empty().to_owned());
	run_move(app, chat_id, Some(&to)).await?;
	// The chat has moved: what goes wrong from here is logged, never said as a move that failed.
	let removed = remove_if_empty(app, from_id, is_bare).unwrap_or_else(|err| {
		eprintln!("[spaces] {from_id}: could not remove the new space that {chat_id} left: {err}");
		false
	});
	if !removed
		&& app.stores.spaces.get_space(from_id).is_some()
		&& let Err(failure) = update_space(app, from_id, &json!({ "fits": null }))
	{
		eprintln!("[spaces] {from_id}: could not take away the offer {chat_id} took: {}", failure.error);
	}
	Ok(MovedToFit { to, removed: removed.then(|| from_id.to_owned()) })
}

/// What a move did, for the work that follows it outside the locks.
struct Moved {
	space: Json,
	was_unsorted: bool,
	rebuild_facts: bool,
	/// Whether the lesson's record was saved, once its facts had left the old graph.
	saved: Result<(), String>,
}

fn homework_stays<T>() -> SpaceOutcome<T> {
	fail("homework_stays", "This lesson works on a deadline of its space, so it stays there.")
}

/// The move into `target`, or with none into a new space made for it. Returns the space.
async fn run_move(app: &Arc<App>, chat_id: &str, target: Option<&str>) -> SpaceOutcome<Json> {
	if chat_id == TALK_CHAT_ID {
		return fail("talk_kept", "The archived Talk chat cannot be moved");
	}
	let Some(record) = app.stores.chats.get_chat(chat_id) else { return fail("not_found", "No such lesson") };
	if let Some(target) = target {
		let Some(space) = app.stores.spaces.get_space(target) else { return fail("space_not_found", "No such space") };
		if space_of(&record) == Some(target) {
			return Ok(space);
		}
	}
	if stays_with_deadline(app, &record) {
		return homework_stays();
	}
	if let Some(blocker) = quiesce_chat_for_rewrite(app, chat_id).await {
		return fail(blocker.code, blocker.error);
	}
	let moved = match target {
		Some(target) => move_under_locks(app, chat_id, target)?,
		None => {
			let _made = app.spaces.new_spaces.lock();
			let made = add_new_space(app)?;
			let id = made["id"].str_or_empty();
			let moved = move_under_locks(app, chat_id, id);
			// A move that failed leaves no empty space behind for the window to show.
			if !moved.as_ref().is_ok_and(|moved| moved.saved.is_ok())
				&& let Err(err) = remove_if_empty(app, id, is_untouched)
			{
				eprintln!("[spaces] {id}: could not remove the new space {chat_id} did not move into: {err}");
			}
			moved?
		}
	};
	if moved.was_unsorted && moved.saved.is_ok() {
		crate::jobs::resume_moved_chat(app, chat_id);
	}
	// Also after a failed save: the facts have left the old graph, and the lesson still needs them.
	if moved.rebuild_facts {
		let (app, chat_id) = (app.clone(), chat_id.to_owned());
		detach("spaces", async move {
			if let Err(err) = extraction(&app).run_extraction(&chat_id).await {
				eprintln!("[spaces] rebuild after move skipped for {chat_id}: {err}");
			}
		});
	}
	moved.saved.map_err(SpaceFailure::thrown)?;
	Ok(moved.space)
}

/// The move itself, once the lesson's work has wound down. Space, then lesson, as the lock order
/// asks. The target's lock keeps its delete from running until the lesson is in it (the delete then
/// sees it); the lesson's lock keeps a turn from starting (or saving into the record) during the
/// move. Both records are read again: the space may have been deleted, or another move finished,
/// during the wind-down.
fn move_under_locks(app: &Arc<App>, chat_id: &str, target: &str) -> SpaceOutcome<Moved> {
	let _space = app.locks.lock(LockKey::Space(target));
	let _lesson = app.locks.lock(LockKey::Chat(chat_id));
	let Some(space) = app.stores.spaces.get_space(target) else { return fail("space_not_found", "No such space") };
	if let Some(blocker) = rewrite_blocker(app, chat_id) {
		return fail(blocker.code, blocker.error);
	}
	let Some(record) = app.stores.chats.get_chat(chat_id) else { return fail("not_found", "No such lesson") };
	let from = space_of(&record);
	if from == Some(target) {
		return Ok(Moved { space, was_unsorted: false, rebuild_facts: false, saved: Ok(()) });
	}
	// The new card is made before anything changes: a target whose graph cannot be read refuses the
	// move, and the lesson stays whole where it is.
	let messages = messages_with_space_card(app, &record, &space).map_err(SpaceFailure::thrown)?;
	// The facts go first: a lesson whose facts are gone is read again at the next start, while facts
	// left behind in the old graph would stay there for good.
	delete_chat_from_graph(app, from, chat_id, ChatDeleteMode::DeleteNodes).map_err(SpaceFailure::thrown)?;
	// A session that goes on reads only what came after the last message it saw, so it would never
	// read the new card.
	let with_space = [("messages", Json::from(messages)), ("updatedAt", Json::from(time::iso_now())), ("agentSession", Json::Null)];
	let saved = app.stores.chats.set_chat_space(chat_id, Some(target), &with_space).map(drop);
	// Settings only for a chat that extracts facts, as in Node: a read can save an old file anew.
	let rebuild_facts = extracts_facts(&record) && app.stores.settings.effective_settings().is_ok_and(|s| s["graph"]["enabled"].truthy());
	Ok(Moved { space, was_unsorted: from.is_none(), rebuild_facts, saved })
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::graph::topics::{schedule_topic_grouping, topic_grouping_pending};
	use crate::mocks::mock_runs::{is_running, mock_run_key, start_run};
	use gs_core::session::turn_cause::TurnCause;
	use gs_store::jobs::CreateJobInit;
	use crate::turns::active_turns::begin_turn;
	use crate::turns::agent_catch_up::catch_up_lessons;
	use crate::turns::agent_catch_up::tests::{handed_out, taught_lesson, waits_to_be_read};

	#[test]
	fn a_turn_that_starts_while_a_move_waits_refuses_the_move() {
		let root = scratch_dir("move-turn");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&gs_json::json!({ "name": "Algebra" })).unwrap()["id"].as_str().unwrap().to_owned();
		let chat_id = app.stores.chats.create_chat("Sets", None, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		// The learner's message is being written ahead of its turn.
		let writing = app.locks.lock(LockKey::Chat(&chat_id));
		let (moving, lesson, target) = (app.clone(), chat_id.clone(), space_id.clone());
		let moved = std::thread::spawn(move || {
			let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
			runtime.block_on(move_chat_to_space(&moving, &lesson, &target)).map_err(|failure| failure.code)
		});
		std::thread::sleep(std::time::Duration::from_millis(100));
		let _turn = begin_turn(&app, &chat_id, TurnCause::First).unwrap();
		drop(writing);
		assert_eq!(moved.join().unwrap(), Err("turn_in_flight".to_owned()));
		assert!(app.stores.chats.get_chat(&chat_id).unwrap()["spaceId"].is_null());
	}

	#[test]
	fn a_move_into_a_space_deleted_while_it_waits_is_refused() {
		let root = scratch_dir("move-deleted");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&gs_json::json!({ "name": "Algebra" })).unwrap()["id"].as_str().unwrap().to_owned();
		let chat_id = app.stores.chats.create_chat("Sets", None, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		// The space's delete holds it while the move arrives.
		let deleting = app.locks.lock(LockKey::Space(&space_id));
		let (moving, lesson, target) = (app.clone(), chat_id.clone(), space_id.clone());
		let moved = std::thread::spawn(move || {
			let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
			runtime.block_on(move_chat_to_space(&moving, &lesson, &target)).map_err(|failure| failure.code)
		});
		std::thread::sleep(std::time::Duration::from_millis(100));
		app.stores.spaces.delete_space(&space_id).unwrap();
		drop(deleting);
		assert_eq!(moved.join().unwrap(), Err("space_not_found".to_owned()));
		assert!(app.stores.chats.get_chat(&chat_id).unwrap()["spaceId"].is_null());
		assert!(!app.paths.spaces.join(&space_id).exists());
	}

	#[tokio::test]
	async fn an_unsorted_chat_moves_into_a_space_and_between_spaces_with_its_space_card() {
		let root = scratch_dir("move-talk");
		let app = test_app(&root);
		let space = |name: &str| app.stores.spaces.create_space(&gs_json::json!({ "name": name })).unwrap()["id"].as_str().unwrap().to_owned();
		let (algebra, sets) = (space("Algebra"), space("Sets"));
		let talk = app.stores.chats.create_chat("Quick check", Some("talk"), None, None, &[]).unwrap();
		let talk_id = talk["id"].as_str().unwrap().to_owned();
		let cards = |app: &App| {
			let record = app.stores.chats.get_chat(&talk_id).unwrap();
			let cards: Vec<String> = record["messages"].items().iter().filter(|m| m["customType"].as_str() == Some("space-context")).map(gs_json::stringify).collect();
			(record["spaceId"].as_str().map(str::to_owned), cards)
		};

		move_chat_to_space(&app, &talk_id, &algebra).await.unwrap();
		let (space_id, first) = cards(&app);
		assert_eq!(space_id.as_deref(), Some(algebra.as_str()));
		assert_eq!(first.len(), 1, "moving into a space adds its space card");
		assert!(first[0].contains("Algebra"));

		move_chat_to_space(&app, &talk_id, &sets).await.unwrap();
		let (space_id, second) = cards(&app);
		assert_eq!(space_id.as_deref(), Some(sets.as_str()));
		assert_eq!(second.len(), 1, "the card is swapped, never added twice");
		assert!(second[0].contains("Sets"));

		assert_eq!(move_chat_to_space(&app, &talk_id, "spc_gone").await.unwrap_err().code, "space_not_found");
		// Archived chat_talk is never moved.
		let err = move_chat_to_space(&app, TALK_CHAT_ID, &algebra).await.unwrap_err();
		assert_eq!(err.code, "talk_kept");
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_space_delete_that_fails_keeps_its_lessons_and_goes_on_reading_its_files() {
		use crate::app::test_support::set_writable;

		let root = scratch_dir("delete-fails");
		let app = test_app(&root);
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let chat_id = taught_lesson(&app, Some(&id));
		let mock = mock_run_key(&id, "mock_1");
		assert!(start_run(&app, &id, &mock, |_| std::future::pending()));
		schedule_topic_grouping(&app, &id);
		let work_goes_on = || (is_running(&app, &mock), topic_grouping_pending(&app, &id));
		set_writable(&app.paths.spaces, false);
		let failed = delete_space(&app, &id).await;
		set_writable(&app.paths.spaces, true);
		assert!(failed.is_err());
		assert_eq!(work_goes_on(), (true, true), "its mock and its topics are never finished");
		handed_out(&app, &chat_id).await;
		assert!(app.stores.chats.get_chat(&chat_id).is_some(), "the lesson went though the space stayed");
		assert!(app.stores.spaces.get_space(&id).is_some());
		assert!(!app.spaces.cancelled.lock().contains(&id), "the space's files are skipped until the next start");

		assert_eq!(delete_space(&app, &id).await.unwrap(), vec![chat_id.clone()]);
		assert!(app.stores.chats.get_chat(&chat_id).is_none() && app.stores.spaces.get_space(&id).is_none());
		assert_eq!(work_goes_on(), (false, false));
	}

	#[test]
	fn a_space_delete_cut_short_ends_at_the_next_start_with_its_lessons() {
		let root = scratch_dir("delete-cut-short");
		let app = test_app(&root);
		let space_with_chat = |name: &str| {
			let id = app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].str_or_empty().to_owned();
			let chat_id = app.stores.chats.create_chat("Sets", None, Some(&id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
			(id, chat_id)
		};
		let (deleted, its_chat) = space_with_chat("Algebra");
		let (kept, other_chat) = space_with_chat("Botany");
		app.stores.jobs.create_job(&CreateJobInit { kind: "pdf", chat_id: &its_chat, tool_call_id: "c1", activity: None, input: None }).unwrap();
		// The app ended right after the first step of the delete.
		app.stores.spaces.set_space_aside(&deleted).unwrap();
		// A space put back from a backup beside the folder its old delete left.
		let left = app.paths.spaces.join(format!("deleted-{kept}"));
		std::fs::create_dir_all(&left).unwrap();

		finish_space_deletes(&app);
		assert!(app.stores.chats.get_chat(&its_chat).is_none(), "a lesson of a deleted space stayed");
		assert!(app.stores.jobs.list_jobs(&its_chat).is_empty());
		assert!(!app.paths.spaces.join(format!("deleted-{deleted}")).exists());
		assert!(app.stores.chats.get_chat(&other_chat).is_some() && app.stores.spaces.get_space(&kept).is_some(), "a space that is there lost its lesson");
		assert!(!left.exists());
	}

	#[cfg(unix)]
	#[test]
	fn a_deleted_space_keeps_its_mark_until_every_lesson_is_gone() {
		use crate::app::test_support::set_writable;

		let root = scratch_dir("delete-lesson-stays");
		let app = test_app(&root);
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let chat_id = app.stores.chats.create_chat("Sets", None, Some(&id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		app.stores.spaces.set_space_aside(&id).unwrap();
		set_writable(&app.paths.chats, false);
		finish_space_deletes(&app);
		set_writable(&app.paths.chats, true);
		assert!(app.stores.chats.get_chat(&chat_id).is_some());
		assert_eq!(app.stores.spaces.unfinished_deletes(), [id], "the lesson that stayed is never tried again");

		finish_space_deletes(&app);
		assert!(app.stores.chats.get_chat(&chat_id).is_none() && app.stores.spaces.unfinished_deletes().is_empty());
	}

	#[test]
	fn a_deleted_space_keeps_its_mark_while_a_lesson_file_cannot_be_read() {
		let root = scratch_dir("delete-lesson-unreadable");
		let app = test_app(&root);
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let chat_id = app.stores.chats.create_chat("Sets", None, Some(&id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		app.stores.spaces.set_space_aside(&id).unwrap();
		// A folder in the file's place reads as an error on every system.
		let (lesson, away) = (app.paths.chats.join(format!("{chat_id}.json")), root.join("lesson.json"));
		std::fs::rename(&lesson, &away).unwrap();
		std::fs::create_dir(&lesson).unwrap();
		finish_space_deletes(&app);
		assert_eq!(app.stores.spaces.unfinished_deletes(), [id], "nothing says the lesson is of a deleted space any more");

		std::fs::remove_dir(&lesson).unwrap();
		std::fs::rename(&away, &lesson).unwrap();
		finish_space_deletes(&app);
		assert!(app.stores.chats.get_chat(&chat_id).is_none() && app.stores.spaces.unfinished_deletes().is_empty());
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_move_that_cannot_be_saved_reads_the_lesson_s_facts_again_where_it_stays() {
		use crate::app::agents::use_runtime;
		use crate::app::test_support::set_writable;
		use gs_core::graph::coverage::message_fingerprint;
		use gs_runtime::fake::FakeAgent;
		use gs_store::graph::Ledger;

		let root = scratch_dir("move-unsaved");
		let app = test_app(&root);
		let agent = FakeAgent::default();
		use_runtime(&app, agent.runtime());
		let space = |name: &str| app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].str_or_empty().to_owned();
		let (algebra, sets) = (space("Algebra"), space("Sets"));
		let chat_id = app.stores.chats.create_chat("Sets", None, Some(&algebra), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let reply = json!({ "id": "m1", "role": "assistant", "content": [{ "type": "text", "text": "A set holds each thing once." }] });
		app.stores.chats.save_messages(&chat_id, std::slice::from_ref(&reply)).unwrap();
		let read = json!({ "chatId": chat_id, "fp": message_fingerprint(&reply, None), "tokens": 7, "foldedAt": "2030-01-01T00:00:00.000Z" });
		app.stores.graphs.append(Some(&algebra), Ledger::Coverage, &read).unwrap();
		let spaces = app.stores.spaces.list_spaces().len();

		for target in [Some(sets.as_str()), None] {
			let before = agent.sent().len();
			set_writable(&app.paths.chats, false);
			let failed = match target {
				Some(target) => move_chat_to_space(&app, &chat_id, target).await.is_err(),
				None => move_chat_to_new_space(&app, &chat_id).await.is_err(),
			};
			set_writable(&app.paths.chats, true);
			assert!(failed);
			assert_eq!(app.stores.chats.get_chat(&chat_id).unwrap()["spaceId"].as_str(), Some(algebra.as_str()));
			assert_eq!(app.stores.spaces.list_spaces().len(), spaces, "a move that failed left a new space");
			let asked = async {
				while !agent.sent()[before..].iter().any(|m| gs_json::stringify(m).contains("A set holds each thing once.")) {
					clock::sleep(10).await;
				}
			};
			tokio::select! {
				() = asked => {}
				() = clock::sleep(10_000) => panic!("the lesson's facts left its space and nothing reads it again"),
			}
			while !extraction_statuses(&app).is_empty() {
				clock::sleep(10).await;
			}
		}
	}

	#[tokio::test]
	async fn a_move_whose_new_card_cannot_be_made_changes_nothing_and_works_once_it_can() {
		use gs_store::graph::Ledger;

		let root = scratch_dir("move-no-card");
		let app = test_app(&root);
		let space = |name: &str| app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].str_or_empty().to_owned();
		let (algebra, sets) = (space("Algebra"), space("Sets"));
		let chat_id = app.stores.chats.create_chat("Groups", Some("study"), None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		move_chat_to_space(&app, &chat_id, &algebra).await.unwrap();
		app.stores.chats.set_agent_session(&chat_id, &json!({ "agent": "claude", "id": "ses_1", "promptHash": "h", "seen": "m_1" })).unwrap();
		let read = json!({ "chatId": chat_id, "fp": "f", "tokens": 7, "foldedAt": "2030-01-01T00:00:00.000Z" });
		app.stores.graphs.append(Some(&algebra), Ledger::Coverage, &read).unwrap();
		let before = app.stores.chats.get_chat(&chat_id).unwrap();

		// A folder in the ledger's place reads as an error on every system.
		let ledger = app.paths.spaces.join(&sets).join("graph/nodes.jsonl");
		std::fs::create_dir_all(&ledger).unwrap();
		assert!(move_chat_to_space(&app, &chat_id, &sets).await.is_err());
		assert_eq!(app.stores.chats.get_chat(&chat_id).unwrap(), before, "a refused move left the chat half moved");
		assert_eq!(app.stores.graphs.read(Some(&algebra), Ledger::Coverage).unwrap().len(), 1, "a refused move took the chat out of its graph");

		std::fs::remove_dir(&ledger).unwrap();
		move_chat_to_space(&app, &chat_id, &sets).await.unwrap();
		let moved = app.stores.chats.get_chat(&chat_id).unwrap();
		assert_eq!(moved["spaceId"].as_str(), Some(sets.as_str()));
		let cards: Vec<String> = moved["messages"].items().iter().filter(|m| m["customType"].as_str() == Some("space-context")).map(gs_json::stringify).collect();
		assert!(cards.len() == 1 && cards[0].contains("Sets"), "{cards:?}");
		assert!(moved["agentSession"].is_null(), "the session goes on, so the teacher never reads the new card");
	}

	#[tokio::test]
	async fn a_homework_lesson_stays_in_the_space_of_its_deadline() {
		let root = scratch_dir("move-homework");
		let app = test_app(&root);
		let space = |name: &str| app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].str_or_empty().to_owned();
		let (algebra, sets) = (space("Algebra"), space("Sets"));
		let deadline = app.stores.spaces.add_deadline(&algebra, &json!({ "name": "HW6", "kind": "homework", "date": "2099-01-15" })).unwrap()["id"].str_or_empty().to_owned();
		let chat_id = app.stores.chats.create_chat("Work on HW6", Some("homework"), Some(&algebra), Some(&deadline), &[]).unwrap()["id"].str_or_empty().to_owned();
		update_space(&app, &algebra, &json!({ "fits": sets })).unwrap();
		let before = app.stores.chats.get_chat(&chat_id).unwrap();
		let spaces = app.stores.spaces.list_spaces().len();

		assert_eq!(move_chat_to_space(&app, &chat_id, &sets).await.unwrap_err().code, "homework_stays");
		assert_eq!(move_chat_to_new_space(&app, &chat_id).await.unwrap_err().code, "homework_stays");
		assert_eq!(fitting_space(&app, &chat_id), None, "a move that is refused is offered");
		assert_eq!(move_chat_to_fitting_space(&app, &chat_id).await.unwrap_err().code, "homework_stays");
		assert_eq!(app.stores.chats.get_chat(&chat_id).unwrap(), before);
		assert_eq!(app.stores.spaces.list_spaces().len(), spaces, "a refused move left a new space");

		// One that is away from its deadline, or in no space, can go to it.
		for from in [Some(sets.as_str()), None] {
			app.stores.chats.set_chat_space(&chat_id, from, &[]).unwrap();
			move_chat_to_space(&app, &chat_id, &algebra).await.unwrap();
			assert_eq!(app.stores.chats.get_chat(&chat_id).unwrap()["spaceId"].as_str(), Some(algebra.as_str()));
		}
	}

	#[tokio::test]
	async fn a_reopened_space_reads_the_files_and_lessons_it_left_and_is_asked_for_its_topics() {
		let root = scratch_dir("reopen-waiting");
		let app = test_app(&root);
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let file = |file_id: &str, status: &str| json!({ "id": file_id, "origin": "copied", "name": format!("{file_id}.md"), "path": format!("{file_id}/{file_id}.md"), "kind": "study", "contentFp": "", "status": status, "addedAt": "2030-01-01T00:00:00.000Z" });
		app.stores.spaces.save_files(&id, vec![file("f1", "pending"), file("f2", "ready"), file("f3", "extracting")], &[]).unwrap();
		let (lesson, elsewhere) = (taught_lesson(&app, Some(&id)), taught_lesson(&app, None));
		// The queue is a task of this test's one thread, so it takes nothing before the checks.
		let queued = || {
			let mut keys: Vec<String> = app.spaces.queued.lock().iter().cloned().collect();
			keys.sort();
			keys
		};
		update_space(&app, &id, &json!({ "closed": true })).unwrap();
		update_space(&app, &id, &json!({ "description": "Second year" })).unwrap();
		assert!(queued().is_empty(), "a closed space reads no files");
		assert!(!topic_grouping_pending(&app, &id), "a closed space is asked for no grouping");
		catch_up_lessons(&app, None);
		assert!(!waits_to_be_read(&app, &lesson), "the start leaves a closed space's lessons unread");
		assert!(waits_to_be_read(&app, &elsewhere));
		update_space(&app, &id, &json!({ "closed": false })).unwrap();
		assert_eq!(queued(), [format!("{id}:f1"), format!("{id}:f3")]);
		assert!(topic_grouping_pending(&app, &id), "a grouping the space still owes is asked for");
		handed_out(&app, &lesson).await;
	}

	#[test]
	fn a_new_space_left_as_made_is_removed_and_one_with_a_chat_or_the_one_shown_stays() {
		let root = scratch_dir("untouched-spaces");
		let app = test_app(&root);
		let named = app.stores.spaces.create_space(&gs_json::json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let new_space = || add_new_space(&app).unwrap()["id"].str_or_empty().to_owned();
		let (left, shown, used) = (new_space(), new_space(), new_space());
		crate::turns::lessons::create_chat(&app, "What is a group?", Some(&used)).unwrap().unwrap();
		let card = app.stores.chats.list_space_chats(&used)[0]["id"].str_or_empty().to_owned();
		let card = gs_json::stringify(&app.stores.chats.get_chat(&card).unwrap()["messages"]);
		assert!(card.contains("nobody has named it"), "the first chat's space card does not ask for a name: {card}");

		assert_eq!(drop_untouched_spaces(&app, std::slice::from_ref(&shown)).unwrap(), vec![left.clone()], "the ids removed, for the window to drop their views");
		let there = |id: &str| app.stores.spaces.get_space(id).is_some();
		assert!(!there(&left), "a new space left as made stayed");
		assert!(there(&shown) && there(&used) && there(&named), "a space that is shown, used or named was removed");

		// Named by the teacher, it is a space like any other.
		update_space(&app, &shown, &gs_json::json!({ "name": "Group theory" })).unwrap();
		drop_untouched_spaces(&app, &[]).unwrap();
		assert!(there(&shown));
		assert_eq!(app.stores.spaces.get_space(&shown).unwrap().get("unnamed"), None);
	}

	#[test]
	fn a_new_space_stays_while_its_chat_cannot_be_read() {
		let root = scratch_dir("untouched-unreadable");
		let made = test_app(&root);
		let space = add_new_space(&made).unwrap()["id"].str_or_empty().to_owned();
		let chat = crate::turns::lessons::create_chat(&made, "What is a group?", Some(&space)).unwrap().unwrap()["id"].str_or_empty().to_owned();
		// A start that read no chat yet, with a folder in the place of the file, which no system reads.
		let app = test_app(&root);
		let file = app.paths.chats.join(format!("{chat}.json"));
		let kept = file.with_extension("kept");
		std::fs::rename(&file, &kept).unwrap();
		std::fs::create_dir(&file).unwrap();
		assert_eq!(drop_untouched_spaces(&app, &[]).unwrap(), Vec::<String>::new(), "the space of a chat nobody could read was removed");
		std::fs::remove_dir(&file).unwrap();
		std::fs::rename(&kept, &file).unwrap();
		assert_eq!(app.stores.chats.list_space_chats(&space).len(), 1);
	}

	#[test]
	fn a_new_space_is_not_removed_while_its_first_chat_is_being_made() {
		let root = scratch_dir("new-space-gate");
		let app = test_app(&root);
		let made = new_space_with(&app, |space| {
			let id = space["id"].str_or_empty().to_owned();
			let removing = app.clone();
			let removal = std::thread::spawn(move || drop_untouched_spaces(&removing, &[]).unwrap());
			std::thread::sleep(std::time::Duration::from_millis(100));
			crate::turns::lessons::create_chat(&app, "What is a group?", Some(&id)).unwrap().unwrap();
			(id, removal)
		});
		let (id, removal) = made.unwrap();
		assert_eq!(removal.join().unwrap(), Vec::<String>::new(), "the removal did not wait for the chat");
		assert!(app.stores.spaces.get_space(&id).is_some());
		assert_eq!(app.stores.chats.list_space_chats(&id).len(), 1);
	}

	#[tokio::test]
	async fn a_chat_moves_into_a_new_space_made_with_the_move_and_its_next_turn_reads_the_ask() {
		let root = scratch_dir("move-new-space");
		let app = test_app(&root);
		let chat_id = app.stores.chats.create_chat("Loops", Some("study"), None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		app.stores.chats.set_agent_session(&chat_id, &gs_json::json!({ "agent": "claude", "id": "ses_1", "promptHash": "h", "seen": "m_1" })).unwrap();

		let space = move_chat_to_new_space(&app, &chat_id).await.unwrap();
		let moved = app.stores.chats.get_chat(&chat_id).unwrap();
		assert_eq!(moved["spaceId"], space["id"]);
		assert!(gs_json::stringify(&moved["messages"]).contains("nobody has named it"), "the moved chat's space card does not ask the teacher for a name");
		assert!(moved["agentSession"].is_null(), "the session goes on, so the teacher never reads the new card");
		assert_eq!(drop_untouched_spaces(&app, &[]).unwrap(), Vec::<String>::new(), "the new space with its chat was removed");

		// A move that is refused leaves no space behind.
		let before = app.stores.spaces.list_spaces().len();
		assert_eq!(move_chat_to_new_space(&app, "chat_gone").await.unwrap_err().code, "not_found");
		let _turn = begin_turn(&app, &chat_id, TurnCause::First).unwrap();
		assert_eq!(move_chat_to_new_space(&app, &chat_id).await.unwrap_err().code, "turn_in_flight");
		assert_eq!(app.stores.spaces.list_spaces().len(), before, "a refused move left a new space");
	}

	#[tokio::test]
	async fn a_chat_moves_to_the_space_its_new_space_fits_and_the_emptied_new_space_goes() {
		use crate::spaces::space_actions::{Mark, space_actions};
		let root = scratch_dir("move-to-fit");
		let app = test_app(&root);
		let cse = app.stores.spaces.create_space(&gs_json::json!({ "name": "CSE 21", "description": "Discrete math" })).unwrap()["id"].str_or_empty().to_owned();
		// A new space with its first chat, which the teacher named, gave a path and said fits CSE 21,
		// all in the one call its card asks for.
		let new_chat = |title: &str| {
			let space = add_new_space(&app).unwrap()["id"].str_or_empty().to_owned();
			let chat = crate::turns::lessons::create_chat(&app, title, Some(&space)).unwrap().unwrap()["id"].str_or_empty().to_owned();
			let card = gs_json::stringify(&app.stores.chats.get_chat(&chat).unwrap()["messages"]);
			assert!(card.contains(&format!("CSE 21 (id {cse}): Discrete math")), "the card does not list the other space: {card}");
			let path = json!({ "goal": "discrete math", "topics": [{ "name": "Base case", "covers": "The first step of a proof." }] });
			space_actions(&app, None, Mark::Started).update_space(&json!({ "space_id": space, "only_if_unnamed": true, "name": "Induction proofs", "icon": "sigma", "path": path, "fits_space_id": cse }));
			assert!(app.stores.spaces.get_space(&space).unwrap()["path"].truthy(), "the naming call saved no path");
			(space, chat)
		};
		let there = |id: &str| app.stores.spaces.get_space(id).is_some();

		let (space, chat) = new_chat("Strong induction");
		assert_eq!(fitting_space(&app, &chat).map(|to| to["id"].clone()), Some(gs_json::json!(cse)));
		let moved = move_chat_to_fitting_space(&app, &chat).await.unwrap();
		assert_eq!((moved.to.as_str(), moved.removed.as_deref()), (cse.as_str(), Some(space.as_str())));
		assert_eq!(app.stores.chats.get_chat(&chat).unwrap()["spaceId"].as_str(), Some(cse.as_str()));
		assert!(!there(&space), "the emptied new space stayed");

		// A new space that holds something else stays, and offers the move no more.
		let (space, chat) = new_chat("Recurrences");
		update_space(&app, &space, &gs_json::json!({ "replies": "longer" })).unwrap();
		let moved = move_chat_to_fitting_space(&app, &chat).await.unwrap();
		assert_eq!(moved.removed, None);
		assert!(there(&space) && app.stores.spaces.get_space(&space).unwrap().get("fits").is_none());

		// So does one the learner asked for another path in, which the move would remove.
		let (space, chat) = new_chat("Sums");
		let asked = json!({ "goal": "sums", "topics": [{ "name": "Telescoping", "covers": "Sums whose middle terms cancel." }] });
		space_actions(&app, None, Mark::Started).update_space(&json!({ "space_id": space, "path": asked }));
		assert_eq!(app.stores.spaces.get_space(&space).unwrap()["path"]["goal"].as_str(), Some("sums"));
		assert_eq!(move_chat_to_fitting_space(&app, &chat).await.unwrap_err().code, "no_offer");

		// The space it fits was closed meanwhile: nothing moves.
		let (space, chat) = new_chat("Graphs");
		update_space(&app, &cse, &gs_json::json!({ "closed": true })).unwrap();
		assert_eq!(move_chat_to_fitting_space(&app, &chat).await.unwrap_err().code, "space_not_found");
		assert_eq!(app.stores.chats.get_chat(&chat).unwrap()["spaceId"].as_str(), Some(space.as_str()));
		// And a chat whose space fits nothing has nothing to move to.
		assert_eq!(fitting_space(&app, &chat), None);
		update_space(&app, &space, &gs_json::json!({ "fits": null })).unwrap();
		assert_eq!(move_chat_to_fitting_space(&app, &chat).await.unwrap_err().code, "no_offer");
	}

	/// The mocks taken in a space and the facts a deleted chat left are the learner's: the space
	/// stays with them. The facts of the chat that moves out go with it, so they hold nothing back.
	#[tokio::test]
	async fn an_emptied_new_space_stays_while_it_holds_a_mock_or_a_fact() {
		let root = scratch_dir("emptied-space-holds");
		let app = test_app(&root);
		let cse = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let hold = |space: &str, what: &str, chat: &str| match what {
			"mock" => app.stores.mocks.write_mock(space, &gs_core::mocks::mock::new_mock("mock_00000001", None, 1.0, &json!({ "questions": 1 }), "t")).unwrap(),
			_ => {
				let fact = json!({ "id": format!("n_{chat}"), "name": "Base case", "statement": "s", "aliases": [], "createdAt": "t", "provenance": [{ "chatId": chat, "messageId": "m1" }] });
				app.stores.graphs.append(Some(space), gs_store::graph::Ledger::Nodes, &fact).unwrap();
			}
		};
		for (what, stays) in [("mock", true), ("a deleted chat's fact", true), ("its own fact", false)] {
			let space = add_new_space(&app).unwrap()["id"].str_or_empty().to_owned();
			let chat = crate::turns::lessons::create_chat(&app, "Induction", Some(&space)).unwrap().unwrap()["id"].str_or_empty().to_owned();
			hold(&space, what, if stays { "chat_deleted" } else { &chat });
			update_space(&app, &space, &json!({ "name": "Induction proofs", "fits": cse })).unwrap();
			let moved = move_chat_to_fitting_space(&app, &chat).await.unwrap();
			assert_eq!(moved.removed.is_none(), stays, "the space the chat left, holding {what}");
			let left = app.stores.spaces.get_space(&space);
			assert_eq!(left.is_some(), stays, "{what}");
			assert!(left.is_none_or(|left| left.get("fits").is_none()), "a space that stays still offers the move");

			if stays {
				let unnamed = add_new_space(&app).unwrap()["id"].str_or_empty().to_owned();
				hold(&unnamed, what, "chat_deleted");
				assert_eq!(drop_untouched_spaces(&app, &[]).unwrap(), Vec::<String>::new(), "an unnamed space went with {what}");
			}
		}
	}

	#[test]
	fn naming_an_unnamed_space_directly_upgrades_its_duplicate_chat_title_from_plan() {
		let root = scratch_dir("lifecycle-name-sync");
		let app = test_app(&root);
		let space_id = add_new_space(&app).unwrap()["id"].str_or_empty().to_owned();
		let chat_id = app.stores.chats.create_chat("Machine Learning", Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let tree = json!({
			"nodes": [{ "id": "vecs", "title": "Vectors and matrices" }],
			"edges": [],
		});
		app.stores.chats.save_tree(&chat_id, &tree).unwrap();
		let mut events = app.events.subscribe();
		update_space(&app, &space_id, &json!({ "name": "Machine Learning" })).unwrap();
		assert_eq!(app.stores.chats.get_chat(&chat_id).unwrap()["title"].as_str(), Some("Vectors and matrices"));
		let changed = std::iter::from_fn(|| events.try_recv().ok()).any(|e| e.kind == EventKind::RecordChanged && e.payload["chatId"] == json!(chat_id));
		assert!(changed, "RecordChanged emitted when learner names an unnamed space");
	}

	#[tokio::test]
	async fn closing_or_opening_a_space_has_the_notes_that_wait_told_again() {
		let root = scratch_dir("lifecycle-close-notes");
		let app = test_app(&root);
		let space_id = add_new_space(&app).unwrap()["id"].str_or_empty().to_owned();
		let mut events = app.events.subscribe();
		for (patch, told) in [(json!({ "closed": true }), true), (json!({ "name": "Algebra" }), false), (json!({ "closed": false }), true)] {
			update_space(&app, &space_id, &patch).unwrap();
			let notes = std::iter::from_fn(|| events.try_recv().ok()).filter(|e| e.kind == EventKind::VaultNotesChanged).count();
			assert_eq!(notes > 0, told, "{patch:?}");
		}
	}
}
