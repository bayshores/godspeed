//! Where the open file's view stands. It opens at rest on the page the file is opened at, and glides
//! there when another page is asked for while the file already shows. The learner's own scroll wins
//! over both, and what they read stays in its place as the pages around it come and go.

use std::cell::Cell;

use gpui_kit::{App, ScrollHandle, SharedString, Window};

use crate::motion::scroll::{self, Glide, ReadingPlace};

#[derive(Default)]
pub(crate) struct FilePlace {
	pub(crate) scroll: ScrollHandle,
	glide: Glide,
	reading: ReadingPlace,
	/// The view is to go to the file's current page, which a draw does once that page is laid out.
	asked: Cell<bool>,
}

impl FilePlace {
	/// Sends the view to the file's current page.
	pub(crate) fn ask(&self) {
		self.asked.set(true);
	}

	/// Notes a scroll by the learner, which wins over a page asked for.
	pub(crate) fn wheeled(&self) {
		self.reading.wheeled();
		self.asked.set(false);
	}

	/// Notes where a draw laid the view out.
	pub(crate) fn laid(&self) {
		self.reading.laid(&self.scroll);
	}

	/// Moves the view in the draw that shows `pages` of `file_id`, each a child of the view and
	/// none for a page shown as a strip, before they are laid out. The file's current page is the one at `at`. `hovered` is the page under a
	/// pointed-at citation: its card comes and goes with the pointer and does not hold the view.
	pub(crate) fn settle(&self, (file_id, hovered): (&SharedString, Option<usize>), (pages, at): (Vec<Option<usize>>, usize), window: &mut Window, cx: &mut App) {
		// Kept only while the file is drawn frame after frame, so it is none for a file that opens.
		let drawn = window.use_keyed_state("ow-file:drawn", cx, |_, _| None::<(SharedString, Option<usize>)>);
		let last = drawn.update(cx, |drawn, _| drawn.replace((file_id.clone(), hovered)));
		let stood = last.as_ref().is_some_and(|(id, _)| id == file_id);
		if !stood {
			self.glide.stop();
			if self.asked.take() {
				scroll::place_at_item(&self.scroll, at);
			}
		} else if !self.reading.drew(&pages) {
			// The last layout does not know where these pages stand, so a glide under way goes on
			// from the next draw.
			if self.glide.gliding() && self.glide.holds(&self.scroll) {
				self.asked.set(true);
			}
			self.glide.stop();
		} else if self.asked.get() && self.glide.to_item(&self.scroll, at) {
			self.asked.set(false);
		}
		if self.asked.get() {
			window.request_animation_frame();
		}
		self.glide.drive(&self.scroll, window, cx);
		let same_hover = last.is_some_and(|(_, was)| was == hovered);
		self.reading.keep(&self.scroll, pages, stood && same_hover && !self.glide.gliding());
	}
}
