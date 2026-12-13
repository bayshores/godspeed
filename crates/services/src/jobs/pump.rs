//! The pump: one per chat, it waits for the chat to go idle and fires the wake turn that carries
//! every pending marker.

use std::sync::Arc;

use gs_base::clock;
use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_base::tasks::detach;
use gs_core::messages::role::is_custom;
use gs_core::messages::native_messages::{dangling_question_of, open_question_held};
use gs_core::messages::input_events::TurnInput;
use gs_core::session::jobs::{JobKind, steer_delivered};
use gs_json::{Json, json};

use super::wake::{QueuedSteer, Wake, complete_entry, hand_off_eligible, held_by, is_probe_handoff, job_id_of, note_steers_durable, steer_id};
use crate::App;
use crate::turns::TurnStartOutcome;
use crate::turns::active_turns::{is_turn_running, live_agent};
use crate::turns::chat_handler::read_only;

pub(super) const POLL_MS: i64 = 400;

/// After the gates open, a learner's answer may still be on its way: wait a beat so the wake does
/// not find the chat busy. A miss heals itself through the busy backoff.
pub(super) const GRACE_MS: i64 = 750;

/// Busy backoff, capped so a busy chat cannot spin the pump.
const RETRY_BACKOFF_MS: [i64; 4] = [500, 1000, 2000, 5000];

/// A job steer's chat is on its job record; any other marker names its chat.
pub(super) fn chat_id_of(app: &App, steer: &Json) -> String {
	match job_id_of(steer) {
		Some(id) => app.stores.jobs.get_job(id).and_then(|job| job["chatId"].as_str().map(str::to_owned)).unwrap_or_default(),
		None => steer["details"]["chatId"].str_or_empty().to_owned(),
	}
}

/// Releases `chat_id` from `pumping` and reports whether another pass must start: when the pump did
/// not park or a repump was requested while it ran, and eligible work remains.
pub(super) fn finish_pump(app: &App, chat_id: &str, parked: bool) -> bool {
	let mut wake = app.jobs.wake.lock();
	wake.pumping.remove(chat_id);
	let requested = wake.repump.remove(chat_id);
	// A marker that arrived after the last check, or a repump asked while this pump was parking.
	// Handed markers are settlement's to revive.
	let has_work = wake.queue(chat_id).iter().any(|e| e.handed_to.is_none() && !e.waking && !e.deferred);
	(requested || !parked) && has_work
}

/// Starts the chat's pump unless one runs. When one already runs, records a repump so an exiting or
/// parking pump restarts if pending work remains. The pump clears dead weight, then hands every
/// eligible marker to a live turn, or waits for idle and fires one wake turn.
pub(super) fn pump(app: &Arc<App>, chat_id: String) {
	if chat_id.is_empty() {
		return;
	}
	{
		let mut wake = app.jobs.wake.lock();
		if !wake.pumping.insert(chat_id.clone()) {
			wake.repump.insert(chat_id);
			return;
		}
		wake.repump.remove(&chat_id);
	}
	let app = app.clone();
	detach("jobs", async move {
		let parked = run_pump(&app, &chat_id).await;
		if finish_pump(&app, &chat_id, parked) {
			pump(&app, chat_id);
		}
	});
}

/// Marks the markers in `fire` as on their way in a wake turn, and returns them.
fn start_waking(app: &App, chat_id: &str, fire: &[u64]) -> Vec<Json> {
	let mut wake = app.jobs.wake.lock();
	fire.iter()
		.filter_map(|seq| {
			let entry = wake.entry(chat_id, *seq)?;
			entry.waking = true;
			Some(entry.steer.clone())
		})
		.collect()
}

/// The chat was busy when the wake turn tried to start: its markers wait again for the next wake.
fn stop_waking(app: &App, chat_id: &str, owned: &[u64]) {
	let mut wake = app.jobs.wake.lock();
	for seq in owned {
		if let Some(entry) = wake.entry(chat_id, *seq) {
			entry.waking = false;
			entry.wake_agent = None;
		}
	}
}

/// The pump's loop; true when it parked (the queue waits for something other than time).
async fn run_pump(app: &Arc<App>, chat_id: &str) -> bool {
	let mut attempt = 0;
	loop {
		{
			let mut wake = app.jobs.wake.lock();
			if wake.queue(chat_id).is_empty() {
				wake.queues.remove(chat_id);
				return false;
			}
		}
		let Some(record) = app.stores.chats.get_chat(chat_id) else {
			let gone = app.jobs.wake.lock().queues.remove(chat_id).unwrap_or_default();
			for entry in gone {
				eprintln!("chat {chat_id} not found \u{2014} cannot deliver steer {}", steer_id(&entry.steer));
			}
			continue;
		};
		// Markers already in the transcript resolve without firing anything.
		note_steers_durable(app, chat_id, record["messages"].items());
		let still_pending: Vec<u64> = app.jobs.wake.lock().queue(chat_id).iter().filter(|e| !e.waking && !e.deferred).map(|e| e.seq).collect();
		if still_pending.is_empty() {
			return true;
		}
		// A chat in no space takes nothing: park the pump without polling until it moves into a
		// space, which restarts it.
		if read_only(&record).is_some() {
			return true;
		}

		// The live run: its agent takes every eligible marker; settlement re-pumps the rest.
		if let Some(live) = live_agent(app, chat_id) {
			hand_off_eligible(app, chat_id, &live);
			let (handable, handoff_waits) = {
				let wake = app.jobs.wake.lock();
				let pending: Vec<&QueuedSteer> = wake.queue(chat_id).iter().filter(|e| still_pending.contains(&e.seq)).collect();
				(pending.iter().any(|e| held_by(&e.handed_to, &live)), pending.iter().any(|e| is_probe_handoff(&e.steer)))
			};
			if handable && !handoff_waits {
				return false;
			}
			if handable {
				clock::sleep(POLL_MS).await;
				wait_for_idle(app, chat_id).await;
				continue;
			}
		}

		// The idle wake: one server-side turn carrying every pending marker.
		wait_for_idle(app, chat_id).await;
		// Read again: the wait may have outlasted a quiz answer the wake must not clobber.
		let Some(fresh) = app.stores.chats.get_chat(chat_id) else { continue };
		// A live run may have delivered some while the gates were closed.
		let fresh_messages = fresh["messages"].items();
		note_steers_durable(app, chat_id, fresh_messages);
		let held = open_question_held(fresh_messages);
		if held && !is_turn_running(app, chat_id) && show_held_artifacts(app, chat_id) {
			continue;
		}
		let (fire, has_other_pending) = {
			let wake = app.jobs.wake.lock();
			let pending: Vec<&QueuedSteer> = wake.queue(chat_id).iter().filter(|e| !e.waking && !e.deferred && e.handed_to.is_none()).collect();
			let fire: Vec<u64> = pending.iter().filter(|e| !held || is_held_wakeable(&e.steer)).map(|e| e.seq).collect();
			(fire, !pending.is_empty())
		};
		if fire.is_empty() {
			if has_other_pending {
				continue;
			}
			return false;
		}
		let steers = start_waking(app, chat_id, &fire);
		let outcome = wake_turn(app, chat_id, steers).await;
		if let Some(saved) = app.stores.chats.get_chat(chat_id) {
			note_steers_durable(app, chat_id, saved["messages"].items());
		}
		let owned: Vec<u64> = {
			let wake = app.jobs.wake.lock();
			fire.into_iter().filter(|seq| wake.queue(chat_id).iter().any(|e| e.seq == *seq)).collect()
		};
		let why = match &outcome {
			TurnStartOutcome::Busy => {
				stop_waking(app, chat_id, &owned);
				clock::sleep(RETRY_BACKOFF_MS[attempt.min(RETRY_BACKOFF_MS.len() - 1)]).await;
				attempt += 1;
				continue;
			}
			TurnStartOutcome::Accepted => None,
			TurnStartOutcome::NotStarted => Some("the turn failed to start once its steers were saved"),
			TurnStartOutcome::ForLearner(why) | TurnStartOutcome::Refused(why) => Some(why.as_str()),
		};
		attempt = 0;
		for seq in owned {
			let is_job = app.jobs.wake.lock().entry(chat_id, seq).map(|e| job_id_of(&e.steer).is_some());
			let Some(is_job) = is_job else { continue };
			if why.is_none() && !is_job {
				// A marker of no job (a probe handoff, a passed test) is accepted with its turn.
				complete_entry(app, chat_id, seq);
			} else if why.is_some() || !is_turn_running(app, chat_id) {
				defer_or_reject(app, chat_id, seq, why.unwrap_or("its turn ended before saving it"));
			}
			// An accepted live turn owns its cargo until the save or settlement.
		}
	}
}

/// Fires the wake turn that carries `steers` into the chat.
async fn wake_turn(app: &Arc<App>, chat_id: &str, steers: Vec<Json>) -> TurnStartOutcome {
	#[cfg(test)]
	{
		let fake = app.jobs.wake.lock().fake_turns.clone();
		if let Some(fake) = fake {
			return fake(chat_id.to_owned(), steers).await;
		}
	}
	// Their views heard of each steer as it was steered.
	crate::turns::handle_chat_input(app, chat_id, TurnInput::Steers(steers), None).await
}

/// A job marker that failed to start stays pending (deferred); a marker of no job is dropped,
/// and the chat's views are told to look again: a terminal that waited for the teacher's words
/// gives the line back to the learner.
fn defer_or_reject(app: &App, chat_id: &str, seq: u64, error: &str) {
	{
		let mut wake = app.jobs.wake.lock();
		let Some(entry) = wake.entry(chat_id, seq) else { return };
		entry.waking = false;
		entry.wake_agent = None;
		if job_id_of(&entry.steer).is_some() {
			entry.deferred = true;
			eprintln!("[steer {}] delivery remains pending: {error}", steer_id(&entry.steer));
			return;
		}
		eprintln!("[steer {}] dropped, its wake turn did not start: {error}", steer_id(&entry.steer));
		wake.remove_entry(chat_id, seq);
	}
	app.events.emit(EventKind::RecordChanged, json!({ "chatId": chat_id }));
}

/// Waits until the chat can take a wake turn: no turn running and no unheld open question (its
/// answer arrives as the call's result, and no turn may run in between). While a side question
/// holds the open question, finished demos show at once (`show_held_artifacts`) and non-demo job
/// briefs/aborts wake as a side turn so the open question stays untouched. The record is parsed
/// again only when its file changed.
async fn wait_for_idle(app: &Arc<App>, chat_id: &str) {
	// The record's version, whether a question waits, and whether a side question holds it.
	let mut seen: Option<(String, bool, bool)> = None;
	// None when the chat is gone.
	let mut question_waits = || -> Option<(bool, bool)> {
		let version = app.stores.chats.chat_version(chat_id)?;
		if seen.as_ref().is_none_or(|(v, _, _)| *v != version) {
			let record = app.stores.chats.get_chat(chat_id)?;
			let messages = record["messages"].items();
			seen = Some((version, dangling_question_of(messages).is_some(), open_question_held(messages)));
		}
		seen.as_ref().map(|(_, dangling, held)| (*dangling, *held))
	};
	let queue_state = || -> (bool, bool) {
		let wake = app.jobs.wake.lock();
		let mut any = false;
		let mut non_artifact_job = false;
		for e in wake.queue(chat_id).iter().filter(|e| !e.waking && !e.deferred && e.handed_to.is_none()) {
			any = true;
			if is_held_wakeable(&e.steer) {
				non_artifact_job = true;
			}
		}
		(any, non_artifact_job)
	};
	loop {
		let Some((question, held)) = question_waits() else { return };
		let (fireable, held_wakeable) = queue_state();
		if !fireable {
			return;
		}
		if held && !is_turn_running(app, chat_id) && show_held_artifacts(app, chat_id) {
			continue;
		}
		let can_wake = !question || (held && held_wakeable);
		if !is_turn_running(app, chat_id) && can_wake {
			clock::sleep(GRACE_MS).await;
			let (still_fireable, still_held_wakeable) = queue_state();
			if !is_turn_running(app, chat_id) && still_fireable && question_waits().is_some_and(|(q, h)| !q || (h && still_held_wakeable)) {
				return;
			}
		}
		clock::sleep(POLL_MS).await;
	}
}

/// Whether `steer` is a non-demo background job notice that may wake a side-held lesson.
fn is_held_wakeable(steer: &Json) -> bool {
	job_id_of(steer).is_some() && !is_artifact(steer)
}

/// A finished demo's result marker (not its abort notice): what the window draws.
fn is_artifact(steer: &Json) -> bool {
	is_custom(steer, "subagent-steer") && steer["details"]["kind"].as_str() == Some(JobKind::Demo.name())
}

/// Writes the waiting demos into the lesson with no turn while a side question holds
/// the open question: the learner sees each at once, the question stays as it is, and the teacher
/// reads them with the answer. Under the chat lock the turn start takes, so no turn begins in
/// between. True when it wrote any.
fn show_held_artifacts(app: &App, chat_id: &str) -> bool {
	let waiting = |wake: &Wake| -> Vec<Json> { wake.queue(chat_id).iter().filter(|e| !e.waking && !e.deferred && e.handed_to.is_none() && is_artifact(&e.steer)).map(|e| e.steer.clone()).collect() };
	// Other markers can wait here for long: the record is read only when a demo waits.
	if waiting(&app.jobs.wake.lock()).is_empty() {
		return false;
	}
	{
		let _guard = app.locks.lock(LockKey::Chat(chat_id));
		if is_turn_running(app, chat_id) {
			return false;
		}
		let Some(record) = app.stores.chats.get_chat(chat_id) else { return false };
		// A chat in no space takes nothing; the pump parks until the chat moves into a space, where
		// a held demo shows at once and an unheld one rides a wake turn.
		if read_only(&record).is_some() {
			return false;
		}
		let mut messages = record["messages"].items().to_vec();
		if !open_question_held(&messages) {
			return false;
		}
		let artifacts: Vec<Json> = waiting(&app.jobs.wake.lock()).into_iter().filter(|s| !steer_delivered(&messages, steer_id(s))).collect();
		if artifacts.is_empty() {
			return false;
		}
		messages.extend(artifacts);
		if let Err(err) = app.stores.chats.save_messages(chat_id, &messages) {
			eprintln!("[chat {chat_id}] demo could not be saved: {err}");
			return false;
		}
		note_steers_durable(app, chat_id, &messages);
	}
	app.events.emit(EventKind::RecordChanged, json!({ "chatId": chat_id }));
	true
}
