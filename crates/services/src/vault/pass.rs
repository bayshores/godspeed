//! The pass that turns a lesson's answers into notes. A lesson end, leaving a lesson that has new
//! answers, and the start of the app (for a lesson left when it quit) each queue the lesson here.
//! The queued answers go to the teacher once, as a notes block: on the space's next topic
//! grouping while one is on its way, else as a job of its own once no lesson turn runs.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gs_agent::extraction::topic_grouper::RidingNotes;
use gs_agent::subagents::job_agent::Priority;
use gs_agent::subagents::pi_run::{SubagentRunOptions, run_subagent};
use gs_agent::tools::vault_note::{WriteVaultNote, write_vault_note_tool};
use gs_agent::vault::notes_block::{Block, Entry, Mistake, Section, Topic, Words, notes_block};
use gs_base::tasks::detach;
use gs_base::text::composed;
use gs_base::{clock, fsx, time};
use gs_core::vault::note_file::{fits_in_link, name_at};
use gs_core::vault::note_keys::confidence_word;
use gs_core::vault::note_record::NoteState;
use gs_core::vault::note_tool::{ASKS_MAX, LINKS_MAX, WORDS_MAX};
use gs_engine::turn::tool::Tool;
use gs_json::{Json, json};
use gs_search::vault::VaultOwner;
use parking_lot::Mutex;

use super::notes_list::{kind_of, page};
use super::record::{state_of, written_sections};
use super::topic_data::{TopicFacts, space_topics};
use super::whereabouts::{Missing, Sight, may_link_to};
use super::write::{picked_vault, write_vault_note};
use super::{notes_changed, setup, with_reader};
use crate::App;
use crate::app::window_page::window_page;
use crate::graph::extraction_runs::runs;
use crate::graph::progress::{AnsweredTopics, lesson_answered_topics, progress_for, space_mistakes};
use crate::graph::topics::topic_grouping_pending;
use crate::jobs::job_agent::job_agent;
use crate::turns::active_turns::{is_turn_running, turns_running};
use crate::turns::terminal_views::in_terminal;

/// After a failed run, the same pass is not sent again for this long.
const RETRY_AFTER_MS: i64 = 10 * 60_000;
/// Mistakes sent for one topic in one pass.
const MISTAKES_PER_TOPIC: usize = 4;
/// Passages and covering notes offered for one topic.
const PASSAGES_PER_TOPIC: usize = 2;
const COVERING_PER_TOPIC: usize = 3;
/// Handed-over notes offered in one pass.
const KEPT_PER_PASS: usize = 3;
/// Skips after which a note is never asked for again.
const SKIPS_BEFORE_NEVER: i64 = 2;

/// Model calls a pass of its own may always make, however few topics it has.
const OWN_CALLS_MIN: usize = 24;

const INSTRUCTIONS: &str = "You write notes for a learner in godspeed, a learning app, into their Obsidian vault. These instructions are short to save tokens. The learner does not see this conversation. Follow the [Vault notes] block with write_vault_note, once per idea, then end with one short line saying what you wrote.";

#[derive(Default)]
struct Waiting {
	lessons: BTreeSet<String>,
	not_before: i64,
}

/// What the pass knows in memory only: a restart finds the same lessons again from their
/// markers.
#[derive(Default)]
pub(crate) struct PassState {
	waiting: Mutex<HashMap<String, Waiting>>,
	/// A space's topics whose block was sent and whose run has not ended; none yet while the block
	/// is being built.
	sending: Mutex<HashMap<String, HashSet<String>>>,
	caught_up: AtomicBool,
}

/// A block taken from the queue: it is finished with `done`, which marks the lessons as sent, or
/// puts them back when the run failed or a note could not be taken.
pub struct Taken {
	app: Arc<App>,
	space_id: String,
	built: Built,
	/// A note was refused because the space was closed or the folder unlinked during the run.
	missed: Arc<AtomicBool>,
}

impl Taken {
	/// The block and the tool that writes it, for the job that carries them.
	pub fn riding(&self) -> RidingNotes {
		RidingNotes { block: self.built.text.clone(), tool: notes_tool(&self.app, &self.space_id, &self.missed), topics: self.built.topics.len() }
	}

	pub fn done(self, app: &App, ok: bool) {
		app.vault.pass.sending.lock().remove(&self.space_id);
		if ok && !self.missed.load(Ordering::SeqCst) {
			mark_sent(app, &self.built);
		} else {
			let lessons = self.built.lessons.into_iter().map(|(lesson, _)| lesson).collect();
			requeue(app, &self.space_id, lessons, clock::now_ms() + RETRY_AFTER_MS);
		}
		notes_changed(app);
	}
}

fn set_in(rec: &mut Json, map: &str, key: &str, value: Json) -> Result<(), String> {
	rec.get_mut(map).and_then(Json::as_obj_mut).ok_or_else(|| format!("vault-notes.json has no {map}."))?.insert(key, value);
	Ok(())
}

fn requeue(app: &App, space_id: &str, lessons: Vec<String>, not_before: i64) {
	let mut waiting = app.vault.pass.waiting.lock();
	let entry = waiting.entry(space_id.to_owned()).or_default();
	entry.lessons.extend(lessons);
	entry.not_before = not_before;
}

/// What the lesson's answers that no pass has sent yet count for: the ones since its last pass, and
/// older ones that had no topic or no grade then. `record` is the vault notes record.
fn unsent_answers(app: &App, record: &Json, chat_id: &str) -> Result<AnsweredTopics, String> {
	lesson_answered_topics(app, chat_id, record["passes"][chat_id].as_str(), &record["noTopic"][chat_id])
}

/// Whether notes can be written for the space now: a folder is picked and the space is open.
fn takes_notes(app: &App, space_id: &str) -> bool {
	picked_vault(app) && app.stores.spaces.get_space(space_id).is_some_and(|space| !space["closed"].truthy())
}

/// The lesson's space, when its answers no pass has sent yet earned a note, the lesson has the
/// vault (it began after one was picked) and the vault is still picked.
fn earning_space(app: &App, chat_id: &str) -> Result<Option<String>, String> {
	let Some(record) = app.stores.chats.get_chat(chat_id) else { return Ok(None) };
	let Some(space_id) = record["spaceId"].as_str().filter(|s| !s.is_empty()) else { return Ok(None) };
	if !record["vaultPicked"].truthy() || !takes_notes(app, space_id) {
		return Ok(None);
	}
	let unsent = unsent_answers(app, &app.stores.vault_notes.read(), chat_id)?;
	Ok((!unsent.counts.is_empty()).then(|| space_id.to_owned()))
}

/// Queues the lesson's new answers for a pass, and sends them now when no grouping is on its way.
pub fn queue_lesson(app: &Arc<App>, chat_id: &str) {
	match earning_space(app, chat_id) {
		Ok(Some(space_id)) => {
			{
				let mut waiting = app.vault.pass.waiting.lock();
				waiting.entry(space_id).or_default().lessons.insert(chat_id.to_owned());
			}
			notes_changed(app);
			send_waiting(app);
		}
		Ok(None) => {}
		Err(why) => eprintln!("[vault] pass for {chat_id} not queued: {why}"),
	}
}

/// The chat a window page's path shows.
fn chat_of(path: &str) -> Option<&str> {
	path.strip_prefix("/chat/")
}

/// A lesson was left: the one the window showed is not the one it shows now.
pub fn lesson_left(app: &Arc<App>, was: Option<&str>, now: Option<&str>) {
	if let Some(left) = was.and_then(chat_of).filter(|id| Some(*id) != now.and_then(chat_of)) {
		chat_left(app, left);
	}
}

/// The learner left chat `chat_id` in the window or in a terminal. The sitting ends, and the chat's
/// new answers are queued, once neither the window nor a terminal shows it.
pub(crate) fn chat_left(app: &Arc<App>, chat_id: &str) {
	let in_window = window_page(app).is_some_and(|shown| chat_of(&shown.path) == Some(chat_id));
	if !in_window && !in_terminal(app, chat_id) {
		queue_lesson(app, chat_id);
	}
}

/// Once per run of the app: every lesson that has new answers and is not open now, since the
/// app may have quit before its pass.
pub(crate) fn catch_up(app: &Arc<App>) {
	if app.vault.pass.caught_up.swap(true, Ordering::SeqCst) || !picked_vault(app) {
		return;
	}
	let open = window_page(app).and_then(|w| chat_of(&w.path).map(str::to_owned));
	for summary in app.stores.chats.list_chats() {
		let Some(id) = summary["id"].as_str().filter(|id| Some(*id) != open.as_deref()) else { continue };
		queue_lesson(app, id);
	}
}

/// Sends each waiting space's pass on its own when it may: no lesson turn runs, and no grouping
/// that could carry it is on its way.
pub fn send_waiting(app: &Arc<App>) {
	let now = clock::now_ms();
	let candidates: Vec<(String, Vec<String>)> = {
		let waiting = app.vault.pass.waiting.lock();
		let busy = app.vault.pass.sending.lock();
		waiting.iter().filter(|(space, w)| !busy.contains_key(*space) && now >= w.not_before).map(|(space, w)| (space.clone(), w.lessons.iter().cloned().collect())).collect()
	};
	let ready: Vec<String> = candidates.into_iter().filter(|(space, lessons)| !grouping_on_its_way(app, space, lessons)).map(|(space, _)| space).collect();
	if ready.is_empty() || turns_running(app) > 0 {
		return;
	}
	for space_id in ready {
		let app = app.clone();
		detach("vault", async move {
			let Some(taken) = take_block(&app, &space_id).await else { return };
			let ok = run_own_item(&app, &space_id, taken.riding()).await;
			taken.done(&app, ok);
		});
	}
}

/// Whether a topic grouping that would carry the space's block is on its way: one waits or runs
/// for the space, or one of the block's lessons is being read into the graph, which asks for one.
fn grouping_on_its_way(app: &App, space_id: &str, lessons: &[String]) -> bool {
	topic_grouping_pending(app, space_id) || lessons.iter().any(|id| runs(app).in_flight(id))
}

/// The space's waiting block, taken once: by its next topic grouping, or to send on its own. A
/// lesson that moved to another space while it waited is queued there instead. One whose reply runs
/// keeps waiting: what the teacher graded in that reply is saved only when it ends, with an earlier
/// time than this pass.
pub async fn take_block(app: &Arc<App>, space_id: &str) -> Option<Taken> {
	let lessons: Vec<String> = {
		let mut waiting = app.vault.pass.waiting.lock();
		let mut sending = app.vault.pass.sending.lock();
		if sending.contains_key(space_id) || waiting.get(space_id)?.not_before > clock::now_ms() {
			return None;
		}
		let taken = waiting.remove(space_id)?;
		let (running, ready): (BTreeSet<String>, BTreeSet<String>) = taken.lessons.into_iter().partition(|id| is_turn_running(app, id));
		if !running.is_empty() {
			waiting.insert(space_id.to_owned(), Waiting { lessons: running, not_before: taken.not_before });
		}
		if ready.is_empty() {
			return None;
		}
		// Held while the block is built, so a lesson queued again meanwhile is not sent twice.
		sending.insert(space_id.to_owned(), HashSet::new());
		ready.into_iter().collect()
	};
	let (here, moved): (Vec<String>, Vec<String>) = lessons.into_iter().partition(|id| app.stores.chats.get_chat(id).is_some_and(|chat| chat["spaceId"].as_str() == Some(space_id)));
	for lesson in &moved {
		queue_lesson(app, lesson);
	}
	let built = match build(app, space_id, &here).await {
		// A pass with nothing to write still counts as sent, so its answers are not looked at again.
		Ok(Some(built)) if built.topics.is_empty() => {
			mark_sent(app, &built);
			None
		}
		Ok(built) => built,
		Err(why) => {
			eprintln!("[vault] block for {space_id} not built: {why}");
			requeue(app, space_id, here, clock::now_ms() + RETRY_AFTER_MS);
			None
		}
	};
	let mut sending = app.vault.pass.sending.lock();
	let Some(built) = built else {
		sending.remove(space_id);
		drop(sending);
		// A lesson end shows a queued note as being saved, and none is now.
		notes_changed(app);
		return None;
	};
	sending.insert(space_id.to_owned(), built.topics.iter().cloned().collect());
	Some(Taken { app: app.clone(), space_id: space_id.to_owned(), built, missed: Arc::default() })
}

/// Marks the lessons' answers as sent, but for the ones that have no topic or no grade yet: a later
/// pass sends those once they have both.
fn mark_sent(app: &App, built: &Built) {
	let saved = app.stores.vault_notes.update(|rec| {
		for (lesson, left) in &built.lessons {
			set_in(rec, "passes", lesson, Json::from(built.at.as_str()))?;
			set_in(rec, "noTopic", lesson, left.iter().collect())?;
		}
		for (lesson, topics) in &built.asks {
			set_in(rec, "asks", lesson, topics.iter().collect())?;
		}
		Ok(())
	});
	if let Err(why) = saved {
		eprintln!("[vault] could not mark a pass as sent: {why}");
	}
}

/// `write_vault_note` for the space's notes block: its space is fixed, and `asked` never counts,
/// since no learner started a pass. `missed` is set once the space takes no notes any more.
fn notes_tool(app: &Arc<App>, space_id: &str, missed: &Arc<AtomicBool>) -> Arc<dyn Tool> {
	let (call_app, space, missed) = (app.clone(), space_id.to_owned(), missed.clone());
	let write: WriteVaultNote = Arc::new(move |args: &Json| {
		let mut args = args.clone();
		args.try_set("space_id", space.as_str())?;
		args.try_set("asked", false)?;
		let written = write_vault_note(&call_app, &args);
		if written.is_err() && !takes_notes(&call_app, &space) {
			missed.store(true, Ordering::SeqCst);
		}
		written
	});
	Arc::new(write_vault_note_tool(write))
}

/// Sends the notes as a job of their own. A run stopped at its limit still counts as sent: sending
/// the block again would write every note in it again.
async fn run_own_item(app: &Arc<App>, space_id: &str, notes: RidingNotes) -> bool {
	let label = format!("Notes: {}", app.stores.spaces.get_space(space_id).map_or_else(String::new, |s| s["name"].str_or_empty().to_owned()));
	let max_calls = notes.calls().max(OWN_CALLS_MIN);
	let mut run = SubagentRunOptions::new(label, INSTRUCTIONS, notes.block, max_calls);
	run.priority = Priority::Waited;
	match run_subagent(job_agent(app).as_ref(), vec![notes.tool], run).await {
		Ok(finished) => {
			if finished.capped {
				eprintln!("[vault] the notes item for {space_id} stopped after {max_calls} model calls, so some notes may be missing");
			}
			true
		}
		Err(why) => {
			eprintln!("[vault] the notes item for {space_id} failed: {why}");
			false
		}
	}
}

struct Built {
	text: String,
	/// The topics it asks a note for; none when no topic needs one.
	topics: Vec<String>,
	at: String,
	/// The lessons it was built from, each with the keys of its answers that have no topic or no grade yet.
	lessons: Vec<(String, Vec<String>)>,
	/// Per lesson, the topics to ask "My words" for.
	asks: Vec<(String, Vec<String>)>,
}

/// The learner adds "My words" (the setting's other value: the teacher writes the whole note).
fn learner_writes(words: &str) -> bool {
	words == "mine"
}

/// The sections of an existing note that are still godspeed's, with their text.
fn godspeed_sections(vault: &Path, rel: &str, note: &Json) -> Vec<Section> {
	let Ok(text) = fsx::read_text(&vault.join(rel)) else { return Vec::new() };
	written_sections(note, &text).into_iter().map(|(kind, text)| Section { name: kind.name().to_owned(), text }).collect()
}

/// The block for the lessons' unsent answers. None with no lesson, and while the space is closed or
/// no folder is picked: the lessons stay unmarked then, so the next leave or start finds them again.
async fn build(app: &Arc<App>, space_id: &str, lessons: &[String]) -> Result<Option<Built>, String> {
	let Some(space) = app.stores.spaces.get_space(space_id).filter(|s| !s["closed"].truthy()) else { return Ok(None) };
	let setting = setup::setting(app)?;
	let Some(vault) = setting.path.filter(|_| !lessons.is_empty()) else { return Ok(None) };
	let at = time::iso_now();
	let record = app.stores.vault_notes.read();
	let mut counts: Vec<(String, usize)> = Vec::new();
	let mut per_lesson: Vec<(String, Vec<String>)> = Vec::new();
	let mut left: Vec<(String, Vec<String>)> = Vec::new();
	for lesson in lessons {
		let unsent = unsent_answers(app, &record, lesson)?;
		per_lesson.push((lesson.clone(), unsent.counts.iter().map(|(t, _)| t.clone()).collect()));
		left.push((lesson.clone(), unsent.left));
		for (topic, n) in unsent.counts {
			match counts.iter_mut().find(|(id, _)| *id == topic) {
				Some((_, total)) => *total += n,
				None => counts.push((topic, n)),
			}
		}
	}
	counts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
	let known = space_topics(app, space_id)?.unwrap_or_default();
	let progress = progress_for(app, space_id, None)?.unwrap_or(Json::Null);
	let mistakes = space_mistakes(app, space_id, &progress)?;
	let ctx = Context { app, vault: &vault, space_id, space: &space, mistakes: &mistakes, record: &record };
	let mut topics = Vec::new();
	for (id, _) in &counts {
		let Some(facts) = known.iter().find(|t| t.id == *id) else { continue };
		let note = &record["notes"][id.as_str()];
		if matches!(NoteState::parse(note["state"].str_or_empty()), Some(NoteState::Removed | NoteState::Yours)) {
			continue;
		}
		topics.extend(ctx.topic(facts, note).await);
	}
	let noteless: Vec<&str> = topics.iter().filter(|t| matches!(t.entry, Entry::New)).map(|t| t.name.as_str()).collect();
	let kept = with_reader(app, |r| r.kept_for(&noteless, KEPT_PER_PASS)).unwrap_or_default();
	let included: Vec<String> = topics.iter().map(|t| t.id.clone()).collect();
	let asks = if learner_writes(setting.words) { asks_of(&per_lesson, &included, &record) } else { Vec::new() };
	let words = if learner_writes(setting.words) { Words::Mine } else { Words::Teacher };
	let block = Block { space_id: space_id.to_owned(), space_name: space["name"].str_or_empty().to_owned(), words, topics, kept };
	Ok(Some(Built { text: notes_block(&block), topics: included, at, lessons: left, asks }))
}

/// What the topics of one block are read from.
struct Context<'a> {
	app: &'a App,
	vault: &'a str,
	space_id: &'a str,
	space: &'a Json,
	mistakes: &'a [Json],
	record: &'a Json,
}

impl Context<'_> {
	/// What the block says of a topic. None when its note is out of sight in a vault with more notes
	/// than are read: `write_vault_note` would refuse it.
	async fn topic(&self, facts: &TopicFacts, note: &Json) -> Option<Topic> {
		let Context { app, vault, space_id, space, mistakes, .. } = *self;
		let (vault, recorded) = (Path::new(vault), note["path"].as_str());
		let sight = with_reader(app, |r| Sight::of(r, &facts.id, recorded)).unwrap_or_default();
		let found = sight.path_now(vault, recorded);
		let missing = recorded.filter(|_| found.is_none()).map(|path| sight.missing(vault, path));
		if matches!(missing, Some(Missing::OutOfSight)) {
			return None;
		}
		let entry = match &found {
			Some(rel) => Entry::Update(godspeed_sections(vault, rel, note)),
			None => Entry::New,
		};
		let sent: HashSet<&str> = note["mistakeIds"].items().iter().filter_map(Json::as_str).collect();
		let mut mine: Vec<&Json> = mistakes.iter().filter(|m| m["topicIds"].items().iter().any(|t| t.as_str() == Some(facts.id.as_str())) && !sent.contains(m["id"].str_or_empty())).collect();
		mine.sort_by(|a, b| b["at"].str_or_empty().cmp(a["at"].str_or_empty()));
		let mistakes = mine.into_iter().take(MISTAKES_PER_TOPIC).map(|m| Mistake { id: m["id"].str_or_empty().to_owned(), kind: if m["kind"].as_str() == Some("hint") { "hint" } else { "wrong" }, text: m["text"].str_or_empty().to_owned() }).collect();
		let passages = match app.search.search_space_files(space_id, space["files"].items(), &facts.name, PASSAGES_PER_TOPIC).await {
			Ok((_, rows)) => rows.iter().map(|p| (p["id"].str_or_empty().to_owned(), p["text"].str_or_empty().to_owned())).collect(),
			Err(why) => {
				eprintln!("[vault] no passages for {}: {why}", facts.name);
				Vec::new()
			}
		};
		// A note that cannot be read now is still the topic's, so no other may take its place.
		let covering: Vec<(String, String)> = if found.is_some() || matches!(missing, Some(Missing::Unreadable(_))) {
			Vec::new()
		} else {
			with_reader(app, |r| r.search(&facts.name, r.len()).into_iter().filter(|h| h.owner == VaultOwner::Learner).take(COVERING_PER_TOPIC).map(|h| (h.path, h.snippet)).collect()).unwrap_or_default()
		};
		let links = self.links(facts, &covering);
		Some(Topic {
			id: facts.id.clone(),
			name: facts.name.clone(),
			entry,
			standing: confidence_word(facts.status).unwrap_or("untested").to_owned(),
			answered: facts.answered.clone(),
			mistakes,
			kinds: note["kinds"].items().iter().filter_map(|k| k.as_str().map(str::to_owned)).collect(),
			passages,
			links,
			covering,
		})
	}

	/// The notes the topic's note may link to, by name, with whether each is the learner's own. The
	/// ones `covering` it are first, then the space's own as well as they match its name. Of
	/// those that do not match it, the newest go first.
	fn links(&self, facts: &TopicFacts, covering: &[(String, String)]) -> Vec<(String, bool)> {
		let Context { app, vault, space_id, record, .. } = *self;
		let mine = |(id, note): &(&String, &Json)| id.as_str() != facts.id && note["spaceId"].as_str() == Some(space_id) && state_of(note) != Some(NoteState::Removed);
		let mut paths: Vec<&str> = record["notes"].as_obj().into_iter().flatten().filter(mine).filter_map(|(_, note)| note["path"].as_str()).filter(|path| may_link_to(Path::new(vault), path)).collect();
		paths.reverse();
		let places: HashMap<String, usize> = with_reader(app, |r| r.search(&facts.name, r.len()).into_iter().enumerate().map(|(place, hit)| (hit.path, place)).collect()).unwrap_or_default();
		paths.sort_by_key(|path| places.get(*path).copied().unwrap_or(usize::MAX));
		let mut links: Vec<(String, bool)> = with_reader(app, |r| covering.iter().filter_map(|(path, _)| Some((r.note(path)?.name.clone(), true))).collect()).unwrap_or_default();
		links.extend(paths.into_iter().map(|path| (name_at(path).to_owned(), false)));
		let mut seen = HashSet::new();
		links.retain(|(name, _)| fits_in_link(name) && seen.insert(composed(name).to_lowercase()));
		links.truncate(LINKS_MAX);
		links
	}
}

/// Per lesson, up to `ASKS_MAX` of its topics in this block whose note is new or has no "My
/// words" yet and was not skipped twice.
fn asks_of(per_lesson: &[(String, Vec<String>)], included: &[String], record: &Json) -> Vec<(String, Vec<String>)> {
	per_lesson
		.iter()
		.map(|(lesson, topics)| {
			let asked = topics.iter().filter(|t| included.contains(t)).filter(|t| askable(&record["notes"][t.as_str()])).take(ASKS_MAX).cloned().collect();
			(lesson.clone(), asked)
		})
		.filter(|(_, asked): &(String, Vec<String>)| !asked.is_empty())
		.collect()
}

fn askable(note: &Json) -> bool {
	!note["words"].truthy() && note["skips"].as_i64().unwrap_or(0) < SKIPS_BEFORE_NEVER
}

/// The lesson's pages (the shape `notes_list::page` makes, in the order the topics were
/// answered), the asks it still owes and whether a note could not be written:
/// `{pages, asks: [{topicId, name, maxLength}], refused}`. None when the lesson does not exist.
pub fn lesson_vault_notes(app: &App, chat_id: &str) -> Result<Option<Json>, String> {
	let Some(record) = app.stores.chats.get_chat(chat_id) else { return Ok(None) };
	let Some(space_id) = record["spaceId"].as_str().filter(|s| !s.is_empty()) else { return Ok(Some(json!({ "pages": [], "asks": [], "refused": false }))) };
	let known = space_topics(app, space_id)?.unwrap_or_default();
	let saved = app.stores.vault_notes.read();
	let sending = app.vault.pass.sending.lock().get(space_id).cloned().unwrap_or_default();
	let queued = app.vault.pass.waiting.lock().get(space_id).is_some_and(|w| w.lessons.contains(chat_id));
	let fresh: HashSet<String> = if queued { unsent_answers(app, &saved, chat_id)?.counts.into_iter().map(|(t, _)| t).collect() } else { HashSet::new() };
	let mut pages = Vec::new();
	// With no folder picked nothing is on its way: a note that waits is written once one is picked.
	let picked = picked_vault(app);
	let (missing, mut refused) = (setup::folder_missing(app), false);
	for (id, _) in lesson_answered_topics(app, chat_id, None, &Json::Null)?.counts {
		let Some(facts) = known.iter().find(|t| t.id == id) else { continue };
		let note = &saved["notes"][id.as_str()];
		let waiting = picked && !note["pending"].is_null();
		refused |= picked && setup::was_refused(note, missing);
		let kind = if note["path"].is_null() { None } else { NoteState::parse(note["state"].str_or_empty()).and_then(kind_of) };
		match kind {
			Some(kind) => pages.push(page(facts, note, kind, waiting)),
			None if waiting || (picked && (sending.contains(&id) || fresh.contains(&id))) => pages.push(page(facts, &json!({}), "godspeed", true)),
			None => {}
		}
	}
	let asks: Vec<Json> = saved["asks"][chat_id]
		.items()
		.iter()
		.filter_map(Json::as_str)
		.filter(|t| setup::setting(app).is_ok_and(|s| learner_writes(s.words)) && saved["notes"][*t]["path"].as_str().is_some() && askable(&saved["notes"][*t]))
		.filter_map(|t| known.iter().find(|k| k.id == t).map(|k| json!({ "topicId": t, "name": k.name, "maxLength": WORDS_MAX })))
		.collect();
	Ok(Some(json!({ "pages": pages, "asks": asks, "refused": refused })))
}
