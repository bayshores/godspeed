//! Live turn registry: one state machine per chat tracking liveness, running `TurnHandle`,
//! steerable `SessionTurn`, live desk `TurnWork`, parked problem dismissal, and last settlement
//! failure behind a single leaf lock and `Notify`.
//!
//! Lock discipline: `ActiveTurns::inner` is a pure leaf lock (never held across disk I/O,
//! `LockKey::Chat`, `Wake`, `Approvals`, or event emission). Finish paths hold `LockKey::Chat`
//! while applying any parked dismissal, saving the learner's lines the turn left out and removing
//! the active entry, eliminating the race window between dismissal parking and turn settlement.
//! Quitting saves the dismissal and those lines the same way, under the same lock.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gs_base::clock;
use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_core::messages::input_events::{DismissInput, dismiss_appends};
use gs_core::messages::native_messages::beside_open_question;
use gs_core::session::turn_cause::TurnCause;
use gs_engine::turn::session_turn::SessionTurn;
use gs_engine::turn::ui_stream::TurnHandle;
use gs_json::{Json, json};
use parking_lot::Mutex;
use tokio::sync::Notify;

use super::turn_work::{self, TurnWork};
use super::{approvals, test_watch};
use crate::App;
use crate::jobs::{close_to_steers, park_steers};

/// All in-flight turn state inside `TurnsState`.
#[derive(Default)]
pub(crate) struct ActiveTurns {
	inner: Mutex<Inner>,
	/// Notified when a turn attaches its handle or ends, or an input is no longer on its way, so
	/// `attach_turn` and `ArrivingInput::after_stopped` look again.
	changed: Notify,
}

impl ActiveTurns {
	/// Waits until `look` finds something, looking again at each change.
	async fn until<T>(&self, look: impl Fn(&Inner) -> Option<T>) -> T {
		loop {
			let changed = self.changed.notified();
			tokio::pin!(changed);
			changed.as_mut().enable();
			let found = look(&self.inner.lock());
			if let Some(found) = found {
				return found;
			}
			changed.await;
		}
	}
}

/// The longest an input waits for a stopped turn to end before it is refused as a busy chat's. It
/// stays well above the time the engine gives an agent to end that turn (`STOP_GRACE_MS`).
const STOPPED_END_MS: i64 = 10_000;

/// The longest quitting waits for the locks of the chats whose lines it saves, all of them
/// together, and as long again for the inputs being saved.
pub const QUIT_WAIT: Duration = Duration::from_millis(500);

/// How many settled chat snapshots `ActiveTurns` keeps in memory for late readers.
const MAX_SETTLED_SNAPSHOTS: usize = 16;

#[derive(Default)]
struct Inner {
	turns: HashMap<String, ActiveTurn>,
	/// The chat of each input on its way to a turn, and whether Stop was pressed meanwhile.
	arriving: Vec<(String, Arc<AtomicBool>)>,
	/// The kept notice of a chat whose last turn failed to settle.
	failures: HashMap<String, String>,
	/// How many turns each chat began since the app started.
	begun: HashMap<String, u64>,
	/// Recent chat records as their turns settled, so a view that hears a settle late reads that
	/// turn's own snapshot rather than mixing it with a later turn's record. Only the last two of
	/// each chat, since each holds all the chat's pictures.
	settled: VecDeque<(String, u64, Arc<Json>)>,
}

struct ActiveTurn {
	/// Its place among the chat's turns since the app started, as its events tell it.
	number: u64,
	phase: TurnPhase,
	/// Stopped, or its reply has ended: it takes no more approvals or steers.
	aborted: bool,
	work: TurnWork,
	parked_dismissal: Option<DismissInput>,
}

enum TurnPhase {
	/// Write-ahead accepted; `TurnHandle` is still being built.
	Starting,
	/// Turn handle is registered. `steerable` is true when background job deliveries and learner
	/// steers may ride this turn.
	Running { handle: TurnHandle, steerable: bool },
}

/// RAII guard for a turn that began and has not started yet. Dropping it before `mark_started`
/// releases the chat atomically (including on startup error or panic) so the chat never stays
/// stuck busy and waiting `attach_turn` callers wake with `None`.
pub struct StartingTurn {
	app: Option<Arc<App>>,
	chat_id: String,
	number: u64,
	/// The notice the chat keeps when the turn never starts.
	not_started: Option<&'static str>,
}

impl StartingTurn {
	/// Should the turn never start, it settles with `notice` as its failure.
	pub(super) fn settle_unstarted_with(&mut self, notice: &'static str) {
		self.not_started = Some(notice);
	}

	/// Transitions the active turn from `Starting` to `Running` with its `TurnHandle` and wakes
	/// any waiting `attach_turn` callers. Keeps the guard armed until `mark_started`. A turn stopped
	/// while its handle was being built stops here.
	pub(crate) fn attach_handle(&self, handle: TurnHandle, steerable: bool) {
		let Some(app) = &self.app else { return };
		let stopped = {
			let mut inner = app.turns.active.inner.lock();
			inner.turns.get_mut(&self.chat_id).is_some_and(|turn| {
				turn.phase = TurnPhase::Running { handle: handle.clone(), steerable };
				turn.aborted
			})
		};
		if stopped {
			handle.abort();
		}
		app.turns.active.changed.notify_waiters();
	}

	/// Disarms the guard once the running turn has started and settlement owns finishing it.
	pub(crate) fn mark_started(mut self) {
		self.app = None;
	}
}

impl Drop for StartingTurn {
	fn drop(&mut self) {
		if let Some(app) = self.app.take() {
			finish_turn_logged(&app, &self.chat_id, self.not_started);
		}
	}
}

/// An input on its way to a turn (its files are being stored, its chat shortened), so a Stop
/// pressed before the turn begins still reaches it.
pub(super) struct ArrivingInput {
	app: Arc<App>,
	chat_id: String,
	stopped: Arc<AtomicBool>,
}

impl ArrivingInput {
	pub(super) fn new(app: &Arc<App>, chat_id: &str) -> Self {
		let stopped = Arc::<AtomicBool>::default();
		app.turns.active.inner.lock().arriving.push((chat_id.to_owned(), stopped.clone()));
		Self { app: app.clone(), chat_id: chat_id.to_owned(), stopped }
	}

	/// Waits for the chat's stopped or closed turn to end, so words sent right after Stop, or as a
	/// reply ends, are not refused for it. An earlier input stopped on its way is waited for too,
	/// since its turn begins stopped.
	pub(super) async fn after_stopped(&self) {
		let ended = self.app.turns.active.until(|inner| {
			let mut earlier = inner.arriving.iter().take_while(|(_, stopped)| !Arc::ptr_eq(stopped, &self.stopped));
			let stopping = earlier.any(|(id, stopped)| *id == self.chat_id && stopped.load(Ordering::SeqCst)) || inner.turns.get(&self.chat_id).is_some_and(|turn| turn.aborted);
			(!stopping).then_some(())
		});
		if clock::within(STOPPED_END_MS, ended).await.is_none() {
			eprintln!("[chat {}] its stopped turn has not ended after {STOPPED_END_MS} ms", self.chat_id);
		}
	}

	/// The input's turn began: a Stop pressed before that stops the turn now, and a later one finds
	/// the turn itself.
	pub(super) fn turn_began(self) {
		if self.stopped.load(Ordering::SeqCst) {
			abort_turn(&self.app, &self.chat_id);
		}
	}
}

impl Drop for ArrivingInput {
	fn drop(&mut self) {
		let active = &self.app.turns.active;
		active.inner.lock().arriving.retain(|(_, stopped)| !Arc::ptr_eq(stopped, &self.stopped));
		active.changed.notify_waiters();
	}
}

/// Atomically checks occupancy, clears any prior failure notice, registers the turn in the
/// `Starting` phase with its desk work, and notifies work observers. Returns `None` if a turn is
/// already active for `chat_id` (one turn per chat).
pub fn begin_turn(app: &Arc<App>, chat_id: &str, cause: TurnCause) -> Option<StartingTurn> {
	let number;
	{
		let mut inner = app.turns.active.inner.lock();
		if inner.turns.contains_key(chat_id) {
			return None;
		}
		inner.failures.remove(chat_id);
		let begun = inner.begun.entry(chat_id.to_owned()).or_default();
		*begun += 1;
		number = *begun;
		inner.turns.insert(
			chat_id.to_owned(),
			ActiveTurn { number, phase: TurnPhase::Starting, aborted: false, work: TurnWork::new(cause), parked_dismissal: None },
		);
	}
	turn_work::notify_turn_changed(app, chat_id);
	Some(StartingTurn { app: Some(app.clone()), chat_id: chat_id.to_owned(), number, not_started: None })
}

/// Announces `TurnStarted` once write-ahead input is saved, so views reading the record on it see
/// the input. Its handle attaches a moment later (`attach_turn` waits for it).
pub(crate) fn turn_started(app: &App, starting: &StartingTurn) {
	app.events.emit(EventKind::TurnStarted, json!({ "chatId": starting.chat_id.as_str(), "turn": starting.number }));
}

/// The number of the turn a "turn-started" tells of.
pub fn started_turn(payload: &Json) -> Option<u64> {
	payload["turn"].as_i64().and_then(|turn| u64::try_from(turn).ok())
}

/// What "turn-settled" tells of its turn: its number, how many messages the chat's record held
/// once it settled (None when the record could not be read), and the failure it left. A view that
/// hears of it after a later turn began reads the chat as this turn left it.
#[derive(Clone, Debug, PartialEq)]
pub struct SettledTurn {
	pub turn: u64,
	pub messages: Option<usize>,
	pub failure: Option<String>,
}

impl SettledTurn {
	pub fn of(payload: &Json) -> Option<SettledTurn> {
		let messages = payload["messages"].as_i64().and_then(|count| usize::try_from(count).ok());
		Some(SettledTurn { turn: started_turn(payload)?, messages, failure: payload["failure"].as_str().map(str::to_owned) })
	}

	/// The chat record as this turn left it when it settled, if still kept in memory.
	pub fn record(&self, app: &App, chat_id: &str) -> Option<Arc<Json>> {
		app.turns
			.active
			.inner
			.lock()
			.settled
			.iter()
			.rev()
			.find(|(id, number, _)| *number == self.turn && id == chat_id)
			.map(|(_, _, record)| Arc::clone(record))
	}

	fn payload(&self, chat_id: &str) -> Json {
		json!({ "chatId": chat_id, "turn": self.turn, "messages": self.messages, "failure": self.failure.as_deref() })
	}
}

/// Applies a parked dismissal to `chat_id` while the caller holds `LockKey::Chat(chat_id)`.
/// Returns `Ok(true)` when a dismissal marker was saved to disk.
fn write_dismissal(app: &App, chat_id: &str, input: &DismissInput) -> Result<bool, String> {
	let Some(record) = app.stores.chats.get_chat(chat_id) else { return Ok(false) };
	// A refusal means the discarded problem never materialized: drop the park.
	let Ok(appends) = dismiss_appends(&record, input) else { return Ok(false) };
	let mut messages: Vec<Json> = record["messages"].as_arr().cloned().unwrap_or_default();
	messages.extend(appends);
	app.stores.chats.save_messages(chat_id, &messages)?;
	Ok(true)
}

/// Saves the learner's `lines` that the ended turn left out of the record, while the caller holds
/// `LockKey::Chat(chat_id)`, so they show in the chat and the next turn reads them. Returns
/// `Ok(true)` when any was saved.
fn write_left_steers(app: &App, chat_id: &str, lines: &[Json]) -> Result<bool, String> {
	let record = app.stores.chats.get_chat(chat_id).ok_or("the chat could not be read")?;
	let mut messages: Vec<Json> = record["messages"].as_arr().cloned().unwrap_or_default();
	let left: Vec<Json> = lines.iter().filter(|line| !messages.iter().any(|m| m["id"] == line["id"])).map(|line| beside_open_question(&messages, line.clone())).collect();
	if left.is_empty() {
		return Ok(false);
	}
	messages.extend(left);
	app.stores.chats.save_messages(chat_id, &messages)?;
	Ok(true)
}

/// Closes the chat's turn to steers and saves the learner's lines it left out, while the caller
/// holds `LockKey::Chat(chat_id)`. None when no turn is active, else whether a line was saved.
fn close_and_save_steers(app: &App, chat_id: &str) -> Option<bool> {
	let lines = close_to_steers(app, chat_id)?;
	if lines.is_empty() {
		return Some(false);
	}
	Some(write_left_steers(app, chat_id, &lines).unwrap_or_else(|err| {
		eprintln!("[chat {chat_id}] the learner's lines were not saved and wait for the next turn: {err}");
		park_steers(app, chat_id, lines);
		false
	}))
}

/// Takes the dismissal parked on the chat's active turn.
fn take_parked_dismissal(app: &App, chat_id: &str) -> Option<DismissInput> {
	app.turns.active.inner.lock().turns.get_mut(chat_id).and_then(|turn| turn.parked_dismissal.take())
}

/// As the app quits: saves the parked dismissals and the learner's lines that running turns have
/// not saved yet, since those turns may never end. It waits for no agent, and for busy chats no
/// longer than `QUIT_WAIT`, so quitting never hangs.
pub fn save_before_quit(app: &App) {
	let deadline = Instant::now() + QUIT_WAIT;
	for chat_id in running_chat_ids(app) {
		let Some(_chat_guard) = app.locks.try_lock_until(LockKey::Chat(&chat_id), deadline) else {
			eprintln!("[chat {chat_id}] still busy as the app quits, so a line sent or a problem discarded during its reply may not be saved");
			continue;
		};
		if let Some(input) = take_parked_dismissal(app, &chat_id) {
			let saved = write_dismissal(app, &chat_id, &input).unwrap_or_else(|err| {
				eprintln!("[chat {chat_id}] the discarded problem was not saved as the app quits: {err}");
				false
			});
			// The turn may still end in time and save the problem it posed, so the dismissal waits
			// for that. Parking fails only on a chat with no turn, and this lock keeps the turn.
			if !saved {
				let _ = park_dismissal(app, &chat_id, input);
			}
		}
		close_and_save_steers(app, &chat_id);
	}
}

fn finish_turn_inner(app: &App, chat_id: &str, failure: Option<&str>, propagate_dismissal_error: bool) -> Result<(), String> {
	let mut record_changed = false;
	let (settled, cancelled) = {
		let _chat_guard = app.locks.lock(LockKey::Chat(chat_id));
		if let Some(input) = take_parked_dismissal(app, chat_id) {
			match write_dismissal(app, chat_id, &input) {
				Ok(wrote) => {
					record_changed = wrote;
					if wrote {
						// As a problem closed after the reply does: going on ends a reply that failed.
						clear_turn_failure(app, chat_id);
					}
				}
				Err(err) if propagate_dismissal_error => return Err(err),
				Err(err) => eprintln!("[chat {chat_id}] parked dismissal failed: {err}"),
			}
		}
		// Close the turn and extract turn-owned approvals while still holding `LockKey::Chat` and
		// before removing `chat_id` from `inner.turns`, so no newly starting turn's approvals can
		// ever be cancelled by this turn's teardown.
		let saved_lines = close_and_save_steers(app, chat_id);
		let had_turn = saved_lines.is_some();
		record_changed |= saved_lines.unwrap_or(false);
		let cancelled = had_turn.then(|| approvals::take_turn(app, chat_id));
		// Read under the chat's lock, so no later input, replan, or insert is in the snapshot.
		let snapshot = if had_turn { app.stores.chats.get_chat(chat_id).map(Arc::new) } else { None };
		let messages = snapshot.as_ref().map(|record| record["messages"].items().len());
		let mut inner = app.turns.active.inner.lock();
		if let Some(text) = failure {
			inner.failures.insert(chat_id.to_owned(), text.to_owned());
		}
		let failure = inner.failures.get(chat_id).cloned();
		let settled = inner.turns.remove(chat_id).map(|turn| {
			if let Some(record) = snapshot {
				inner.settled.retain(|(id, number, _)| id != chat_id || number + 1 >= turn.number);
				if inner.settled.len() >= MAX_SETTLED_SNAPSHOTS {
					inner.settled.pop_front();
				}
				inner.settled.push_back((chat_id.to_owned(), turn.number, record));
			}
			SettledTurn { turn: turn.number, messages, failure }
		});
		(settled, cancelled)
	};
	if record_changed {
		app.events.emit(EventKind::RecordChanged, json!({ "chatId": chat_id }));
	}
	if let Some(cancelled) = cancelled {
		approvals::deliver_cancelled(app, chat_id, cancelled);
	}
	// Before the turn is told as settled: a /test typed on that word finds the folder let go.
	test_watch::turn_ended(app, chat_id);
	if let Some(settled) = settled {
		app.turns.active.changed.notify_waiters();
		app.events.emit(EventKind::TurnSettled, settled.payload(chat_id));
		turn_work::notify_turn_changed(app, chat_id);
	}
	Ok(())
}

/// Atomically applies any parked problem dismissal, saves the learner's lines the turn left out
/// and finishes the active turn. If saving the
/// parked dismissal fails, the active turn remains registered (with the failed dismissal cleared)
/// and `Err` is returned so the caller's failure path can record the error before `TurnSettled`.
pub(crate) fn finish_turn(app: &App, chat_id: &str) -> Result<(), String> {
	finish_turn_inner(app, chat_id, None, true)
}

/// Finishes the active turn unconditionally (for failure and drop paths), logging any parked
/// dismissal save error and optionally recording `failure` before emitting `TurnSettled`.
pub(crate) fn finish_turn_logged(app: &App, chat_id: &str, failure: Option<&str>) {
	let _ = finish_turn_inner(app, chat_id, failure, false);
}

/// Atomically parks a problem dismissal onto the active turn for `chat_id` (last park wins), or
/// returns `Err(input)` when no turn is active. Callers hold `LockKey::Chat(chat_id)` so no
/// dismissal can race with `finish_turn`.
pub(crate) fn park_dismissal(app: &App, chat_id: &str, input: DismissInput) -> Result<(), DismissInput> {
	let mut inner = app.turns.active.inner.lock();
	match inner.turns.get_mut(chat_id) {
		Some(turn) => {
			turn.parked_dismissal = Some(input);
			Ok(())
		}
		None => Err(input),
	}
}

/// How many turns of `chat_id` began since the app started: two reads tell whether one began
/// in between, also one that has ended since.
pub fn turns_begun(app: &App, chat_id: &str) -> u64 {
	app.turns.active.inner.lock().begun.get(chat_id).copied().unwrap_or(0)
}

pub fn is_turn_running(app: &App, chat_id: &str) -> bool {
	app.turns.active.inner.lock().turns.contains_key(chat_id)
}

/// How many chats and lessons have a turn running.
pub(crate) fn turns_running(app: &App) -> usize {
	app.turns.active.inner.lock().turns.len()
}

/// Snapshot of chat ids that currently have an active turn.
pub(crate) fn running_chat_ids(app: &App) -> HashSet<String> {
	app.turns.active.inner.lock().turns.keys().cloned().collect()
}

pub fn running_turn(app: &App, chat_id: &str) -> Option<TurnHandle> {
	let inner = app.turns.active.inner.lock();
	match &inner.turns.get(chat_id)?.phase {
		TurnPhase::Running { handle, .. } => Some(handle.clone()),
		TurnPhase::Starting => None,
	}
}

/// The live agent of the chat's running turn when steers and job deliveries may ride it. None once
/// the turn was stopped or is ending: it takes nothing more.
pub(crate) fn live_agent(app: &App, chat_id: &str) -> Option<Arc<SessionTurn>> {
	let inner = app.turns.active.inner.lock();
	match &inner.turns.get(chat_id).filter(|turn| !turn.aborted)?.phase {
		TurnPhase::Running { handle, steerable: true } => Some(handle.turn().clone()),
		TurnPhase::Starting | TurnPhase::Running { steerable: false, .. } => None,
	}
}

/// Closes the chat's turn to steers and approvals as it ends; the learner's next input waits for
/// it to settle (`ArrivingInput::after_stopped`). False when no turn is active.
pub(crate) fn close_turn(app: &App, chat_id: &str) -> bool {
	app.turns.active.inner.lock().turns.get_mut(chat_id).is_some_and(|turn| {
		turn.aborted = true;
		true
	})
}

/// True while a turn is active for `chat_id` and has not been stopped.
pub(crate) fn accepts_turn_approvals(app: &App, chat_id: &str) -> bool {
	app.turns.active.inner.lock().turns.get(chat_id).is_some_and(|turn| !turn.aborted)
}

/// The turn a view attaches to, with its number: `turn` when given (a view that heard of that turn
/// late never gets a later one), else the chat's running turn. A turn that began but whose handle
/// is still being built (its agent, its job deliveries) is waited for, so a view that reacts to
/// "turn-started" gets the live turn, not the settled terminal.
pub async fn attach_turn(app: &App, chat_id: &str, turn: Option<u64>) -> Option<(u64, TurnHandle)> {
	let ready = |inner: &Inner| match inner.turns.get(chat_id).filter(|running| turn.is_none_or(|turn| turn == running.number)) {
		Some(ActiveTurn { number, phase: TurnPhase::Running { handle, .. }, .. }) => Some(Some((*number, handle.clone()))),
		Some(ActiveTurn { phase: TurnPhase::Starting, .. }) => None,
		None => Some(None),
	};
	app.turns.active.until(ready).await
}

/// The remote kill. A turn whose handle is still being built stops as the handle attaches, and an
/// input still on its way stops as its turn begins, also one that waits for a stopped turn to end.
/// False when the chat has none of these: nothing to abort.
pub fn abort_turn(app: &App, chat_id: &str) -> bool {
	let handle = {
		let mut inner = app.turns.active.inner.lock();
		let mut stopped = false;
		if inner.turns.get(chat_id).is_none_or(|turn| turn.aborted) {
			for (_, stop) in inner.arriving.iter().filter(|(id, _)| id == chat_id) {
				stop.store(true, Ordering::SeqCst);
				stopped = true;
			}
		}
		let Some(turn) = inner.turns.get_mut(chat_id) else { return stopped };
		turn.aborted = true;
		match &turn.phase {
			TurnPhase::Running { handle, .. } => Some(handle.clone()),
			TurnPhase::Starting => None,
		}
	};
	// Before the waiting questions are refused, so the turn knows Stop refused them, not the learner.
	if let Some(handle) = handle {
		handle.abort();
	}
	approvals::cancel_turn(app, chat_id);
	true
}

pub(crate) fn remember_turn_failure(app: &App, chat_id: &str, error_text: &str) {
	app.turns.active.inner.lock().failures.insert(chat_id.to_owned(), error_text.to_owned());
}

pub fn turn_failure(app: &App, chat_id: &str) -> Option<String> {
	app.turns.active.inner.lock().failures.get(chat_id).cloned()
}

pub fn clear_turn_failure(app: &App, chat_id: &str) {
	app.turns.active.inner.lock().failures.remove(chat_id);
}

pub(super) fn with_work<R>(app: &App, chat_id: &str, f: impl FnOnce(&TurnWork) -> R) -> Option<R> {
	let inner = app.turns.active.inner.lock();
	inner.turns.get(chat_id).map(|turn| f(&turn.work))
}

pub(super) fn with_work_mut<R>(app: &App, chat_id: &str, f: impl FnOnce(&mut TurnWork) -> R) -> Option<R> {
	let mut inner = app.turns.active.inner.lock();
	inner.turns.get_mut(chat_id).map(|turn| f(&mut turn.work))
}

pub(super) fn with_newest_work<R>(app: &App, f: impl FnOnce(&str, &TurnWork) -> R) -> Option<R> {
	let inner = app.turns.active.inner.lock();
	let (chat_id, turn) = inner.turns.iter().max_by_key(|(chat_id, turn)| (turn.work.since(), chat_id.as_str()))?;
	Some(f(chat_id.as_str(), &turn.work))
}

#[cfg(test)]
mod tests {
	use gs_core::messages::input_events::{ChatInput, TurnInput};
	use gs_core::messages::native_messages::{active_problem_of, dangling_question_of, new_user_steer};
	use gs_engine::turn::events::AgentEvent;
	use gs_engine::turn::session_turn::SessionTurnSpec;
	use gs_engine::turn::tool_host::ToolHost;
	use gs_engine::turn::ui_stream::{TurnSpec, run_pi_turn};
	use gs_runtime::Ask;
	use gs_runtime::fake::FakeAgent;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::jobs::steer_live_chat;
	use crate::turns::chat_handler::{TurnStartOutcome, handle_chat_input, handle_tracked_input};
	use crate::turns::learner_sent::{OnTheirWay, SentFrom};
	use crate::turns::stand_in::{Lesson, bash, lesson, lesson_in, lesson_on, text, tool};

	fn dummy_handle() -> TurnHandle {
		let turn = SessionTurn::new(SessionTurnSpec {
			open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
			host: ToolHost::new(Vec::new(), Default::default()),
			check_text: Box::new(|text: &str, _| text.to_owned()),
			model: Json::Null,
			used_tool_call_ids: Vec::new(),
			refuse_asks: None,
			allow_asks: None,
			approve: None,
		});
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

	fn problem_call(id: &str) -> [Json; 2] {
		[
			json!({ "id": "msg_a", "role": "assistant", "content": [{ "type": "toolCall", "id": id, "name": "problem", "arguments": {} }], "stopReason": "toolUse" }),
			json!({ "role": "toolResult", "toolCallId": id, "toolName": "problem", "isError": false }),
		]
	}

	fn discard(call: &str) -> DismissInput {
		DismissInput { problem_call_id: call.to_owned() }
	}

	#[test]
	fn each_turn_begun_counts_once_for_its_own_chat_and_stays_counted_once_it_ended() {
		let app = test_app(&scratch_dir("active-turns-begun"));
		let first = begin_turn(&app, "chat_a", TurnCause::First).expect("first turn begins");
		assert!(begin_turn(&app, "chat_a", TurnCause::Message).is_none(), "one turn per chat");
		assert_eq!((turns_begun(&app, "chat_a"), turns_begun(&app, "chat_b")), (1, 0), "a refused begin is no turn");
		drop(first);
		drop(begin_turn(&app, "chat_a", TurnCause::Message).expect("the next turn begins"));
		assert_eq!(turns_begun(&app, "chat_a"), 2, "an ended turn still counts");
	}

	#[test]
	fn a_settled_turn_tells_its_number_the_record_it_left_and_its_failure() {
		let app = test_app(&scratch_dir("active-turns-told"));
		let id = app.stores.chats.create_chat("t", None, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		app.stores.chats.save_messages(&id, &problem_call("p1")).unwrap();
		let mut events = app.events.subscribe();
		drop(begin_turn(&app, &id, TurnCause::First).unwrap());
		let guard = begin_turn(&app, &id, TurnCause::Message).unwrap();
		turn_started(&app, &guard);
		finish_turn_logged(&app, &id, Some("overloaded"));
		drop(guard);

		let told: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).filter(|e| matches!(e.kind, EventKind::TurnStarted | EventKind::TurnSettled)).map(|e| (e.kind, e.payload)).collect();
		assert_eq!(
			told,
			[
				(EventKind::TurnSettled, json!({ "chatId": id.as_str(), "turn": 1, "messages": 2, "failure": null })),
				(EventKind::TurnStarted, json!({ "chatId": id.as_str(), "turn": 2 })),
				(EventKind::TurnSettled, json!({ "chatId": id.as_str(), "turn": 2, "messages": 2, "failure": "overloaded" })),
			]
		);
		assert_eq!(SettledTurn::of(&told[2].1), Some(SettledTurn { turn: 2, messages: Some(2), failure: Some("overloaded".to_owned()) }));
	}

	#[test]
	fn settled_record_keeps_each_turns_own_snapshot_and_stays_bounded() {
		let app = test_app(&scratch_dir("active-turns-snapshots"));
		let id = app.stores.chats.create_chat("t", None, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		let plan_a = json!({ "nodes": [{ "id": "a", "title": "Factorials" }], "edges": [] });
		let plan_b = json!({ "nodes": [{ "id": "a", "title": "Counting" }], "edges": [] });

		let turn1 = begin_turn(&app, &id, TurnCause::First).unwrap();
		app.stores.chats.save_tree(&id, &plan_a).unwrap();
		app.stores.chats.save_messages(&id, &problem_call("p1")).unwrap();
		drop(turn1);

		let turn2 = begin_turn(&app, &id, TurnCause::Message).unwrap();
		app.stores.chats.save_tree(&id, &plan_b).unwrap();
		let mut after = problem_call("p1").to_vec();
		after.insert(0, json!({ "role": "custom", "customType": "space-context", "content": "ctx" }));
		app.stores.chats.save_messages(&id, &after).unwrap();
		drop(turn2);

		let snap_of = |turn| SettledTurn { turn, messages: None, failure: None }.record(&app, &id);
		let snap1 = snap_of(1).expect("turn 1 snapshot is kept");
		let snap2 = snap_of(2).expect("turn 2 snapshot is kept");
		assert_eq!(snap1["tree"], plan_a);
		assert_eq!(snap1["messages"].items().len(), 2);
		assert_eq!(snap2["tree"], plan_b);
		assert_eq!(snap2["messages"].items().len(), 3);

		drop(begin_turn(&app, &id, TurnCause::Message).unwrap());
		assert!(snap_of(1).is_none(), "a long chat with many pictures would stay in memory once for each reply");
		assert!(snap_of(2).is_some() && snap_of(3).is_some(), "the last two are kept");

		for n in 0..MAX_SETTLED_SNAPSHOTS {
			let other = app.stores.chats.create_chat(&format!("t{n}"), None, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
			drop(begin_turn(&app, &other, TurnCause::First).unwrap());
		}
		assert!(snap_of(3).is_none(), "oldest snapshot evicted past the cap for all chats");
		assert_eq!(app.turns.active.inner.lock().settled.len(), MAX_SETTLED_SNAPSHOTS);
	}

	#[test]
	fn one_turn_per_chat_clears_failure_and_emits_only_for_real_changes() {
		let root = scratch_dir("active-turns-liveness");
		let app = test_app(&root);
		let mut events = app.events.subscribe();
		remember_turn_failure(&app, "chat_a", "old");
		assert_eq!(turn_failure(&app, "chat_a").as_deref(), Some("old"));

		let guard = begin_turn(&app, "chat_a", TurnCause::First).expect("first turn begins");
		turn_started(&app, &guard);
		assert_eq!(turn_failure(&app, "chat_a"), None, "an accepted begin clears the old notice");
		assert!(begin_turn(&app, "chat_a", TurnCause::Message).is_none(), "one turn per chat");
		assert!(is_turn_running(&app, "chat_a"));

		guard.mark_started();
		finish_turn(&app, "chat_a").unwrap();
		finish_turn(&app, "chat_a").unwrap();
		assert!(!is_turn_running(&app, "chat_a"));

		let turn_events: Vec<_> = std::iter::from_fn(|| events.try_recv().ok())
			.filter(|e| matches!(e.kind, EventKind::TurnStarted | EventKind::TurnSettled))
			.map(|e| (e.kind, e.payload))
			.collect();
		assert_eq!(
			turn_events,
			[
				(EventKind::TurnStarted, json!({ "chatId": "chat_a", "turn": 1 })),
				(EventKind::TurnSettled, json!({ "chatId": "chat_a", "turn": 1, "messages": null, "failure": null }))
			]
		);
	}

	#[test]
	fn parked_dismissal_applies_atomically_on_finish_and_last_park_wins() {
		let root = scratch_dir("active-turns-park");
		let app = test_app(&root);
		let id = app.stores.chats.create_chat("t", None, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();

		// When idle, park_dismissal refuses atomically and returns the input back to the caller.
		assert_eq!(park_dismissal(&app, &id, discard("call_1")), Err(discard("call_1")));

		// If the discarded problem never materialized, finish_turn drops the park quietly.
		let guard = begin_turn(&app, &id, TurnCause::Message).unwrap();
		assert_eq!(park_dismissal(&app, &id, discard("call_gone")), Ok(()));
		guard.mark_started();
		finish_turn(&app, &id).unwrap();
		assert_eq!(app.stores.chats.get_chat(&id).unwrap()["messages"], json!([]));

		// Multiple parks during one turn: last park wins and emits RecordChanged before TurnSettled.
		app.stores.chats.save_messages(&id, &problem_call("call_1")).unwrap();
		let guard = begin_turn(&app, &id, TurnCause::Message).unwrap();
		assert_eq!(park_dismissal(&app, &id, discard("call_0")), Ok(()));
		assert_eq!(park_dismissal(&app, &id, discard("call_1")), Ok(()));
		guard.mark_started();
		let mut events = app.events.subscribe();
		finish_turn(&app, &id).unwrap();

		let messages = app.stores.chats.get_chat(&id).unwrap()["messages"].as_arr().unwrap().clone();
		assert_eq!(messages.len(), 3, "the last park wins");
		assert_eq!(messages[2]["customType"], json!("problem-dismissed"));
		let kinds: Vec<EventKind> = std::iter::from_fn(|| events.try_recv().ok())
			.filter(|e| matches!(e.kind, EventKind::RecordChanged | EventKind::TurnSettled))
			.map(|e| e.kind)
			.collect();
		assert_eq!(kinds, [EventKind::RecordChanged, EventKind::TurnSettled], "dismissal lands before TurnSettled");
	}

	#[test]
	fn a_problem_discarded_during_a_reply_stays_discarded_after_a_quit() {
		let root = scratch_dir("active-turns-park-quit");
		let app = test_app(&root);
		let id = app.stores.chats.create_chat("t", None, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		app.stores.chats.save_messages(&id, &problem_call("call_1")).unwrap();
		assert!(active_problem_of(app.stores.chats.get_chat(&id).unwrap()["messages"].items()).is_some());
		let guard = begin_turn(&app, &id, TurnCause::Message).unwrap();
		guard.mark_started();
		assert_eq!(park_dismissal(&app, &id, discard("call_1")), Ok(()));
		save_before_quit(&app);
		let reopened = test_app(&root).stores.chats.get_chat(&id).unwrap();
		assert!(active_problem_of(reopened["messages"].items()).is_none(), "the next start reads it as discarded");

		// A turn that ends after all writes it no second time.
		finish_turn(&app, &id).unwrap();
		assert_eq!(app.stores.chats.get_chat(&id).unwrap()["messages"].items().len(), 3);

		// A problem the running turn has not saved yet stays parked for the turn's end.
		let guard = begin_turn(&app, &id, TurnCause::Message).unwrap();
		guard.mark_started();
		assert_eq!(park_dismissal(&app, &id, discard("call_2")), Ok(()));
		save_before_quit(&app);
		let messages = [app.stores.chats.get_chat(&id).unwrap()["messages"].items(), &problem_call("call_2")].concat();
		app.stores.chats.save_messages(&id, &messages).unwrap();
		finish_turn(&app, &id).unwrap();
		assert!(active_problem_of(app.stores.chats.get_chat(&id).unwrap()["messages"].items()).is_none());
	}

	#[test]
	fn finish_turn_waits_for_chat_lock_before_removing_active_turn_so_parking_cannot_race() {
		let root = scratch_dir("active-turns-park-lock");
		let app = test_app(&root);
		let id = app.stores.chats.create_chat("t", None, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		let guard = begin_turn(&app, &id, TurnCause::Message).unwrap();
		guard.mark_started();

		let held = app.locks.lock(LockKey::Chat(&id));
		let (finishing, chat_id) = (app.clone(), id.clone());
		let worker = std::thread::spawn(move || finish_turn(&finishing, &chat_id));
		std::thread::sleep(std::time::Duration::from_millis(50));
		app.stores.chats.save_messages(&id, &problem_call("call_1")).unwrap();
		assert_eq!(park_dismissal(&app, &id, discard("call_1")), Ok(()), "active turn stays parkable until chat lock releases");
		drop(held);

		worker.join().unwrap().unwrap();
		assert!(!is_turn_running(&app, &id));
		let messages = app.stores.chats.get_chat(&id).unwrap()["messages"].as_arr().unwrap().clone();
		assert_eq!(messages.len(), 3, "park filed while finish waited on chat lock landed atomically");
		assert_eq!(messages[2]["customType"], json!("problem-dismissed"));
	}

	#[tokio::test]
	async fn attach_turn_waits_through_starting_and_wakes_on_handle_or_drop() {
		let root = scratch_dir("active-turns-attach");
		let app = test_app(&root);

		// 1. Attaching during Starting wakes with the handle once attached.
		let guard = begin_turn(&app, "chat_1", TurnCause::Message).unwrap();
		assert!(running_turn(&app, "chat_1").is_none());
		assert!(live_agent(&app, "chat_1").is_none());
		let waiter = gs_base::tasks::spawn("test-attach", {
			let app = app.clone();
			async move { attach_turn(&app, "chat_1", None).await.is_some() }
		});
		tokio::task::yield_now().await;
		assert!(!waiter.is_finished());
		let handle = dummy_handle();
		guard.attach_handle(handle.clone(), true);
		assert!(waiter.await.unwrap());
		assert!(live_agent(&app, "chat_1").is_some_and(|a| Arc::ptr_eq(&a, handle.turn())));
		drop(guard);
		assert!(!is_turn_running(&app, "chat_1"));
		assert!(live_agent(&app, "chat_1").is_none());

		// 2. Dropping StartingTurn without attaching wakes attach_turn with None.
		let guard = begin_turn(&app, "chat_2", TurnCause::Message).unwrap();
		let waiter = gs_base::tasks::spawn("test-attach-drop", {
			let app = app.clone();
			async move { attach_turn(&app, "chat_2", None).await.is_none() }
		});
		tokio::task::yield_now().await;
		assert!(!waiter.is_finished());
		drop(guard);
		assert!(waiter.await.unwrap());

		// 3. Non-steerable handle is attachable but hidden from live_agent.
		let guard = begin_turn(&app, "chat_3", TurnCause::Message).unwrap();
		guard.attach_handle(dummy_handle(), false);
		assert!(running_turn(&app, "chat_3").is_some());
		assert!(live_agent(&app, "chat_3").is_none());
		drop(guard);

		// 4. A view that heard of an earlier turn late never gets a later one.
		drop(begin_turn(&app, "chat_4", TurnCause::Message).unwrap());
		let guard = begin_turn(&app, "chat_4", TurnCause::Message).unwrap();
		guard.attach_handle(dummy_handle(), true);
		assert!(attach_turn(&app, "chat_4", Some(1)).await.is_none());
		assert_eq!(attach_turn(&app, "chat_4", Some(2)).await.map(|(turn, _)| turn), Some(2));
		assert_eq!(attach_turn(&app, "chat_4", None).await.map(|(turn, _)| turn), Some(2));
		drop(guard);
	}

	#[tokio::test]
	async fn abort_turn_marks_aborted_and_cancels_only_turn_approvals() {
		let root = scratch_dir("active-turns-abort");
		let app = test_app(&root);
		let guard = begin_turn(&app, "chat_1", TurnCause::Message).unwrap();
		guard.attach_handle(dummy_handle(), true);

		let bash = Ask::Tool { name: "Bash".to_owned(), input: json!({ "command": "ls" }) };
		let turn_ask = approvals::approve_turn(&app, "chat_1".to_owned())(bash.clone());
		let job_ask = approvals::approve_job(&app, "chat_1".to_owned())(bash);
		assert_eq!(approvals::cards_for(&app, "chat_1").len(), 2);

		assert!(abort_turn(&app, "chat_1"));
		assert!(!accepts_turn_approvals(&app, "chat_1"));
		assert!(!turn_ask.await.allow);
		assert_eq!(approvals::cards_for(&app, "chat_1").len(), 1, "job ask stays waiting after turn abort");
		let job_id = approvals::cards_for(&app, "chat_1")[0]["id"].str_or_empty().to_owned();
		assert!(approvals::answer_approval(&app, "chat_1", &job_id, true, None, None));
		assert!(job_ask.await.allow);
		drop(guard);
	}

	#[tokio::test]
	async fn a_turn_stopped_before_its_handle_attaches_never_asks_the_agent() {
		let app = test_app(&scratch_dir("active-turns-abort-starting"));
		assert!(!abort_turn(&app, "chat_1"), "an idle chat has nothing to stop");
		let guard = begin_turn(&app, "chat_1", TurnCause::Message).unwrap();
		assert!(abort_turn(&app, "chat_1"));
		let handle = dummy_handle();
		guard.attach_handle(handle.clone(), true);
		// The stand-in's session cannot open, so only a stopped turn ends without that error.
		assert_eq!(handle.turn().run().await, Ok(()), "the turn went to its agent after Stop");
		assert!(live_agent(&app, "chat_1").is_none(), "a stopped turn takes no steers");
		drop(guard);
	}

	#[test]
	fn a_stop_reaches_only_the_input_on_its_way_when_it_was_pressed() {
		let app = test_app(&scratch_dir("active-turns-abort-arriving"));
		let arriving = ArrivingInput::new(&app, "chat_1");
		assert!(!abort_turn(&app, "chat_2"), "another chat has no input on its way");
		assert!(abort_turn(&app, "chat_1"));
		let guard = begin_turn(&app, "chat_1", TurnCause::Message).unwrap();
		arriving.turn_began();
		assert!(!accepts_turn_approvals(&app, "chat_1"), "the turn is stopped as it begins");
		drop(guard);
		assert!(!abort_turn(&app, "chat_1"), "the input is no longer on its way");

		let next = ArrivingInput::new(&app, "chat_1");
		let guard = begin_turn(&app, "chat_1", TurnCause::Message).unwrap();
		next.turn_began();
		assert!(accepts_turn_approvals(&app, "chat_1"), "an earlier Stop leaves the next input alone");
		drop(guard);
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn a_stop_pressed_while_the_message_is_still_being_taken_keeps_it_from_the_agent() {
		let fx = lesson("active-turns-stop-sending", None, vec![vec![text("Sets are groups.")]]);
		// The message is saved under the chat's lock, so holding it keeps the turn from beginning.
		let held = fx.app.locks.lock(LockKey::Chat(&fx.chat_id));
		let stop = async {
			for _ in 0..500 {
				if abort_turn(&fx.app, &fx.chat_id) {
					drop(held);
					return;
				}
				gs_base::clock::sleep(10).await;
			}
			panic!("the stop never found the message");
		};
		tokio::join!(fx.say("Teach me sets"), stop);
		fx.settled().await;
		assert_eq!(fx.sends(), Vec::<String>::new());
		assert_eq!(fx.messages().iter().filter(|m| m["content"].as_str() == Some("Teach me sets")).count(), 1, "the message stays in the chat");
	}

	/// Words sent right after Stop wait for the stopped turn. Taken back as godspeed quits, they are
	/// not saved once that turn ends after all, and words already saved are not taken back.
	#[tokio::test(flavor = "multi_thread")]
	async fn words_taken_back_while_they_wait_for_a_stopped_turn_never_reach_the_chat() {
		let fx = lesson("active-turns-take-back", None, vec![vec![text("Sets are groups.")]]);
		let send = |words: &str, way: &OnTheirWay| gs_base::tasks::spawn("test", handle_tracked_input(&fx.app, &fx.chat_id, TurnInput::Chat(ChatInput::Text { text: words.to_owned(), attachments: None, about: None }), Some(SentFrom::Window), way.clone()));
		let in_chat = |words: &str| fx.messages().iter().filter(|m| m["content"].as_str() == Some(words)).count();
		let stopped = begin_turn(&fx.app, &fx.chat_id, TurnCause::Message).unwrap();
		assert!(abort_turn(&fx.app, &fx.chat_id));
		let way = OnTheirWay::default();
		let sent = send("What is a set?", &way);
		assert!(way.take_back(Instant::now()), "the words were on their way");
		drop(stopped);
		assert!(matches!(sent.await.unwrap(), TurnStartOutcome::Refused(_)));
		assert_eq!(in_chat("What is a set?"), 0, "words taken back were saved too");

		let way = OnTheirWay::default();
		assert_eq!(send("And a map?", &way).await.unwrap(), TurnStartOutcome::Accepted);
		assert!(!way.take_back(Instant::now()), "saved words were taken back too");
		assert_eq!(in_chat("And a map?"), 1);
		fx.settled().await;
	}

	/// What waits for a stopped turn to end is let go as it ends, and waits for no other turn.
	#[tokio::test]
	async fn an_input_waits_for_a_stopped_turn_to_end_and_for_no_other() {
		let app = test_app(&scratch_dir("active-turns-after-stopped"));
		let arriving = ArrivingInput::new(&app, "chat_1");
		let guard = begin_turn(&app, "chat_1", TurnCause::Message).unwrap();
		let waits = async |input: &ArrivingInput| {
			tokio::select! {
				biased;
				() = input.after_stopped() => false,
				() = std::future::ready(()) => true,
			}
		};
		assert!(!waits(&arriving).await, "a turn that goes on is not waited for");
		assert!(abort_turn(&app, "chat_1"));
		assert!(waits(&arriving).await, "the input did not wait for the stopped turn");
		let end = async { drop(guard) };
		tokio::join!(arriving.after_stopped(), end);
		assert!(!is_turn_running(&app, "chat_1"));
		assert!(!waits(&arriving).await);

		// An input stopped on its way holds the next one until its turn began and ended.
		assert!(abort_turn(&app, "chat_1"));
		let next = ArrivingInput::new(&app, "chat_1");
		assert!(waits(&next).await, "the next input overtook the stopped one");
		drop(arriving);
		assert!(!waits(&next).await);
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn a_message_sent_while_a_stopped_turn_ends_goes_through_and_a_second_stop_reaches_it() {
		let fx = lesson("active-turns-send-after-stop", None, vec![vec![text("Sets are groups.")]]);
		let guard = begin_turn(&fx.app, &fx.chat_id, TurnCause::Message).unwrap();
		assert!(abort_turn(&fx.app, &fx.chat_id));
		let stop_again = async {
			while fx.app.turns.active.inner.lock().arriving.is_empty() {
				tokio::task::yield_now().await;
			}
			assert!(abort_turn(&fx.app, &fx.chat_id));
			drop(guard);
		};
		tokio::join!(fx.say("Teach me sets"), stop_again);
		fx.settled().await;
		assert_eq!(fx.sends(), Vec::<String>::new(), "the second Stop missed the message");
		assert_eq!(fx.messages().iter().filter(|m| m["content"].as_str() == Some("Teach me sets")).count(), 1, "the message stays in the chat");
	}

	/// The saved line `steer_1`, sent while the reply waited on a permission question.
	fn left_line(fx: &Lesson) -> Json {
		let lines: Vec<Json> = fx.messages().into_iter().filter(|m| m["id"].as_str() == Some("steer_1")).collect();
		assert_eq!(lines.len(), 1, "the line is saved once: {lines:?}");
		assert_eq!(fx.app.jobs.wake.lock().user_steers_len(&fx.chat_id), 0, "a saved line is not handed to a turn again");
		lines[0].clone()
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn a_line_sent_during_a_reply_that_ends_with_a_question_is_saved_beside_it_and_read_next() {
		let ask = tool("ask_user_question", json!({ "question": "Which part of sets?" }));
		let fx = lesson("active-turns-steer-question", None, vec![vec![bash(), ask], vec![text("Unions, then.")]]);
		fx.say("Teach me sets").await;
		let id = fx.approval().await;
		assert!(steer_live_chat(&fx.app, &fx.chat_id, new_user_steer("what does stride mean?", "steer_1"), SentFrom::Window));
		assert!(approvals::answer_approval(&fx.app, &fx.chat_id, &id, true, None, None));
		fx.settled().await;
		assert_eq!(left_line(&fx)["side"], json!(true));
		let open = dangling_question_of(&fx.messages()).expect("the question still waits");

		let answer = ChatInput::Answer { tool_call_id: open.tool_call_id, answer: json!({ "kind": "ask", "answers": [{ "label": "Unions", "value": "Unions" }] }) };
		assert_eq!(handle_chat_input(&fx.app, &fx.chat_id, TurnInput::Chat(answer), Some(SentFrom::Window)).await, TurnStartOutcome::Accepted);
		fx.settled().await;
		let sends = fx.sends();
		assert_eq!(sends.len(), 2, "{sends:?}");
		assert_eq!(sends[1].matches("what does stride mean?").count(), 1, "{}", sends[1]);
		left_line(&fx);
	}

	/// The reply is over but its turn has not settled: the agent hears nothing more from that turn.
	#[tokio::test(flavor = "multi_thread")]
	async fn a_line_sent_in_the_moment_a_reply_ends_is_turned_away_and_answered_as_a_message() {
		for runtime in [FakeAgent::runtime, FakeAgent::codex_runtime] {
			let fx = lesson_on("active-turns-steer-end", None, vec![vec![bash(), text("Sets group things.")], vec![text("Stride is the step.")]], runtime);
			fx.say("Teach me sets").await;
			let id = fx.approval().await;
			let (app, chat_id) = (fx.app.clone(), fx.chat_id.clone());
			let (tell, told) = tokio::sync::oneshot::channel();
			let tell = Mutex::new(Some(tell));
			live_agent(&fx.app, &fx.chat_id).expect("the turn runs").subscribe(Arc::new(move |event| {
				let AgentEvent::MessageEnd(message) = event else { return };
				if message["stopReason"].as_str() != Some("stop") {
					return;
				}
				let Some(tell) = tell.lock().take() else { return };
				let steered = steer_live_chat(&app, &chat_id, new_user_steer("what does stride mean?", "steer_1"), SentFrom::Window);
				let closed = is_turn_running(&app, &chat_id) && live_agent(&app, &chat_id).is_none();
				let (app, chat_id) = (app.clone(), chat_id.clone());
				let words = ChatInput::Text { text: "what does stride mean?".to_owned(), attachments: None, about: None };
				let sent = gs_base::tasks::spawn("test-line-at-the-end", async move { handle_chat_input(&app, &chat_id, TurnInput::Chat(words), Some(SentFrom::Window)).await });
				let _ = tell.send((steered, closed, sent));
			}));
			assert!(approvals::answer_approval(&fx.app, &fx.chat_id, &id, true, None, None));
			let (steered, closed, sent) = clock::within(5_000, told).await.expect("the reply must end").unwrap();
			assert!(!steered, "the ended reply took a line nobody would answer");
			assert!(closed, "the turn that settles takes nothing more, so the next input waits for it");
			assert_eq!(clock::within(5_000, sent).await.expect("the line must be taken").unwrap(), TurnStartOutcome::Accepted);
			fx.settled().await;
			assert_eq!(fx.replies(), ["Sets group things.", "Stride is the step."]);
			assert!(!fx.messages().iter().any(|m| m["id"].as_str() == Some("steer_1")), "the line is in the chat once");
		}
	}

	/// Codex takes a line into the turn it runs, but the question ends the turn before a step reads it.
	#[tokio::test(flavor = "multi_thread")]
	async fn a_line_codex_took_as_the_question_came_leaves_the_question_open_and_is_read_next() {
		let ask = tool("ask_user_question", json!({ "question": "Which part of sets?" }));
		let fx = lesson_on("active-turns-steer-codex", None, vec![vec![bash(), text("Which part?"), ask], vec![text("Unions, then.")]], FakeAgent::codex_runtime);
		fx.say("Teach me sets").await;
		let id = fx.approval().await;
		let (app, chat_id) = (fx.app.clone(), fx.chat_id.clone());
		live_agent(&fx.app, &fx.chat_id).expect("the turn runs").subscribe(Arc::new(move |event| {
			if matches!(event, AgentEvent::ToolExecutionStart { .. }) {
				assert!(steer_live_chat(&app, &chat_id, new_user_steer("what does stride mean?", "steer_1"), SentFrom::Window));
			}
		}));
		assert!(approvals::answer_approval(&fx.app, &fx.chat_id, &id, true, None, None));
		fx.settled().await;
		assert_eq!(left_line(&fx)["side"], json!(true));
		let open = dangling_question_of(&fx.messages()).expect("the question still waits");

		let answer = ChatInput::Answer { tool_call_id: open.tool_call_id, answer: json!({ "kind": "ask", "answers": [{ "label": "Unions", "value": "Unions" }] }) };
		assert_eq!(handle_chat_input(&fx.app, &fx.chat_id, TurnInput::Chat(answer), Some(SentFrom::Window)).await, TurnStartOutcome::Accepted);
		fx.settled().await;
		let starts = fx.requests("turn/start");
		assert_eq!(starts.len(), 2, "{starts:?}");
		let next = gs_json::stringify(&starts[1]);
		assert_eq!(next.matches("what does stride mean?").count(), 1, "{next}");
		left_line(&fx);
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn a_line_sent_during_the_reply_to_a_side_question_leaves_the_question_open() {
		let ask = tool("ask_user_question", json!({ "question": "Which part of sets?" }));
		let fx = lesson("active-turns-steer-side", None, vec![vec![ask], vec![bash(), text("Stride is the step.")], vec![text("The step.")]]);
		fx.say("Teach me sets").await;
		fx.settled().await;
		let open = dangling_question_of(&fx.messages()).expect("the question waits");
		let side = ChatInput::Side { text: "what does stride mean?".to_owned(), attachments: None };
		assert_eq!(handle_chat_input(&fx.app, &fx.chat_id, TurnInput::Chat(side), Some(SentFrom::Window)).await, TurnStartOutcome::Accepted);
		let id = fx.approval().await;
		assert!(steer_live_chat(&fx.app, &fx.chat_id, new_user_steer("shorter please", "steer_1"), SentFrom::Window));
		assert!(approvals::answer_approval(&fx.app, &fx.chat_id, &id, true, None, None));
		fx.settled().await;
		assert_eq!(fx.replies(), ["Stride is the step.", "The step."], "the running turn took the line");
		assert_eq!(left_line(&fx)["side"], json!(true));
		assert_eq!(dangling_question_of(&fx.messages()), Some(open));
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn a_line_sent_during_a_reply_that_is_stopped_is_saved_and_the_stopped_turn_takes_no_more() {
		let fx = lesson("active-turns-steer-stop", None, vec![vec![bash(), text("after")]]);
		fx.say("Teach me sets").await;
		fx.approval().await;
		assert!(steer_live_chat(&fx.app, &fx.chat_id, new_user_steer("shorter please", "steer_1"), SentFrom::Window));
		assert!(abort_turn(&fx.app, &fx.chat_id));
		assert!(!steer_live_chat(&fx.app, &fx.chat_id, new_user_steer("too late", "steer_2"), SentFrom::Window));
		fx.settled().await;
		assert!(left_line(&fx)["side"].is_null(), "no question waits, so it is a plain message");
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn a_line_sent_during_a_reply_is_saved_as_the_app_quits_and_once_when_the_reply_ends_after_all() {
		let root = scratch_dir("active-turns-quit");
		let folder = root.to_path_buf();
		let fx = lesson_in(test_app(&folder), root, None, vec![vec![bash(), text("first")], vec![text("second")]], FakeAgent::runtime);
		fx.say("Teach me sets").await;
		let id = fx.approval().await;
		assert!(steer_live_chat(&fx.app, &fx.chat_id, new_user_steer("shorter please", "steer_1"), SentFrom::Window));
		save_before_quit(&fx.app);
		assert!(is_turn_running(&fx.app, &fx.chat_id), "quitting does not wait for the agent");

		let reopened = test_app(&folder).stores.chats.get_chat(&fx.chat_id).unwrap();
		let saved = reopened["messages"].items().iter().filter(|m| m["id"].as_str() == Some("steer_1")).count();
		assert_eq!(saved, 1, "the line is in the chat the next start reads");
		assert!(!steer_live_chat(&fx.app, &fx.chat_id, new_user_steer("too late", "steer_2"), SentFrom::Window));

		// The teacher takes the line after its first words, so the turn's own messages hold it too.
		assert!(approvals::answer_approval(&fx.app, &fx.chat_id, &id, true, None, None));
		fx.settled().await;
		assert_eq!(fx.replies(), ["first", "second"]);
		left_line(&fx);
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn quitting_gives_up_on_a_chat_another_thread_holds_and_leaves_its_line_waiting() {
		let fx = lesson("active-turns-quit-busy", None, vec![vec![bash(), text("after")]]);
		fx.say("Teach me sets").await;
		fx.approval().await;
		assert!(steer_live_chat(&fx.app, &fx.chat_id, new_user_steer("shorter please", "steer_1"), SentFrom::Window));
		{
			let _held = fx.app.locks.lock(LockKey::Chat(&fx.chat_id));
			let quitting = fx.app.clone();
			std::thread::spawn(move || save_before_quit(&quitting)).join().unwrap();
		}
		assert_eq!(fx.app.jobs.wake.lock().user_steers_len(&fx.chat_id), 1, "the line still waits for the turn's end");
		assert!(abort_turn(&fx.app, &fx.chat_id));
		fx.settled().await;
		left_line(&fx);
	}

	#[tokio::test]
	async fn finishing_an_absent_turn_leaves_background_asks_and_later_turns_alone() {
		let root = scratch_dir("active-turns-finish-scope");
		let app = test_app(&root);

		let bash = Ask::Tool { name: "Bash".to_owned(), input: json!({ "command": "ls" }) };
		let guard = begin_turn(&app, "chat_1", TurnCause::Message).unwrap();
		let turn_ask = approvals::approve_turn(&app, "chat_1".to_owned())(bash.clone());
		let job_ask = approvals::approve_job(&app, "chat_1".to_owned())(bash.clone());
		guard.mark_started();

		// Finishing the active turn cancels its own ask while preserving the job ask; a second
		// finish on the now-idle chat is a clean no-op.
		finish_turn(&app, "chat_1").unwrap();
		finish_turn(&app, "chat_1").unwrap();
		assert!(!turn_ask.await.allow);
		assert_eq!(approvals::cards_for(&app, "chat_1").len(), 1);

		// A second turn starts and registers its own ask; a stale finish on an idle chat would
		// not cancel it, and once the second turn is active its ask remains live until answered.
		let next_guard = begin_turn(&app, "chat_1", TurnCause::Message).unwrap();
		let next_ask = approvals::approve_turn(&app, "chat_1".to_owned())(bash);
		assert_eq!(approvals::cards_for(&app, "chat_1").len(), 2);
		let next_id = approvals::cards_for(&app, "chat_1")[1]["id"].str_or_empty().to_owned();
		assert!(approvals::answer_approval(&app, "chat_1", &next_id, true, None, None));
		assert!(next_ask.await.allow);

		let job_id = approvals::cards_for(&app, "chat_1")[0]["id"].str_or_empty().to_owned();
		assert!(approvals::answer_approval(&app, "chat_1", &job_id, true, None, None));
		assert!(job_ask.await.allow);
		drop(next_guard);
	}
}
