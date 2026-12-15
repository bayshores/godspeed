//! The frame's new spaces: the "+" key makes one with no name, and one left as it was made is
//! removed when the window leaves it.

use gpui_kit::{Context, SharedString};

use super::Frame;
use crate::bridge;
use crate::kit::notice::NoticeSpec;

impl Frame {
	/// The "+" key: makes a space with no name yet and goes to it, so the learner types at once.
	/// The teacher names it in its first chat.
	pub(crate) fn add_new_space(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self._add_space = bridge::read(
			cx,
			"add space",
			move || gs_services::spaces::add_new_space(&app).map_err(|failure| failure.error),
			|frame, result, cx| match result.and_then(|made| made) {
				Ok(space) => {
					let id = SharedString::from(space["id"].str_or_empty().to_owned());
					frame.new_space = Some(id.clone());
					frame.open_when_space_ready(id, cx);
				}
				Err(err) => {
					eprintln!("[space] couldn't add a space: {err}");
					frame.notify_notice(NoticeSpec { space_color: None, words: "Couldn't add a space. Try again.".into(), error: true, undo: None }, cx);
				}
			},
		);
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
