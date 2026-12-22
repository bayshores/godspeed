//! The frame's new spaces: the "+" key makes one with no name, the window makes one by itself
//! while no space is open, and one left as it was made is removed when the window leaves it.

use gpui_kit::{Context, SharedString};

use super::Frame;
use super::one_window::Filling;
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
					let shown = frame.place.shown();
					// Arriving at the "+" page asks before the window shows it, so the "+" page is
					// always a place that wants it.
					if *shown == from || *shown == Place::NewSpace || matches!(shown, Place::Space { id: at, .. } if *at == id) {
						frame.new_space = Some(id.clone());
						frame.open_when_space_ready(id, cx);
					} else {
						// The learner or Follow went elsewhere while it was made: it is not wanted.
						frame.drop_untouched_spaces(cx);
					}
				}
				Err(err) => {
					(frame.adding_space, frame.add_space_failed) = (false, true);
					eprintln!("[space] couldn't add a space: {err}");
					// The "+" page says so itself, with Try again.
					if *frame.place.shown() != Place::NewSpace {
						frame.notify_notice(NoticeSpec { space_color: None, words: "Couldn't add a space. Try again.".into(), error: true, key: None }, cx);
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

	/// Removes each new space the learner left as it was made. The one shown stays, and so do the
	/// one about to open and each with an open picker or with files still on their way into it.
	/// Nothing is removed while a new space is being made, or on the "+" page, which makes one: until
	/// the window opens it, it looks like one left. The move into it removes the others.
	pub(super) fn drop_untouched_spaces(&self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let shown = self.place.shown();
		if self.adding_space || *shown == Place::NewSpace {
			return;
		}
		let filling = cx.default_global::<Filling>().0.clone();
		let keep: Vec<String> = self.travel_space_for(shown, cx).iter().chain(&self.pending_space).chain(&filling).map(SharedString::to_string).collect();
		bridge::read(
			cx,
			"drop untouched spaces",
			move || gs_services::spaces::drop_untouched_spaces(&app, &keep),
			|frame, result, cx| match result.and_then(|removed| removed) {
				Ok(removed) => frame.forget_untouched(&removed, cx),
				Err(err) => eprintln!("[space] couldn't remove an untouched new space: {err}"),
			},
		)
		.detach();
	}

	/// Drops the views kept for the new spaces just removed. When the one the window was about to
	/// open is among them, as "+" was pressed while they were being removed, it makes another.
	fn forget_untouched(&mut self, removed: &[String], cx: &mut Context<Self>) {
		removed.iter().for_each(|id| self.drop_space_views(id));
		if self.pending_space.as_ref().is_some_and(|pending| removed.iter().any(|id| **id == **pending)) {
			self.pending_space = None;
			self.add_new_space(cx);
		}
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gpui_kit::{AppContext as _, px, size};
	use gs_json::json;

	use super::*;
	use crate::frame::day_clock::tests::until;
	use crate::headless;
	use crate::pages::SpacePage;
	use crate::records::feed::tests::scratch_app;

	#[test]
	fn another_new_space_opens_when_the_one_about_to_open_was_removed() {
		let (_scratch, app) = scratch_app();
		let named = SharedString::from(app.stores.spaces.create_space(&json!({ "name": "Wave Optics" })).unwrap()["id"].str_or_empty().to_owned());
		let mut cx = headless::context();
		cx.allow_parking();
		let (_window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| {
			cx.new(|cx| {
				let mut frame = Frame::new(app.clone(), window, cx);
				frame.open_at(Place::Space { id: named.clone(), page: SpacePage::Progress }, cx);
				frame
			})
		});
		until(&mut cx, "the spaces", |cx| frame.read(cx).feed.read(cx).data().spaces.ready().is_some());
		cx.update(|cx| {
			frame.update(cx, |frame, cx| {
				frame.pending_space = Some("spc_removed".into());
				frame.forget_untouched(&["spc_other".to_owned()], cx);
				assert!(frame.pending_space.is_some() && !frame.adding_space, "another space's removal stopped the wait");
				frame.forget_untouched(&["spc_removed".to_owned()], cx);
				assert!(frame.pending_space.is_none(), "the window waits for a space that is gone");
			});
		});
		until(&mut cx, "the new space to open", |cx| frame.read(cx).place.shown().space().is_some_and(|id| *id != named));
	}
}
