//! What the teacher's sheet lists, kept live on `Frame`: `ActivityLive` reads the teacher's work
//! from `gs_services` on its events, moves its times on while the sheet is open, and wires Stop,
//! Try again and the jobs' folds.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Context, SharedString, Task};
use gs_base::clock;
use gs_base::events::EventKind;
use gs_core::session::turn_cause::TurnCause;

use super::Frame;
use crate::bridge;
use crate::derive::activity::{ActivityProcess, AskedRow, AskedState, asked_rows, background_peek_line, due_soon, in_front, keep_ended, recent_rows, round_timeline, run_key};
use crate::derive::follow::go_label;
use crate::derive::lesson::wait_sentence;
use crate::derive::time_left;
use crate::kit::error_line::STOP_FAILED;
use crate::kit::{popup, teacher_sheet};
use crate::pages::activity::{ActivityRow, Doing, DueSoonCard, TeacherSheetModel, UnsentAsk, Waiting};
use crate::pages::Place;
use crate::records::activity::{ActivitySnapshot, abort_background, abort_talk_turn, parse_action, read_activity_snapshot};
use crate::route;

/// Per-window live state of the teacher's work, background job fold/abort state, and the turns that ended off screen.
pub(super) struct ActivityLive {
	pub(super) snapshot: ActivitySnapshot,
	/// The plain chats and the lessons whose turn ended while the learner was elsewhere.
	pub(super) ended_talks: Vec<SharedString>,
	pub(super) ended_lessons: Vec<SharedString>,
	/// Chats and lessons that settled before the next snapshot refresh, resolved once `next` lands.
	pub(super) pending_settled: Vec<SharedString>,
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
			ended_talks: Vec::new(),
			ended_lessons: Vec::new(),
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
			if event.kind == EventKind::RecordChanged && !popup::is_open(teacher_sheet::SHEET, cx) && !event.payload["chatId"].is_null() {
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
		// The frame's clock can stand for hours, and the sheet is drawn before the read lands.
		self.activity_live.elapsed_now = clock::now_ms();
		self.activity_live._reload = bridge::read(
			cx,
			"activity snapshot",
			move || read_activity_snapshot(&app),
			|frame, result, cx| match result {
				Ok(next) => frame.apply_activity_snapshot(next, cx),
				Err(why) => eprintln!("[activity] couldn't read activity snapshot: {why}"),
			},
		);
	}

	fn open_ask_id(&self) -> Option<&str> {
		match self.place.shown() {
			Place::SavedLesson(id) => Some(id.as_ref()),
			_ => None,
		}
	}

	/// The chat or lesson on the screen no longer waits in the sheet for the learner to open it.
	pub(super) fn shown_chat_is_opened(&mut self) {
		if let Place::SavedLesson(id) = self.place.shown() {
			self.activity_live.ended_lessons.retain(|ended| ended != id);
			self.activity_live.ended_talks.retain(|ended| ended != id);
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
		let before = std::mem::take(&mut self.activity_live.snapshot);
		let settled = std::mem::take(&mut self.activity_live.pending_settled);
		let (live, shown) = (&self.activity_live, self.open_ask_id());
		let talks = keep_ended(&live.ended_talks, &before.talks, &next.talks, &settled, shown);
		let lessons = keep_ended(&live.ended_lessons, &before.lessons, &next.lessons, &settled, shown);
		(self.activity_live.ended_talks, self.activity_live.ended_lessons) = (talks, lessons);
		self.activity_live.asking_chats = next.waiting_talks.iter().chain(next.waiting_lessons.iter()).cloned().collect();
		let live_blob_keys: HashSet<SharedString> = next.feed.blobs.iter().map(|b| run_key(&b.id, b.started_at)).collect();
		self.activity_live.abort_pending.retain(|k| live_blob_keys.contains(k));
		self.activity_live.abort_failed.retain(|k| live_blob_keys.contains(k));
		let live_talks: HashSet<SharedString> = next.talks.iter().filter(|t| t.running).map(|t| t.id.clone()).collect();
		self.activity_live.stopping_talks.retain(|id| live_talks.contains(id));
		self.activity_live.stop_errors.retain(|id, _| live_talks.contains(id));
		self.activity_live.snapshot = next;
		self.activity_live.elapsed_now = clock::now_ms();
		self.asked_gives_way();
		self.sync_round_lifecycle(before.round.live, cx);
		self.sync_elapsed_ticker(cx);
		cx.notify();
	}

	/// What a key asked the teacher stands in the sheet only until the sheet has a row of its own
	/// for it: Try again when the ask did not go through, or the chat the ask made once the sheet
	/// lists it or it is in front of the learner. It never comes back after.
	fn asked_gives_way(&mut self) {
		let (live, in_front) = (&self.activity_live, self.open_ask_id());
		let listed = asked_rows(&live.snapshot.talks, &live.snapshot.waiting_talks, &live.ended_talks, None);
		let gives_way = |line: &SharedString, chat: &Option<SharedString>| {
			live.unsent_asks.iter().any(|ask| &ask.line == line) || chat.as_ref().is_some_and(|chat| in_front == Some(chat.as_ref()) || listed.iter().any(|row| &row.id == chat))
		};
		if self.watched.iter().any(|(_, row)| matches!(row, ActivityRow::Asked { line, chat } if gives_way(line, chat))) {
			self.watched.clear();
			self._watching = Task::ready(());
		}
	}

	/// The ask `line` was refused for a reason Try again cannot mend, said in a notice: what was
	/// asked leaves the sheet.
	pub(super) fn asked_refused(&mut self, line: &SharedString, cx: &mut Context<Self>) {
		if self.watched.iter().any(|(_, row)| matches!(row, ActivityRow::Asked { line: asked, .. } if asked == line)) {
			self.watched.clear();
			self._watching = Task::ready(());
			cx.notify();
		}
	}

	/// The ask `line` made the chat `chat_id`: what was asked gives way to it once the sheet lists it.
	pub(crate) fn asked_chat_made(&mut self, line: &SharedString, chat_id: SharedString, cx: &mut Context<Self>) {
		for (_, row) in &mut self.watched {
			if let ActivityRow::Asked { line: asked, chat } = row
				&& asked == line
			{
				*chat = Some(chat_id.clone());
			}
		}
		self.asked_gives_way();
		cx.notify();
	}

	/// What waits on the learner (`Waiting`), the one source of the sheet's first rows and of the
	/// "Needs you" its key reads.
	fn waiting(&self) -> Waiting {
		let live = &self.activity_live;
		let rows = [self.talk_rows(), self.lesson_rows()].concat();
		let of = |state: AskedState| rows.iter().filter(|row| row.state == state).map(|row| (row.id.clone(), row.title.clone())).collect();
		Waiting { unsent: live.unsent_asks.clone(), failed: of(AskedState::Failed), chats: of(AskedState::NeedsYou) }
	}

	/// The chat of the teacher's running round waits for the learner's answer, and is not in front
	/// of them.
	pub(super) fn round_asks(&self) -> bool {
		let round = &self.activity_live.snapshot.round;
		round.live && round.chat_id.as_ref().is_some_and(|id| self.waiting().chats.iter().any(|(chat, _)| chat == id))
	}

	/// The plain chats that run, wait on the learner or ended off screen.
	fn talk_rows(&self) -> Vec<AskedRow> {
		let (live, snap) = (&self.activity_live, &self.activity_live.snapshot);
		asked_rows(&snap.talks, &snap.waiting_talks, &live.ended_talks, self.open_ask_id())
	}

	/// The lessons whose whole reply waits for the learner's turn.
	fn ready_lessons(&self) -> Vec<AskedRow> {
		self.lesson_rows().into_iter().filter(|row| row.state == AskedState::Replied).collect()
	}

	/// The lessons that run, wait on the learner or ended off screen.
	fn lesson_rows(&self) -> Vec<AskedRow> {
		let (live, snap) = (&self.activity_live, &self.activity_live.snapshot);
		asked_rows(&snap.lessons, &snap.waiting_lessons, &live.ended_lessons, self.open_ask_id())
	}

	/// Moves the sheet's times on ONLY while it is open, so frames with the sheet shut burn zero CPU:
	/// every second over running jobs, which show their seconds, and every minute otherwise.
	fn sync_elapsed_ticker(&mut self, cx: &mut Context<Self>) {
		if !popup::is_open(teacher_sheet::SHEET, cx) {
			self.activity_live._elapsed = Task::ready(());
			return;
		}
		let wait = Duration::from_secs(if self.activity_live.snapshot.feed.blobs.is_empty() { 60 } else { 1 });
		self.activity_live._elapsed = cx.spawn(async move |frame, cx| {
			cx.background_executor().timer(wait).await;
			let _ = frame.update(cx, |frame, cx| {
				frame.activity_live.elapsed_now = clock::now_ms();
				frame.sync_elapsed_ticker(cx);
				// Shut, the sheet shows no time, so nothing is drawn again.
				if popup::is_open(teacher_sheet::SHEET, cx) {
					cx.notify();
				}
			});
		});
	}

	/// Records a failed `ask_teacher` send in the teacher's sheet so the learner can press Try again.
	pub(super) fn note_unsent_ask(&mut self, line: SharedString, space_id: SharedString, cx: &mut Context<Self>) {
		if !self.activity_live.unsent_asks.iter().any(|existing| existing.line == line && existing.space_id == space_id) {
			self.activity_live.unsent_asks.insert(0, UnsentAsk { line, space_id });
			self.asked_gives_way();
			cx.notify();
		}
	}

	/// Drops the ask `line` in `space_id` that did not go through: the learner waved it off, or sent
	/// it again.
	pub(crate) fn forget_unsent_ask(&mut self, line: &str, space_id: &str, cx: &mut Context<Self>) {
		self.activity_live.unsent_asks.retain(|ask| !(ask.line.as_ref() == line && ask.space_id.as_ref() == space_id));
		cx.notify();
	}

	/// Expands or collapses one background job's detail fold in the teacher's sheet.
	pub(crate) fn toggle_activity_blob(&mut self, id: SharedString, cx: &mut Context<Self>) {
		if self.activity_live.open_blob.as_ref() == Some(&id) {
			self.activity_live.open_blob = None;
		} else {
			self.activity_live.open_blob = Some(id);
		}
		cx.notify();
	}

	/// Stops a running background job or extraction run from the teacher's sheet.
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

	/// Stops a running Ask talk turn from the teacher's sheet or the Follow slip.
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
						frame.activity_live.stop_errors.insert(chat_id, STOP_FAILED.into());
					}
				}
				cx.notify();
			},
		);
		self.activity_live.aborts.insert(task_key, task);
		cx.notify();
	}

	/// Builds what the teacher's sheet lists.
	pub(super) fn teacher_sheet_model(&self, cx: &Context<Self>) -> TeacherSheetModel {
		let data = self.feed.read(cx).data();
		let spaces = data.spaces.ready().map(Vec::as_slice).unwrap_or(&[]);
		let space_name_of = |id: Option<&str>| {
			let id = id?;
			spaces.iter().find(|s| s.id.as_ref() == id).map(|s| s.name.clone())
		};
		let live = &self.activity_live;
		let snap = &live.snapshot;
		let (offer, is_held) = self.active_go_offer();
		let go_offer = offer.and_then(|act| {
			let label = go_label(self.view_state.state().follow, Some(&act), is_held)?;
			Some((SharedString::from(label), act))
		});
		let (here_path, _) = route::path_of(self.place.shown());
		let due = data.deadlines.ready().and_then(|lists| {
			let soon = due_soon(&lists.open, self.now, &here_path)?;
			let due_ms = soon.due_ms?;
			Some(DueSoonCard { space_id: soon.space_id.clone(), space: space_name_of(Some(soon.space_id.as_ref()))?, name: soon.name.clone(), left: time_left::long(due_ms, self.now).into() })
		});
		// The tip reads the same round: a lesson it works in off screen gets its own tile, unless it
		// waits for the learner, which has a row of its own.
		let round_lesson = ((snap.round.live && !self.round_asks()).then_some(snap.round.chat_id.as_ref()).flatten())
			.and_then(|id| snap.lessons.iter().find(|lesson| &lesson.id == id))
			.filter(|lesson| !in_front(lesson, self.open_ask_id()))
			.map(|lesson| lesson.title.clone());
		TeacherSheetModel {
			watched: self.watched.clone(),
			asked_rows: self.talk_rows(),
			waiting: self.waiting(),
			round_chat_id: snap.round.chat_id.clone(),
			round_lesson,
			round_rows: round_timeline(&snap.round, &snap.recent),
			stopping_talks: live.stopping_talks.clone(),
			stop_errors: live.stop_errors.clone(),
			feed: snap.feed.clone(),
			open_blob: live.open_blob.clone(),
			abort_pending: live.abort_pending.clone(),
			abort_failed: live.abort_failed.clone(),
			go_offer,
			ready_lessons: self.ready_lessons(),
			recent: recent_rows(&snap.recent, space_name_of),
			due_soon: due,
			follow: self.view_state.state().follow,
			now_ms: live.elapsed_now,
		}
	}

	/// What the teacher is doing, for its key: what waits on the learner, then ready lessons, then
	/// the teacher's own work.
	pub(super) fn teacher_doing(&self, cx: &Context<Self>) -> Doing {
		if self.waiting().any() {
			return Doing::NeedsYou;
		}
		if !self.ready_lessons().is_empty() {
			return Doing::YourTurn;
		}
		self.teacher_working(cx)
	}

	/// True while a turn runs: the teacher works, or a chat waits for the learner mid-turn. An ask
	/// that did not go through runs nothing.
	pub(super) fn any_turn_running(&self, cx: &Context<Self>) -> bool {
		!self.waiting().chats.is_empty() || self.teacher_working(cx) != Doing::Idle
	}

	/// The teacher's own work: the chat in front, a live Ask, then background jobs; else idle.
	fn teacher_working(&self, cx: &Context<Self>) -> Doing {
		match self.in_lesson().then(|| self.lesson.read(cx).doing()) {
			// Its own card, on screen, asks the learner; the turn is still the teacher's.
			Some(Doing::NeedsYou) => return Doing::Working(None),
			Some(working @ Doing::Working(_)) => return working,
			_ => {}
		}
		if self.activity_live.snapshot.round.live {
			return Doing::Working(self.activity_live.snapshot.round.steps.last().map(|s| s.text.clone()));
		}
		if let Some(first) = self.activity_live.snapshot.feed.blobs.first() {
			return Doing::Working(Some(background_peek_line(first).into()));
		}
		Doing::Idle
	}

	/// Opens a space from the teacher's sheet's row of the deadline due soon.
	pub(crate) fn open_due_soon_space(&mut self, space_id: SharedString, cx: &mut Context<Self>) {
		self.open_space(&space_id, cx);
	}

	/// The lesson's teacher turn, as the teacher's sheet lists it: while the teacher works, why,
	/// then each step; once it is done, its steps.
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

	/// The number the next row of the teacher's sheet is given goes by.
	fn next_row(&mut self) -> u64 {
		self.rows_added += 1;
		self.rows_added
	}

	/// A "stay and watch" key asked the teacher `asked`: the teacher's sheet opens by itself and
	/// shows the live request.
	pub(crate) fn stay_and_watch(&mut self, asked: SharedString, cx: &mut Context<Self>) {
		let window = self.window;
		cx.defer(move |cx| {
			// Err only when the window has closed, and then nothing is left to open.
			let _ = window.update(cx, |_, window, cx| popup::open(teacher_sheet::SHEET, window, cx));
		});
		self.watched.clear();
		let number = self.next_row();
		self.watched.push((number, ActivityRow::Asked { line: asked, chat: None }));
		// With no services, a test watches a step arrive after its settle.
		#[cfg(all(test, target_os = "macos"))]
		if self.app.is_none() {
			self._watching = cx.spawn(async move |frame, cx| {
				cx.background_executor().timer(Duration::from_millis(400)).await;
				let _ = frame.update(cx, |frame, cx| {
					let step = frame.next_row();
					frame.watched.push((step, ActivityRow::Step("Read the space".into())));
					cx.notify();
				});
			});
		}
		cx.notify();
	}

	/// The teacher's sheet opened: what it lists is read again, and its times tick while it is open.
	pub(crate) fn teacher_sheet_opened(&mut self, cx: &mut Context<Self>) {
		self.reload_activity(cx);
		self.sync_elapsed_ticker(cx);
		cx.notify();
	}

	/// Test helper: says Stop did not go through for `chat_id`, or that it is forgotten.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_stop_error_fixture(&mut self, chat_id: SharedString, failed: bool, cx: &mut Context<Self>) {
		if failed {
			self.activity_live.stop_errors.insert(chat_id, STOP_FAILED.into());
		} else {
			self.activity_live.stop_errors.remove(&chat_id);
		}
		cx.notify();
	}

	/// Test helper: injects a live Activity snapshot, the chats and lessons that ended off screen, and unsent asks.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_activity_fixture(
		&mut self,
		snapshot: ActivitySnapshot,
		ended_talks: Vec<SharedString>,
		ended_lessons: Vec<SharedString>,
		unsent: Vec<UnsentAsk>,
		cx: &mut Context<Self>,
	) {
		let prev_live = self.activity_live.snapshot.round.live;
		self.activity_live.snapshot = snapshot;
		self.activity_live.ended_talks = ended_talks;
		self.activity_live.ended_lessons = ended_lessons;
		self.activity_live.unsent_asks = unsent;
		self.activity_live.elapsed_now = self.now;
		self.asked_gives_way();
		self.sync_round_lifecycle(prev_live, cx);
		cx.notify();
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use std::time::Instant;

	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{AppContext as _, HeadlessAppContext, px, size};
	use gs_base::time::parse_date;
	use gs_json::json;
	use gs_services::turns::terminal_views::open_terminal_view;

	use super::*;
	use crate::derive::activity::ChatSummary;
	use crate::frame::day_clock::tests::until;
	use crate::frame::kept_files::replies_kept;
	use crate::headless;
	use crate::records::feed::Snapshot;
	use crate::records::feed::tests::scratch_app;

	/// The teacher's sheet counts from the time it is opened, not from the last time the frame's own
	/// clock moved, and with no job running its times still move on while it is open.
	#[test]
	fn the_teachers_sheet_counts_from_the_time_it_is_open() {
		let moment = |text: &str| parse_date(text).unwrap();
		let _drawn = clock::hold_on_this_thread(moment("2026-12-15T14:00:00Z"));
		let (_scratch, app) = scratch_app();
		let mut cx = headless::context();
		cx.allow_parking();
		let (window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| cx.new(|cx| Frame::new(app, window, cx)));
		until(&mut cx, "the window to open on its first place", |cx| !frame.read(cx).opening);
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let counts_from = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.update(cx, |frame, cx| frame.teacher_sheet_model(cx).now_ms));

		let opened = moment("2026-12-15T18:00:00Z");
		let _opened = clock::hold_on_this_thread(opened);
		assert!(cx.update_window(window, |_, window, cx| popup::open(teacher_sheet::SHEET, window, cx)).unwrap(), "the teacher's sheet did not open");
		cx.run_until_parked();
		assert_eq!(counts_from(&mut cx), opened, "the sheet opened with the times of the last change");

		let later = moment("2026-12-15T18:01:00Z");
		let _later = clock::hold_on_this_thread(later);
		cx.background_executor.advance_clock(Duration::from_secs(60));
		cx.run_until_parked();
		assert_eq!(counts_from(&mut cx), later, "the times stood still in the open sheet");
	}

	/// A chat that does not run, with whether its last reply came whole or failed.
	fn at_rest(id: &'static str, failed: bool) -> ChatSummary {
		ChatSummary { id: id.into(), title: id.into(), running: false, answered: !failed, failed, in_terminal: false }
	}

	fn holds(talks: Vec<ChatSummary>) -> ActivitySnapshot {
		ActivitySnapshot { talks, ..ActivitySnapshot::default() }
	}

	/// The names of the chats the sheet of `frame` lists, by what their row says.
	fn listed(frame: &Frame) -> Vec<(SharedString, AskedState)> {
		frame.talk_rows().into_iter().map(|row| (row.id, row.state)).collect()
	}

	/// On the Mac the app runs on with its window closed. The next window goes on with the sheet of
	/// the closed one: what the learner has read is not listed again, and nothing that waits is lost.
	#[test]
	fn the_next_window_lists_what_still_waits_and_nothing_that_was_read() {
		let mut cx = headless::context();
		let open = |cx: &mut HeadlessAppContext| headless::open(cx, size(px(1100.), px(900.)), |window, cx| cx.new(|cx| Frame::fixed(Snapshot::waiting(Instant::now()), window, cx))).1;
		let first = open(&mut cx);
		let before = vec![at_rest("read", true), at_rest("unread", true), ChatSummary { running: true, ..at_rest("works", false) }, at_rest("quiet", false)];
		let unsent = UnsentAsk { line: "Read the syllabus".into(), space_id: "math".into() };
		cx.update(|cx| {
			first.update(cx, |frame, cx| {
				frame.set_activity_fixture(holds(before), vec!["unread".into()], Vec::new(), vec![unsent.clone()], cx);
				frame.keep_waiting_files(cx);
			});
		});
		let second = open(&mut cx);
		let now = holds(vec![at_rest("read", true), at_rest("unread", true), at_rest("works", false), at_rest("quiet", false)]);
		cx.update(|cx| {
			second.update(cx, |frame, cx| {
				frame.take_kept_files(cx);
				frame.apply_activity_snapshot(now, cx);
				assert_eq!(listed(frame), [("unread".into(), AskedState::Failed), ("works".into(), AskedState::Replied)]);
				assert_eq!(frame.waiting().unsent, [unsent]);
				// A file picked or a send refused later comes to a window that is already open.
				frame.take_kept_files(cx);
				assert_eq!(listed(frame).len(), 2, "the open window's own sheet was emptied");
			});
		});
	}

	/// The teacher answers a finished job with no window open. The next window lists that reply, and
	/// not one that was read in a terminal, also one that has closed since.
	#[test]
	fn the_next_window_lists_a_reply_that_began_and_ended_while_none_was_open() {
		let (_scratch, app) = scratch_app();
		let made = |title: &str| SharedString::from(app.stores.chats.create_chat(title, Some("study"), None, None, &[]).unwrap()["id"].str_or_empty().to_owned());
		let (woken, read) = (made("Pointers"), made("Loops"));
		let mut cx = headless::context();
		cx.allow_parking();
		let open = |cx: &mut HeadlessAppContext| headless::open(cx, size(px(1100.), px(900.)), |window, cx| cx.new(|cx| Frame::new(app.clone(), window, cx))).1;
		let first = open(&mut cx);
		until(&mut cx, "the first read of the chats", |cx| first.read(cx).activity_live.snapshot.talks.len() == 2);
		cx.update(|cx| first.update(cx, |frame, cx| frame.keep_waiting_files(cx)));
		cx.run_until_parked();

		let terminal = open_terminal_view(&app, &read);
		for chat in [&read, &woken] {
			let reply = json!({ "role": "assistant", "id": "m1", "timestamp": 2, "stopReason": "stop", "content": [{ "type": "text", "text": "Done." }] });
			app.stores.chats.save_messages(chat, &[json!({ "role": "user", "id": "m0", "timestamp": 1, "content": "Go on" }), reply]).unwrap();
			app.events.emit(EventKind::TurnSettled, json!({ "chatId": chat.as_ref() }));
		}
		until(&mut cx, "both replies to be looked at", |cx| replies_kept(cx) == Some(1));
		drop(terminal);
		let second = open(&mut cx);
		until(&mut cx, "the reply in the sheet", |cx| !listed(second.read(cx)).is_empty());
		assert_eq!(cx.update(|cx| listed(second.read(cx))), [(woken, AskedState::Replied)]);
	}

	#[test]
	fn a_window_that_opens_on_a_chat_lists_it_no_more() {
		let mut cx = headless::context();
		let (_window, frame) = headless::open(&mut cx, size(px(1100.), px(900.)), |window, cx| cx.new(|cx| Frame::fixed(Snapshot::waiting(Instant::now()), window, cx)));
		cx.update(|cx| {
			frame.update(cx, |frame, cx| {
				frame.apply_activity_snapshot(holds(vec![at_rest("t1", true)]), cx);
				assert_eq!(listed(frame), [("t1".into(), AskedState::Failed)], "it failed while no window was open");
				frame.open_at(Place::SavedLesson("t1".into()), cx);
				frame.open_at(Place::NewSpace, cx);
				assert!(listed(frame).is_empty(), "the learner has opened it");
			});
		});
	}
}
