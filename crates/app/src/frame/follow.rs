//! Follow engine, tour queue, Follow slip lifecycle, and full-border lit target management on
//! `Frame`. Implements `follow.ts`, `tour.ts`, `follow-slip-model.ts`, and `lit-model.ts`.

use std::time::Duration;

use gpui_kit::{Context, SharedString, Task};
use gs_base::clock;

use super::Frame;
use crate::derive::activity::{AgentActionRecord, TimelineRow, round_timeline};
use crate::derive::follow::{
	DONE_MS, FollowPause, FollowState, LitTargets, RESUME_MS, STEP_MS, SlipInput, TourStep, follow_held, follow_pause, follow_visits, go_label, go_offer, held_still, move_waits, next_step,
	open_waits, page_name, safe_page, same_place, slip_view,
};
use crate::pages::Place;
use crate::pages::activity::FollowSlipModel;
use crate::route;

/// How long a Follow move waits for its space to be listed open: the list catches up within a
/// read, so a longer wait means the space stays closed.
const SPACE_WAIT_MS: i64 = 10_000;

/// A Follow move to a space the space list does not have open yet, as when the teacher works in a
/// space it made or reopened a moment ago: moving now would land on a page the older list sends
/// back Home.
struct Waiting {
	page: String,
	space_id: SharedString,
	keys: Vec<SharedString>,
	asked: bool,
	since: i64,
}

/// Per-window Follow state, queued tour visits, Follow slip expansion, and lit targets.
pub(super) struct FollowEngine {
	busy: Option<(i64, FollowPause)>,
	queue: Vec<AgentActionRecord>,
	held: Option<AgentActionRecord>,
	return_to: Option<Place>,
	waiting: Option<Waiting>,
	/// True while `navigate_to_page` is moving the window automatically so `return_to` stays set.
	tour_moving: bool,
	pub(super) lit: LitTargets,
	slip_open: bool,
	round_ended_at: Option<i64>,
	last_round_rows: Vec<TimelineRow>,
	last_round_chat_id: Option<SharedString>,
	_tour: Task<()>,
	_resume: Task<()>,
	_done_hide: Task<()>,
}

impl Default for FollowEngine {
	fn default() -> Self {
		Self {
			busy: None,
			queue: Vec::new(),
			held: None,
			return_to: None,
			waiting: None,
			tour_moving: false,
			lit: LitTargets::default(),
			slip_open: false,
			round_ended_at: None,
			last_round_rows: Vec::new(),
			last_round_chat_id: None,
			_tour: Task::ready(()),
			_resume: Task::ready(()),
			_done_hide: Task::ready(()),
		}
	}
}

impl Frame {
	fn current_place_info(&self) -> (String, Option<String>) {
		let (path, space) = route::path_of(self.place.shown());
		(path, space.map(String::from))
	}

	pub(super) fn has_open_modal(&self, cx: &gpui_kit::App) -> bool {
		self.shortcuts.is_some()
			|| self.about.is_some()
			|| self.search.is_some()
			|| self.ask.is_some()
			|| self.space_dialog.is_some()
			|| self.whats_new.is_some()
			|| self.first_run.onboarding.is_some()
			|| self.first_run.restart_ask.is_some()
			|| self.study.read(cx).is_picker_open()
			|| self.lesson.read(cx).has_open_modal()
			|| self.files.read(cx).browse.confirm.is_some()
			|| self.file_tree.read(cx).browse.confirm.is_some()
			|| self.mock.read(cx).confirm_end.is_some()
			|| self.deadlines.read(cx).dialog.is_some()
			|| self.deadline_detail.read(cx).dialog.is_some()
			|| self.progress.read(cx).has_open_dialog()
			|| self.graph.read(cx).delete_modal.is_some()
	}

	fn lesson_has_unsent_draft(&self) -> bool {
		let Place::SavedLesson(chat_id) = self.place.shown() else {
			return false;
		};
		self.view_state.state().drafts.get(chat_id.as_ref()).is_some_and(|d| !d.is_empty())
	}

	fn follow_state(&self) -> FollowState {
		FollowState { on: self.view_state.state().follow, busy: self.follow.busy }
	}

	/// Handles an incoming `EventKind::AgentAction` for Follow navigation, tour grouping, and
	/// explicit `open_page` visits.
	pub(super) fn handle_agent_action(&mut self, action: AgentActionRecord, cx: &mut Context<Self>) {
		let Some(_) = safe_page(&action.page) else { return };
		let (here_path, here_space) = self.current_place_info();
		let draft = self.lesson_has_unsent_draft();
		let dialog = self.has_open_modal(cx);
		let now = clock::now_ms();
		if action.open {
			if open_waits(&here_path, draft, dialog) {
				self.follow.held = Some(action);
				cx.notify();
			} else {
				self.navigate_to_action(&action, false, cx);
			}
			return;
		}
		if !follow_visits(&action) {
			return;
		}
		if !self.view_state.state().follow {
			cx.notify();
			return;
		}
		// Focused pages (lessons, mocks, cheat sheets, Ask) hold automatic edits as "Go to";
		// open dialogs on normal pages queue + pause ("Paused while this is open") and catch up on close.
		if move_waits(&here_path, draft, false, false) {
			if !same_place(&action.page, action.space_id.as_deref(), &here_path, here_space.as_deref()) {
				self.follow.held = Some(action);
				cx.notify();
			}
			return;
		}
		self.follow.queue.push(action);
		if let Some(why) = follow_pause(self.follow_state(), dialog, now) {
			self.schedule_follow_resume(why, cx);
			cx.notify();
			return;
		}
		self.pump_follow_tour(cx);
	}

	/// Runs the next step in the Follow tour queue (single visit or grouped multi-deadline burst).
	fn pump_follow_tour(&mut self, cx: &mut Context<Self>) {
		if !self.view_state.state().follow || self.follow.queue.is_empty() {
			return;
		}
		let dialog = self.has_open_modal(cx);
		let now = clock::now_ms();
		if let Some(why) = follow_pause(self.follow_state(), dialog, now) {
			self.schedule_follow_resume(why, cx);
			cx.notify();
			return;
		}
		match next_step(&self.follow.queue) {
			TourStep::Done => {}
			TourStep::Visit { action, rest } => {
				self.follow.queue = rest;
				self.navigate_to_action(&action, false, cx);
				if !self.follow.queue.is_empty() {
					self.schedule_tour_step(cx);
				}
			}
			TourStep::Burst { actions, page, space_id, rest } => {
				self.follow.queue = rest;
				let keys: Vec<SharedString> = actions.iter().filter_map(|a| a.target.as_ref().map(|t| t.key())).collect();
				self.navigate_to_page(&page, space_id.as_deref(), &keys, false, cx);
				if !self.follow.queue.is_empty() {
					self.schedule_tour_step(cx);
				}
			}
		}
	}

	fn schedule_tour_step(&mut self, cx: &mut Context<Self>) {
		self.follow._tour = cx.spawn(async move |frame, cx| {
			cx.background_executor().timer(Duration::from_millis(STEP_MS as u64)).await;
			let _ = frame.update(cx, |frame, cx| frame.pump_follow_tour(cx));
		});
	}

	fn schedule_follow_resume(&mut self, why: FollowPause, cx: &mut Context<Self>) {
		let wait_ms = match why {
			FollowPause::Dialog => 500,
			FollowPause::Type => {
				let now = clock::now_ms();
				let remaining = self.follow.busy.map_or(RESUME_MS, |(at, _)| (at + RESUME_MS - now).max(50));
				remaining as u64
			}
		};
		self.follow._resume = cx.spawn(async move |frame, cx| {
			cx.background_executor().timer(Duration::from_millis(wait_ms)).await;
			let _ = frame.update(cx, |frame, cx| {
				frame.pump_follow_tour(cx);
				cx.notify();
			});
		});
	}

	fn navigate_to_action(&mut self, action: &AgentActionRecord, asked: bool, cx: &mut Context<Self>) {
		let keys: Vec<SharedString> = action.target.as_ref().map(|t| vec![t.key()]).unwrap_or_default();
		self.navigate_to_page(&action.page, action.space_id.as_deref(), &keys, asked, cx);
	}

	fn navigate_to_page(&mut self, page: &str, space_id: Option<&str>, target_keys: &[SharedString], asked: bool, cx: &mut Context<Self>) {
		let Some(safe) = safe_page(page) else { return };
		let (here_path, here_space) = self.current_place_info();
		let draft = self.lesson_has_unsent_draft();
		if !asked && follow_held(&here_path, draft) {
			return;
		}
		if !same_place(safe, space_id, &here_path, here_space.as_deref()) {
			if let Some(space) = space_id.map(SharedString::from)
				&& self.app.is_some()
				&& !self.space_is_open(&space, cx)
			{
				self.follow.waiting = Some(Waiting { page: page.to_owned(), space_id: space, keys: target_keys.to_vec(), asked, since: clock::now_ms() });
				return;
			}
			if !asked && self.follow.return_to.is_none() {
				self.follow.return_to = Some(self.place.shown().clone());
			}
			let dest = route::place_of(safe, space_id);
			self.follow.tour_moving = !asked;
			self.go(dest, cx);
			self.follow.tour_moving = false;
		}
		if !target_keys.is_empty() {
			self.follow.lit.light(target_keys.iter().cloned(), SharedString::from(safe.to_owned()));
			if safe == "/"
				&& let Some(dl_id) = target_keys.iter().find_map(|k| k.strip_prefix("deadline:"))
			{
				let id: SharedString = dl_id.to_owned().into();
				self.home.update(cx, |home, cx| home.light_deadline(id, cx));
			}
		}
		cx.notify();
	}

	/// Explicit click on "Go to", a Follow slip change row, or a clickable Recent row.
	pub(crate) fn follow_go(&mut self, action: AgentActionRecord, cx: &mut Context<Self>) {
		self.follow.held = None;
		self.follow.slip_open = false;
		self.navigate_to_action(&action, true, cx);
	}

	/// Returns to the page Follow moved the learner away from.
	pub(crate) fn follow_back(&mut self, cx: &mut Context<Self>) {
		if let Some(prev) = self.follow.return_to.take() {
			self.follow.slip_open = false;
			self.go(prev, cx);
		}
	}

	/// Toggles the Follow slip's expandable past-steps list.
	pub(crate) fn toggle_slip_open(&mut self, cx: &mut Context<Self>) {
		self.follow.slip_open = !self.follow.slip_open;
		cx.notify();
	}

	/// Records that the learner is typing so Follow pauses for `RESUME_MS` before navigating.
	pub(crate) fn note_typing(&mut self, cx: &mut Context<Self>) {
		self.follow.busy = Some((clock::now_ms(), FollowPause::Type));
		if !self.follow.queue.is_empty() {
			self.schedule_follow_resume(FollowPause::Type, cx);
		}
	}

	/// Drops queued Follow visits and timers when the learner turns Follow off.
	pub(super) fn on_follow_toggle(&mut self, on: bool) {
		if !on {
			self.follow.queue.clear();
			self.follow.waiting.take_if(|waiting| !waiting.asked);
			self.follow._tour = Task::ready(());
			self.follow._resume = Task::ready(());
		}
	}

	/// True when `key` (e.g. `deadline:<id>`) is currently lit on the shown page.
	pub(crate) fn is_target_lit(&self, key: &str) -> bool {
		let (path, _) = self.current_place_info();
		self.follow.lit.is_lit(key, &path)
	}

	/// Clears any full-border lit highlights once the learner clicks or focuses on the page.
	pub(crate) fn clear_lit_targets(&mut self, cx: &mut Context<Self>) {
		if self.follow.lit.clear() {
			cx.notify();
		}
	}

	/// Makes the Follow move that waits for its space once the space list has it open, as Follow
	/// would have made it then; drops it once it is too old, or Follow went off for a tour move.
	pub(super) fn retry_waiting_follow(&mut self, cx: &mut Context<Self>) {
		let Some(waiting) = self.follow.waiting.take() else { return };
		let now = clock::now_ms();
		if now - waiting.since > SPACE_WAIT_MS || (!waiting.asked && !self.view_state.state().follow) {
			return;
		}
		let paused = !waiting.asked && follow_pause(self.follow_state(), self.has_open_modal(cx), now).is_some();
		if paused || !self.space_is_open(&waiting.space_id, cx) {
			self.follow.waiting = Some(waiting);
			return;
		}
		self.navigate_to_page(&waiting.page, Some(&waiting.space_id), &waiting.keys, waiting.asked, cx);
	}

	/// Keeps lit target state, `return_to`, and held offers clean when the learner changes pages.
	pub(super) fn follow_on_navigate(&mut self) {
		let (here_path, here_space) = self.current_place_info();
		self.follow.lit.leave_page(&here_path);
		if !self.follow.tour_moving || self.follow.return_to.as_ref() == Some(self.place.shown()) {
			self.follow.return_to = None;
		}
		// The learner moved on, so a move still waiting for its space no longer fits.
		if !self.follow.tour_moving {
			self.follow.waiting = None;
		}
		if let Some(held) = &self.follow.held
			&& !held_still(held, &here_path, here_space.as_deref(), clock::now_ms())
		{
			self.follow.held = None;
		}
		if let Place::SavedLesson(id) = self.place.shown() {
			self.activity_live.ready_lessons.retain(|l| &l.id != id);
		}
		if let Place::Ask(Some(id)) = self.place.shown() {
			self.activity_live.replied_talks.retain(|r| r != id);
		}
	}

	/// Tracks round live -> done transitions so the Follow slip stays up for `DONE_MS`.
	pub(super) fn sync_round_lifecycle(&mut self, prev_live: bool, cx: &mut Context<Self>) {
		let round = &self.activity_live.snapshot.round;
		let rows = round_timeline(round, &self.activity_live.snapshot.recent);
		if round.live {
			if !prev_live {
				self.follow.lit.clear();
				self.follow.return_to = None;
				self.follow.waiting = None;
				self.follow.round_ended_at = None;
				self.follow._done_hide = Task::ready(());
			}
			self.follow.last_round_rows = rows;
			self.follow.last_round_chat_id = round.chat_id.clone();
		} else if prev_live {
			self.follow.round_ended_at = Some(clock::now_ms());
			if !self.follow.last_round_rows.is_empty() {
				self.follow._done_hide = cx.spawn(async move |frame, cx| {
					cx.background_executor().timer(Duration::from_millis(DONE_MS as u64 + 50)).await;
					let _ = frame.update(cx, |_, cx| cx.notify());
				});
			}
		}
	}

	/// Active "Go to <page>" offer when Follow is off or a move was held.
	pub(super) fn active_go_offer(&self) -> (Option<AgentActionRecord>, bool) {
		let (here_path, here_space) = self.current_place_info();
		let now = clock::now_ms();
		if let Some(held) = &self.follow.held
			&& held_still(held, &here_path, here_space.as_deref(), now)
		{
			return (Some(held.clone()), true);
		}
		let offer = go_offer(&self.activity_live.snapshot.recent, self.view_state.state().follow, &here_path, here_space.as_deref(), now).cloned();
		(offer, false)
	}

	/// Builds the Quiet Follow slip model when Activity is shut and a round is live or just finished.
	pub(super) fn follow_slip_model(&self, cx: &gpui_kit::App) -> Option<FollowSlipModel> {
		let (here_path, _) = self.current_place_info();
		let now = clock::now_ms();
		let round = &self.activity_live.snapshot.round;
		let live_rows = if round.live { round_timeline(round, &self.activity_live.snapshot.recent) } else { self.follow.last_round_rows.clone() };
		let pause_why = follow_pause(self.follow_state(), self.has_open_modal(cx), now);
		let (offer, is_held) = self.active_go_offer();
		let pause = pause_why.map(|why| (why, self.follow.queue.last().cloned().or_else(|| offer.clone())));
		let view = slip_view(SlipInput {
			path: &here_path,
			panel_shut: !self.activity.is_open(),
			live: round.live,
			writing: round.writing,
			rows: &live_rows,
			ended_at: self.follow.round_ended_at,
			pause,
			offer: offer.clone(),
			open: self.follow.slip_open,
			now_ms: now,
		})?;
		let chat_id = if round.live { round.chat_id.clone() } else { self.follow.last_round_chat_id.clone() };
		let following = self.view_state.state().follow;
		let return_to_name = self.follow.return_to.as_ref().map(|place| SharedString::from(page_name(&route::path_of(place).0)));
		let go_btn = go_label(following, view.waiting.as_ref(), view.paused || is_held).map(SharedString::from);
		let stopping = chat_id.as_ref().is_some_and(|id| self.activity_live.stopping_talks.contains(id));
		let stop_error = chat_id.as_ref().is_some_and(|id| self.activity_live.stop_errors.contains_key(id));
		Some(FollowSlipModel { view, chat_id, following, return_to_name, go_label: go_btn, open: self.follow.slip_open, stopping, stop_error })
	}

	/// Test helper: marks a follow pause or return place cleanly for layout checks.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_follow_fixture(&mut self, return_to: Option<Place>, held: Option<AgentActionRecord>, slip_open: bool, cx: &mut Context<Self>) {
		self.follow.return_to = return_to;
		self.follow.held = held;
		self.follow.slip_open = slip_open;
		cx.notify();
	}
}
