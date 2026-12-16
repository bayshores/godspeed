//! The learner's answer to the offer to move a new chat into the space the teacher said it fits.

use gpui_kit::{Context, SharedString, Task};
use gs_json::json;
use gs_services::spaces::{move_chat_to_fitting_space, update_space};

use super::lesson::LessonPage;
use crate::bridge;

/// How the offer's card stands while its answer is on its way.
pub(crate) struct MoveOfferUi {
	/// Move it there or Keep it here is on its way to the services.
	pub(crate) busy: bool,
	/// Why the last answer did not go through.
	pub(crate) error: Option<SharedString>,
	_answer: Task<()>,
}

impl Default for MoveOfferUi {
	fn default() -> Self {
		MoveOfferUi { busy: false, error: None, _answer: Task::ready(()) }
	}
}

impl LessonPage {
	/// Moves the chat into the space it fits. The new space it leaves is removed when it holds
	/// nothing else, and then the window drops the views it kept for it.
	pub(crate) fn move_to_fitting_space(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(chat_id)) = (self.app.clone(), self.chat_id.clone()) else { return };
		let id = chat_id.to_string();
		let answer = bridge::run(
			cx,
			"lesson-move-to-fit",
			async move { move_chat_to_fitting_space(&app, &id).await.map_err(|failure| failure.error) },
			move |page, result, cx| {
				page.move_offer.busy = false;
				match result.and_then(|moved| moved) {
					Ok(moved) => {
						page.space = Some(moved.to.into());
						if let (Some(removed), Some(frame)) = (moved.removed, page.frame.upgrade()) {
							cx.defer(move |cx| frame.update(cx, |frame, _| frame.drop_space_views(&removed)));
						}
						page.feed.update(cx, |feed, cx| feed.read_lessons(cx));
						page.reload_chat(chat_id, cx);
					}
					Err(why) => page.move_offer.error = Some(why.into()),
				}
				cx.notify();
			},
		);
		self.move_offer = MoveOfferUi { busy: true, error: None, _answer: answer };
		cx.notify();
	}

	/// Keeps the chat in its new space: the space no longer says where it fits, so the offer goes.
	pub(crate) fn keep_chat_here(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(space)) = (self.app.clone(), self.space.clone()) else { return };
		let answer = bridge::read(
			cx,
			"lesson-keep-here",
			move || update_space(&app, &space, &json!({ "fits": null })).map(drop).map_err(|failure| failure.error),
			|page, result, cx| {
				page.move_offer.busy = false;
				page.move_offer.error = result.and_then(|kept| kept).err().map(Into::into);
				cx.notify();
			},
		);
		self.move_offer = MoveOfferUi { busy: true, error: None, _answer: answer };
		cx.notify();
	}
}
