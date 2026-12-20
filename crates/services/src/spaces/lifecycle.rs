//! Creating, editing and deleting a space, and moving a lesson between spaces (spaces.ts).

use std::collections::HashSet;
use std::sync::Arc;

use gs_base::clock;
use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_base::tasks::detach;
use gs_core::contracts::chat::{TALK_CHAT_ID, extracts_facts};
use gs_core::graph::graph_deletion::ChatDeleteMode;
use gs_core::spaces::space_record::{fits_into, is_bare, is_unnamed, is_untouched};
use gs_json::{Json, json};

use super::space_card::apply_space_card;
use super::files::{source_id_for};
use super::{SpaceFailure, SpaceOutcome, fail, no_space};
use crate::App;
use crate::graph::extraction::extraction;
use crate::graph::extraction_runs::{abort_extraction, extraction_statuses};
use crate::graph::graph::delete_chat_from_graph;
use crate::graph::topics::cancel_topic_grouping;
use crate::jobs::discard_chat_deliveries;
use crate::mocks::mock_runs::cancel_mock_runs;
use crate::turns::chats::{quiesce_chat_for_rewrite, rewrite_blocker};
use crate::turns::active_turns::clear_turn_failure;

/// How long a delete waits for the space's file imports to stop.
const IMPORT_WIND_DOWN_MS: i64 = 10_000;

/// `patch` may hold `name`, `description`, `closed`, `signature` (null clears it), `icon`,
/// `color`, `tint` (a free color, `{ hue, chroma, lightness }` in Oklch; null takes it away, and
/// a `color` alone does too), `rules`, `replies` (`Replies`) and `fits` (null takes the offer to
/// move its chat away).
pub fn update_space(app: &App, id: &str, patch: &Json) -> SpaceOutcome<Json> {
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
	Ok(space)
}

/// Deletes a space with its lessons, copied files and graph; the ids of the lessons removed.
/// Refused while any of its lessons has a turn or job running; extractions are aborted and waited
/// out. A linked folder on the learner's computer is untouched.
pub async fn delete_space(app: &Arc<App>, id: &str) -> SpaceOutcome<Vec<String>> {
	// On its own task: a request whose client goes away is dropped at its next await, and once the
	// waits have aborted the space's work the delete must still finish.
	let (app, id) = (app.clone(), id.to_owned());
	gs_base::tasks::spawn("space", async move { run_delete_space(&app, &id).await }).await.unwrap_or_else(|err| Err(SpaceFailure::thrown(err.to_string())))
}

async fn run_delete_space(app: &Arc<App>, id: &str) -> SpaceOutcome<Vec<String>> {
	let Some(record) = app.stores.spaces.get_space(id) else { return no_space() };
	for lesson in app.stores.chats.list_space_chats(id) {
		if let Some(blocker) = quiesce_chat_for_rewrite(app, lesson["id"].str_or_empty()).await {
			return fail(blocker.code, format!("{}: {}", lesson["title"].str_or_empty(), blocker.error));
		}
	}
	// The space's file imports: abort and wait them out. Aborted again on every pass, since the
	// queue can start the next file during the wait.
	let source_ids: HashSet<String> = record["files"].items().iter().map(|f| source_id_for(id, f["id"].str_or_empty())).collect();
	let deadline = clock::now_ms() + IMPORT_WIND_DOWN_MS;
	while extraction_statuses(app).iter().any(|run| run["chatId"].as_str().is_some_and(|c| source_ids.contains(c))) {
		for sid in &source_ids {
			abort_extraction(app, sid);
		}
		if clock::now_ms() > deadline {
			return fail("extraction_winding_down", "The space's file imports are still stopping. Try again in a moment.");
		}
		clock::sleep(50).await;
	}
	let mut lesson_ids = Vec::new();
	{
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
		cancel_topic_grouping(app, id);
		cancel_mock_runs(app, id);
		for lesson in &current {
			let lesson_id = lesson["id"].str_or_empty();
			app.stores.jobs.delete_jobs_for_chat(lesson_id);
			if app.stores.chats.delete_chat(lesson_id) {
				discard_chat_deliveries(app, lesson_id);
				clear_turn_failure(app, lesson_id);
				lesson_ids.push(lesson_id.to_owned());
			}
		}
		app.stores.spaces.delete_space(id).map_err(SpaceFailure::thrown)?;
	}
	forget_space(app, id);
	Ok(lesson_ids)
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

/// Whether `record` is a new space left as it was made: no name, no chat, nothing added.
fn is_left_as_made(app: &App, record: &Json) -> bool {
	holds_nothing(app, record, is_untouched)
}

/// Whether the space holds no chat and its record is as `empty` says.
fn holds_nothing(app: &App, record: &Json, empty: fn(&Json) -> bool) -> bool {
	empty(record) && app.stores.chats.list_space_chats(record["id"].str_or_empty()).is_empty()
}

/// The ids of the new spaces left as they were made. The window removes them when it moves on,
/// so they are not offered where a learner picks a space to use later.
pub fn untouched_space_ids(app: &App) -> Vec<String> {
	app.stores.spaces.list_space_records().iter().filter(|record| is_left_as_made(app, record)).map(|record| record["id"].str_or_empty().to_owned()).collect()
}

/// Removes each new space left as it was made, but `keep`, the one the window shows. It waits
/// for a new space being made with its first chat or for a move (`new_spaces`), and a chat is
/// created under the space's lock, so a space is never removed with a chat just born in it.
/// Returns the ids of the spaces removed.
pub fn drop_untouched_spaces(app: &Arc<App>, keep: Option<&str>) -> Result<Vec<String>, String> {
	let _made = app.spaces.new_spaces.lock();
	let mut removed = Vec::new();
	for id in untouched_space_ids(app) {
		if Some(id.as_str()) != keep && remove_if_empty(app, &id, is_untouched)? {
			removed.push(id);
		}
	}
	Ok(removed)
}

/// Removes the space `id` when it holds no chat and its record is still as `empty` says, and says
/// whether it did. Under the space's lock, which a chat is created under and a move runs under.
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
/// it holding nothing but its name, and otherwise no longer says where it fits.
pub async fn move_chat_to_fitting_space(app: &Arc<App>, chat_id: &str) -> SpaceOutcome<MovedToFit> {
	let (app, chat_id) = (app.clone(), chat_id.to_owned());
	gs_base::tasks::spawn("space", async move { run_move_to_fit(&app, &chat_id).await }).await.unwrap_or_else(|err| Err(SpaceFailure::thrown(err.to_string())))
}

/// The space a chat is offered a move to: the open one the teacher said its new space fits.
pub fn fitting_space(app: &App, chat_id: &str) -> Option<Json> {
	let from = app.stores.chats.get_chat(chat_id).as_ref().and_then(space_of).and_then(|id| app.stores.spaces.get_space(id))?;
	from["fits"].as_str().and_then(|id| app.stores.spaces.get_space(id)).filter(|target| fits_into(target, &from))
}

async fn run_move_to_fit(app: &Arc<App>, chat_id: &str) -> SpaceOutcome<MovedToFit> {
	let Some(chat) = app.stores.chats.get_chat(chat_id) else { return fail("not_found", "No such lesson") };
	let Some(from) = space_of(&chat).and_then(|id| app.stores.spaces.get_space(id)) else { return no_space() };
	if from.get("fits").is_none() {
		return fail("no_offer", "No space was offered for this chat.");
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
			// A move refused leaves no space behind for the window to show.
			if moved.is_err() && app.stores.spaces.delete_space(id).map_err(SpaceFailure::thrown)? {
				forget_space(app, id);
			}
			moved?
		}
	};
	if moved.was_unsorted {
		crate::jobs::resume_moved_chat(app, chat_id);
	}
	if moved.rebuild_facts {
		let (app, chat_id) = (app.clone(), chat_id.to_owned());
		detach("spaces", async move {
			if let Err(err) = extraction(&app).run_extraction(&chat_id).await {
				eprintln!("[spaces] rebuild after move skipped for {chat_id}: {err}");
			}
		});
	}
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
		return Ok(Moved { space, was_unsorted: false, rebuild_facts: false });
	}
	delete_chat_from_graph(app, from, chat_id, ChatDeleteMode::DeleteNodes).map_err(SpaceFailure::thrown)?;
	app.stores.chats.set_chat_space(chat_id, Some(target)).map_err(SpaceFailure::thrown)?;
	apply_space_card(app, chat_id, &space).map_err(SpaceFailure::thrown)?;
	// A session that goes on reads only what came after the last message it saw, so it would
	// never read the new card.
	app.stores.chats.set_agent_session(chat_id, &Json::Null).map_err(SpaceFailure::thrown)?;
	// Settings only for a chat that extracts facts, as in Node: a read can save an old file anew.
	let rebuild_facts = extracts_facts(&record) && app.stores.settings.effective_settings().is_ok_and(|s| s["graph"]["enabled"].truthy());
	Ok(Moved { space, was_unsorted: from.is_none(), rebuild_facts })
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use gs_core::session::turn_cause::TurnCause;
	use crate::turns::active_turns::begin_turn;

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

		assert_eq!(drop_untouched_spaces(&app, Some(&shown)).unwrap(), vec![left.clone()], "the ids removed, for the window to drop their views");
		let there = |id: &str| app.stores.spaces.get_space(id).is_some();
		assert!(!there(&left), "a new space left as made stayed");
		assert!(there(&shown) && there(&used) && there(&named), "a space that is shown, used or named was removed");

		// Named by the teacher, it is a space like any other.
		update_space(&app, &shown, &gs_json::json!({ "name": "Group theory" })).unwrap();
		drop_untouched_spaces(&app, None).unwrap();
		assert!(there(&shown));
		assert_eq!(app.stores.spaces.get_space(&shown).unwrap().get("unnamed"), None);
	}

	#[test]
	fn a_new_space_is_not_removed_while_its_first_chat_is_being_made() {
		let root = scratch_dir("new-space-gate");
		let app = test_app(&root);
		let made = new_space_with(&app, |space| {
			let id = space["id"].str_or_empty().to_owned();
			let removing = app.clone();
			let removal = std::thread::spawn(move || drop_untouched_spaces(&removing, None).unwrap());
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
		assert_eq!(drop_untouched_spaces(&app, None).unwrap(), Vec::<String>::new(), "the new space with its chat was removed");

		// A move that is refused leaves no space behind.
		let before = app.stores.spaces.list_spaces().len();
		assert_eq!(move_chat_to_new_space(&app, "chat_gone").await.unwrap_err().code, "not_found");
		let _turn = begin_turn(&app, &chat_id, TurnCause::First).unwrap();
		assert_eq!(move_chat_to_new_space(&app, &chat_id).await.unwrap_err().code, "turn_in_flight");
		assert_eq!(app.stores.spaces.list_spaces().len(), before, "a refused move left a new space");
	}

	#[tokio::test]
	async fn a_chat_moves_to_the_space_its_new_space_fits_and_the_emptied_new_space_goes() {
		let root = scratch_dir("move-to-fit");
		let app = test_app(&root);
		let cse = app.stores.spaces.create_space(&gs_json::json!({ "name": "CSE 21", "description": "Discrete math" })).unwrap()["id"].str_or_empty().to_owned();
		// A new space with its first chat, which the teacher named and said fits CSE 21.
		let new_chat = |title: &str| {
			let space = add_new_space(&app).unwrap()["id"].str_or_empty().to_owned();
			let chat = crate::turns::lessons::create_chat(&app, title, Some(&space)).unwrap().unwrap()["id"].str_or_empty().to_owned();
			let card = gs_json::stringify(&app.stores.chats.get_chat(&chat).unwrap()["messages"]);
			assert!(card.contains(&format!("CSE 21 (id {cse}): Discrete math")), "the card does not list the other space: {card}");
			update_space(&app, &space, &gs_json::json!({ "name": "Induction proofs", "icon": "sigma", "fits": cse })).unwrap();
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
}
