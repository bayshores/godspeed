//! Live Activity controller on `Frame`: owns `ActivityLive` (4 sections + live sidebar teacher
//! status), subscribes to `gs_services` Activity/Follow/Turn events, ticks elapsed times once per
//! second only while background jobs run, and wires Stop/Abort/Retry actions.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Context, SharedString, Task};
use gs_base::clock;
use gs_base::events::EventKind;
use gs_core::session::turn_cause::TurnCause;

use super::Frame;
use crate::bridge;
use crate::derive::activity::{
	ActivityProcess, ReadyLesson, asked_rows, background_peek_line, due_soon, keep_ready, keep_replied, recent_rows, round_timeline, run_key,
};
use crate::derive::follow::go_label;
use crate::derive::lesson::wait_sentence;
use crate::derive::time_left;
use crate::motion::moment::Moment;
use crate::pages::activity::{ActivityPanelModel, ActivityRow, BackgroundPeekItem, Doing, DueSoonCard, TeacherPopoverModel, UnsentAsk};
use crate::pages::{Place, SpacePage};
use crate::records::activity::{ActivitySnapshot, abort_background, abort_talk_turn, parse_action, read_activity_snapshot};
use crate::route;

/// Per-window live Activity state, background job fold/abort state, and ready lessons.
pub(super) struct ActivityLive {
	pub(super) snapshot: ActivitySnapshot,
	pub(super) replied_talks: Vec<SharedString>,
	pub(super) ready_lessons: Vec<ReadyLesson>,
	/// Chats and lessons that settled before the next snapshot refresh, resolved once `next` lands.
	pending_settled: Vec<SharedString>,
	/// Chats reported as waiting on an approval via `EventKind::LessonWork` (`asking: true`).
	asking_chats: HashSet<SharedString>,
	pub(super) unsent_asks: Vec<UnsentAsk>,
	pub(super) open_blob: Option<SharedString>,
	pub(super) abort_pending: HashSet<SharedString>,
	pub(super) abort_failed: HashSet<SharedString>,
	pub(super) stopping_talks: HashSet<SharedString>,
	pub(super) stop_errors: HashMap<SharedString, SharedString>,
	pub(super) elapsed_now: i64,
	_reload: Task<()>,
	_elapsed: Task<()>,
	/// Per-item abort tasks so concurrent Stops never cancel an earlier in-flight abort.
	aborts: HashMap<SharedString, Task<()>>,
}

impl Default for ActivityLive {
	fn default() -> Self {
		Self {
			snapshot: ActivitySnapshot::default(),
			replied_talks: Vec::new(),
			ready_lessons: Vec::new(),
			pending_settled: Vec::new(),
			asking_chats: HashSet::new(),
			unsent_asks: Vec::new(),
			open_blob: None,
			abort_pending: HashSet::new(),
			abort_failed: HashSet::new(),
			stopping_talks: HashSet::new(),
			stop_errors: HashMap::new(),
			elapsed_now: clock::now_ms(),
			_reload: Task::ready(()),
			_elapsed: Task::ready(()),
			aborts: HashMap::new(),
		}
	}
}

impl Frame {
	/// Subscribes Activity and Follow to live `gs_services` events and triggers the initial read.
	pub(super) fn watch_activity_events(&mut self, app: Arc<gs_services::App>, cx: &mut Context<Self>) -> Task<()> {
		self.reload_activity(cx);
		let kinds: &'static [EventKind] = &[
			EventKind::LessonWork,
			EventKind::JobsChanged,
			EventKind::ActivityChanged,
			EventKind::AgentAction,
			EventKind::DeadlineRequestChanged,
			EventKind::TeacherWork,
			EventKind::ChatsChanged,
			EventKind::TurnStarted,
			EventKind::TurnSettled,
			EventKind::RecordChanged,
		];
		bridge::on_event(&app.events, kinds, cx, move |frame: &mut Frame, event, cx| {
			if event.kind == EventKind::LessonWork {
				// Update approval-waiting flags in-place without triggering a full snapshot reload on every step.
				if let Some(chat_id) = event.payload["chatId"].as_str() {
					let cid: SharedString = chat_id.to_owned().into();
					if event.payload["asking"].truthy() {
						frame.activity_live.asking_chats.insert(cid);
					} else {
						frame.activity_live.asking_chats.remove(&cid);
						frame.activity_live.snapshot.waiting_talks.retain(|id| id != &cid);
						frame.activity_live.snapshot.waiting_lessons.retain(|id| id != &cid);
					}
					frame.sync_asking_flags();
					cx.notify();
				}
				return;
			}
			if event.kind == EventKind::AgentAction {
				let action = parse_action(&event.payload);
				frame.activity_live.snapshot.recent.retain(|a| a.id != action.id);
				frame.activity_live.snapshot.recent.insert(0, action.clone());
				frame.handle_agent_action(action, cx);
				cx.notify();
				return;
			}
			if event.kind == EventKind::RecordChanged && !frame.activity.is_open() && !event.payload["chatId"].is_null() {
				return;
			}
			if event.kind == EventKind::TurnSettled
				&& let Some(chat_id) = event.payload["chatId"].as_str()
			{
				let cid: SharedString = chat_id.to_owned().into();
				frame.activity_live.asking_chats.remove(&cid);
				if frame.place.shown() != &Place::SavedLesson(cid.clone()) && !frame.activity_live.pending_settled.contains(&cid) {
					frame.activity_live.pending_settled.push(cid);
				}
			}
			frame.reload_activity(cx);
		})
	}

	/// Reads all live Activity slices off the UI thread (newest read wins via single `_reload` slot).
	pub(super) fn reload_activity(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let include_costs = self.activity.is_open();
		let scope = self.active_space_id().map(String::from);
		let space_name = scope.as_deref().and_then(|id| {
			self.feed.read(cx).data().spaces.ready()?.iter().find(|s| s.id.as_ref() == id).map(|s| s.name.clone())
		});
		self.activity_live._reload = bridge::read(
			cx,
			"activity snapshot",
			move || read_activity_snapshot(&app, scope.as_deref(), space_name, include_costs),
			|frame, result, cx| match result {
				Ok(next) => frame.apply_activity_snapshot(next, cx),
				Err(why) => eprintln!("[activity] couldn't read activity snapshot: {why}"),
			},
		);
	}

	fn active_space_id(&self) -> Option<&str> {
		self.place.shown().space().map(|s| s.as_ref()).or(self.last_space.as_deref())
	}

	fn open_ask_id(&self) -> Option<&str> {
		match self.place.shown() {
			Place::SavedLesson(id) => Some(id.as_ref()),
			_ => None,
		}
	}

	fn sync_asking_flags(&mut self) {
		let snap = &mut self.activity_live.snapshot;
		for id in &self.activity_live.asking_chats {
			if snap.talks.iter().any(|t| &t.id == id) {
				if !snap.waiting_talks.contains(id) {
					snap.waiting_talks.push(id.clone());
				}
			} else if snap.lessons.iter().any(|l| &l.id == id) && !snap.waiting_lessons.contains(id) {
				snap.waiting_lessons.push(id.clone());
			}
		}
		snap.waiting_talks.retain(|id| {
			self.activity_live.asking_chats.contains(id)
				|| snap.talks.iter().any(|t| &t.id == id && t.running)
				|| snap.feed.blobs.iter().any(|b| &b.chat_id == id)
		});
		snap.waiting_lessons.retain(|id| self.activity_live.asking_chats.contains(id) || snap.lessons.iter().any(|l| &l.id == id));
	}

	fn apply_activity_snapshot(&mut self, next: ActivitySnapshot, cx: &mut Context<Self>) {
		let prev_live = self.activity_live.snapshot.round.live;
		let before_talks = std::mem::replace(&mut self.activity_live.snapshot.talks, next.talks.clone());
		let pending = std::mem::take(&mut self.activity_live.pending_settled);
		let replied = keep_replied(&self.activity_live.replied_talks, &before_talks, &next.talks, &pending, self.open_ask_id());
		self.activity_live.replied_talks = replied;
		let mut ready = keep_ready(&self.activity_live.ready_lessons, &next.lessons, None);
		for cid in pending {
			let is_talk = next.talks.iter().any(|t| t.id == cid);
			let is_open = self.place.shown() == &Place::SavedLesson(cid.clone());
			if !is_talk && !is_open {
				ready = keep_ready(&ready, &next.lessons, Some(&cid));
			}
		}
		self.activity_live.ready_lessons = ready;
		self.activity_live.asking_chats = next.waiting_talks.iter().chain(next.waiting_lessons.iter()).cloned().collect();
		let live_blob_keys: HashSet<SharedString> = next.feed.blobs.iter().map(|b| run_key(&b.id, b.started_at)).collect();
		self.activity_live.abort_pending.retain(|k| live_blob_keys.contains(k));
		self.activity_live.abort_failed.retain(|k| live_blob_keys.contains(k));
		let live_talks: HashSet<SharedString> = next.talks.iter().filter(|t| t.running).map(|t| t.id.clone()).collect();
		self.activity_live.stopping_talks.retain(|id| live_talks.contains(id));
		self.activity_live.stop_errors.retain(|id, _| live_talks.contains(id));
		self.activity_live.snapshot = next;
		self.activity_live.elapsed_now = clock::now_ms();
		self.sync_round_lifecycle(prev_live, cx);
		self.sync_elapsed_ticker(cx);
		cx.notify();
	}

	/// Runs a 1-second ticker ONLY while Activity is open and background jobs are running so idle
	/// or closed-drawer frames burn zero CPU.
	fn sync_elapsed_ticker(&mut self, cx: &mut Context<Self>) {
		if !self.activity.is_open() || self.activity_live.snapshot.feed.blobs.is_empty() {
			self.activity_live._elapsed = Task::ready(());
			return;
		}
		self.activity_live._elapsed = cx.spawn(async move |frame, cx| {
			cx.background_executor().timer(Duration::from_secs(1)).await;
			let _ = frame.update(cx, |frame, cx| {
				frame.activity_live.elapsed_now = clock::now_ms();
				frame.sync_elapsed_ticker(cx);
				cx.notify();
			});
		});
	}

	/// Records a failed `ask_teacher` send under "You asked" so the learner can press Try again.
	pub(super) fn note_unsent_ask(&mut self, line: SharedString, space_id: Option<SharedString>, cx: &mut Context<Self>) {
		if !self.activity_live.unsent_asks.iter().any(|existing| existing.line == line && existing.space_id == space_id) {
			self.activity_live.unsent_asks.insert(0, UnsentAsk { line, space_id });
			cx.notify();
		}
	}

	/// Retries an unsent ask line from Activity's "You asked" section, preserving its target space.
	pub(crate) fn retry_unsent_ask(&mut self, line: SharedString, space_id: Option<SharedString>, cx: &mut Context<Self>) {
		let _ = take_unsent_ask(&mut self.activity_live.unsent_asks, &line, space_id.as_deref());
		self.ask_teacher(line, space_id, cx);
	}

	/// Expands or collapses one background job's inline detail fold in Activity.
	pub(crate) fn toggle_activity_blob(&mut self, id: SharedString, cx: &mut Context<Self>) {
		if self.activity_live.open_blob.as_ref() == Some(&id) {
			self.activity_live.open_blob = None;
		} else {
			self.activity_live.open_blob = Some(id);
		}
		cx.notify();
	}

	/// Stops a running background job or extraction run from Activity.
	pub(crate) fn abort_activity_blob(&mut self, process: ActivityProcess, id: SharedString, chat_id: SharedString, started_at: i64, cx: &mut Context<Self>) {
		let key = run_key(&id, started_at);
		if self.activity_live.abort_pending.contains(&key) {
			return;
		}
		let Some(app) = self.app.clone() else {
			self.activity_live.snapshot.feed.blobs.retain(|b| b.id != id);
			cx.notify();
			return;
		};
		self.activity_live.abort_failed.remove(&key);
		self.activity_live.abort_pending.insert(key.clone());
		let task_key = key.clone();
		let (id_str, chat_str) = (id.to_string(), chat_id.to_string());
		let task = bridge::read(
			cx,
			"abort background job",
			move || abort_background(&app, process, &id_str, &chat_str),
			move |frame, result, cx| {
				frame.activity_live.aborts.remove(&key);
				frame.activity_live.abort_pending.remove(&key);
				match result.and_then(|r| r) {
					Ok(()) => frame.reload_activity(cx),
					Err(why) => {
						eprintln!("[activity] couldn't stop background job: {why}");
						frame.activity_live.abort_failed.insert(key);
					}
				}
				cx.notify();
			},
		);
		self.activity_live.aborts.insert(task_key, task);
		cx.notify();
	}

	/// Stops a running Ask talk turn from Activity's "You asked" or the Follow slip.
	pub(crate) fn stop_talk_turn(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		if self.activity_live.stopping_talks.contains(&chat_id) {
			return;
		}
		let Some(app) = self.app.clone() else {
			self.activity_live.snapshot.round.live = false;
			for t in &mut self.activity_live.snapshot.talks {
				if t.id == chat_id {
					t.running = false;
				}
			}
			cx.notify();
			return;
		};
		self.activity_live.stop_errors.remove(&chat_id);
		self.activity_live.stopping_talks.insert(chat_id.clone());
		let task_key: SharedString = format!("talk:{chat_id}").into();
		let done_key = task_key.clone();
		let cid = chat_id.to_string();
		let task = bridge::read(
			cx,
			"stop talk turn",
			move || abort_talk_turn(&app, &cid),
			move |frame, result, cx| {
				frame.activity_live.aborts.remove(&done_key);
				frame.activity_live.stopping_talks.remove(&chat_id);
				match result {
					Ok(_) => frame.reload_activity(cx),
					Err(why) => {
						eprintln!("[activity] couldn't stop talk turn: {why}");
						frame.activity_live.stop_errors.insert(chat_id, "Stop didn't go through. Try again.".into());
					}
				}
				cx.notify();
			},
		);
		self.activity_live.aborts.insert(task_key, task);
		cx.notify();
	}

	/// Builds the 4-section render model for Activity's panel.
	pub(super) fn activity_panel_model(&self, cx: &Context<Self>) -> ActivityPanelModel {
		let data = self.feed.read(cx).data();
		let spaces = data.spaces.ready().map(Vec::as_slice).unwrap_or(&[]);
		let space_name_of = |id: Option<&str>| {
			let id = id?;
			spaces.iter().find(|s| s.id.as_ref() == id).map(|s| s.name.clone())
		};
		let live = &self.activity_live;
		let snap = &live.snapshot;
		let asked = asked_rows(&snap.talks, &snap.waiting_talks, &live.replied_talks, self.open_ask_id());
		let round_rows = round_timeline(&snap.round, &snap.recent);
		let recent = recent_rows(&snap.recent, space_name_of);
		let now_ms = if snap.feed.blobs.is_empty() { self.now } else { live.elapsed_now };
		ActivityPanelModel {
			asked_rows: asked,
			asked_unsent: live.unsent_asks.clone(),
			round_chat_id: snap.round.chat_id.clone(),
			round_rows,
			stopping_talks: live.stopping_talks.clone(),
			stop_errors: live.stop_errors.clone(),
			feed: snap.feed.clone(),
			open_blob: live.open_blob.clone(),
			abort_pending: live.abort_pending.clone(),
			abort_failed: live.abort_failed.clone(),
			recent,
			graph_costs: snap.graph_costs.clone(),
			now_ms,
		}
	}

	/// Unified sidebar teacher status combining lesson work, waiting approvals, ready lessons, and
	/// live Ask/background work.
	pub(super) fn teacher_doing(&self, cx: &Context<Self>) -> Doing {
		let lesson_doing = self.lesson.read(cx).doing();
		if lesson_doing == Doing::NeedsYou || !self.activity_live.snapshot.waiting_talks.is_empty() || !self.activity_live.snapshot.waiting_lessons.is_empty() {
			return Doing::NeedsYou;
		}
		if !self.activity_live.ready_lessons.is_empty() {
			return Doing::YourTurn;
		}
		if matches!(lesson_doing, Doing::Working(_)) {
			return lesson_doing;
		}
		if self.activity_live.snapshot.round.live {
			let step = self.activity_live.snapshot.round.steps.last().map(|s| s.text.clone());
			return Doing::Working(step.or_else(|| Some("Working".into())));
		}
		if let Some(first) = self.activity_live.snapshot.feed.blobs.first() {
			return Doing::Working(Some(background_peek_line(first).into()));
		}
		Doing::Idle
	}

	/// Builds the compact bottom-left sidebar teacher popover model.
	pub(super) fn teacher_popover_model(&self, teacher: SharedString, cx: &Context<Self>) -> TeacherPopoverModel {
		let snap = &self.activity_live.snapshot;
		let waits_at = snap
			.waiting_talks
			.first()
			.or_else(|| snap.waiting_lessons.first())
			.map(|id| Place::SavedLesson(id.clone()));
		let (offer, is_held) = self.active_go_offer();
		let go_offer = offer.and_then(|act| {
			let label = go_label(self.view_state.state().follow, Some(&act), is_held)?;
			Some((SharedString::from(label), act))
		});
		let data = self.feed.read(cx).data();
		let (here_path, _) = route::path_of(self.place.shown());
		let due_soon_card = data.deadlines.ready().and_then(|lists| {
			let soon = due_soon(&lists.open, self.now, &here_path)?;
			let due_ms = soon.due_ms?;
			let color = data.spaces.ready().and_then(|s| s.iter().find(|sp| sp.id == soon.space_id)).map_or(0, |sp| sp.color_index);
			Some(DueSoonCard {
				space_id: soon.space_id.clone(),
				space_color: color,
				name: soon.name.clone(),
				left: time_left::long(due_ms, self.now).into(),
			})
		});
		let background_items: Vec<BackgroundPeekItem> = snap
			.feed
			.blobs
			.iter()
			.map(|blob| BackgroundPeekItem { id: blob.id.clone(), line: background_peek_line(blob).into() })
			.collect();
		TeacherPopoverModel {
			teacher,
			activity_open: self.activity.is_open(),
			waits_at,
			ready_lessons: self.activity_live.ready_lessons.clone(),
			background_items,
			go_offer,
			due_soon: due_soon_card,
		}
	}

	/// Opens a space's Progress page from the sidebar teacher popover's due-soon row.
	pub(crate) fn open_due_soon_space(&mut self, space_id: SharedString, cx: &mut Context<Self>) {
		self.go(Place::Space { id: space_id, page: SpacePage::Progress }, cx);
	}

	/// The lesson's teacher turn, as Activity lists it: while the teacher works, why, then each
	/// step; once it is done, its steps.
	pub(crate) fn lesson_work(&mut self, cause: Option<TurnCause>, steps: Vec<SharedString>, cx: &mut Context<Self>) {
		let teacher = self.feed.read(cx).data().teacher_name();
		let working = cause.map(|cause| ActivityRow::Working(wait_sentence(&teacher, cause, !steps.is_empty()).into()));
		// A row already listed keeps its number, so it does not fade in again.
		let mut kept = std::mem::take(&mut self.watched);
		for row in working.into_iter().chain(steps.into_iter().map(ActivityRow::Step)) {
			let number = kept.iter().position(|(_, listed)| *listed == row).map_or_else(|| self.next_row(), |at| kept.remove(at).0);
			self.watched.push((number, row));
		}
		self._watching = Task::ready(());
		cx.notify();
	}

	/// The number the next row Activity is given goes by.
	fn next_row(&mut self) -> u64 {
		self.rows_added += 1;
		self.rows_added
	}

	/// A "stay and watch" key asked the teacher `asked`: Activity opens by itself and shows the
	/// live request.
	pub(crate) fn stay_and_watch(&mut self, asked: SharedString, cx: &mut Context<Self>) {
		let was_open = self.activity.is_open();
		if !was_open {
			self.activity_changed = Some(Moment::now(cx));
		}
		self.activity.watch();
		if !was_open {
			self.reload_activity(cx);
			self.sync_elapsed_ticker(cx);
		}
		self.watched.clear();
		let number = self.next_row();
		self.watched.push((number, ActivityRow::Asked(asked)));
		#[cfg(all(test, target_os = "macos"))]
		if self.app.is_none() {
			self._watching = cx.spawn(async move |frame, cx| {
				cx.background_executor().timer(Duration::from_millis(400)).await;
				let _ = frame.update(cx, |frame, cx| {
					let step = frame.next_row();
					frame.watched.push((step, ActivityRow::Step("Read the space".into())));
					cx.notify();
				});
				cx.background_executor().timer(Duration::from_millis(800)).await;
				let _ = frame.update(cx, |frame, cx| {
					let ready = frame.next_row();
					frame.watched.push((ready, ActivityRow::Replied));
					cx.notify();
				});
			});
		}
		cx.notify();
	}

	/// The teacher's key: the learner opens or closes Activity.
	pub(crate) fn toggle_activity(&mut self, cx: &mut Context<Self>) {
		self.activity.toggle();
		self.activity_changed = Some(Moment::now(cx));
		if self.activity.is_open() {
			self.reload_activity(cx);
		}
		self.sync_elapsed_ticker(cx);
		cx.notify();
	}

	/// Activity's close key, or "Hide".
	pub(crate) fn close_activity(&mut self, cx: &mut Context<Self>) {
		self.activity.close();
		self.activity_changed = Some(Moment::now(cx));
		self.sync_elapsed_ticker(cx);
		cx.notify();
	}

	/// Test helper: injects a live Activity snapshot, replied talks, ready lessons, and unsent asks.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_activity_fixture(
		&mut self,
		snapshot: ActivitySnapshot,
		replied: Vec<SharedString>,
		ready: Vec<ReadyLesson>,
		unsent: Vec<SharedString>,
		cx: &mut Context<Self>,
	) {
		let prev_live = self.activity_live.snapshot.round.live;
		self.activity_live.snapshot = snapshot;
		self.activity_live.replied_talks = replied;
		self.activity_live.ready_lessons = ready;
		self.activity_live.unsent_asks = unsent.into_iter().map(|line| UnsentAsk { line, space_id: None }).collect();
		self.activity_live.elapsed_now = self.now;
		self.sync_round_lifecycle(prev_live, cx);
		cx.notify();
	}
}

/// Removes and returns the unsent ask matching `(line, space_id)` exactly.
fn take_unsent_ask(unsent: &mut Vec<UnsentAsk>, line: &str, space_id: Option<&str>) -> Option<UnsentAsk> {
	let idx = unsent.iter().position(|existing| existing.line.as_ref() == line && existing.space_id.as_deref() == space_id)?;
	Some(unsent.remove(idx))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn take_unsent_ask_matches_both_line_and_space_id() {
		let mut unsent = vec![
			UnsentAsk { line: "Change the path".into(), space_id: Some("spc_b".into()) },
			UnsentAsk { line: "Change the path".into(), space_id: Some("spc_a".into()) },
			UnsentAsk { line: "Change the path".into(), space_id: None },
		];
		let picked = take_unsent_ask(&mut unsent, "Change the path", Some("spc_a"));
		assert_eq!(picked, Some(UnsentAsk { line: "Change the path".into(), space_id: Some("spc_a".into()) }));
		assert_eq!(
			unsent,
			vec![
				UnsentAsk { line: "Change the path".into(), space_id: Some("spc_b".into()) },
				UnsentAsk { line: "Change the path".into(), space_id: None },
			]
		);
		assert_eq!(take_unsent_ask(&mut unsent, "Change the path", Some("spc_missing")), None);
		assert_eq!(take_unsent_ask(&mut unsent, "Change the path", None), Some(UnsentAsk { line: "Change the path".into(), space_id: None }));
		assert_eq!(unsent.len(), 1);
		assert_eq!(unsent[0].space_id.as_deref(), Some("spc_b"));
	}
}
