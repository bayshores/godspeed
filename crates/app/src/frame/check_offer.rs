//! The space checks the services propose, which the corner offers one at a time: the learner runs
//! one (the teacher then checks the space) or skips it. A check that ended is told here.

use std::sync::Arc;

use gpui_kit::{Context, SharedString};
use gs_base::events::EventKind;
use gs_json::Json;
use gs_services::outcome::Stop;
use gs_services::spaces::proposals::list_proposals;
use gs_services::spaces::space_checks::{run_approved_check, skip_check};

use super::Frame;
use crate::bridge;
use crate::derive::space_dialog::{SpaceCheckCard, SpaceCheckOffer, check_offers};
use crate::kit::notice::NoticeSpec;
use crate::records::Read;
use crate::records::feed::Snapshot;

/// What can change which checks are proposed.
/// The file queue sends `ProposalsChanged` itself when a file's reading ends.
const OFFER_EVENTS: &[EventKind] = &[EventKind::ProposalsChanged, EventKind::SpaceChecked, EventKind::SpacesChanged, EventKind::DeadlineRequestChanged];

/// What the learner does with an offered check.
#[derive(Clone, Copy)]
pub(crate) enum OfferAnswer {
	Run,
	Skip,
}

impl Frame {
	/// Reads the offers now and again whenever one of `OFFER_EVENTS` comes. A refusal's line goes once
	/// what refused the press may be over: a check ended, or a deadline's request in that space did.
	pub(super) fn watch_check_offers(&mut self, app: &Arc<gs_services::App>, cx: &mut Context<Self>) {
		self.corner._offer_events = bridge::on_event(&app.events, OFFER_EVENTS, cx, |frame: &mut Frame, event, cx| {
			let over = |space_id: &str| event.payload["checkEnded"] == Json::Bool(true) || event.kind == EventKind::DeadlineRequestChanged && event.payload["spaceId"].as_str() == Some(space_id);
			if frame.corner.offer_error.take_if(|(space_id, _)| over(space_id)).is_some() {
				cx.notify();
			}
			frame.reload_check_offers(cx);
		});
		self.reload_check_offers(cx);
	}

	fn reload_check_offers(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.corner._offers_read = bridge::read(cx, "space-check-offers", move || check_offers(&list_proposals(&app)), |frame, offers, cx| match offers {
			Ok(offers) => frame.set_check_offers(offers, cx),
			Err(why) => eprintln!("[space-check] couldn't read the proposed checks: {why}"),
		});
	}

	/// Shows `offers` in the corner. A refusal's line goes when they change, since the press it
	/// refused was on one of the old offers.
	pub(crate) fn set_check_offers(&mut self, offers: Vec<SpaceCheckOffer>, cx: &mut Context<Self>) {
		if self.corner.check_offers == offers {
			return;
		}
		self.corner.offer_error = None;
		self.corner.check_offers = offers;
		cx.notify();
	}

	/// Tells how a check the learner ran ended: what it changed on a corner card, or a notice when
	/// there is nothing to undo.
	pub(super) fn space_checked(&mut self, ended: &Json, cx: &mut Context<Self>) {
		match SpaceCheckCard::from_event(ended) {
			Some(check) => self.push_space_check(check, cx),
			None => self.note_check(ended, cx),
		}
	}

	/// Says in a notice that the check did not finish, or that it changed nothing, with the teacher's
	/// line on what it found.
	fn note_check(&mut self, ended: &Json, cx: &mut Context<Self>) {
		let data = self.feed.read(cx).data();
		let Some(space) = checked_space_name(data, ended["spaceId"].str_or_empty()) else { return };
		let teacher = data.teacher_name();
		let failed = ended["failed"].truthy();
		let words = match ended["said"].as_str() {
			_ if failed => format!("{teacher} couldn't finish checking {space}."),
			Some(said) => format!("{teacher} checked {space}: {said}"),
			None => format!("{teacher} checked {space} and changed nothing."),
		};
		self.notify_notice(NoticeSpec { space_color: None, words: words.into(), error: failed, key: None }, cx);
	}

	/// Runs or skips the check offered for `space_id`. The offer stays, its keys faded, until the
	/// answer comes back; a refusal leaves it with its reason.
	pub(crate) fn answer_check_offer(&mut self, space_id: SharedString, answer: OfferAnswer, cx: &mut Context<Self>) {
		if self.corner.offer_busy {
			return;
		}
		let Some(app) = self.app.clone() else {
			self.corner.check_offers.retain(|offer| offer.space_id != space_id);
			cx.notify();
			return;
		};
		self.corner.offer_busy = true;
		self.corner.offer_error = None;
		let space = space_id.to_string();
		self.corner._offer_answer = bridge::read(
			cx,
			"answer-space-check-offer",
			move || {
				let done = match answer {
					OfferAnswer::Run => run_approved_check(&app, &space),
					OfferAnswer::Skip => skip_check(&app, &space),
				};
				done.map_err(|stop| match stop {
					Stop::Refuse(why) => why,
					Stop::Throw(err) => {
						eprintln!("[space-check] couldn't save the answer for {space}: {err}");
						"Couldn't save that. Try again.".to_owned()
					}
				})
			},
			move |frame, result, cx| {
				frame.corner.offer_busy = false;
				match result.and_then(|done| done) {
					Ok(()) => frame.corner.check_offers.retain(|offer| offer.space_id != space_id),
					Err(why) => {
						eprintln!("[space-check] couldn't answer the offer for {space_id}: {why}");
						frame.corner.offer_error = Some((space_id, SharedString::from(why)));
					}
				}
				cx.notify();
			},
		);
		cx.notify();
	}
}

/// What to call the space a check ran on, or none once that space is deleted: then nothing is left
/// to tell or to undo.
pub(super) fn checked_space_name(data: &Snapshot, space_id: &str) -> Option<SharedString> {
	match &data.spaces {
		Read::Ready(spaces) => spaces.iter().find(|space| space.id.as_ref() == space_id).map(|space| space.name.clone()),
		Read::Waiting { .. } | Read::Failed(_) => Some("the space".into()),
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::frame::day_clock::tests::until;
	use crate::frame::service_notices::tests::open_window;

	/// The offers are the same before and after another space's check ends, and the line that said it
	/// was running goes all the same. The running check's own changes and a file whose reading ends
	/// leave the line, and so does a deadline's request in another space.
	#[test]
	fn a_refusal_goes_when_the_check_that_caused_it_ends() {
		let (_scratch, app, mut cx, _window, frame) = open_window();
		let refused = |cx: &gpui_kit::App| frame.read(cx).corner.offer_error.is_some();
		cx.update(|cx| frame.update(cx, |frame, _| frame.corner.offer_error = Some(("s1".into(), "Another space check is already running.".into()))));
		for (kind, payload) in [(EventKind::SpacesChanged, json!({})), (EventKind::ProposalsChanged, json!({})), (EventKind::DeadlineRequestChanged, json!({ "spaceId": "s2" }))] {
			app.events.emit(kind, payload);
			cx.run_until_parked();
			assert!(cx.update(|cx| refused(cx)), "{kind:?} took the line while the check still ran");
		}
		app.events.emit(EventKind::ProposalsChanged, json!({ "checkEnded": true }));
		until(&mut cx, "the refusal to go", |cx| !refused(cx));
		cx.update(|cx| frame.update(cx, |frame, _| frame.corner.offer_error = Some(("s1".into(), "Another check or request is already running on this space.".into()))));
		app.events.emit(EventKind::DeadlineRequestChanged, json!({ "spaceId": "s1" }));
		until(&mut cx, "the request's refusal to go", |cx| !refused(cx));
	}

	/// The learner pressed Run check, so a check that changed nothing says so, in one notice. There
	/// is nothing to undo, so no card comes with it.
	#[test]
	fn a_check_that_changed_nothing_is_told_in_one_notice() {
		let (_scratch, app, mut cx, _window, frame) = open_window();
		let space = app.stores.spaces.create_space(&json!({ "name": "Calculus" })).unwrap()["id"].str_or_empty().to_owned();
		app.events.emit(EventKind::SpacesChanged, json!({}));
		until(&mut cx, "the space to be read", |cx| frame.read(cx).feed.read(cx).data().spaces.ready().is_some_and(|spaces| spaces.iter().any(|read| read.id.as_ref() == space.as_str())));
		for (checked, said) in [("deleted", Json::Null), (space.as_str(), json!("Midterm 2 looks cancelled.")), (space.as_str(), Json::Null)] {
			app.events.emit(EventKind::SpaceChecked, json!({ "spaceId": checked, "agent": "Teacher", "said": said }));
		}
		until(&mut cx, "the notices about the checks", |cx| frame.read(cx).notice_words().len() >= 2);
		cx.update(|cx| {
			let frame = frame.read(cx);
			let teacher = frame.feed.read(cx).data().teacher_name();
			let told: Vec<String> = frame.notice_words().iter().map(ToString::to_string).collect();
			assert_eq!(told, [format!("{teacher} checked Calculus: Midterm 2 looks cancelled."), format!("{teacher} checked Calculus and changed nothing.")]);
			assert!(frame.corner.space_checks.is_empty(), "a card offers to undo nothing");
		});
	}
}
