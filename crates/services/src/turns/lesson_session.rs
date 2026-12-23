//! Each chat's agent session: the one it goes on with, a new one when
//! it rolls over, and what each turn sends it. The record keeps `agentSession {agent, id,
//! promptHash, seen}`: the agent and its session that hold the chat, the hash of the instructions,
//! tools and working folder it opened with, and the last message it saw. A changed agent or hash, a
//! cut (compaction) after `seen`, a session the agent no longer has, or Try again start a new session,
//! which gets the summary and the kept tail. A session with no hash is a chat from the teacher's
//! terminal, which goes on as it is. An open session stays open between turns
//! and closes after 10 idle minutes. A reasoning effort the model does not offer is not sent, so
//! the model's own default runs. Where the agent names that default (Codex) and the model offers
//! it, a new or resumed session is sent it, since a resumed one would otherwise keep the effort it
//! last had. A resumed session is sent the agent's default model by name for the same reason.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use gs_base::hash::sha256_text;
use gs_base::{clock, tasks};
use gs_core::messages::compaction_marks::active_compaction_of;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_engine::turn::session_turn::{OpenFn, Opened, Opening, SessionTurn, input_of};
use gs_json::{Json, json, stringify};
use gs_runtime::{Change, Model, Part, Runtime, Session, SessionSpec, ToolSpec};

use crate::App;
use crate::app::agent_folder::{DEFAULT_PICK, folder_agent};

const IDLE_CLOSE_MS: i64 = 10 * 60_000;

/// A chat's open session, the runtime it runs on, the model and effort it was given, and the number of its last use.
pub(super) struct Kept {
	session: Arc<Session>,
	runtime: Arc<Runtime>,
	model: Option<String>,
	effort: Option<String>,
	used: u64,
}

/// What a chat's turn opens its session with and sends it.
pub(super) struct SessionPlan {
	pub chat_id: String,
	pub runtime: Arc<Runtime>,
	/// The folder the agent works in.
	pub cwd: PathBuf,
	/// The folders the agent reads without asking: the chat's folder of files the learner sent,
	/// and godspeed's own folder for a chat that works in the learner's.
	pub read_dirs: Vec<PathBuf>,
	/// The chat's own model, else the one the learner picked for new chats and lessons; None is the
	/// agent's own default.
	pub model: Option<String>,
	/// The chat's own effort, else the one the learner picked for new chats and lessons; None is
	/// the model's own default. Sent only when the model offers it.
	pub effort: Option<String>,
	pub prompt: String,
	pub tools: Vec<ToolSpec>,
	/// The record's `agentSession`.
	pub stored: Json,
	/// The record the turn runs on.
	pub messages: Vec<Json>,
	/// Try again: a new session, from before the failed or stopped reply.
	pub fresh: bool,
	/// The notes on the teacher's last reply, sent first.
	pub notes: Option<String>,
	/// A lesson's rules, sent last to a session that read them only when it opened.
	pub rules: String,
	/// The time now and the time due, for a homework lesson on the day it is due: no stored
	/// message keeps it current, so every turn ends with it.
	pub due_today: Option<String>,
	/// Whether to load the learner's own agent skills, plugins, and MCP servers for this chat.
	pub use_own_tools: bool,
	/// Whether the agent may use its own web search. The instructions name the switch while it is
	/// off, so a change of it changes their hash and opens a new session.
	pub web_search: bool,
}

/// What a turn's settle needs of its plan.
pub(super) struct SessionPlanFacts {
	pub agent: &'static str,
	pub hash: String,
	/// The id of the last message sent to the session when the turn opened.
	pub last_sent: Option<String>,
}

/// The hash of a session's instructions, tools, own-tools setting and working folder: a change opens
/// a new session. The agent cannot move an open session to another folder.
fn prompt_hash(prompt: &str, tools: &[ToolSpec], use_own_tools: bool, cwd: &Path) -> String {
	let specs: Vec<Json> = tools.iter().map(|t| json!({ "name": t.name, "description": t.description, "inputSchema": t.input_schema })).collect();
	sha256_text(&format!("{prompt}\0{}\0{use_own_tools}\0{}", stringify(&Json::Arr(specs)), cwd.display()))[..32].to_owned()
}

impl SessionPlan {
	fn hash(&self) -> String {
		prompt_hash(&self.prompt, &self.tools, self.use_own_tools, &self.cwd)
	}

	pub(super) fn facts(&self) -> SessionPlanFacts {
		let last_sent = self.messages.last().and_then(|m| m["id"].as_str()).map(str::to_owned);
		SessionPlanFacts { agent: self.runtime.agent().name(), hash: self.hash(), last_sent }
	}

	/// The stored session and the last message it saw, when the chat goes on with it. A chat from
	/// the teacher's terminal (no hash) goes on whatever the prompt, past the words it had there.
	fn goes_on(&self) -> Option<(&str, Option<&str>)> {
		let stored = &self.stored;
		let same_agent = stored["agent"].as_str() == Some(self.runtime.agent().name());
		if self.fresh || !same_agent {
			return None;
		}
		let id = stored["id"].as_str()?;
		if stored["promptHash"].is_null() {
			return Some((id, stored["seen"].as_str()));
		}
		if stored["promptHash"].as_str() != Some(self.hash().as_str()) {
			return None;
		}
		let seen = stored["seen"].as_str()?;
		let at = self.messages.iter().position(|m| m["id"].as_str() == Some(seen))?;
		let cut = active_compaction_of(&self.messages).and_then(|marker| self.messages.iter().position(|m| m["id"] == marker["id"]));
		cut.is_none_or(|cut| cut < at).then_some((id, Some(seen)))
	}

	fn wanted_model(&self) -> Option<&str> {
		self.model.as_deref().filter(|model| *model != DEFAULT_PICK)
	}

	fn spec(&self, model: Option<&str>, effort: Option<&str>, resume: Option<&str>) -> SessionSpec {
		SessionSpec {
			cwd: self.cwd.clone(),
			read_dirs: self.read_dirs.clone(),
			model: model.map(str::to_owned),
			effort: effort.map(str::to_owned),
			instructions: self.prompt.clone(),
			tools: self.tools.clone(),
			resume: resume.map(str::to_owned),
			persist: true,
			builtin_tools: None,
			use_own_tools: self.use_own_tools,
			web_search: self.web_search,
		}
	}

	/// The notes, what the session has not seen, the rules for a session that goes on, and the
	/// clock on the day a homework lesson is due.
	fn input(&self, seen: Option<&str>) -> Vec<Part> {
		let notes = self.notes.iter().map(|notes| Part::Text(notes.clone()));
		let rules = seen.is_some().then(|| Part::Text(self.rules.clone())).into_iter();
		let due_today = self.due_today.iter().map(|line| Part::Text(line.clone()));
		notes.chain(input_of(&self.messages, seen)).chain(rules).chain(due_today).collect()
	}
}

/// The effort a session is given: `wanted` when `model` offers it, else the model's own default
/// where the agent names one the model offers. None leaves the agent to run its default.
fn given_effort(model: Option<&Model>, wanted: Option<&str>) -> Option<String> {
	let model = model?;
	[wanted, model.default_effort.as_deref()].into_iter().flatten().find(|level| model.offers(level)).map(str::to_owned)
}

/// Looks up the model the plan runs on when needed: always on Codex (its default effort and
/// default model id come from the list), and on Claude Code only when an effort is wanted
/// (Claude Code starts a program to list models, and names no default effort).
async fn model_for(plan: &SessionPlan, wanted: Option<&str>) -> Option<Model> {
	if plan.effort.is_none() && plan.runtime.agent() == FolderAgent::Claude {
		return None;
	}
	plan.runtime.model(wanted).await.unwrap_or_else(|err| {
		eprintln!("[chat {}] the model could not be listed, so its own default runs: {err}", plan.chat_id);
		None
	})
}

/// The name a session that goes on is given for its model. One given none keeps the model it last
/// had, so the agent's own default is named too. None when that default is not known.
fn named_model<'a>(chat_id: &str, agent: FolderAgent, wanted: Option<&'a str>, default_model_id: Option<&'a str>) -> Option<&'a str> {
	let own_default = if agent == FolderAgent::Claude { Some(DEFAULT_PICK) } else { default_model_id };
	let named = wanted.or(own_default);
	if named.is_none() {
		eprintln!("[chat {chat_id}] the session could not change back to the agent's default model: default model unknown");
	}
	named
}

/// The chat's open session, when it is the one named `id`, on the plan's model and `effort` from now on:
/// a model or effort picked since its last turn applies from this one, including switching back to
/// the agent's own default. Antigravity runs a model it changes to at that model's own effort, so
/// there the effort is sent again with every model change. A change the agent refused after it was
/// sent never applied, so it is sent again. A session on another runtime than the plan's, as after
/// the learner changed the agent's start command, is let go of.
fn kept(app: &App, plan: &SessionPlan, id: &str, default_model_id: Option<&str>, effort: Option<&str>) -> Option<Arc<Session>> {
	let (chat_id, wanted) = (plan.chat_id.as_str(), plan.wanted_model());
	let mut sessions = app.turns.sessions.lock();
	if sessions.get(chat_id).is_some_and(|k| !Arc::ptr_eq(&k.runtime, &plan.runtime)) {
		sessions.remove(chat_id);
	}
	let kept = sessions.get_mut(chat_id).filter(|k| k.session.native_id() == id)?;
	kept.used = app.turns.session_uses.fetch_add(1, Ordering::SeqCst);
	let mut effort_lost = false;
	if (kept.session.take_refused(Change::Model) || kept.model.as_deref() != wanted)
		&& let Some(target) = named_model(chat_id, plan.runtime.agent(), wanted, default_model_id)
	{
		match kept.session.set_model(target) {
			Ok(()) => {
				kept.model = wanted.map(str::to_owned);
				effort_lost = plan.runtime.agent() == FolderAgent::Antigravity;
			}
			Err(err) => eprintln!("[chat {chat_id}] the session could not change its model to {target}: {err}"),
		}
	}
	if kept.session.take_refused(Change::Effort) || effort_lost || kept.effort.as_deref() != effort {
		match kept.session.set_effort(effort) {
			Ok(()) => kept.effort = effort.map(str::to_owned),
			Err(err) => eprintln!("[chat {chat_id}] the session could not change its effort to {effort:?}: {err}"),
		}
	}
	Some(kept.session.clone())
}

fn keep(app: &App, plan: &SessionPlan, effort: Option<&str>, session: &Arc<Session>) {
	let used = app.turns.session_uses.fetch_add(1, Ordering::SeqCst);
	let kept = Kept { session: session.clone(), runtime: plan.runtime.clone(), model: plan.wanted_model().map(str::to_owned), effort: effort.map(str::to_owned), used };
	app.turns.sessions.lock().insert(plan.chat_id.clone(), kept);
}

/// Closes the chats' sessions on the agents `closes` picks that no turn is using, so those agents'
/// programs stop once nothing else holds them.
fn close_idle_sessions(app: &App, closes: impl Fn(FolderAgent) -> bool) {
	let running = super::active_turns::running_chat_ids(app);
	app.turns.sessions.lock().retain(|chat_id, kept| !closes(kept.runtime.agent()) || running.contains(chat_id));
}

/// Closes the idle sessions on agents other than `agent`, which the learner just picked. One in a
/// turn closes when the turn settles.
pub(crate) fn close_other_agents_sessions(app: &App, agent: FolderAgent) {
	close_idle_sessions(app, |held| held != agent);
}

/// Closes the idle sessions on `agent`, whose program is about to be replaced. Each chat's next
/// message resumes its session on the new program.
pub(crate) fn close_agents_sessions(app: &App, agent: FolderAgent) {
	close_idle_sessions(app, |held| held == agent);
}

/// How a chat's turn opens its session.
pub(super) fn opener(app: &Arc<App>, plan: SessionPlan) -> OpenFn {
	let (app, plan) = (Arc::downgrade(app), Arc::new(plan));
	Box::new(move |opening| {
		let (app, plan) = (app.clone(), plan.clone());
		Box::pin(async move {
			let app = app.upgrade().ok_or("godspeed is closing")?;
			open(&app, &plan, opening).await
		})
	})
}

async fn open(app: &App, plan: &SessionPlan, opening: Opening) -> Result<Opened, String> {
	let chat_id = plan.chat_id.as_str();
	let wanted = plan.wanted_model();
	let model_info = model_for(plan, wanted).await;
	let default_model_id = if wanted.is_none() { model_info.as_ref().map(|model| model.id.as_str()) } else { None };
	let effort = given_effort(model_info.as_ref(), plan.effort.as_deref());
	let effort = effort.as_deref();
	if let Some((id, seen)) = plan.goes_on().filter(|_| opening == Opening::GoOn) {
		// A kept session holds what it took: a change it refused is tried again next turn.
		let session = match kept(app, plan, id, default_model_id, effort) {
			Some(session) => Ok(session),
			None => {
				let model = named_model(chat_id, plan.runtime.agent(), wanted, default_model_id);
				plan.runtime.open(plan.spec(model, effort, Some(id))).await.map(Arc::new).inspect(|session| keep(app, plan, effort, session))
			}
		};
		match session {
			Ok(session) => {
				return Ok(Opened { session, input: plan.input(seen), knew: true });
			}
			Err(err) => eprintln!("[chat {chat_id}] the chat's session could not go on ({err}); a new one starts"),
		}
	}
	let session = Arc::new(plan.runtime.open(plan.spec(wanted, effort, None)).await?);
	keep(app, plan, effort, &session);
	Ok(Opened { session, input: plan.input(None), knew: false })
}

/// Whether an error came from the session itself (prompt too long, unresumable or missing
/// session, stopped runtime, or refused sign-in), so storing it would poison later turns.
fn is_session_failure(error: &str) -> bool {
	let lower = error.to_ascii_lowercase();
	[
		"prompt is too long",
		"prompt too long",
		"context length",
		"context_length_exceeded",
		"context window",
		"too many tokens",
		"no conversation found",
		"conversation not found",
		"session not found",
		"thread not found",
		"invalid session",
		"session expired",
		"could not resume",
		"failed to resume",
		"authentication_failed",
		"authentication required",
		"not logged in",
		"isn't signed in",
		"unauthorized",
		"the agent stopped",
		"claude code stopped",
		"the claude helper stopped",
		"codex stopped",
		"antigravity stopped",
		"took too long to start responding",
	]
	.iter()
	.any(|needle| lower.contains(needle))
}

/// Settles the chat's stored agent session after a finished or failed turn. A session that
/// compacted itself, hit a session-level failure or was left before it said its turn was over is
/// cleared and evicted from memory so the next turn starts fresh; otherwise a session that
/// accepted input is saved at `seen` (never advancing past what it received).
pub(super) fn settle_turn_session(
	app: &Arc<App>,
	chat_id: &str,
	facts: &SessionPlanFacts,
	turn: Option<&SessionTurn>,
	seen: Option<&str>,
	reported: Option<&str>,
) {
	let broken = turn.is_some_and(SessionTurn::left_unfinished) || turn.and_then(SessionTurn::end_error).as_deref().is_some_and(is_session_failure) || reported.is_some_and(is_session_failure);
	let compacted = turn.is_some_and(SessionTurn::compacted) || broken;
	let received = turn.is_some_and(SessionTurn::received_input);
	let native_id = turn.filter(|_| received && seen.is_some()).and_then(SessionTurn::native_id);
	settle_session(app, chat_id, facts, native_id, if compacted { None } else { seen }, compacted);
}

/// After a turn: the session that ran it is saved on the record with the last message it saw (a
/// turn that wrote nothing keeps the record as it was, and one whose session cannot go on clears
/// the stored session and drops any cached subprocess right away), and healthy sessions close
/// after 10 idle minutes, or at once when the learner picked another agent meanwhile.
fn settle_session(app: &Arc<App>, chat_id: &str, facts: &SessionPlanFacts, native_id: Option<String>, seen: Option<&str>, compacted: bool) {
	if compacted {
		if let Err(err) = app.stores.chats.set_agent_session(chat_id, &Json::Null) {
			eprintln!("[chat {chat_id}] clearing the chat's agent session failed: {err}");
		}
		app.turns.sessions.lock().remove(chat_id);
		return;
	}
	if let Some(id) = native_id.filter(|_| seen.is_some()) {
		let stored = json!({ "agent": facts.agent, "id": id, "promptHash": facts.hash, "seen": seen });
		if let Err(err) = app.stores.chats.set_agent_session(chat_id, &stored) {
			eprintln!("[chat {chat_id}] saving the chat's agent session failed: {err}");
		}
	}
	if facts.agent == folder_agent(app).name() {
		close_when_idle(app, chat_id);
	} else {
		app.turns.sessions.lock().remove(chat_id);
	}
}

fn close_when_idle(app: &Arc<App>, chat_id: &str) {
	let Some(used) = app.turns.sessions.lock().get(chat_id).map(|k| k.used) else { return };
	let (app, chat_id) = (Arc::downgrade(app), chat_id.to_owned());
	tasks::detach("chat session", async move {
		clock::sleep(IDLE_CLOSE_MS).await;
		let Some(app) = app.upgrade() else { return };
		let mut sessions = app.turns.sessions.lock();
		if sessions.get(&chat_id).is_some_and(|k| k.used == used) {
			sessions.remove(&chat_id);
		}
	});
}

#[cfg(test)]
mod tests {
	use super::*;

	fn model(efforts: &[&str], default_effort: Option<&str>) -> Model {
		Model { id: "m".into(), name: "M".into(), default: true, efforts: efforts.iter().map(|level| (*level).to_owned()).collect(), default_effort: default_effort.map(str::to_owned) }
	}

	#[test]
	fn a_session_is_given_an_effort_its_model_offers_else_the_default_the_model_names() {
		let codex = model(&["low", "medium", "high"], Some("medium"));
		let given = |model: Option<&Model>, wanted: Option<&str>| given_effort(model, wanted);
		assert_eq!(given(Some(&codex), Some("high")).as_deref(), Some("high"));
		assert_eq!(given(Some(&codex), Some("max")).as_deref(), Some("medium"), "a level this model does not offer");
		assert_eq!(given(Some(&codex), None).as_deref(), Some("medium"));
		assert_eq!(given(Some(&model(&["low", "high"], None)), Some("max")), None, "Claude Code names no default");
		assert_eq!(given(Some(&model(&[], None)), Some("high")), None, "a model that takes no effort");
		assert_eq!(given(Some(&model(&[], Some("low"))), None), None, "nor its named default, which it does not offer");
		assert_eq!(given(None, Some("high")), None, "a model the agent did not list");
	}

	#[test]
	fn session_level_failures_are_distinguished_from_transient_errors() {
		for broken in [
			"Prompt is too long",
			"No conversation found with session ID: sess-1",
			"context_length_exceeded",
			"Claude Code stopped",
			"Antigravity stopped: broken pipe",
			"Authentication required (-32000)",
			"Not logged in · Please run /login",
			"Claude Code isn't signed in.",
			"Claude Code took too long to start responding",
		] {
			assert!(is_session_failure(broken), "expected session failure: {broken}");
		}
		for transient in ["overloaded", "The reply could not be saved.", "rate limit exceeded", "upstream 502"] {
			assert!(!is_session_failure(transient), "expected non-session error: {transient}");
		}
	}
}
