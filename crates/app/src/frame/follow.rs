//! Follow engine, tour queue, Follow slip lifecycle, and full-border lit target management on
//! `Frame`.

use std::time::Duration;

use gpui_kit::{App, Context, SharedString, Subscription, Task};
use gs_base::clock;
use gs_services::turns::turn_work::StepOpens;

use super::Frame;
use super::keys::in_text_field;
use crate::derive::activity::{AgentActionRecord, TimelineRow, round_timeline};
use crate::derive::follow::{
	DONE_MS, FollowPause, FollowState, LitTargets, RESUME_MS, STEP_MS, SlipInput, TourStep, follow_pause, follow_visits, go_label, go_offer, held_still, move_waits, next_step,
	open_waits, page_name, safe_page, same_place, slip_view,
};
use crate::kit::notice::NoticeSpec;
use crate::kit::{popup, search, teacher_sheet};
use crate::pages::{Place, SpacePage};
use crate::pages::activity::FollowSlipModel;
use crate::route;

/// Per-window Follow state, queued tour visits, Follow slip expansion, and lit targets.
pub(super) struct FollowEngine {
	busy: Option<(i64, FollowPause)>,
	queue: Vec<AgentActionRecord>,
	held: Option<AgentActionRecord>,
	return_to: Option<Place>,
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
	/// Tells the frame of each key typed in a field.
	_typing: Subscription,
}

impl FollowEngine {
	pub(super) fn new(cx: &mut Context<Frame>) -> Self {
		Self {
			busy: None,
			queue: Vec::new(),
			held: None,
			return_to: None,
			tour_moving: false,
			lit: LitTargets::default(),
			slip_open: false,
			round_ended_at: None,
			last_round_rows: Vec::new(),
			last_round_chat_id: None,
			_tour: Task::ready(()),
			_resume: Task::ready(()),
			_done_hide: Task::ready(()),
			_typing: hear_typing(cx),
		}
	}
}

/// Hears the keys typed in any field, so no field has to tell Follow itself. They are heard before
/// the key bindings, since a field takes Backspace as one. A shortcut with Cmd or Ctrl is no typing.
fn hear_typing(cx: &mut Context<Frame>) -> Subscription {
	let frame = cx.weak_entity();
	cx.intercept_keystrokes(move |event, window, cx| {
		let key = &event.keystroke;
		let types = key.key_char.is_some() || matches!(key.key.as_str(), "backspace" | "delete");
		if types && !key.modifiers.platform && !key.modifiers.control && in_text_field(window) {
			// A frame that is gone has no Follow left to pause.
			let _ = frame.update(cx, |frame, cx| frame.note_typing(cx));
		}
	})
}

impl Frame {
	fn here_path(&self) -> String {
		route::path_of(self.place.shown()).0
	}

	/// A dialog of the learner's is open. The teacher's sheet is not one: Follow and the teacher's
	/// page opens go on behind it, so the learner can watch.
	pub(super) fn has_modal_other_than_enlarged(&self, cx: &gpui_kit::App) -> bool {
		self.shortcuts.is_some()
			|| self.about.is_some()
			|| popup::is_shown(search::SHEET, cx)
			|| self.ask.is_some()
			|| self.space_dialog.is_some()
			|| self.space_color.is_some()
			|| self.sync_dialog_open()
			|| self.whats_new.is_some()
			|| self.first_run.onboarding.is_some()
			|| self.first_run.restart_ask.is_some()
			|| self.progress_dialog_drawn(cx)
			|| (self.in_lesson() && self.lesson.read(cx).panels.dialog.is_some())
			|| self.file_tools.read(cx).trash.is_some()
			|| self.mock.read(cx).confirm_end.is_some()
			|| self.deadline_detail.read(cx).dialog.is_some()
			|| self.graph.read(cx).all_facts.is_some()
	}

	/// A space's own dialog, or a picture made large, is on the screen: over the space's page or
	/// beside a chat. On another page it is not drawn, so it takes no keys there.
	pub(super) fn progress_dialog_drawn(&self, cx: &gpui_kit::App) -> bool {
		matches!(self.place.shown(), Place::Space { page: SpacePage::Progress, .. } | Place::SavedLesson(_)) && self.progress.read(cx).has_open_modal()
	}

	pub(super) fn has_open_modal(&self, cx: &gpui_kit::App) -> bool {
		self.has_modal_other_than_enlarged(cx) || self.lesson.read(cx).enlarged.is_some()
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
		if action.open {
			if open_waits(&self.here_path(), self.lesson_has_unsent_draft(), self.has_open_modal(cx)) {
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
		self.follow.queue.push(action);
		self.pump_follow_tour(cx);
	}

	/// Runs the next step in the Follow tour queue (single visit or grouped multi-deadline burst).
	fn pump_follow_tour(&mut self, cx: &mut Context<Self>) {
		if !self.view_state.state().follow || self.follow.queue.is_empty() {
			return;
		}
		// Focused pages (lessons, mocks, Ask) hold automatic edits as "Go to", those queued before
		// the learner opened the page too; open dialogs on normal pages queue + pause ("Paused while
		// this is open") and catch up on close.
		if move_waits(&self.here_path(), self.lesson_has_unsent_draft(), false, false) {
			self.hold_queued_visits();
			cx.notify();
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

	/// Empties the queue and keeps its newest visit to another page as the held "Go to", unless a
	/// newer one is held.
	fn hold_queued_visits(&mut self) {
		let newest = std::mem::take(&mut self.follow.queue).into_iter().rev().find(|action| !same_place(&action.page, action.space_id.as_deref(), self.place.shown()));
		if let Some(newest) = newest
			&& self.follow.held.as_ref().is_none_or(|held| held.at_ms <= newest.at_ms)
		{
			self.follow.held = Some(newest);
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
		if !same_place(safe, space_id, self.place.shown()) {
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
		}
		cx.notify();
	}

	/// Explicit click on "Go to", a Follow slip change row, or a clickable Recent row.
	pub(crate) fn follow_go(&mut self, action: AgentActionRecord, cx: &mut Context<Self>) {
		self.follow.held = None;
		self.follow.slip_open = false;
		self.navigate_to_action(&action, true, cx);
	}

	/// Opens the file a pressed step of the slip read, at the page it read. The file can have left
	/// its space since, which a notice says.
	pub(crate) fn follow_open_file(&mut self, file: &StepOpens, cx: &mut Context<Self>) {
		self.follow.slip_open = false;
		let (space_id, file_id) = (SharedString::from(file.space_id.clone()), SharedString::from(file.file_id.clone()));
		if self.file_gone(&space_id, &file_id, cx) {
			self.notify_notice(NoticeSpec { space_color: None, words: "This file is no longer in the space.".into(), error: true, key: None }, cx);
		} else {
			self.open_space_file(space_id, file_id, file.page, cx);
		}
	}

	/// Returns to the page Follow moved the learner away from.
	pub(crate) fn follow_back(&mut self, cx: &mut Context<Self>) {
		if let Some(prev) = self.follow.return_to.take() {
			self.follow.slip_open = false;
			self.go(prev, cx);
		}
	}

	/// Takes Back off the slip when the page it returns to is `gone`.
	pub(super) fn forget_return(&mut self, gone: impl FnOnce(&Self, &Place, &App) -> bool, cx: &mut Context<Self>) {
		if self.follow.return_to.as_ref().is_some_and(|place| gone(self, place, cx)) {
			self.follow.return_to = None;
			cx.notify();
		}
	}

	/// Toggles the Follow slip's expandable past-steps list.
	pub(crate) fn toggle_slip_open(&mut self, cx: &mut Context<Self>) {
		self.follow.slip_open = !self.follow.slip_open;
		cx.notify();
	}

	/// Records that the learner is typing so Follow pauses for `RESUME_MS` before navigating. The
	/// keys of every field come here (`hear_typing`). The Ask box tells its own changes too, so words
	/// that come with no key press (pasted, dictated, or from an input method) count there.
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
			self.follow._tour = Task::ready(());
			self.follow._resume = Task::ready(());
		}
	}

	/// Clears any full-border lit highlights once the learner clicks or focuses on the page.
	pub(crate) fn clear_lit_targets(&mut self, cx: &mut Context<Self>) {
		if self.follow.lit.clear() {
			cx.notify();
		}
	}

	/// Keeps lit target state, `return_to`, and held offers clean when the learner changes pages.
	pub(super) fn follow_on_navigate(&mut self) {
		self.follow.lit.leave_page(&self.here_path());
		if !self.follow.tour_moving || self.follow.return_to.as_ref() == Some(self.place.shown()) {
			self.follow.return_to = None;
		}
		if let Some(held) = &self.follow.held
			&& !held_still(held, self.place.shown(), clock::now_ms())
		{
			self.follow.held = None;
		}
		if let Place::SavedLesson(id) = self.place.shown() {
			self.activity_live.ended_lessons.retain(|ended| ended != id);
			self.activity_live.ended_talks.retain(|ended| ended != id);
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
		let here = self.place.shown();
		let now = clock::now_ms();
		if let Some(held) = &self.follow.held
			&& held_still(held, here, now)
		{
			return (Some(held.clone()), true);
		}
		let offer = go_offer(&self.activity_live.snapshot.recent, self.view_state.state().follow, here, now).cloned();
		(offer, false)
	}

	/// Builds the Quiet Follow slip model when the teacher's sheet is shut and a round is live or just finished.
	pub(super) fn follow_slip_model(&self, cx: &gpui_kit::App) -> Option<FollowSlipModel> {
		let here_path = self.here_path();
		let now = clock::now_ms();
		let round = &self.activity_live.snapshot.round;
		let live_rows = if round.live { round_timeline(round, &self.activity_live.snapshot.recent) } else { self.follow.last_round_rows.clone() };
		let pause_why = follow_pause(self.follow_state(), self.has_open_modal(cx), now);
		let (offer, is_held) = self.active_go_offer();
		let queued = self.follow.queue.last().filter(|action| !same_place(&action.page, action.space_id.as_deref(), self.place.shown()));
		let pause = pause_why.map(|why| (why, queued.cloned().or_else(|| offer.clone())));
		let view = slip_view(SlipInput {
			path: &here_path,
			panel_shut: !popup::is_open(teacher_sheet::SHEET, cx),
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

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{AppContext as _, Keystroke, px, size};
	use gs_json::json;

	use super::*;
	use crate::frame::day_clock::tests::until;
	use crate::headless;
	use crate::records::feed::{Snapshot, tests::scratch_app};

	/// A change to the space `spc_2`'s files, which Follow shows.
	fn change(id: &str, at_ms: i64) -> AgentActionRecord {
		AgentActionRecord {
			id: id.to_owned().into(),
			at: "".into(),
			at_ms,
			agent: "Claude".into(),
			label: "Changed a file".into(),
			space_id: Some("spc_2".into()),
			target: None,
			page: "/space/files".into(),
			removed: false,
			open: false,
			background: false,
			stay: false,
		}
	}

	/// A space's Files and Deadlines are on its one page, so a change there from that page is no visit.
	#[test]
	fn a_change_on_the_page_shown_leaves_no_way_back() {
		let mut cx = headless::context();
		let (_window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| {
			let since = cx.background_executor().now();
			cx.new(|cx| Frame::fixed(Snapshot::waiting(since), window, cx))
		});
		let space = |id: &str| Place::Space { id: id.to_owned().into(), page: SpacePage::Progress };
		let returns_to = |cx: &mut gpui_kit::HeadlessAppContext, from: Place| {
			cx.update(|cx| {
				frame.update(cx, |frame, cx| {
					frame.open_at(from, cx);
					frame.navigate_to_page("/space/files", Some("spc_1"), &["file:f_1".into()], false, cx);
					assert_eq!(*frame.place.shown(), space("spc_1"));
					frame.follow.return_to.clone()
				})
			})
		};
		assert_eq!(returns_to(&mut cx, space("spc_1")), None);
		assert_eq!(returns_to(&mut cx, space("spc_2")), Some(space("spc_2")));
	}

	/// Deleting a space takes Back off the slip when it leads to a chat or a page of that space, and
	/// leaves it alone when it leads elsewhere.
	#[test]
	fn the_way_back_goes_with_the_space_it_leads_to() {
		let mut cx = headless::context();
		let (_window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| {
			let since = cx.background_executor().now();
			cx.new(|cx| Frame::fixed(Snapshot::waiting(since), window, cx))
		});
		let chat = Place::SavedLesson("chat_a".into());
		let graph = Place::Space { id: "spc_1".into(), page: SpacePage::Graph };
		for (from, deleted, stays) in [(chat.clone(), "spc_1", false), (graph, "spc_1", false), (chat, "spc_3", true)] {
			cx.update(|cx| {
				frame.update(cx, |frame, cx| {
					frame.open_at(from.clone(), cx);
					frame.navigate_to_page("/space/files", Some("spc_2"), &[], false, cx);
					let shown = frame.place.shown().clone();
					assert_eq!(frame.follow.return_to, Some(from.clone()));
					let chats = if deleted == "spc_1" { vec!["chat_a".to_owned()] } else { Vec::new() };
					frame.finish_deleted_space(deleted.into(), &chats, cx);
					assert_eq!(frame.follow.return_to, stays.then_some(from), "the way back after {deleted} was deleted");
					assert_eq!(*frame.place.shown(), shown, "the delete moved the window");
				});
			});
		}
	}

	/// Follow waits while a dialog is open. When the learner then opens a chat or a mock, the
	/// window stays there and the newest waiting visit is a "Go to", unless a newer one is held.
	#[test]
	fn a_visit_queued_on_another_page_is_held_once_a_chat_or_a_mock_is_open() {
		let mut cx = headless::context();
		let (window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| {
			let since = cx.background_executor().now();
			cx.new(|cx| Frame::fixed(Snapshot::waiting(since), window, cx))
		});
		let now = clock::now_ms();
		let mock = Place::Mock { space: "spc_1".into(), mock: "mock_1".into() };
		for (opened, already_held, expected) in [
			(Place::SavedLesson("chat_1".into()), None, "second"),
			(mock, None, "second"),
			(Place::SavedLesson("chat_1".into()), Some(change("newer", now + 1)), "newer"),
		] {
			cx.update_window(window, |_, window, cx| {
				frame.update(cx, |frame, cx| {
					frame.open_at(Place::Space { id: "spc_1".into(), page: SpacePage::Progress }, cx);
					frame.show_shortcuts(window, cx);
					frame.handle_agent_action(change("first", now - 1), cx);
					frame.handle_agent_action(change("second", now), cx);
					assert_eq!(frame.follow.queue.len(), 2, "Follow did not wait while a dialog was open");
					frame.shortcuts = None;
					frame.open_at(opened.clone(), cx);
					frame.follow.held = already_held;
					frame.pump_follow_tour(cx);
					assert_eq!(*frame.place.shown(), opened, "Follow took the window out of the page just opened");
					assert!(frame.follow.queue.is_empty(), "the waiting visits were not taken off the queue");
					assert_eq!(frame.follow.held.as_ref().map(|held| held.id.clone()), Some(expected.into()), "the wrong visit is held");
				});
			})
			.unwrap();
		}
	}

	/// The box for the notes folder's path stands for every field outside the Ask box.
	#[test]
	fn typing_in_a_field_holds_the_window_until_the_learner_stops() {
		let (_scratch, app) = scratch_app();
		let space: SharedString = app.stores.spaces.create_space(&json!({ "name": "Wave Optics" })).unwrap()["id"].str_or_empty().to_owned().into();
		let mut cx = headless::context();
		cx.allow_parking();
		let (window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| cx.new(|cx| Frame::new(app, window, cx)));
		until(&mut cx, "the window to open on its first place", |cx| !frame.read(cx).opening && frame.read(cx).feed.read(cx).data().spaces.ready().is_some());
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
		until(&mut cx, "the settings", |cx| frame.read(cx).settings.read(cx).record.ready().is_some());
		cx.update_window(window, |_, window, cx| {
			let settings = frame.read(cx).settings.clone();
			settings.update(cx, |settings, cx| settings.open_vault_field(window, cx));
			window.render_frame(cx);
			assert!(in_text_field(window), "the keys are not in the field");
		})
		.unwrap();

		let now = clock::now_ms();
		let _typed = clock::hold_on_this_thread(now);
		let mut busy_after = |keys: &'static str| {
			cx.update_window(window, |_, window, cx| {
				window.dispatch_keystroke(Keystroke::parse(keys).unwrap(), cx);
				frame.update(cx, |frame, _| frame.follow.busy.take())
			})
			.unwrap()
		};
		assert_eq!(busy_after("cmd-a"), None, "a shortcut counted as typing");
		let typing = Some((now, FollowPause::Type));
		assert_eq!(busy_after("backspace"), typing);
		assert_eq!(busy_after("n"), typing);

		let visit = AgentActionRecord { space_id: Some(space.clone()), ..change("files", now) };
		cx.update(|cx| {
			frame.update(cx, |frame, cx| {
				frame.follow.busy = typing;
				frame.handle_agent_action(visit, cx);
				assert_eq!(*frame.place.shown(), Place::Settings, "Follow took the window away from the field");
				let _stopped = clock::hold_on_this_thread(now + RESUME_MS);
				frame.pump_follow_tour(cx);
				assert_eq!(*frame.place.shown(), Place::Space { id: space, page: SpacePage::Progress }, "Follow did not go on once the typing stopped");
			});
		});
	}
}
