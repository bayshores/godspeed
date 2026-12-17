//! The frame's new spaces: the "+" key makes one with no name, the window makes one by itself
//! while no space is open, and one left as it was made is removed when the window leaves it.

use gpui_kit::{Context, SharedString};

use super::Frame;
use crate::bridge;
use crate::kit::notice::NoticeSpec;
use crate::pages::Place;

impl Frame {
	/// The "+" key: makes a space with no name yet and goes to it, so the learner types at once.
	/// The teacher names it in its first chat.
	pub(crate) fn add_new_space(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		if self.adding_space {
			return;
		}
		(self.adding_space, self.add_space_failed) = (true, false);
		let from = self.place.shown().clone();
		self._add_space = bridge::read(
			cx,
			"add space",
			move || gs_services::spaces::add_new_space(&app).map_err(|failure| failure.error),
			move |frame, result, cx| match result.and_then(|made| made) {
				Ok(space) => {
					frame.adding_space = false;
					let id = SharedString::from(space["id"].str_or_empty().to_owned());
					let shown = frame.place.shown().clone();
					let shown_space = match &shown {
						Place::Space { id, .. } => Some(id.clone()),
						_ => None,
					};
					// Arriving at the "+" page asks before the window shows it, so the "+" page is
					// always a place that wants it.
					if shown == from || shown == Place::NewSpace || shown_space.as_ref() == Some(&id) {
						frame.new_space = Some(id.clone());
						frame.open_when_space_ready(id, cx);
					} else {
						// The learner or Follow went elsewhere while it was made: it is not wanted.
						frame.drop_untouched_spaces(shown_space, cx);
					}
				}
				Err(err) => {
					(frame.adding_space, frame.add_space_failed) = (false, true);
					eprintln!("[space] couldn't add a space: {err}");
					// The "+" page says so itself, with Try again.
					if *frame.place.shown() != Place::NewSpace {
						frame.notify_notice(NoticeSpec { space_color: None, words: "Couldn't add a space. Try again.".into(), error: true, undo: None }, cx);
					}
				}
			},
		);
	}

	/// With every space closed or none made yet, makes a new space to type in, as "+" does, so the
	/// learner never meets a page with nothing to do but add one. A failed try waits for Try again.
	pub(super) fn make_space_if_none(&mut self, cx: &mut Context<Self>) {
		let none_open = self.feed.read(cx).data().spaces.ready().is_some_and(|spaces| spaces.iter().all(|space| space.closed));
		if none_open && self.pending_space.is_none() && !self.add_space_failed {
			self.add_new_space(cx);
		}
	}

	/// Removes each new space the learner left as it was made, but `keep`, the one now shown.
	pub(super) fn drop_untouched_spaces(&self, keep: Option<SharedString>, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		bridge::read(
			cx,
			"drop untouched spaces",
			move || gs_services::spaces::drop_untouched_spaces(&app, keep.as_deref()),
			|frame, result, _| match result.and_then(|removed| removed) {
				Ok(removed) => removed.iter().for_each(|id| frame.drop_space_views(id)),
				Err(err) => eprintln!("[space] couldn't remove an untouched new space: {err}"),
			},
		)
		.detach();
	}
}
