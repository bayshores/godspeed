//! Corner upkeep cards (`GapCard` and `OverdueCard`) and live `ask_teacher`: owns the per-window
//! dismissed-gap set, multi-overdue tick selection, single-send save guards, and error lines.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::{AnyElement, Context, SharedString, Task, Window, px};
use gs_core::messages::input_events::{ChatInput, TurnInput};
use gs_services::spaces::deadline_requests::not_yet;
use gs_services::spaces::gaps::answer_gap as save_answer_gap;
use gs_services::talk::create_talk_chat;
use gs_services::turns::chat_handler::handle_chat_input;

use super::Frame;
use crate::bridge;
use crate::derive::gap_card::{corner_cards_held, gap_to_show, overdue_to_ask, update_line};
use crate::kit::home_gap::{GapCardModel, gap_card};
use crate::kit::home_overdue::{OverdueModel, overdue_notice};
use crate::kit::notice::NoticeSpec;
use crate::kit::popup::OnAction;
use crate::pages::Place;

/// Window-scoped state for the persistent corner cards above `NoticeStack`.
pub(super) struct CornerState {
	/// Missing-deadline gap keys handed to the teacher during this run of the window.
	pub(super) gap_updated: HashSet<SharedString>,
	pub(super) gap_busy: bool,
	/// Last gap save failure, scoped to the gap key that failed so other gaps never inherit it.
	pub(super) gap_error: Option<(SharedString, SharedString)>,
	/// Overdue deadline ids ticked in a multi-item overdue notice.
	pub(super) overdue_ticked: HashSet<SharedString>,
	pub(super) overdue_busy: bool,
	pub(super) overdue_error: Option<SharedString>,
	/// Monotonic change count so cached Home models rebuild when overdue state changes.
	pub(super) version: u64,
	_gap_save: Task<()>,
	_overdue_save: Task<()>,
	_ask: Task<()>,
}

impl Default for CornerState {
	fn default() -> Self {
		Self {
			gap_updated: HashSet::new(),
			gap_busy: false,
			gap_error: None,
			overdue_ticked: HashSet::new(),
			overdue_busy: false,
			overdue_error: None,
			version: 0,
			_gap_save: Task::ready(()),
			_overdue_save: Task::ready(()),
			_ask: Task::ready(()),
		}
	}
}

impl Frame {
	/// Hands `line` to the teacher: opens Activity to watch immediately, and when live services
	/// are attached creates a real talk chat and dispatches the turn.
	pub(crate) fn ask_teacher(&mut self, line: SharedString, cx: &mut Context<Self>) {
		self.stay_and_watch(line.clone(), cx);
		let Some(app) = self.app.clone() else { return };
		let prompt = line.to_string();
		self.corner._ask = bridge::run(
			cx,
			"ask teacher",
			async move {
				let app_create = app.clone();
				let prompt_create = prompt.clone();
				let chat = gs_base::tasks::spawn_blocking("create talk chat", move || create_talk_chat(&app_create, &prompt_create, None))
					.await
					.map_err(|err| err.to_string())??;
				let chat_id = chat["id"].str_or_empty().to_owned();
				let reply = handle_chat_input(&app, &chat_id, TurnInput::Chat(ChatInput::Text { text: prompt, attachments: None, about: None })).await;
				if reply.ok() { Ok(chat_id) } else { Err(reply.text()) }
			},
			|frame, result, cx| match result {
				Ok(Ok(_chat_id)) => cx.notify(),
				Ok(Err(why)) | Err(why) => {
					eprintln!("[ask] couldn't ask the teacher: {why}");
					frame.notify_notice(NoticeSpec { space_color: None, words: "Couldn't reach the teacher. Try again.".into(), error: true, undo: None }, cx);
				}
			},
		);
	}

	/// Hands a space's missing-deadline gap to the teacher as `Update <space>` and hides its card
	/// for this run of the window.
	pub(crate) fn ask_gap_update(&mut self, key: SharedString, space_name: SharedString, cx: &mut Context<Self>) {
		self.corner.gap_updated.insert(key);
		self.corner.gap_error = None;
		self.corner.version += 1;
		self.ask_teacher(update_line(&space_name).into(), cx);
		cx.notify();
	}

	/// Waves off a space's missing-deadline gap via `answer_gap`, guarding against double sends.
	pub(crate) fn answer_gap(&mut self, space_id: SharedString, key: SharedString, cx: &mut Context<Self>) {
		if self.corner.gap_busy {
			return;
		}
		self.corner.gap_error = None;
		let Some(app) = self.app.clone() else {
			self.feed.update(cx, |feed, cx| feed.wave(&key, cx));
			cx.notify();
			return;
		};
		self.corner.gap_busy = true;
		let (sp, gap_key, err_key) = (space_id.to_string(), key.to_string(), key);
		self.corner._gap_save = bridge::read(
			cx,
			"answer gap",
			move || save_answer_gap(&app, &sp, &gap_key).map_err(|stop| format!("{stop:?}")),
			move |frame, result, cx| {
				frame.corner.gap_busy = false;
				match result.and_then(|saved| saved) {
					Ok(()) => frame.feed.update(cx, |feed, cx| feed.reload_deadlines(cx)),
					Err(why) => {
						eprintln!("[gap] couldn't save gap answer: {why}");
						frame.corner.gap_error = Some((err_key, "Couldn't save that. Try again.".into()));
					}
				}
				cx.notify();
			},
		);
		cx.notify();
	}

	/// Closes a space directly from its "Is <space> over?" corner card and raises an Undo notice.
	pub(crate) fn close_space_from_gap(&mut self, gap_key: SharedString, space_id: SharedString, name: SharedString, color: usize, cx: &mut Context<Self>) {
		if self.corner.gap_busy {
			return;
		}
		self.corner.gap_error = None;
		let Some(app) = self.app.clone() else {
			if self.place.shown().space() == Some(&space_id) {
				self.go(Place::Home, cx);
			}
			self.notify_notice(NoticeSpec { space_color: Some(color), words: format!("Closed {name}.").into(), error: false, undo: None }, cx);
			return;
		};
		self.corner.gap_busy = true;
		let id_str = space_id.to_string();
		self.corner._gap_save = bridge::read(
			cx,
			"close space from gap",
			move || gs_services::spaces::update_space(&app, &id_str, &gs_json::json!({ "closed": true })).map(|_| ()).map_err(|failure| failure.error),
			move |frame, result, cx| {
				frame.corner.gap_busy = false;
				match result.and_then(|saved| saved) {
					Ok(()) => {
						if frame.place.shown().space() == Some(&space_id) {
							frame.go(Place::Home, cx);
						}
						let entity = cx.entity();
						let reopen_id = space_id.clone();
						let undo: OnAction = Rc::new(move |_, cx| {
							entity.update(cx, |frame, cx| frame.reopen_space(reopen_id.clone(), cx));
						});
						frame.notify_notice(NoticeSpec { space_color: Some(color), words: format!("Closed {name}.").into(), error: false, undo: Some(undo) }, cx);
					}
					Err(why) => {
						eprintln!("[gap] couldn't close space {space_id}: {why}");
						frame.corner.gap_error = Some((gap_key, why.into()));
					}
				}
				cx.notify();
			},
		);
		cx.notify();
	}

	/// Toggles one deadline's checkbox in a multi-item overdue notice.
	pub(crate) fn toggle_overdue_tick(&mut self, id: SharedString, cx: &mut Context<Self>) {
		if !self.corner.overdue_ticked.remove(&id) {
			self.corner.overdue_ticked.insert(id);
		}
		self.corner.version += 1;
		cx.notify();
	}

	/// Drops `ids` from the multi-item overdue selection once they are marked done.
	pub(crate) fn clear_overdue_ticks(&mut self, ids: &[SharedString], cx: &mut Context<Self>) {
		for id in ids {
			self.corner.overdue_ticked.remove(id);
		}
		self.corner.overdue_error = None;
		self.corner.version += 1;
		cx.notify();
	}

	/// Records "Not yet" for each `(space_id, deadline_id)` so godspeed stops asking about them.
	pub(crate) fn overdue_not_yet(&mut self, targets: Vec<(SharedString, SharedString)>, cx: &mut Context<Self>) {
		if self.corner.overdue_busy || targets.is_empty() {
			return;
		}
		self.corner.overdue_error = None;
		let Some(app) = self.app.clone() else {
			self.feed.update(cx, |feed, cx| {
				for (_, id) in &targets {
					feed.mark_not_yet_local(id, cx);
				}
			});
			for (_, id) in &targets {
				self.corner.overdue_ticked.remove(id);
			}
			self.corner.version += 1;
			cx.notify();
			return;
		};
		self.corner.overdue_busy = true;
		self.corner.version += 1;
		let pairs: Vec<(String, String)> = targets.iter().map(|(sp, dl)| (sp.to_string(), dl.to_string())).collect();
		self.corner._overdue_save = bridge::read(
			cx,
			"overdue not yet",
			move || {
				let mut any_saved = false;
				for (sp, dl) in &pairs {
					if let Err(stop) = not_yet(&app, sp, dl) {
						return (any_saved, Err(format!("{stop:?}")));
					}
					any_saved = true;
				}
				(any_saved, Ok(()))
			},
			move |frame, result, cx| {
				frame.corner.overdue_busy = false;
				match result {
					Ok((any_saved, Ok(()))) => {
						for (_, id) in &targets {
							frame.corner.overdue_ticked.remove(id);
						}
						if any_saved {
							frame.feed.update(cx, |feed, cx| feed.reload_deadlines(cx));
						}
					}
					Ok((any_saved, Err(why))) => {
						eprintln!("[overdue] couldn't save Not yet: {why}");
						if any_saved {
							frame.feed.update(cx, |feed, cx| feed.reload_deadlines(cx));
						}
						frame.corner.overdue_error = Some("Couldn't save that. Try again.".into());
					}
					Err(why) => {
						eprintln!("[overdue] couldn't save Not yet: {why}");
						frame.corner.overdue_error = Some("Couldn't save that. Try again.".into());
					}
				}
				frame.corner.version += 1;
				cx.notify();
			},
		);
		cx.notify();
	}

	/// Builds at most one persistent corner upkeep card (`GapCard`, or `OverdueCard` on non-Home
	/// pages when no gap waits) stacked directly above `NoticeStack`. Showing one quiet card at a
	/// time keeps the bottom of the page clear; answering it surfaces the next one immediately.
	pub(super) fn corner_cards_drawn(&self, window: &Window, cx: &Context<Self>) -> Vec<AnyElement> {
		let place = self.place.shown();
		if corner_cards_held(place) || (matches!(place, Place::Space { page: crate::pages::SpacePage::Files, .. }) && self.files.read(cx).boxes_shown()) {
			return Vec::new();
		}
		let data = self.feed.read(cx).data();
		let (Some(spaces), Some(deadlines)) = (data.spaces.ready(), data.deadlines.ready()) else {
			return Vec::new();
		};
		let max_w = (window.viewport_size().width - px(32.)).max(px(200.)).min(px(560.));
		let color_of = |space_id: &str| spaces.iter().find(|s| !s.closed && s.id.as_ref() == space_id).map_or(0, |s| s.color_index);
		let open_ids: HashSet<&str> = spaces.iter().filter(|s| !s.closed).map(|s| s.id.as_ref()).collect();
		if let Some(gap) = gap_to_show(&deadlines.gaps, place, &open_ids, &self.corner.gap_updated) {
			let space = spaces.iter().find(|s| !s.closed && s.id.as_ref() == gap.space_id.as_str());
			let space_name = space.map(|s| s.name.clone()).unwrap_or_default();
			let space_color = space.map_or(0, |s| s.color_index);
			return vec![gap_card(
				GapCardModel {
					frame: cx.entity(),
					gap: gap.clone(),
					space_name,
					space_color,
					teacher: data.teacher_name(),
					busy: self.corner.gap_busy,
					error: self.corner.gap_error.as_ref().filter(|(k, _)| k.as_ref() == gap.key.as_str()).map(|(_, msg)| msg.clone()),
				},
				max_w,
				cx,
			)];
		}
		// On Home, overdue deadlines render inline under This week; on other pages they wait here.
		if *place != Place::Home {
			let overdue: Vec<_> = overdue_to_ask(&deadlines.open, &deadlines.overdue_asked, self.now)
				.into_iter()
				.map(|d| (d.clone(), color_of(&d.space_id)))
				.collect();
			if !overdue.is_empty()
				&& let Some(card) = overdue_notice(
					OverdueModel {
						frame: cx.entity(),
						deadlines: overdue,
						ticked: self.corner.overdue_ticked.clone(),
						busy: self.corner.overdue_busy,
						error: self.corner.overdue_error.clone(),
						floating: true,
					},
					Some(max_w),
					cx,
				)
			{
				return vec![card];
			}
		}
		Vec::new()
	}
}
