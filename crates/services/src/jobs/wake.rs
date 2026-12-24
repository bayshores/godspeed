//! The wake pipeline: delivers finished sub-agent jobs (and probe handoffs, and a problem's first
//! passed test) into their lesson.
//!
//! One registry per chat, two vehicles. While a turn streams, pending markers go into the live
//! agent's steering queue and land at its next turn boundary; settlement (`settle_steers`) then
//! resolves what the run persisted and returns the rest to pending. With no live turn the pump
//! waits for the chat to go idle (no turn, no open question) and fires one wake turn carrying
//! every pending marker. A marker already in the transcript is never delivered twice.
//!
//! Job records own the obligation (`delivery: pending`), so recovery after a restart rebuilds
//! the registry from them. Learner steers (`steer_live_chat`) are in memory until their turn ends
//! or the app quits, which saves the ones not in the record yet (`close_to_steers`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gs_base::locks::LockKey;
use gs_core::messages::native_messages::beside_open_question;
use gs_core::messages::role::{Role, is_custom};
use gs_engine::turn::session_turn::SessionTurn;
use gs_json::Json;

use super::lifecycle::{finalize_job, restore_pending_deliveries};
use super::pump::{chat_id_of, pump};
use crate::App;
use crate::turns::active_turns::{close_turn, live_agent};
use crate::turns::learner_sent::{SentFrom, told_sent};

/// A test's stand-in for the wake turn: takes the chat and its steers.
#[cfg(test)]
pub(crate) type FakeWakeTurns = Arc<dyn Fn(String, Vec<Json>) -> std::pin::Pin<Box<dyn std::future::Future<Output = crate::turns::TurnStartOutcome> + Send>> + Send + Sync>;

/// A test's stand-in for re-running an orphaned job.
#[cfg(test)]
pub(crate) type FakeRespawn = Arc<dyn Fn(String) + Send + Sync>;

pub(super) struct QueuedSteer {
	/// Tells entries apart while the lock is let go (the TS compares objects).
	pub(super) seq: u64,
	pub(super) steer: Json,
	/// Wake cargo: still owned here, but never steered into its own run.
	pub(super) waking: bool,
	/// The wake's agent, once its turn registered it. Until then only the pump frees `waking`.
	pub(super) wake_agent: Option<Arc<SessionTurn>>,
	/// A failed start waits for a learner run or a restart, not a timer.
	pub(super) deferred: bool,
	/// The live agent this marker was steered into; cleared at settlement if it never landed.
	pub(super) handed_to: Option<Arc<SessionTurn>>,
}

/// A learner steer parked until its turn ends or, when it could not be saved then, the next one.
pub(super) struct UserSteer {
	message: Json,
	pub(super) handed_to: Option<Arc<SessionTurn>>,
}

#[derive(Default)]
pub(crate) struct Wake {
	#[cfg(test)]
	pub(super) fake_turns: Option<FakeWakeTurns>,
	#[cfg(test)]
	pub(super) fake_respawn: Option<FakeRespawn>,
	/// chat id → markers awaiting delivery, in arrival order.
	pub(super) queues: HashMap<String, Vec<QueuedSteer>>,
	/// chat id → learner steers not yet known to be in the record.
	pub(super) user_steers: HashMap<String, Vec<UserSteer>>,
	/// Chats whose pump runs (one per chat).
	pub(super) pumping: HashSet<String>,
	/// Chats asked to pump again while their pump was already running (for example, moved into a
	/// space while the pump was parking), so an exiting pump restarts instead of stranding work.
	pub(super) repump: HashSet<String>,
	pub(super) last_sweep_at: i64,
	next_seq: u64,
}

impl Wake {
	pub(super) fn queue(&self, chat_id: &str) -> &[QueuedSteer] {
		self.queues.get(chat_id).map_or(&[], Vec::as_slice)
	}

	pub(super) fn entry(&mut self, chat_id: &str, seq: u64) -> Option<&mut QueuedSteer> {
		self.queues.get_mut(chat_id)?.iter_mut().find(|e| e.seq == seq)
	}

	pub(super) fn remove_entry(&mut self, chat_id: &str, seq: u64) -> Option<QueuedSteer> {
		let queue = self.queues.get_mut(chat_id)?;
		let at = queue.iter().position(|e| e.seq == seq)?;
		let entry = queue.remove(at);
		if queue.is_empty() {
			self.queues.remove(chat_id);
		}
		Some(entry)
	}

	#[cfg(test)]
	pub(crate) fn user_steers_len(&self, chat_id: &str) -> usize {
		self.user_steers.get(chat_id).map_or(0, Vec::len)
	}
}

pub(super) fn held_by(handed: &Option<Arc<SessionTurn>>, agent: &Arc<SessionTurn>) -> bool {
	handed.as_ref().is_some_and(|h| Arc::ptr_eq(h, agent))
}

pub(super) fn is_probe_handoff(steer: &Json) -> bool {
	is_custom(steer, "probe-handoff")
}

/// The job a steer belongs to; None for a probe handoff or a passed test.
pub(super) fn job_id_of(steer: &Json) -> Option<&str> {
	steer["details"]["jobId"].as_str()
}

pub(super) fn steer_id(steer: &Json) -> &str {
	steer["id"].str_or_empty()
}

/// Runs the test's stand-in instead of a real wake turn.
#[cfg(test)]
pub(crate) fn fake_wake_turns(app: &App, run: FakeWakeTurns) {
	app.jobs.wake.lock().fake_turns = Some(run);
}

/// Runs the test's stand-in instead of re-running an orphaned job.
#[cfg(test)]
pub(crate) fn fake_respawn(app: &App, respawn: FakeRespawn) {
	app.jobs.wake.lock().fake_respawn = Some(respawn);
}

/// Call only after the conversation is saved: acknowledges every job marker in `persisted` and
/// drops the registry entries it holds. Streaming visibility is not acceptance.
pub fn note_steers_durable(app: &App, chat_id: &str, persisted: &[Json]) {
	for message in persisted.iter().filter(|m| Role::Custom.is(m)) {
		finalize_steer(app, message);
	}
	let ids: HashSet<&str> = persisted.iter().filter_map(|m| m["id"].as_str()).collect();
	let done: Vec<u64> = app.jobs.wake.lock().queue(chat_id).iter().filter(|e| ids.contains(steer_id(&e.steer))).map(|e| e.seq).collect();
	for seq in done {
		complete_entry(app, chat_id, seq);
	}
}

pub(super) fn complete_entry(app: &App, chat_id: &str, seq: u64) {
	let steer = app.jobs.wake.lock().entry(chat_id, seq).map(|e| e.steer.clone());
	if let Some(steer) = steer {
		finalize_steer(app, &steer);
		app.jobs.wake.lock().remove_entry(chat_id, seq);
	}
}

/// A deleted chat drops its obligations and is never woken.
pub(crate) fn discard_chat_deliveries(app: &App, chat_id: &str) {
	let mut wake = app.jobs.wake.lock();
	wake.queues.remove(chat_id);
	wake.user_steers.remove(chat_id);
	wake.repump.remove(chat_id);
}

pub(super) fn finalize_steer(app: &App, steer: &Json) {
	if let Some(job_id) = job_id_of(steer) {
		finalize_job(app, job_id);
	}
}

/// Queues one delivery per steer id (a duplicate shares the entry) and starts the pump. Nothing
/// waits for it: the job record keeps the obligation until the marker is saved.
pub(crate) fn deliver_job_result(app: &Arc<App>, steer: Json) {
	let chat_id = chat_id_of(app, &steer);
	queue_steer(app, &chat_id, steer);
	pump(app, chat_id);
}

/// After a chat moves out of no space into a space, restores any pending deliveries from disk,
/// clears deferred flags and starts the pump so waiting demos or jobs deliver.
pub(crate) fn resume_moved_chat(app: &Arc<App>, chat_id: &str) {
	if let Err(err) = restore_pending_deliveries(app, chat_id) {
		eprintln!("[jobs] restore after move failed for {chat_id}: {err}");
	}
	let has_pending = {
		let mut wake = app.jobs.wake.lock();
		if let Some(queue) = wake.queues.get_mut(chat_id) {
			for entry in queue.iter_mut() {
				entry.deferred = false;
			}
			!queue.is_empty()
		} else {
			false
		}
	};
	if has_pending {
		pump(app, chat_id.to_owned());
	}
}

/// True while the marker `id` waits to be delivered in the chat.
pub(crate) fn steer_waits(app: &App, chat_id: &str, id: &str) -> bool {
	app.jobs.wake.lock().queue(chat_id).iter().any(|entry| steer_id(&entry.steer) == id)
}

pub(super) fn queue_steer(app: &App, chat_id: &str, steer: Json) {
	let mut wake = app.jobs.wake.lock();
	if wake.queue(chat_id).iter().any(|e| steer_id(&e.steer) == steer_id(&steer)) {
		return;
	}
	wake.next_seq += 1;
	let seq = wake.next_seq;
	wake.queues.entry(chat_id.to_owned()).or_default().push(QueuedSteer { seq, steer, waking: false, wake_agent: None, deferred: false, handed_to: None });
}

/// Steers `message` into the chat's live `agent`, while the caller holds the wake lock since it read
/// that agent. False when the agent's reply has just ended: the turn then closes to steers, so the
/// learner's next input waits for it to settle and the pump waits for the chat to go idle.
fn steer_agent(app: &App, chat_id: &str, agent: &Arc<SessionTurn>, message: &Json) -> bool {
	let taken = agent.steer(message.clone());
	if !taken {
		close_turn(app, chat_id);
	}
	taken
}

/// Steers every eligible pending marker, then every parked learner steer, into a live agent
/// (once per agent). What it no longer takes stays pending. Probe handoffs never ride a live run:
/// they must start the teacher's run.
pub(crate) fn hand_off_eligible(app: &App, chat_id: &str, agent: &Arc<SessionTurn>) {
	let mut wake = app.jobs.wake.lock();
	if !live_agent(app, chat_id).is_some_and(|cur| Arc::ptr_eq(&cur, agent)) {
		return;
	}
	if let Some(queue) = wake.queues.get_mut(chat_id) {
		for entry in queue.iter_mut().filter(|e| !e.waking && !e.deferred && !held_by(&e.handed_to, agent) && !is_probe_handoff(&e.steer)) {
			if steer_agent(app, chat_id, agent, &entry.steer) {
				entry.handed_to = Some(agent.clone());
			}
		}
	}
	if let Some(queue) = wake.user_steers.get_mut(chat_id) {
		for entry in queue.iter_mut().filter(|e| !held_by(&e.handed_to, agent)) {
			if steer_agent(app, chat_id, agent, &entry.message) {
				entry.handed_to = Some(agent.clone());
			}
		}
	}
}

/// Restores pending deliveries from disk and marks deferred/wake cargo for the turn about to
/// attach `agent`. Called before `StartingTurn::attach_handle`, followed by `hand_off_eligible`.
pub(crate) fn prepare_turn_steers(app: &App, chat_id: &str, agent: &Arc<SessionTurn>, allow_deferred: bool, wake_steer_ids: Option<&HashSet<String>>) -> Result<(), String> {
	restore_pending_deliveries(app, chat_id)?;
	if let Some(queue) = app.jobs.wake.lock().queues.get_mut(chat_id) {
		for entry in queue.iter_mut() {
			if allow_deferred {
				entry.deferred = false;
			}
			if entry.waking && wake_steer_ids.is_some_and(|ids| ids.contains(steer_id(&entry.steer))) {
				entry.wake_agent = Some(agent.clone());
			}
		}
	}
	Ok(())
}

/// The steer route's hand-off of the learner's `message`, sent `from` the window or a terminal:
/// false when no turn is live or its reply has just ended (the caller sends the line as a message
/// of its own). The parked copy is saved as the turn ends, or as the app quits, if the turn itself
/// did not save it. The views hear who sent it as the turn takes it. A line sent during the reply
/// to a side question goes beside the open question too. The chat's lock keeps the record and the
/// live turn together: no turn begins or ends in between.
pub fn steer_live_chat(app: &App, chat_id: &str, message: Json, from: SentFrom) -> bool {
	let message = {
		let _guard = app.locks.lock(LockKey::Chat(chat_id));
		let record = app.stores.chats.get_chat(chat_id);
		let message = beside_open_question(record.as_ref().map_or(&[][..], |r| r["messages"].items()), message);
		let mut wake = app.jobs.wake.lock();
		let Some(agent) = live_agent(app, chat_id) else { return false };
		if !steer_agent(app, chat_id, &agent, &message) {
			return false;
		}
		wake.user_steers.entry(chat_id.to_owned()).or_default().push(UserSteer { message: message.clone(), handed_to: Some(agent) });
		message
	};
	told_sent(app, chat_id, from, &[message], true);
	true
}

/// As the chat's turn ends or the app quits, under the chat's lock: closes it to steers and takes
/// the lines parked for it, in one hold of the lock, so a line sent meanwhile is either among them
/// or turned away.
/// None when no turn is active.
pub(crate) fn close_to_steers(app: &App, chat_id: &str) -> Option<Vec<Json>> {
	let mut wake = app.jobs.wake.lock();
	close_turn(app, chat_id).then(|| wake.user_steers.remove(chat_id).unwrap_or_default().into_iter().map(|entry| entry.message).collect())
}

/// Parks lines that could not be saved as their turn ended: the chat's next turn takes them.
pub(crate) fn park_steers(app: &App, chat_id: &str, lines: Vec<Json>) {
	app.jobs.wake.lock().user_steers.entry(chat_id.to_owned()).or_default().extend(lines.into_iter().map(|message| UserSteer { message, handed_to: None }));
}

/// At settlement, with the run's persisted messages: markers it delivered are acknowledged;
/// markers handed to it (or carried by it) that never landed return to pending, deferred when
/// the run failed, and the pump restarts.
pub(crate) fn settle_steers(app: &Arc<App>, chat_id: &str, persisted: &[Json], failed: bool, settled_agent: Option<&Arc<SessionTurn>>) {
	let delivered_ids: HashSet<&str> = persisted.iter().filter_map(|m| m["id"].as_str()).filter(|id| !id.is_empty()).collect();
	let (delivered, any_left) = {
		let mut wake = app.jobs.wake.lock();
		let Some(queue) = wake.queues.remove(chat_id).filter(|q| !q.is_empty()) else { return };
		let mut delivered = Vec::new();
		let mut remaining = Vec::new();
		for mut entry in queue {
			if delivered_ids.contains(steer_id(&entry.steer)) {
				delivered.push(entry.steer);
				continue;
			}
			let handed_here = entry.handed_to.as_ref().is_some_and(|h| settled_agent.is_none_or(|a| Arc::ptr_eq(h, a)));
			let wake_here = settled_agent.is_some_and(|a| held_by(&entry.wake_agent, a));
			if handed_here {
				entry.handed_to = None;
			}
			if wake_here {
				entry.waking = false;
				entry.wake_agent = None;
			}
			if failed && (handed_here || wake_here) && job_id_of(&entry.steer).is_some() {
				entry.deferred = true;
			}
			remaining.push(entry);
		}
		let any_left = !remaining.is_empty();
		if any_left {
			wake.queues.insert(chat_id.to_owned(), remaining);
		}
		(delivered, any_left)
	};
	for steer in &delivered {
		finalize_steer(app, steer);
	}
	if any_left {
		pump(app, chat_id.to_owned());
	}
}
