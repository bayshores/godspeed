//! One chat turn over the server-owned record (chat-handler.ts). A chat turn takes one input
//! event (text, answer, side, next, continue, opener-answer), never a client transcript; the wake
//! pipeline's steers come through here too. The event becomes record appends (written ahead,
//! before the turn runs), the turn's instructions and tools are built from the record, and the
//! turn runs on the chat's agent session as a background object that views attach to through
//! `active_turns`. Sending the event only acknowledges.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use gs_base::events::EventKind;
use gs_base::fsx::real_path;
use gs_base::locks::LockKey;
use gs_base::{ids, time};
use gs_core::contracts::chat::{ChatKind, TALK_CHAT_ID, extracts_facts};
use gs_core::messages::app_notes::app_note_for;
use gs_core::messages::attachments::PdfReader;
use gs_core::messages::input_events::{About, ChatInput, ChatInputError, TurnInput, input_appends};
use gs_core::messages::native_messages::{dangling_question_of, has_probe_done, is_side_turn, open_question_held, retry_context};
use gs_core::messages::role::Role;
use gs_core::session::jobs::steer_delivered;
use gs_core::session::prices::CallUsage;
use gs_core::session::turn_cause::{TurnCause, learner_asks, turn_cause};
use gs_core::study::topic_end::pass_stop;
use gs_engine::turn::messages::{agent_model, agent_model_id};
use gs_engine::turn::record::collect_tool_call_ids;
use gs_engine::turn::events::AgentEvent;
use gs_engine::turn::session_turn::{SessionTurn, SessionTurnSpec, TextCheck};
use gs_engine::turn::ui_stream::{SettleError, TurnSpec, run_pi_turn};
use gs_json::{Json, json};
use parking_lot::Mutex;

use super::active_turns::{ArrivingInput, StartingTurn, begin_turn, finish_turn, finish_turn_logged, remember_turn_failure, turn_started};
use super::approvals;
use super::attachments::{AttachmentError, input_files, store_attachments};
use super::compaction::{compaction_deps, ensure_compacted, kick_chat_compaction};
use super::folder_chats::{chat_folder, free_changes};
use super::homework::due_today_line_for;
use super::lesson_problems::problems_view;
use super::lesson_session::{SessionPlan, SessionPlanFacts, opener, settle_turn_session};
use super::lesson_setup::{LessonTurn, draws_figures, every_turn_rules_for, lesson_setup};
use super::test_watch;
use super::reply_nudges::{add_notes, reply_notes, take_notes};
use super::review::askable;
use super::learner_sent::{OnTheirWay, SentFrom, told_sent};
use super::turn_service::{persist_turn, trigger_extraction};
use super::turn_work;
use crate::App;
use crate::app::settings_record::agent_use_own_tools;
use crate::app::agent_actions::record_answer;
use crate::app::agent_folder::{chat_effort, chat_model, start_model, working_folder};
use crate::app::agents;
use crate::app::today_note::today_note_for;
use crate::graph::progress::lesson_ended;
use crate::spaces::citations::{check_cites, mark_notes};
use crate::jobs::{hand_off_eligible, note_steers_durable, prepare_turn_steers, settle_steers};

/// The live update window of a turn's stream.
const UPDATE_FLUSH_MS: i64 = 100;
const NOT_SAVED: &str = "Your input could not be saved. Please try again.";
const UNKNOWN_CHAT: &str = "Unknown chat";
/// What the chat's page says, beside Try again, when what the learner sent is saved but got no turn.
const NOT_STARTED: &str = "What you sent is saved, but the reply did not start.";
/// Ask Teacher on a question from earlier that is no longer the open one.
pub const REVIEW_NOT_OPEN: &str = "That question from earlier is not open";

/// What a message to the old Talk chat answers.
const TALK_REPLACED: &str = "Talk was replaced by chats.";
/// Said for a chat from before every chat had a space, which reads only until it is moved into one.
pub(crate) const IN_NO_SPACE: &str = "Move this chat into a space to go on with it.";

/// Why `chat` takes no turn and no write from the learner, or None when it does: a chat in no
/// space reads only until it is moved into one. A turn, Discard problem, ending a plan
/// and showing a held demo each ask this; a turn's own writes come after its ask.
pub(crate) fn read_only(chat: &Json) -> Option<&'static str> {
	chat["spaceId"].as_str().is_none_or(str::is_empty).then_some(IN_NO_SPACE)
}
/// Refusal returned immediately when a job-woken turn asks the learner for permission.
const JOB_ASK_REFUSAL: &str = "The learner did not start this turn; say in your reply what you want to run.";

/// How a chat's input ends: its turn started, or why not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnStartOutcome {
	/// The input was saved and its turn started, or saved with no turn while a sibling question waits.
	Accepted,
	/// A turn already runs for this chat.
	Busy,
	/// The input was saved, but its turn did not start: sending it again would save it twice.
	NotStarted,
	/// Turned away with a sentence worded for the learner, such as a file that is not a PDF.
	ForLearner(String),
	/// Turned away or failed; the reason is for the log.
	Refused(String),
}

type StartFuture = Pin<Box<dyn Future<Output = TurnStartOutcome> + Send>>;

/// The turn composition: one input event, sent `from` the window or a terminal, its record appends,
/// one agent turn in the background. Every view is told who sent it once it is saved. Also the wake
/// pipeline's entry (`TurnInput::Steers`, sent from no view: its views heard of each steer as it
/// was steered). Runs on its own task once polled: a request whose client went away is dropped at
/// its next await, and the learner's input must still be saved and its turn run.
pub fn handle_chat_input(app: &Arc<App>, chat_id: &str, input: TurnInput, from: Option<SentFrom>) -> StartFuture {
	handle_tracked_input(app, chat_id, input, from, OnTheirWay::default())
}

/// `handle_chat_input` for a sender that may take the words back while they are on their `way`.
pub fn handle_tracked_input(app: &Arc<App>, chat_id: &str, input: TurnInput, from: Option<SentFrom>, way: OnTheirWay) -> StartFuture {
	let (app, chat_id) = (app.clone(), chat_id.to_owned());
	let saves = way.clone();
	Box::pin(async move { gs_base::tasks::spawn("chat", async move { run(&app, &chat_id, input, from, &saves).await }).await.unwrap_or_else(|err| task_failed(err, way.arrived())) })
}

async fn run(app: &Arc<App>, chat_id: &str, input: TurnInput, from: Option<SentFrom>, way: &OnTheirWay) -> TurnStartOutcome {
	// An older build's Talk chat is kept as it was.
	if chat_id == TALK_CHAT_ID {
		return TurnStartOutcome::Refused(TALK_REPLACED.to_owned());
	}
	let Some(chat) = app.stores.chats.get_chat(chat_id) else {
		return TurnStartOutcome::Refused(UNKNOWN_CHAT.to_owned());
	};
	if let Some(why) = read_only(&chat) {
		return TurnStartOutcome::ForLearner(why.to_owned());
	}

	let arriving = ArrivingInput::new(app, chat_id);
	if from.is_some() {
		arriving.after_stopped().await;
	}

	// The learner's files first: nothing may run between the record read below and the
	// write-ahead.
	let mut attachments = Vec::new();
	if let Some(files) = input_files(&input) {
		let mut save = |name: &str, bytes: &[u8]| app.stores.chats.save_attachment(chat_id, name, bytes).map(|p| p.to_string_lossy().into_owned());
		match store_attachments(files, PdfReader::PdfTool, &mut save) {
			Ok(parts) => attachments = parts,
			Err(AttachmentError::Input(err)) => return TurnStartOutcome::ForLearner(err.0),
			Err(AttachmentError::Save(err)) => return failed(err),
		}
	}
	let effective = match app.stores.settings.effective_settings() {
		Ok(effective) => effective,
		Err(err) => return failed(err),
	};

	// The compaction gate: a record still over the threshold is shortened now, at once (no
	// model). It runs before the appends and begin_turn, and the record is read again after it.
	ensure_compacted(app, &compaction_deps(&effective), chat_id);

	let landed = match write_ahead(app, chat_id, &input, &attachments, from, way) {
		Ok(landed) => landed,
		Err(outcome) => return outcome,
	};
	arriving.turn_began();
	match start_turn(app, chat_id, &input, &effective, landed) {
		Ok(()) => TurnStartOutcome::Accepted,
		Err(err) => {
			eprintln!("[chat {chat_id}] turn failed to start: {err}");
			TurnStartOutcome::NotStarted
		}
	}
}

/// An unexpected error while taking the input, logged.
fn failed(err: impl std::fmt::Display) -> TurnStartOutcome {
	eprintln!("chat turn error: {err}");
	TurnStartOutcome::Refused(err.to_string())
}

/// The turn's task ended without an outcome, as a panic does. Once the input was `saved`, the chat
/// holds the learner's words.
fn task_failed(err: impl std::fmt::Display, saved: bool) -> TurnStartOutcome {
	if !saved {
		return failed(err);
	}
	eprintln!("chat turn error once the input was saved: {err}");
	TurnStartOutcome::NotStarted
}

/// The input as it landed: the record it was read from, its appends, the saved list, why it ran,
/// and the `StartingTurn` guard that releases the chat if startup aborts or panics.
struct Landed {
	record: Json,
	appends: Vec<Json>,
	merged: Vec<Json>,
	cause: TurnCause,
	starting: StartingTurn,
}

/// Saves the chat's `messages`, the input among them, unless its sender took it back.
fn save_input(app: &App, chat_id: &str, messages: &[Json], way: &OnTheirWay) -> Result<(), TurnStartOutcome> {
	way.save(|| app.stores.chats.save_messages(chat_id, messages)).map_err(|err| {
		eprintln!("[chat {chat_id}] write-ahead persist failed: {err}");
		TurnStartOutcome::Refused(NOT_SAVED.to_owned())
	})
}

/// Turns the input into record appends and writes them ahead of the turn, under the chat's lock,
/// then tells the views who sent it, before its turn starts. Err is how the input ends without a
/// turn (refusals, the deferred answer, a busy chat).
fn write_ahead(app: &Arc<App>, chat_id: &str, input: &TurnInput, attachments: &[Json], from: Option<SentFrom>, way: &OnTheirWay) -> Result<Landed, TurnStartOutcome> {
	let _guard = app.locks.lock(LockKey::Chat(chat_id));
	let Some(mut record) = app.stores.chats.get_chat(chat_id) else { return Err(TurnStartOutcome::Refused(UNKNOWN_CHAT.to_owned())) };
	// His own input goes on from a stop that waits: Keep going is saved first, so the sitting and
	// the [Resumed] line count from it. Try again is no input of his.
	if let TurnInput::Chat(chat) = input
		&& !matches!(chat, ChatInput::Continue)
		&& let Some(kept) = pass_stop(record["messages"].items())
		&& let Some(list) = record.get_mut("messages").and_then(Json::as_arr_mut)
	{
		list.push(kept);
	}
	let messages = record["messages"].as_arr().cloned().unwrap_or_default();

	// Ask Teacher on a question from earlier: it must still be askable, and its note carries it whole.
	let asked = match input {
		TurnInput::Chat(ChatInput::Text { about: Some(About::Review { of, .. }), .. }) => match askable(app, chat_id, &record, of) {
			Ok(Some(open)) => Some(open),
			Ok(None) => return Err(TurnStartOutcome::Refused(REVIEW_NOT_OPEN.to_owned())),
			Err(err) => return Err(failed(err)),
		},
		_ => None,
	};

	// A pick names one of the lesson's problems.
	if let TurnInput::Chat(ChatInput::Open { number }) = input {
		let view = problems_view(app, &record);
		if !view.is_some_and(|v| v["problems"].items().iter().any(|p| p["number"].as_str() == Some(number.as_str()))) {
			return Err(TurnStartOutcome::Refused(format!("no problem numbered {number}")));
		}
	}

	// The wake carries every queued marker; one already in the record is a re-fire.
	let mut appends = match input {
		TurnInput::Steers(steers) => steers.iter().filter(|s| !steer_delivered(&messages, s["id"].str_or_empty())).cloned().collect(),
		TurnInput::Chat(chat) => input_appends(&record, chat, attachments).map_err(|ChatInputError(message)| TurnStartOutcome::Refused(message))?,
	};

	// What the open problem's test last gave, for the app note, while the teacher has not heard.
	let (test_run, test_note) = test_watch::news(app, &record, chat_id).unzip();
	let mut test_told = None;

	// The [Today] note goes right before a learner message when the day, the open deadlines or a
	// compaction call for a fresh one. The app note goes there too.
	if let TurnInput::Chat(chat @ (ChatInput::Text { .. } | ChatInput::Side { .. } | ChatInput::Idea { .. } | ChatInput::Next | ChatInput::Open { .. })) = input {
		let at = appends.len().saturating_sub(1);
		let notes = today_note_for(app, &record).into_iter().chain(app_note_for(&record, chat, asked.as_ref(), test_note.clone()));
		appends.splice(at..at, notes);
		test_told = test_run;
	}
	let mut merged: Vec<Json> = messages.iter().chain(&appends).cloned().collect();

	// An answer that leaves a sibling question waiting starts no turn: the last answer fires the
	// one reaction turn with every result next to its calls.
	let sibling_waits = matches!(input, TurnInput::Chat(ChatInput::Answer { .. })) && dangling_question_of(&merged).is_some();
	// The app note follows the batch's last answer, where the agent reads it with the answers; none
	// sits between two results of one call batch.
	if let TurnInput::Chat(chat @ ChatInput::Answer { .. }) = input
		&& !sibling_waits
		&& let Some(note) = app_note_for(&record, chat, None, test_note)
	{
		appends.push(note.clone());
		merged.push(note);
		test_told = test_run;
	}
	if let TurnInput::Chat(ChatInput::Answer { answer, .. }) = input
		&& sibling_waits
	{
		save_input(app, chat_id, &merged, way)?;
		record_answer(app, &record, answer);
		if let Some(from) = from {
			told_sent(app, chat_id, from, &appends, false);
		}
		app.events.emit(EventKind::RecordChanged, json!({ "chatId": chat_id }));
		return Err(TurnStartOutcome::Accepted);
	}

	// One turn per chat: a second request means a stale client raced a live one.
	let cause = turn_cause(input, &messages);
	let Some(mut starting) = begin_turn(app, chat_id, cause) else {
		eprintln!("[chat {chat_id}] turn already in flight — request rejected");
		return Err(TurnStartOutcome::Busy);
	};
	if let Err(refused) = save_input(app, chat_id, &merged, way) {
		drop(_guard);
		// The begun turn is announced and settled, as Node's begin and end did.
		turn_started(app, &starting);
		drop(starting);
		return Err(refused);
	}
	if let Some(from) = from {
		starting.settle_unstarted_with(NOT_STARTED);
		told_sent(app, chat_id, from, &appends, false);
	}
	turn_started(app, &starting);
	if let TurnInput::Chat(ChatInput::Answer { answer, .. }) = input {
		record_answer(app, &record, answer);
	}
	if let Some(run) = test_told {
		test_watch::told(app, chat_id, run);
	}
	note_steers_durable(app, chat_id, &merged);
	Ok(Landed { record, appends, merged, cause, starting })
}

/// Each text has its source marks checked. A finished one notes what was removed for the next reply:
/// the words of one still coming are checked again, and the teacher is told once.
fn cites_check(app: &Arc<App>, chat_id: &str) -> TextCheck {
	let (app, chat_id) = (Arc::downgrade(app), chat_id.to_owned());
	Box::new(move |text: &str, finished: bool| {
		let Some(app) = app.upgrade() else { return text.to_owned() };
		let checked = check_cites(&app, text);
		if finished {
			add_notes(&app, &chat_id, [mark_notes(&checked)]);
		}
		checked.text
	})
}

/// Builds the turn on the chat's agent session and starts it as a background object.
fn start_turn(app: &Arc<App>, chat_id: &str, input: &TurnInput, effective: &Json, landed: Landed) -> Result<(), String> {
	let Landed { record, appends, merged, cause, starting } = landed;
	let kind = ChatKind::of(&record);
	// Try again runs again from before a failed or stopped reply, on a new session.
	let fresh = matches!(input, TurnInput::Chat(ChatInput::Continue));
	let context: Vec<Json> = if fresh { retry_context(&merged).to_vec() } else { merged.clone() };
	let held_open = open_question_held(&context);
	let side_turn = is_side_turn(&context) || (matches!(input, TurnInput::Steers(_)) && held_open);
	let (model, model_id) = (agent_model(), agent_model_id());
	let runtime = agents::runtime(app);
	let agent = runtime.agent();
	let teaching = has_probe_done(&merged);
	// A chat started from the learner's terminal works in its own folder and reads godspeed's.
	let godspeed_folder = working_folder(app)?;
	let folder = chat_folder(&record, &app.paths.home, &godspeed_folder);
	let setup = lesson_setup(app, &record, effective, LessonTurn { chat_id: chat_id.to_owned(), teaching, side_turn, folder: folder.clone(), look: false, learner_asks: learner_asks(input) });
	let figures = draws_figures(&setup);
	let free_writes = folder.as_ref().filter(|folder| folder.free_writes).map(|folder| folder.path.clone());
	let attachments = app.stores.chats.attachments_dir(chat_id)?;
	let (cwd, read_dirs) = match folder {
		Some(folder) => (folder.path, vec![attachments, godspeed_folder]),
		None => (godspeed_folder, vec![attachments]),
	};
	let works_in = real_path(&cwd).unwrap_or_else(|| cwd.clone());
	let plan = SessionPlan {
		chat_id: chat_id.to_owned(),
		runtime,
		cwd,
		read_dirs,
		model: chat_model(&record, agent, start_model(app, agent)),
		effort: chat_effort(app, &record, agent),
		tools: setup.host.specs(),
		prompt: setup.prompt,
		stored: record["agentSession"].clone(),
		messages: context,
		fresh,
		notes: take_notes(app, chat_id),
		rules: every_turn_rules_for(app, &record, effective, figures),
		due_today: due_today_line_for(app, &record),
		use_own_tools: agent_use_own_tools(app),
		web_search: setup.web_search,
	};
	let facts = plan.facts();
	let turn = SessionTurn::new(SessionTurnSpec {
		open: opener(app, plan),
		host: setup.host,
		check_text: cites_check(app, chat_id),
		model,
		used_tool_call_ids: collect_tool_call_ids(&merged),
		refuse_asks: (cause == TurnCause::Job).then(|| JOB_ASK_REFUSAL.to_owned()),
		allow_asks: free_writes.map(|folder| free_changes(app, chat_id, folder, works_in.clone())),
		approve: Some(approvals::approve_turn(app, chat_id.to_owned())),
	});

	turn.subscribe(turn_work::listener(app, chat_id, record["spaceId"].as_str()));
	// First: the watch has ended by the time the tool shows as a step.
	turn.on_desk(test_watch::desk_listener(app, chat_id, works_in));
	turn.on_desk(turn_work::desk_listener(app, chat_id));
	let steps = collect_usage_and_notes(app, chat_id, kind == ChatKind::Chat, &turn);

	let steerable = !side_turn || held_open;
	// Restored before attaching the handle, so a disk failure aborts startup via `StartingTurn`.
	if steerable {
		let wake_ids = matches!(input, TurnInput::Steers(_)).then(|| appends.iter().filter_map(|m| m["id"].as_str().map(str::to_owned)).collect());
		let allow_deferred = !matches!(input, TurnInput::Steers(_) | TurnInput::Chat(ChatInput::Continue));
		prepare_turn_steers(app, chat_id, &turn, allow_deferred, wake_ids.as_ref())?;
	}

	let settle = Settle { app: Arc::downgrade(app), chat_id: chat_id.to_owned(), turn: Arc::downgrade(&turn), session: Arc::new(facts), session_settled: Arc::new(AtomicBool::new(false)) };
	let failure = settle.clone();
	let finish = settle.clone();
	let scope = record["spaceId"].as_str().map(str::to_owned);
	let graph_enabled = effective["graph"]["enabled"].truthy();
	let chunk_tokens = effective["graph"]["extractionChunkTokens"].as_f64().unwrap_or_default();
	let turn_usage_id = ids::uuid();
	let format_tool = super::step_names::stream_tool_formatter(app, scope.clone());
	let handle = run_pi_turn(TurnSpec {
		turn,
		on_error: Box::new({
			let chat_id = chat_id.to_owned();
			let app = Arc::downgrade(app);
			move |err| {
				eprintln!("[chat {chat_id}] turn error: {err}");
				let text = Some(err.trim()).filter(|s| !s.is_empty()).unwrap_or("An error occurred.").to_owned();
				// Remembered so a view that attaches after the turn ended still shows it.
				if let Some(app) = app.upgrade() {
					remember_turn_failure(&app, &chat_id, &text);
				}
				text
			}
		}),
		on_settle_error: Box::new(settlement_error_text),
		on_settle_failure: Box::new(move |err, reported| failure.failed(err, reported)),
		on_finish: Box::new(move |turn_messages| {
			let Some(app) = finish.app.upgrade() else { return Ok(()) };
			let steps = steps.lock().clone();
			let usage = Usage { id: &turn_usage_id, model: &model_id, steps: &steps };
			finish.finished(&app, &turn_messages, usage, graph_enabled.then_some((scope.as_deref(), chunk_tokens)))
		}),
		update_flush_ms: UPDATE_FLUSH_MS,
		format_tool: Some(format_tool),
	});
	starting.attach_handle(handle.clone(), steerable);
	// Steered after attaching (so `live_agent` sees this handle) and before `start()` (so pending
	// markers ride the turn's first call).
	if steerable {
		hand_off_eligible(app, chat_id, handle.turn());
	}
	handle.start();
	starting.mark_started();
	Ok(())
}

/// Collects finished assistant step usage and queues Chat reply notes for the next turn.
fn collect_usage_and_notes(app: &Arc<App>, chat_id: &str, chat: bool, turn: &SessionTurn) -> Arc<Mutex<Vec<Json>>> {
	let steps: Arc<Mutex<Vec<Json>>> = Arc::default();
	let sink = steps.clone();
	let (notes_app, notes_chat) = (Arc::downgrade(app), chat_id.to_owned());
	turn.subscribe(Arc::new(move |event: &AgentEvent| {
		let AgentEvent::MessageEnd(message) = event else { return };
		if !Role::Assistant.is(message) {
			return;
		}
		if message.get("usage").is_some() && message["stopReason"].as_str() != Some("aborted") {
			sink.lock().push(CallUsage::from_model_usage(&message["usage"]).to_json());
		}
		let text: String = message["content"].items().iter().filter(|b| b["type"].as_str() == Some("text")).map(|b| b["text"].str_or_empty()).collect();
		// The prose checks apply to Chat sessions.
		if let Some(app) = notes_app.upgrade().filter(|_| chat && !text.trim().is_empty()) {
			add_notes(&app, &notes_chat, reply_notes(&app, &notes_chat, message, &text));
		}
	}));
	steps
}

/// What views see when settlement failed.
fn settlement_error_text(err: &SettleError) -> String {
	match err {
		SettleError::NotSaved => err.to_string(),
		SettleError::Other(_) => "An error occurred.".to_owned(),
	}
}

struct Usage<'a> {
	id: &'a str,
	model: &'a str,
	steps: &'a [Json],
}

/// The turn's settle paths. Weak links: the running turn must not keep the app or itself alive.
#[derive(Clone)]
struct Settle {
	app: Weak<App>,
	chat_id: String,
	turn: Weak<SessionTurn>,
	session: Arc<SessionPlanFacts>,
	session_settled: Arc<AtomicBool>,
}

impl Settle {
	/// Shared teardown for succeeded and failed settlement: atomically finishes the active turn
	/// (applying any parked dismissal, saving the learner's lines it left out and recording
	/// `failure`), then settles job steers.
	fn complete(&self, app: &Arc<App>, persisted: &[Json], turn: Option<&Arc<SessionTurn>>, failure: Option<&str>) -> Result<(), String> {
		let chat_id = self.chat_id.as_str();
		match failure {
			None => finish_turn(app, chat_id)?,
			Some(text) => finish_turn_logged(app, chat_id, Some(text)),
		}
		settle_steers(app, chat_id, persisted, failure.is_some(), turn);
		Ok(())
	}

	/// Persist and finish, in the order that makes "turn-settled" imply durable truth: persist,
	/// usage, extraction, atomic parked-dismissal apply and turn release, job steer settlement,
	/// then vault queueing and the compaction kick.
	fn finished(&self, app: &Arc<App>, turn_messages: &[Json], usage: Usage, extraction: Option<(Option<&str>, f64)>) -> Result<(), SettleError> {
		let chat_id = self.chat_id.as_str();
		let stamped = persist_turn(app, chat_id, 0, turn_messages)?;
		let turn = self.turn.upgrade();
		// The session saw the turn's own messages, up to its last, only when it accepted input.
		let seen = stamped.last().and_then(|m| m["id"].as_str());
		settle_turn_session(app, chat_id, &self.session, turn.as_deref(), seen, None);
		self.session_settled.store(true, Ordering::SeqCst);
		let saved_record = app.stores.chats.get_chat(chat_id);
		let durable = saved_record.as_ref().and_then(|r| r["messages"].as_arr().cloned());
		note_steers_durable(app, chat_id, durable.as_deref().unwrap_or(&stamped));
		// The provenance message is the turn's first new assistant message.
		if let Some(response) = stamped.iter().find(|m| Role::Assistant.is(m))
			&& !usage.steps.is_empty()
		{
			let entry = json!({ "id": usage.id, "messageId": response["id"], "at": time::iso_now(), "model": usage.model, "steps": usage.steps.to_vec() });
			app.stores.chats.append_turn_usage(chat_id, &entry)?;
		}
		if let Some((scope, chunk_tokens)) = extraction
			&& saved_record.as_ref().is_some_and(extracts_facts)
		{
			trigger_extraction(app, chat_id, scope, chunk_tokens);
		}
		self.complete(app, &stamped, turn.as_ref(), None)?;
		if lesson_ended(app, chat_id) {
			crate::vault::queue_lesson(app, chat_id);
		}
		kick_chat_compaction(app, chat_id);
		Ok(())
	}

	/// Settlement failed: release the chat and keep a notice for a view that attaches late.
	fn failed(&self, err: &SettleError, reported: Option<&str>) {
		let Some(app) = self.app.upgrade() else { return };
		let chat_id = self.chat_id.as_str();
		let notice = reported.map_or_else(|| settlement_error_text(err), str::to_owned);
		// The save may have landed before later bookkeeping failed: reconcile against what is on disk.
		let persisted = app.stores.chats.get_chat(chat_id).and_then(|r| r["messages"].as_arr().cloned()).unwrap_or_default();
		let turn = self.turn.upgrade();
		if !self.session_settled.swap(true, Ordering::SeqCst) {
			let seen = self.session.last_sent.as_deref().filter(|id| persisted.iter().any(|m| m["id"].as_str() == Some(*id)));
			settle_turn_session(&app, chat_id, &self.session, turn.as_deref(), seen, reported);
		}
		let _ = self.complete(&app, &persisted, turn.as_ref(), Some(&notice));
	}
}

#[cfg(test)]
mod tests {
	use gs_base::clock;
	use gs_core::messages::attachments::ChatAttachment;
	use gs_json::stringify;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::turns::active_turns::{SettledTurn, attach_turn, is_turn_running, turn_failure};
	use crate::turns::approvals::answer_approval;

	fn lesson(app: &App) -> String {
		let space_id = app.stores.spaces.create_space(&gs_json::json!({ "name": "Math" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores.chats.create_chat("Sets", None, Some(&space_id), None, &[]).unwrap()["id"].as_str().unwrap().to_owned()
	}

	fn text(text: &str) -> TurnInput {
		TurnInput::Chat(ChatInput::Text { text: text.to_owned(), attachments: None, about: None })
	}

	/// Writes `input` ahead for a sender that never takes it back.
	fn write_ahead(app: &Arc<App>, chat_id: &str, input: &TurnInput, attachments: &[Json], from: Option<SentFrom>) -> Result<Landed, TurnStartOutcome> {
		super::write_ahead(app, chat_id, input, attachments, from, &OnTheirWay::default())
	}

	fn saved(app: &App, chat_id: &str, text: &str) -> bool {
		app.stores.chats.get_chat(chat_id).is_some_and(|record| stringify(&record["messages"]).contains(text))
	}

	#[test]
	fn a_turn_whose_task_broke_off_once_the_input_was_saved_says_it_is_saved() {
		assert_eq!(task_failed("the turn panicked", true), TurnStartOutcome::NotStarted, "sending it again would save it twice");
		assert_eq!(task_failed("the turn panicked", false), TurnStartOutcome::Refused("the turn panicked".to_owned()));
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn only_a_refusal_worded_for_the_learner_gives_its_sentence() {
		let root = scratch_dir("chat-refusal");
		let app = test_app(&root);
		let chat_id = lesson(&app);
		let file = ChatAttachment { name: "b.pdf".to_owned(), mime_type: "application/pdf".to_owned(), data: String::new() };
		let bad_file = handle_chat_input(&app, &chat_id, TurnInput::Chat(ChatInput::Text { text: "Look".to_owned(), attachments: Some(vec![file]), about: None }), Some(SentFrom::Window)).await;
		assert_eq!(bad_file, TurnStartOutcome::ForLearner("b.pdf is not a PDF.".to_owned()));
		let unknown = handle_chat_input(&app, "no-such-chat", text("Hi"), Some(SentFrom::Window)).await;
		assert_eq!(unknown, TurnStartOutcome::Refused(UNKNOWN_CHAT.to_owned()));
	}

	/// A chat in no space is read-only: no turn starts in it, its words are not saved, and the
	/// learner is told how to go on with it.
	#[tokio::test(flavor = "multi_thread")]
	async fn a_chat_in_no_space_takes_no_turn_and_says_how_to_go_on() {
		let root = scratch_dir("chat-no-space");
		let app = test_app(&root);
		let chat_id = app.stores.chats.create_chat("Logarithms", None, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		let sent = handle_chat_input(&app, &chat_id, text("What is a log?"), Some(SentFrom::Window)).await;
		assert_eq!(sent, TurnStartOutcome::ForLearner("Move this chat into a space to go on with it.".to_owned()), "a turn began in a chat in no space");
		assert!(!saved(&app, &chat_id, "What is a log?"), "the words were saved in a read-only chat");
		assert!(!is_turn_running(&app, &chat_id));
	}

	/// The other writers of a chat's messages keep the same rule: Discard problem and
	/// End plan leave a chat in no space as it was, and say how to go on with it.
	#[test]
	fn a_chat_in_no_space_takes_no_discard_or_plan_end() {
		use gs_core::messages::input_events::DismissInput;

		use crate::turns::chats::end_chat_plan;
		use crate::turns::lesson_events::{DismissOutcome, dismiss_problem};

		let root = scratch_dir("chat-no-space-writers");
		let app = test_app(&root);
		let chat_id = app.stores.chats.create_chat("Logarithms", Some("study"), None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		let messages = [
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "number": "1", "question": "Solve log x = 2." } }], "timestamp": 2 }),
			json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "details": { "part": "problem" }, "isError": false, "timestamp": 2 }),
		];
		app.stores.chats.save_tree(&chat_id, &json!({ "nodes": [{ "id": "log", "title": "Logarithms" }], "edges": [] })).unwrap();
		app.stores.chats.save_messages(&chat_id, &messages).unwrap();
		let before = app.stores.chats.get_chat(&chat_id).unwrap()["messages"].clone();
		let outcomes = (dismiss_problem(&app, &chat_id, DismissInput { problem_call_id: "p1".to_owned() }), end_chat_plan(&app, &chat_id));
		let refused = (Ok(DismissOutcome::Refused(IN_NO_SPACE.to_owned())), Err(IN_NO_SPACE.to_owned()));
		assert_eq!(outcomes, refused, "a writer took a chat in no space");
		assert_eq!(app.stores.chats.get_chat(&chat_id).unwrap()["messages"], before, "a writer changed a chat in no space");
	}

	/// The input is in the record though its reply never began, so the chat's page says so instead
	/// of the learner's words going back in the box. The settle tells it too, for a view that hears
	/// of the turn only from its events.
	#[tokio::test(flavor = "multi_thread")]
	async fn a_saved_input_whose_reply_does_not_start_leaves_the_chat_saying_so() {
		let root = scratch_dir("chat-reply-not-started");
		let app = test_app(&root);
		let chat_id = lesson(&app);
		// A file where the chat's own folder goes keeps its turn from starting.
		gs_base::fsx::write_text_atomic(&app.paths.chats.join(&chat_id), "").unwrap();
		let mut events = app.events.subscribe();
		let sent = handle_chat_input(&app, &chat_id, text("What is a set?"), Some(SentFrom::Window)).await;
		assert_eq!(sent, TurnStartOutcome::NotStarted);
		assert!(saved(&app, &chat_id, "What is a set?"));
		assert_eq!(turn_failure(&app, &chat_id).as_deref(), Some(NOT_STARTED));
		let told: Vec<Option<String>> = std::iter::from_fn(|| events.try_recv().ok()).filter(|e| e.kind == EventKind::TurnSettled).map(|e| SettledTurn::of(&e.payload).unwrap().failure).collect();
		assert_eq!(told, [Some(NOT_STARTED.to_owned())]);
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn a_turn_whose_start_panics_releases_its_chat() {
		let root = scratch_dir("chat-unstarted");
		let app = test_app(&root);
		let chat_id = lesson(&app);
		let starting = begin_turn(&app, &chat_id, TurnCause::First).unwrap();
		let running = gs_base::tasks::spawn("test", async move {
			let _guard = starting;
			panic!("the agent could not be built");
		});
		assert!(running.await.unwrap_err().is_panic());
		assert!(!is_turn_running(&app, &chat_id));
		assert!(attach_turn(&app, &chat_id, None).await.is_none());
	}

	#[cfg(unix)]
	#[test]
	fn a_write_ahead_that_cannot_save_still_announces_its_turn() {
		use std::os::unix::fs::PermissionsExt;
		let root = scratch_dir("chat-not-saved");
		let app = test_app(&root);
		let chat_id = lesson(&app);
		let mut events = app.events.subscribe();
		// The record stays readable, but nothing new can be written beside it.
		let set_mode = |mode| std::fs::set_permissions(&app.paths.chats, std::fs::Permissions::from_mode(mode)).unwrap();
		set_mode(0o555);
		let written = write_ahead(&app, &chat_id, &text("What is a set?"), &[], None).err();
		set_mode(0o755);
		assert_eq!(written, Some(TurnStartOutcome::Refused(NOT_SAVED.to_owned())));
		let turn_events: Vec<EventKind> = std::iter::from_fn(|| events.try_recv().ok()).map(|e| e.kind).filter(|kind| matches!(kind, EventKind::TurnStarted | EventKind::TurnSettled)).collect();
		assert_eq!(turn_events, [EventKind::TurnStarted, EventKind::TurnSettled]);
		assert!(!is_turn_running(&app, &chat_id));
	}

	#[test]
	fn a_pick_names_one_of_the_lessons_problems() {
		let root = scratch_dir("chat-open-pick");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		let sheet = json!({ "id": "f_test", "origin": "copied", "name": "Practice.pdf", "path": "p", "kind": "info", "contentFp": "x", "status": "ready", "addedAt": "t" });
		app.stores.spaces.save_files(&space_id, vec![sheet], &[]).unwrap();
		let deadline_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "HW6", "kind": "homework", "date": "2099-01-15" })).unwrap()["id"].str_or_empty().to_owned();
		let homework = app.stores.chats.create_chat("HW6", Some("homework"), Some(&space_id), Some(&deadline_id), &[]).unwrap();
		let on_files = app.stores.chats.create_chat("Practice", Some("study"), Some(&space_id), None, &["f_test".to_owned()]).unwrap();
		for chat in [homework, on_files] {
			let problems = super::super::lesson_problems::lesson_problem_list(&app, &chat).unwrap();
			assert_eq!(problems.post(&[json!({ "number": "2b", "title": "Sums", "text": "Sum 1 to n." })]), None);
			problems.mark_done("2b");
			let chat_id = chat["id"].str_or_empty().to_owned();
			let pick = |number: &str| TurnInput::Chat(ChatInput::Open { number: number.to_owned() });
			let refused = write_ahead(&app, &chat_id, &pick("7"), &[], None).err();
			assert_eq!(refused, Some(TurnStartOutcome::Refused("no problem numbered 7".to_owned())));
			let opened = write_ahead(&app, &chat_id, &pick("2b"), &[], None).err();
			assert_eq!(opened, None, "a done one opens again");
			assert_eq!(custom_types(&app, &chat_id).last().map(String::as_str), Some("practice-next"), "{:?}", chat["kind"]);
		}
	}

	/// A stop a day ago that he kept going from an hour ago, then `tail`.
	fn resumed_lesson(app: &App, tail: Vec<Json>) -> String {
		let (day_ago, hour_ago) = (clock::now_ms() - 24 * 3_600_000, clock::now_ms() - 3_600_000);
		let mut messages = vec![
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "solved" } }], "timestamp": day_ago }),
			json!({ "role": "toolResult", "toolCallId": "c1", "toolName": "conclude", "details": { "stop": { "kind": "topic", "nodeId": "reg", "activeMinutes": 30, "at": time::iso(day_ago) } }, "isError": false, "timestamp": day_ago }),
			json!({ "role": "custom", "customType": "keep-going", "content": "", "details": { "stopOf": "c1", "at": time::iso(hour_ago) }, "timestamp": hour_ago }),
		];
		messages.extend(tail);
		let chat_id = lesson(app);
		app.stores.chats.save_messages(&chat_id, &messages).unwrap();
		chat_id
	}

	fn custom_types(app: &App, chat_id: &str) -> Vec<String> {
		let record = app.stores.chats.get_chat(chat_id).unwrap();
		record["messages"].as_arr().unwrap().iter().map(|m| m["customType"].as_str().or(m["role"].as_str()).unwrap_or_default().to_owned()).collect()
	}

	#[test]
	fn the_app_note_goes_before_his_message_and_after_his_answer() {
		let root = scratch_dir("chat-app-note");
		let app = test_app(&root);
		let typed = resumed_lesson(&app, Vec::new());
		assert!(write_ahead(&app, &typed, &text("Where were we?"), &[], None).is_ok());
		assert_eq!(custom_types(&app, &typed)[3..], ["today-context", "app-note", "user"]);

		let quiz = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": {} }], "stopReason": "toolUse", "timestamp": clock::now_ms() });
		let hinted = resumed_lesson(&app, vec![quiz.clone()]);
		let hint = TurnInput::Chat(ChatInput::Side { text: "Give me a hint".to_owned(), attachments: None });
		assert!(write_ahead(&app, &hinted, &hint, &[], None).is_ok());
		assert_eq!(custom_types(&app, &hinted)[4..], ["today-context", "app-note", "user"], "a side question carries the same notes");

		let answered = resumed_lesson(&app, vec![quiz]);
		let answer = TurnInput::Chat(ChatInput::Answer { tool_call_id: "q1".to_owned(), answer: json!({ "kind": "quiz", "dontKnow": true }), attachments: None });
		assert!(write_ahead(&app, &answered, &answer, &[], None).is_ok());
		let types = custom_types(&app, &answered);
		assert_eq!(types[types.len() - 2..], ["toolResult", "app-note"]);
		let record = app.stores.chats.get_chat(&answered).unwrap();
		assert_eq!(record["messages"].as_arr().unwrap().last().unwrap()["content"], json!("[Resumed] He came back to this session after a stop."));
	}

	#[test]
	fn his_message_at_a_stop_saves_keep_going_first_and_try_again_does_not() {
		let root = scratch_dir("chat-pass-stop");
		let app = test_app(&root);
		let day_ago = clock::now_ms() - 24 * 3_600_000;
		let stopped = vec![
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "solved" } }], "timestamp": day_ago }),
			json!({ "role": "toolResult", "toolCallId": "c1", "toolName": "conclude", "details": { "stop": { "kind": "topic", "nodeId": "reg", "activeMinutes": 30, "at": time::iso(day_ago) } }, "isError": false, "timestamp": day_ago }),
		];
		let chat_id = lesson(&app);
		app.stores.chats.save_messages(&chat_id, &stopped).unwrap();
		assert!(write_ahead(&app, &chat_id, &TurnInput::Chat(ChatInput::Continue), &[], None).is_ok());
		assert!(!custom_types(&app, &chat_id).iter().any(|t| t == "keep-going"), "Try again is no input of his");
		assert!(write_ahead(&app, &chat_id, &text("Where were we?"), &[], None).is_ok());
		let types = custom_types(&app, &chat_id);
		let kept = types.iter().position(|t| t == "keep-going").unwrap();
		assert_eq!(types[kept..], ["keep-going", "today-context", "app-note", "user"]);
		let record = app.stores.chats.get_chat(&chat_id).unwrap();
		let note = record["messages"].items().iter().find(|m| m["customType"] == json!("app-note")).unwrap();
		assert!(note["content"].str_or_empty().starts_with("[Resumed]"), "a later sitting: {note:?}");
	}

	#[test]
	fn a_skipped_question_starts_the_turn() {
		let root = scratch_dir("chat-skip");
		let app = test_app(&root);
		let quiz = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": {} }], "stopReason": "toolUse", "timestamp": clock::now_ms() });
		let chat_id = resumed_lesson(&app, vec![quiz]);
		let skip = TurnInput::Chat(ChatInput::Answer { tool_call_id: "q1".to_owned(), answer: json!({ "kind": "quiz", "dismissed": true }), attachments: None });
		let accepted = write_ahead(&app, &chat_id, &skip, &[], None).expect("a skip is owed a reaction like any answer");
		assert!(is_turn_running(&app, &chat_id));
		drop(accepted);
		let record = app.stores.chats.get_chat(&chat_id).unwrap();
		let saved = record["messages"].as_arr().unwrap().iter().find(|m| m["toolCallId"].as_str() == Some("q1") && Role::ToolResult.is(m)).unwrap();
		assert_eq!(saved["details"]["dismissed"], json!(true));
		assert!(crate::app::agent_actions::recent_agent_actions(&app).is_empty(), "a skip is not logged as a wrong answer");
	}

	#[test]
	fn the_views_hear_who_sent_an_input_once_it_is_saved_and_before_its_turn() {
		let root = scratch_dir("chat-sent-from");
		let app = test_app(&root);
		let both = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": {} }, { "type": "toolCall", "id": "q2", "name": "quiz", "arguments": {} }], "stopReason": "toolUse", "timestamp": clock::now_ms() });
		let chat_id = resumed_lesson(&app, vec![both]);
		let mut events = app.events.subscribe();
		let mut told = || std::iter::from_fn(|| events.try_recv().ok()).filter(|e| matches!(e.kind, EventKind::LearnerSent | EventKind::TurnStarted)).map(|e| (e.kind, SentFrom::of(&e.payload), e.payload["messages"].items().iter().filter_map(|m| m["toolCallId"].as_str().map(str::to_owned)).collect::<Vec<_>>())).collect::<Vec<_>>();
		let answer = |id: &str| TurnInput::Chat(ChatInput::Answer { tool_call_id: id.to_owned(), answer: json!({ "kind": "quiz", "dontKnow": true }), attachments: None });
		let terminal = SentFrom::Terminal(7);

		// An answer that leaves its sibling waiting starts no turn, and is still told.
		assert!(write_ahead(&app, &chat_id, &answer("q1"), &[], Some(terminal)).is_err());
		assert_eq!(told(), [(EventKind::LearnerSent, Some(terminal), vec!["q1".to_owned()])]);
		let accepted = write_ahead(&app, &chat_id, &answer("q2"), &[], Some(SentFrom::Window)).expect("the last answer starts the turn");
		assert_eq!(told(), [(EventKind::LearnerSent, Some(SentFrom::Window), vec!["q2".to_owned()]), (EventKind::TurnStarted, None, Vec::new())], "before the turn it begins");

		// A message turned away (a turn runs) is told to no view.
		assert!(write_ahead(&app, &chat_id, &text("And sets?"), &[], Some(terminal)).is_err());
		assert!(told().is_empty());
		drop(accepted);
	}

	#[test]
	fn the_app_note_waits_for_the_last_answer_of_a_call_batch() {
		let root = scratch_dir("chat-app-note-batch");
		let app = test_app(&root);
		let both = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": {} }, { "type": "toolCall", "id": "q2", "name": "quiz", "arguments": {} }], "stopReason": "toolUse", "timestamp": clock::now_ms() });
		let chat_id = resumed_lesson(&app, vec![both]);
		let answer = |id: &str| TurnInput::Chat(ChatInput::Answer { tool_call_id: id.to_owned(), answer: json!({ "kind": "quiz", "dontKnow": true }), attachments: None });
		assert!(write_ahead(&app, &chat_id, &answer("q1"), &[], None).is_err(), "q2 still waits: no turn");
		assert_eq!(custom_types(&app, &chat_id)[3..], ["assistant", "toolResult"]);
		assert!(write_ahead(&app, &chat_id, &answer("q2"), &[], None).is_ok());
		assert_eq!(custom_types(&app, &chat_id)[3..], ["assistant", "toolResult", "toolResult", "app-note"]);
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn a_view_that_attaches_on_turn_started_gets_the_live_turn() {
		let root = scratch_dir("chat-started");
		let app = test_app(&root);
		let chat_id = lesson(&app);
		let mut events = app.events.subscribe();
		// The turn is held up after its input is saved, before its handle is registered.
		let held = app.jobs.wake.lock();
		let request = gs_base::tasks::spawn("test", handle_chat_input(&app, &chat_id, text("What is a set?"), None));
		std::thread::sleep(std::time::Duration::from_millis(200));
		assert!(std::iter::from_fn(|| events.try_recv().ok()).any(|e| e.kind == EventKind::TurnStarted));
		assert!(saved(&app, &chat_id, "What is a set?"));
		let attach = gs_base::tasks::spawn("test", {
			let (app, chat_id) = (app.clone(), chat_id.clone());
			async move { attach_turn(&app, &chat_id, None).await.is_some() }
		});
		std::thread::sleep(std::time::Duration::from_millis(100));
		assert!(!attach.is_finished());
		drop(held);
		assert_eq!(request.await.unwrap(), TurnStartOutcome::Accepted);
		assert!(attach.await.unwrap());
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn a_job_woken_turn_refuses_asks_while_learner_turns_and_probe_handoffs_wait() {
		use gs_runtime::fake::{FakeAgent, FakeStep};

		use crate::app::agent_folder::set_folder_agent;
		use crate::app::agents::use_runtime;

		let root = scratch_dir("chat-job-refuses-asks");
		let app = test_app(&root);

		// 1. Job-woken turn on an already-taught lesson: Ask::Tool is refused immediately without hanging.
		let job_agent = FakeAgent::new(vec![vec![
			FakeStep::Approval { tool: "Bash".into(), input: json!({ "command": "ls" }) },
			FakeStep::Text("Would you like me to run ls?".into()),
		]]);
		let rt = job_agent.runtime();
		set_folder_agent(&app, rt.agent()).unwrap();
		use_runtime(&app, rt);
		let chat_id = lesson(&app);
		app.stores.chats.save_messages(
			&chat_id,
			&[
				json!({ "id": "u1", "role": "user", "content": "Pointers", "timestamp": 1 }),
				json!({ "id": "a1", "role": "assistant", "content": [{ "type": "text", "text": "Sure." }], "stopReason": "stop", "timestamp": 2 }),
			],
		)
		.unwrap();
		let steer = json!({ "id": "steer_job_1", "role": "custom", "customType": "subagent-steer", "content": "PDF brief ready.", "timestamp": 3 });
		assert_eq!(handle_chat_input(&app, &chat_id, TurnInput::Steers(vec![steer]), None).await, TurnStartOutcome::Accepted);
		for _ in 0..100 {
			if !is_turn_running(&app, &chat_id) {
				break;
			}
			clock::sleep(30).await;
		}
		assert!(!is_turn_running(&app, &chat_id), "job-woken turn finished without waiting for approval");
		let approvals: Vec<Json> = job_agent.sent().into_iter().filter(|m| m["type"].as_str() == Some("approval")).collect();
		assert_eq!(approvals.len(), 1);
		assert_eq!(approvals[0]["allow"], json!(false));
		assert_eq!(approvals[0]["message"], json!(JOB_ASK_REFUSAL));

		// 2. Learner steer, probe-handoff and passed-test turns STILL wait for approval instead of refusing.
		for (label, existing, input) in [
			(
				"learner steer",
				vec![
					json!({ "id": "u1", "role": "user", "content": "Pointers", "timestamp": 1 }),
					json!({ "id": "a1", "role": "assistant", "content": [{ "type": "text", "text": "Sure." }], "stopReason": "stop", "timestamp": 2 }),
				],
				TurnInput::Steers(vec![json!({ "id": "s1", "role": "user", "content": "Run the test", "timestamp": 3 })]),
			),
			(
				"probe-handoff",
				Vec::new(),
				TurnInput::Steers(vec![json!({ "id": "h1", "role": "custom", "customType": "probe-handoff", "content": "Start lesson", "timestamp": 1 })]),
			),
			(
				"passed test",
				vec![
					json!({ "id": "u1", "role": "user", "content": "Pointers", "timestamp": 1 }),
					json!({ "id": "a1", "role": "assistant", "content": [{ "type": "text", "text": "Sure." }], "stopReason": "stop", "timestamp": 2 }),
				],
				TurnInput::Steers(vec![json!({ "id": "steer_test_p1", "role": "custom", "customType": "test-passed", "content": "[Test] It passed.", "timestamp": 3 })]),
			),
		] {
			let agent = FakeAgent::new(vec![vec![
				FakeStep::Approval { tool: "Bash".into(), input: json!({ "command": "ls" }) },
				FakeStep::Text("Ran it.".into()),
			]]);
			use_runtime(&app, agent.runtime());
			let id = lesson(&app);
			app.stores.chats.save_messages(&id, &existing).unwrap();
			assert_eq!(handle_chat_input(&app, &id, input, None).await, TurnStartOutcome::Accepted, "{label}");
			let mut approval_id = None;
			for _ in 0..100 {
				if let Some(work) = turn_work::lesson_work(&app, &id)
					&& let Some(found) = work.approvals.first().and_then(|a| a["id"].as_str()).map(str::to_owned)
				{
					approval_id = Some(found);
					break;
				}
				clock::sleep(30).await;
			}
			let approval_id = approval_id.unwrap_or_else(|| panic!("{label} turn must wait for approval"));
			assert!(answer_approval(&app, &id, &approval_id, true, None, None), "{label}");
			for _ in 0..100 {
				if !is_turn_running(&app, &id) {
					break;
				}
				clock::sleep(30).await;
			}
			assert!(!is_turn_running(&app, &id), "{label} finished after approval");
		}
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn failed_settlement_saves_healthy_session_at_last_sent_and_rejects_broken_or_unsent_sessions() {
		use gs_engine::turn::session_turn::Opened;
		use gs_engine::turn::tool_host::ToolHost;
		use gs_runtime::Part;
		use gs_runtime::fake::{FakeAgent, FakeStep};

		let root = scratch_dir("chat-failed-settle-session");
		let app = test_app(&root);

		let make_turn = |steps: Vec<FakeStep>, send_ok: bool| async move {
			let agent = FakeAgent::new(vec![steps]);
			let runtime = Arc::new(agent.runtime());
			let turn = SessionTurn::new(SessionTurnSpec {
				open: Box::new(move |_| {
					let runtime = runtime.clone();
					Box::pin(async move {
						let spec = gs_runtime::SessionSpec {
							cwd: std::env::temp_dir(),
							read_dirs: Vec::new(),
							model: None,
							effort: None,
							instructions: String::new(),
							tools: Vec::new(),
							resume: None,
							persist: true,
							builtin_tools: None,
							use_own_tools: false,
							web_search: true,
						};
						let session = Arc::new(runtime.open(spec).await?);
						Ok(Opened { session, input: vec![Part::Text("hi".into())], knew: false })
					})
				}),
				host: ToolHost::new(Vec::new(), Default::default()),
				check_text: Box::new(|text: &str, _| text.to_owned()),
				model: agent_model(),
				used_tool_call_ids: Vec::new(),
				refuse_asks: None,
				allow_asks: None,
				approve: None,
			});
			if send_ok {
				turn.run().await.unwrap();
			}
			turn
		};

		// 1. Healthy newly opened session that received input, then persistence failed: saved at last_sent!
		let chat_ok = lesson(&app);
		app.stores.chats.save_messages(&chat_ok, &[json!({ "id": "m_user_1", "role": "user", "content": "Hello", "timestamp": 1 })]).unwrap();
		let turn_ok = make_turn(vec![FakeStep::Text("Hi.".into())], true).await;
		let expected_id = turn_ok.native_id().unwrap();
		let settle_ok = Settle {
			app: Arc::downgrade(&app),
			chat_id: chat_ok.clone(),
			turn: Arc::downgrade(&turn_ok),
			session: Arc::new(SessionPlanFacts { agent: "claude", hash: "hash1".into(), last_sent: Some("m_user_1".into()) }),
			session_settled: Arc::new(AtomicBool::new(false)),
		};
		settle_ok.failed(&SettleError::NotSaved, None);
		let stored = app.stores.chats.get_chat(&chat_ok).unwrap()["agentSession"].clone();
		assert_eq!(stored, json!({ "agent": "claude", "id": expected_id, "promptHash": "hash1", "seen": "m_user_1" }));

		// 2. Session-level failures (prompt too long / resume error) MUST NOT store a poisoned session.
		for err in ["Prompt is too long", "No conversation found with session ID: bad"] {
			let chat_bad = lesson(&app);
			app.stores.chats.save_messages(&chat_bad, &[json!({ "id": "m_u", "role": "user", "content": "Hello", "timestamp": 1 })]).unwrap();
			let turn_bad = make_turn(vec![FakeStep::Fail(err.into())], true).await;
			let settle_bad = Settle {
				app: Arc::downgrade(&app),
				chat_id: chat_bad.clone(),
				turn: Arc::downgrade(&turn_bad),
				session: Arc::new(SessionPlanFacts { agent: "claude", hash: "hash2".into(), last_sent: Some("m_u".into()) }),
				session_settled: Arc::new(AtomicBool::new(false)),
			};
			settle_bad.failed(&SettleError::NotSaved, Some(err));
			assert!(app.stores.chats.get_chat(&chat_bad).unwrap()["agentSession"].is_null(), "must not store broken session for: {err}");
		}

		// 3. A turn that never sent input (`received_input() == false`) must NOT store a session or advance seen.
		let chat_unsent = lesson(&app);
		app.stores.chats.save_messages(&chat_unsent, &[json!({ "id": "m_u", "role": "user", "content": "Hello", "timestamp": 1 })]).unwrap();
		let turn_unsent = make_turn(vec![], false).await;
		let settle_unsent = Settle {
			app: Arc::downgrade(&app),
			chat_id: chat_unsent.clone(),
			turn: Arc::downgrade(&turn_unsent),
			session: Arc::new(SessionPlanFacts { agent: "claude", hash: "hash3".into(), last_sent: Some("m_u".into()) }),
			session_settled: Arc::new(AtomicBool::new(false)),
		};
		settle_unsent.failed(&SettleError::NotSaved, None);
		assert!(app.stores.chats.get_chat(&chat_unsent).unwrap()["agentSession"].is_null());

		// 4. If Settle::finished already stored a newer seen, Settle::failed does not roll seen backwards.
		let chat_newer = lesson(&app);
		app.stores.chats.save_messages(&chat_newer, &[
			json!({ "id": "m_u1", "role": "user", "content": "Hello", "timestamp": 1 }),
			json!({ "id": "m_a1", "role": "assistant", "content": [{ "type": "text", "text": "Hi." }], "timestamp": 2 }),
		]).unwrap();
		let saved_session = json!({ "agent": "claude", "id": expected_id, "promptHash": "hash1", "seen": "m_a1" });
		app.stores.chats.set_agent_session(&chat_newer, &saved_session).unwrap();
		let settle_already = Settle {
			app: Arc::downgrade(&app),
			chat_id: chat_newer.clone(),
			turn: Arc::downgrade(&turn_ok),
			session: Arc::new(SessionPlanFacts { agent: "claude", hash: "hash1".into(), last_sent: Some("m_u1".into()) }),
			session_settled: Arc::new(AtomicBool::new(true)),
		};
		settle_already.failed(&SettleError::Other("usage write failed".into()), None);
		assert_eq!(app.stores.chats.get_chat(&chat_newer).unwrap()["agentSession"], saved_session);
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn session_failure_without_native_id_clears_poisoned_session_and_evicts_cache() {
		use gs_engine::turn::session_turn::{Opened, SessionTurn, SessionTurnSpec};
		use gs_engine::turn::tool_host::ToolHost;
		use gs_runtime::Part;
		use gs_runtime::fake::{FakeAgent, FakeStep};

		let root = scratch_dir("chat-settle-poison");
		let app = test_app(&root);
		let chat_poison = lesson(&app);
		app.stores.chats.save_messages(&chat_poison, &[json!({ "id": "m_p", "role": "user", "content": "Hello", "timestamp": 1 })]).unwrap();
		app.stores.chats.set_agent_session(&chat_poison, &json!({ "agent": "claude", "id": "sess-poison", "promptHash": "hash1", "seen": "m_p" })).unwrap();
		let seed_agent = FakeAgent::new(vec![vec![FakeStep::Text("seed".into())]]);
		agents::use_runtime(&app, seed_agent.runtime());
		let _ = handle_chat_input(&app, &chat_poison, text("seed"), None).await;
		let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
		while is_turn_running(&app, &chat_poison) && std::time::Instant::now() < deadline {
			clock::sleep(10).await;
		}
		assert!(app.turns.sessions.lock().contains_key(&chat_poison), "seeded session is cached in memory");
		let turn_open_failed = SessionTurn::new(SessionTurnSpec {
			open: Box::new(|_| Box::pin(async { Ok(Opened { session: Arc::new(FakeAgent::new(vec![]).runtime().open(gs_runtime::SessionSpec { cwd: std::env::temp_dir(), read_dirs: Vec::new(), model: None, effort: None, instructions: String::new(), tools: Vec::new(), resume: None, persist: true, builtin_tools: None, use_own_tools: false, web_search: true }).await?), input: vec![Part::Text("hi".into())], knew: false }) })),
			host: ToolHost::new(Vec::new(), Default::default()),
			check_text: Box::new(|text: &str, _| text.to_owned()),
			model: agent_model(),
			used_tool_call_ids: Vec::new(),
			refuse_asks: None,
			allow_asks: None,
			approve: None,
		});
		assert_eq!(turn_open_failed.native_id(), None);
		let settle_poison = Settle {
			app: Arc::downgrade(&app),
			chat_id: chat_poison.clone(),
			turn: Arc::downgrade(&turn_open_failed),
			session: Arc::new(SessionPlanFacts { agent: "claude", hash: "hash1".into(), last_sent: Some("m_p".into()) }),
			session_settled: Arc::new(AtomicBool::new(false)),
		};
		settle_poison.failed(&SettleError::Other("open failed".into()), Some("No conversation found with session ID: sess-poison"));
		assert!(app.stores.chats.get_chat(&chat_poison).unwrap()["agentSession"].is_null(), "poisoned agentSession is cleared even when native_id is None");
		assert!(!app.turns.sessions.lock().contains_key(&chat_poison), "dead subprocess is evicted immediately instead of waiting 10 idle minutes");
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn settle_saves_user_steers_before_waking_pending_jobs() {
		use gs_core::messages::native_messages::new_user_steer;
		use gs_core::session::jobs::build_subagent_steer;
		use gs_engine::turn::tool_host::ToolHost;
		use gs_engine::turn::ui_stream::{TurnSpec, run_pi_turn};
		use crate::jobs::{deliver_job_result, steer_live_chat};

		let root = scratch_dir("chat-settle-steer-order");
		let app = test_app(&root);
		let chat_id = lesson(&app);
		let turn = SessionTurn::new(SessionTurnSpec {
			open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
			host: ToolHost::new(Vec::new(), Default::default()),
			check_text: Box::new(|text: &str, _| text.to_owned()),
			model: agent_model(),
			used_tool_call_ids: Vec::new(),
			refuse_asks: None,
			allow_asks: None,
			approve: None,
		});
		let handle = run_pi_turn(TurnSpec {
			turn: turn.clone(),
			on_error: Box::new(str::to_owned),
			on_settle_error: Box::new(|e| e.to_string()),
			on_settle_failure: Box::new(|_, _| {}),
			on_finish: Box::new(|_| Ok(())),
			update_flush_ms: 100,
			format_tool: None,
		});
		let guard = begin_turn(&app, &chat_id, TurnCause::Message).unwrap();
		guard.attach_handle(handle, true);
		guard.mark_started();

		let user_steer = new_user_steer("wait up", "steer_u1");
		assert!(steer_live_chat(&app, &chat_id, user_steer, SentFrom::Window));
		let job = app
			.stores
			.jobs
			.create_job(&gs_store::jobs::CreateJobInit { kind: "research", chat_id: &chat_id, tool_call_id: "c_j1", activity: None, input: None })
			.unwrap();
		let job_id = job["id"].str_or_empty().to_owned();
		let patched = app
			.stores
			.jobs
			.update_job(&job_id, &json!({ "status": "done", "result": { "brief": "ok", "sources": [] }, "delivery": { "kind": "result", "status": "pending" } }))
			.unwrap()
			.unwrap();
		deliver_job_result(&app, build_subagent_steer(&patched, &patched["result"]));

		let seen_user_steers_on_wake = Arc::new(Mutex::new(None::<usize>));
		let capture = seen_user_steers_on_wake.clone();
		let weak = Arc::downgrade(&app);
		crate::jobs::fake_wake_turns(
			&app,
			Arc::new(move |id, _steers| {
				let app = weak.upgrade().unwrap();
				let count = app.jobs.wake.lock().user_steers_len(&id);
				*capture.lock() = Some(count);
				Box::pin(async { TurnStartOutcome::Accepted })
			}),
		);

		let settle = Settle {
			app: Arc::downgrade(&app),
			chat_id: chat_id.clone(),
			turn: Arc::downgrade(&turn),
			session: Arc::new(SessionPlanFacts { agent: "claude", hash: "h".into(), last_sent: None }),
			session_settled: Arc::new(AtomicBool::new(true)),
		};
		settle.complete(&app, &[], Some(&turn), None).unwrap();
		assert!(!is_turn_running(&app, &chat_id));
		assert!(saved(&app, &chat_id, "wait up"));
		assert_eq!(app.jobs.wake.lock().user_steers_len(&chat_id), 0, "the learner's steer is saved before the job pump wakes");
		for _ in 0..100 {
			if seen_user_steers_on_wake.lock().is_some() {
				break;
			}
			clock::sleep(20).await;
		}
		assert_eq!(*seen_user_steers_on_wake.lock(), Some(0), "wake turn saw zero stale learner steers");
	}
}
