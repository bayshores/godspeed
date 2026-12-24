//! Where the open file's view stands. It opens at rest on the page the file is opened at, and glides
//! there when another page is asked for while the file already shows, and on to the words quoted
//! from the page where they stand out of sight below. The learner's own scroll wins over all, and what they read stays in its place as the pages around it come and go.

use std::cell::Cell;

use gpui_kit::{App, ScrollHandle, SharedString, Window};

use crate::derive::lesson_dock::Marked;
use crate::motion::scroll::{self, Glide, ReadingPlace};

#[derive(Default)]
pub(crate) struct FilePlace {
	pub(crate) scroll: ScrollHandle,
	glide: Glide,
	reading: ReadingPlace,
	/// The view is to go to the file's current page, which a draw does once that page is laid out.
	asked: Cell<bool>,
	/// The page was asked for by a mark that may quote words of it.
	to_marks: Cell<bool>,
	/// What the last draw had to go to on the page.
	marked: Cell<Option<Marked>>,
}

impl FilePlace {
	/// Sends the view to the file's current page, and for a source mark (`to_marks`) to the words it
	/// quotes there, which are found once the page is asked for.
	pub(crate) fn ask(&self, to_marks: bool) {
		// The learner's scroll before now is over.
		self.laid();
		self.asked.set(true);
		self.to_marks.set(to_marks);
	}

	/// Notes that the learner's wheel or trackpad moved the view, which wins over a page asked for.
	pub(crate) fn wheeled(&self) {
		self.reading.wheeled();
		self.stay();
	}

	/// Leaves the view where the learner has put it.
	fn stay(&self) {
		self.asked.set(false);
		self.to_marks.set(false);
	}

	/// Notes where a draw laid the view out.
	pub(crate) fn laid(&self) {
		self.reading.laid(&self.scroll);
	}

	/// Moves the view in the draw that shows `pages` of `file_id`, each a child of the view and
	/// none for a page shown as a strip, before they are laid out. The file's current page is the one
	/// at `at`, with the words quoted from it `marked`. `hovered` is the page under a pointed-at
	/// citation: its card comes and goes with the pointer and does not hold the view.
	pub(crate) fn settle(&self, (file_id, hovered): (&SharedString, Option<usize>), (pages, at, marked): (Vec<Option<usize>>, usize, Option<Marked>), window: &mut Window, cx: &mut App) {
		// Kept only while the file is drawn frame after frame, so it is none for a file that opens.
		let drawn = window.use_keyed_state("ow-file:drawn", cx, |_, _| None::<(SharedString, Option<usize>)>);
		let last = drawn.update(cx, |drawn, _| drawn.replace((file_id.clone(), hovered)));
		let stood = last.as_ref().is_some_and(|(id, _)| id == file_id);
		// A dragged scrollbar moves the view without a word.
		if stood && self.reading.moved(&self.scroll) {
			self.stay();
		}
		let marked = marked.filter(|_| self.to_marks.get());
		if self.marked.replace(marked) != marked && marked.is_some() {
			self.asked.set(true);
		}
		if !stood {
			self.glide.stop();
			if self.asked.take() {
				scroll::place_at_item(&self.scroll, at);
				// Where the words stand is known once the page is laid out.
				self.asked.set(marked.is_some());
			}
		} else if !self.reading.drew(&pages) {
			// The last layout does not know where these pages stand, so a glide under way goes on
			// from the next draw.
			if self.glide.gliding() && self.glide.holds(&self.scroll) {
				self.asked.set(true);
			}
			self.glide.stop();
		} else if self.asked.get() && self.glide.to_item(&self.scroll, at, marked) {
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
