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
const OFFER_EVENTS: &[EventKind] = &[EventKind::ProposalsChanged, EventKind::SpaceChecked, EventKind::SpacesChanged];

/// What the learner does with an offered check.
#[derive(Clone, Copy)]
pub(crate) enum OfferAnswer {
	Run,
	Skip,
}

impl Frame {
	/// Reads the offers now and again whenever one of `OFFER_EVENTS` comes.
	pub(super) fn watch_check_offers(&mut self, app: &Arc<gs_services::App>, cx: &mut Context<Self>) {
		self.corner._offer_events = bridge::on_event(&app.events, OFFER_EVENTS, cx, |frame: &mut Frame, _, cx| frame.reload_check_offers(cx));
		self.reload_check_offers(cx);
	}

	fn reload_check_offers(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.corner._offers_read = bridge::read(cx, "space-check-offers", move || check_offers(&list_proposals(&app)), |frame, offers, cx| match offers {
			Ok(offers) => frame.set_check_offers(offers, cx),
			Err(why) => eprintln!("[space-check] couldn't read the proposed checks: {why}"),
		});
	}

	/// Shows `offers` in the corner. A refusal's line goes when the offers change: what refused
	/// the press (another check running) may be over.
	pub(crate) fn set_check_offers(&mut self, offers: Vec<SpaceCheckOffer>, cx: &mut Context<Self>) {
		if self.corner.check_offers == offers {
			return;
		}
		self.corner.offer_error = None;
		self.corner.check_offers = offers;
		cx.notify();
	}

	/// Tells how a check the learner ran ended: what it changed on a corner card, or a notice that it
	/// did not finish.
	pub(super) fn space_checked(&mut self, ended: &Json, cx: &mut Context<Self>) {
		if ended["failed"].truthy() {
			self.note_failed_check(ended["spaceId"].str_or_empty(), cx);
		} else if let Some(check) = SpaceCheckCard::from_event(ended) {
			self.push_space_check(check, cx);
		}
	}

	/// Says in a notice that the check the learner ran on `space_id` did not finish.
	fn note_failed_check(&mut self, space_id: &str, cx: &mut Context<Self>) {
		let data = self.feed.read(cx).data();
		let Some(space) = checked_space_name(data, space_id) else { return };
		let words = format!("{} couldn't finish checking {space}.", data.teacher_name());
		self.notify_notice(NoticeSpec { space_color: None, words: words.into(), error: true, key: None }, cx);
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
