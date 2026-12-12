//! Corner upkeep cards (the gap card and `OverdueCard`) and live `ask_teacher`: owns the per-window
//! dismissed-gap set, multi-overdue tick selection, single-send save guards, and error lines.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::{AnyElement, Context, SharedString, Task, Window, px};
use gs_core::messages::input_events::ChatInput;
use gs_services::outcome::Stop;
use gs_services::spaces::deadline_requests::not_yet;
use gs_services::spaces::gaps::answer_gap as save_answer_gap;
use gs_services::spaces::space_checks::undo_check;
use gs_services::turns::lessons::create_chat;
use gs_services::turns::learner_sent::SentFrom;

use super::Frame;
use super::check_offer::OfferAnswer;
use crate::bridge;
use crate::derive::gap_card::{corner_cards_held, gap_to_show, overdue_to_ask, update_line};
use crate::derive::space_dialog::{SpaceCheckCard, SpaceCheckOffer, add_check, undone_words};
use crate::kit::home_gap::{GapCardModel, gap_card};
use crate::kit::home_overdue::{OverdueModel, overdue_notice};
use crate::kit::notice::NoticeSpec;
use crate::kit::one_window::right_column::RightGapData;
use crate::kit::space_check::{SpaceCheckMode, SpaceCheckOfferView, SpaceCheckView, space_check_card, space_check_offer_card};
use crate::pages::{Place, SpacePage};
use crate::records::feed::Feed;
use crate::records::send::send_input;

const CHECK_UNDONE_LEAVE: Duration = Duration::from_secs(3);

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
	/// Active background space upkeep check cards (`EventKind::SpaceChecked`), keyed by space id.
	pub(super) space_checks: Vec<(SpaceCheckCard, SpaceCheckMode)>,
	/// The space checks the services propose; the first one is offered.
	pub(super) check_offers: Vec<SpaceCheckOffer>,
	pub(super) offer_busy: bool,
	/// Why the last Run check or Skip was refused, with the space it was for.
	pub(super) offer_error: Option<(SharedString, SharedString)>,
	/// Monotonic change count so cached Home models rebuild when overdue state changes.
	pub(super) version: u64,
	_gap_save: Task<()>,
	_overdue_save: Task<()>,
	next_ask: u64,
	asks: HashMap<u64, Task<()>>,
	_check_undo: HashMap<SharedString, Task<()>>,
	pub(super) _offer_events: Task<()>,
	pub(super) _offers_read: Task<()>,
	pub(super) _offer_answer: Task<()>,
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
			space_checks: Vec::new(),
			check_offers: Vec::new(),
			offer_busy: false,
			offer_error: None,
			version: 0,
			_gap_save: Task::ready(()),
			_overdue_save: Task::ready(()),
			next_ask: 0,
			asks: HashMap::new(),
			_check_undo: HashMap::new(),
			_offer_events: Task::ready(()),
			_offers_read: Task::ready(()),
			_offer_answer: Task::ready(()),
		}
	}
}

impl Frame {
	/// Hands `line` to the teacher: opens the teacher's sheet to watch at once, and when live services
	/// are attached creates a real chat (scoped to `space_id` when given, otherwise the current
	/// default space) and dispatches the turn. The same ask left from a failure gives way to it; a
	/// new failure lists it again.
	pub(crate) fn ask_teacher(&mut self, line: SharedString, space_id: Option<SharedString>, cx: &mut Context<Self>) {
		let space = space_id.filter(|id| !id.is_empty()).or_else(|| self.new_chat_space_id(cx).map(SharedString::from));
		self.forget_unsent_ask(&line, space.as_deref(), cx);
		self.stay_and_watch(line.clone(), cx);
		let Some(app) = self.app.clone() else { return };
		let prompt = line.to_string();
		let failed_space = space.clone();
		let space = space.map(|id| id.to_string());
		self.corner.next_ask = self.corner.next_ask.wrapping_add(1);
		let ask_id = self.corner.next_ask;
		let task = bridge::run(
			cx,
			"ask teacher",
			async move {
				let app_create = app.clone();
				let prompt_create = prompt.clone();
				let chat = gs_base::tasks::spawn_blocking("create chat", move || create_chat(&app_create, &prompt_create, space.as_deref()))
					.await
					.map_err(|err| err.to_string())??;
				let chat_id = chat["id"].str_or_empty().to_owned();
				send_input(&app, &chat_id, ChatInput::Text { text: prompt, attachments: None, about: None }, SentFrom::Window).await.map(|()| chat_id).map_err(|not_sent| not_sent.sentence)
			},
			move |frame, result, cx| {
				frame.corner.asks.remove(&ask_id);
				match result {
					Ok(Ok(chat_id)) => {
						frame.asked_chat_made(&line, chat_id.into(), cx);
						frame.reload_activity(cx);
					}
					Ok(Err(why)) | Err(why) => {
						eprintln!("[ask] couldn't ask the teacher: {why}");
						frame.note_unsent_ask(line, failed_space, cx);
						frame.notify_notice(NoticeSpec { space_color: None, words: "Couldn't reach the teacher. Try again.".into(), error: true, undo: None }, cx);
					}
				}
			},
		);
		self.corner.asks.insert(ask_id, task);
	}

	/// Hands a space's missing-deadline gap to the teacher as `Update <space>` scoped to `space_id`
	/// and hides its card for this run of the window.
	pub(crate) fn ask_gap_update(&mut self, key: SharedString, space_id: SharedString, space_name: SharedString, cx: &mut Context<Self>) {
		self.corner.gap_updated.insert(key);
		self.corner.gap_error = None;
		self.corner.version += 1;
		self.ask_teacher(update_line(&space_name).into(), Some(space_id), cx);
		cx.notify();
	}

	/// Waves off a space's missing-deadline gap via `answer_gap`, guarding against double sends.
	pub(crate) fn answer_gap(&mut self, space_id: SharedString, key: SharedString, cx: &mut Context<Self>) {
		if self.corner.gap_busy {
			return;
		}
		self.corner.gap_error = None;
		self.corner.version += 1;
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
				frame.corner.version += 1;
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
		self.corner.version += 1;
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
					Ok(()) => frame.finish_closed_space(space_id, name, color, cx),
					Err(why) => {
						eprintln!("[gap] couldn't close space {space_id}: {why}");
						frame.corner.gap_error = Some((gap_key, why.into()));
					}
				}
				frame.corner.version += 1;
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

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_overdue_error_fixture(&mut self, why: &str, cx: &mut Context<Self>) {
		self.corner.overdue_error = Some(why.to_owned().into());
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

	/// Records an upkeep check card (`EventKind::SpaceChecked`), replacing any earlier card for
	/// the same space.
	pub(crate) fn push_space_check(&mut self, check: SpaceCheckCard, cx: &mut Context<Self>) {
		let mut cards: Vec<SpaceCheckCard> = self.corner.space_checks.iter().map(|(c, _)| c.clone()).collect();
		let prev_modes: HashMap<SharedString, SpaceCheckMode> = self.corner.space_checks.drain(..).map(|(c, m)| (c.run, m)).collect();
		add_check(&mut cards, check.clone());
		self.corner.space_checks = cards
			.into_iter()
			.map(|c| {
				let mode = if c.run == check.run { SpaceCheckMode::Ready } else { prev_modes.get(&c.run).cloned().unwrap_or(SpaceCheckMode::Ready) };
				(c, mode)
			})
			.collect();
		cx.notify();
	}

	/// Removes one SpaceCheck card permanently from the corner stack.
	pub(crate) fn dismiss_space_check(&mut self, run: &SharedString, cx: &mut Context<Self>) {
		self.corner.space_checks.retain(|(c, _)| &c.run != run);
		self.corner._check_undo.remove(run);
		cx.notify();
	}

	/// Undoes a SpaceCheck run via `gs_services::spaces::space_checks::undo_check`.
	pub(crate) fn undo_space_check(&mut self, space_id: SharedString, run: SharedString, cx: &mut Context<Self>) {
		let Some((_, mode)) = self.corner.space_checks.iter_mut().find(|(c, _)| c.run == run) else { return };
		if matches!(mode, SpaceCheckMode::Busy | SpaceCheckMode::Undone { .. }) {
			return;
		}
		*mode = SpaceCheckMode::Busy;
		let Some(app) = self.app.clone() else {
			*mode = SpaceCheckMode::Undone { title: "Undone".into(), left: None };
			cx.notify();
			return;
		};
		let (sp, run_str, run_key) = (space_id.to_string(), run.to_string(), run.clone());
		let task = bridge::read(
			cx,
			"undo-space-check",
			move || match undo_check(&app, &sp, &run_str) {
				Ok(answer) => Ok(answer),
				Err(Stop::Refuse(msg) | Stop::Throw(msg)) => Err(msg),
			},
			move |frame, result, cx| {
				frame.corner._check_undo.remove(&run_key);
				let Some((_, mode)) = frame.corner.space_checks.iter_mut().find(|(c, _)| c.run == run_key) else { return };
				match result.and_then(|r| r) {
					Ok(answer) => {
						let (title, left) = undone_words(&answer);
						*mode = SpaceCheckMode::Undone { title, left };
						let dismiss_run = run_key.clone();
						let timer = cx.spawn(async move |frame, cx| {
							cx.background_executor().timer(CHECK_UNDONE_LEAVE).await;
							frame.update(cx, |frame, cx| frame.dismiss_space_check(&dismiss_run, cx)).unwrap_or_default();
						});
						frame.corner._check_undo.insert(run_key, timer);
					}
					Err(why) => {
						eprintln!("[space-check] couldn't undo {run_key}: {why}");
						*mode = SpaceCheckMode::Error(SharedString::from(why));
					}
				}
				cx.notify();
			},
		);
		self.corner._check_undo.insert(run, task);
		cx.notify();
	}

	/// Returns the inline right-column teacher question card data for One Window Home (`None`) or
	/// a Space (`Some(space_id)`), including rhythm gaps so they appear cleanly at the top of the
	/// right column instead of floating in the bottom corner.
	/// Builds at most one persistent corner upkeep card (`SpaceCheck`, the gap card, or `OverdueCard`
	/// on non-Home pages) stacked directly above `NoticeStack`.
	pub(super) fn corner_cards_drawn(&self, window: &Window, cx: &Context<Self>) -> Vec<AnyElement> {
		let place = self.place.shown();
		if corner_cards_held(place) {
			return Vec::new();
		}
		let data = self.feed.read(cx).data();
		if let Some((check, mode)) = self.corner.space_checks.first() {
			let space_name = data
				.spaces
				.ready()
				.and_then(|spaces| spaces.iter().find(|s| s.id == check.space_id))
				.map_or_else(|| SharedString::from("a space"), |s| s.name.clone());
			let (open_frame, open_space) = (cx.entity(), check.space_id.clone());
			let (undo_frame, undo_space, undo_run) = (cx.entity(), check.space_id.clone(), check.run.clone());
			let (close_frame, close_run) = (cx.entity(), check.run.clone());
			return vec![space_check_card(
				SpaceCheckView {
					check: check.clone(),
					teacher: data.teacher_name(),
					space_name,
					mode: mode.clone(),
					on_open: Rc::new(move |_, cx| {
						open_frame.update(cx, |frame, cx| frame.go(Place::Space { id: open_space.clone(), page: SpacePage::Progress }, cx));
					}),
					on_undo: Rc::new(move |_, cx| undo_frame.update(cx, |frame, cx| frame.undo_space_check(undo_space.clone(), undo_run.clone(), cx))),
					on_close: Rc::new(move |_, cx| close_frame.update(cx, |frame, cx| frame.dismiss_space_check(&close_run, cx))),
				},
				cx,
			)];
		}
		if let Some(offer) = self.corner.check_offers.first() {
			let (skip_frame, run_frame, space) = (cx.entity(), cx.entity(), offer.space_id.clone());
			let skip_space = space.clone();
			return vec![space_check_offer_card(
				SpaceCheckOfferView {
					offer: offer.clone(),
					busy: self.corner.offer_busy,
					error: self.corner.offer_error.as_ref().filter(|(of, _)| of == &offer.space_id).map(|(_, why)| why.clone()),
					on_skip: Rc::new(move |_, cx| skip_frame.update(cx, |frame, cx| frame.answer_check_offer(skip_space.clone(), OfferAnswer::Skip, cx))),
					on_run: Rc::new(move |_, cx| run_frame.update(cx, |frame, cx| frame.answer_check_offer(space.clone(), OfferAnswer::Run, cx))),
				},
				cx,
			)];
		}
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
		// On Home the right column lists late deadlines inline; on other pages overdue deadlines
		// wait here.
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
					},
					max_w,
					cx,
				)
			{
				return vec![card];
			}
		}
		Vec::new()
	}
}

/// Derives the top right-column teacher question card for Home (`None`) or a specific Space (`Some`).
pub(super) fn right_column_gap(feed: &Feed, corner: &CornerState, space_filter: Option<&str>) -> Option<RightGapData> {
	let data = feed.data();
	let (spaces, deadlines) = (data.spaces.ready()?, data.deadlines.ready()?);
	let open_ids: HashSet<&str> = spaces.iter().filter(|s| !s.closed).map(|s| s.id.as_ref()).collect();
	let gap = deadlines.gaps.iter().find(|gap| {
		open_ids.contains(gap.space_id.as_str())
			&& !corner.gap_updated.contains(gap.key.as_str())
			&& space_filter.is_none_or(|target| gap.space_id.as_str() == target)
	})?;
	let space = spaces.iter().find(|s| !s.closed && s.id.as_ref() == gap.space_id.as_str());
	Some(RightGapData {
		gap: gap.clone(),
		space_name: space.map(|s| s.name.clone()).unwrap_or_default(),
		space_color: space.map_or(0, |s| s.color_index),
		teacher: data.teacher_name(),
		busy: corner.gap_busy,
		error: corner.gap_error.as_ref().filter(|(k, _)| k.as_ref() == gap.key.as_str()).map(|(_, msg)| msg.clone()),
	})
}
