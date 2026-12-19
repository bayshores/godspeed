//! Find-in-lesson state and passage highlighting for `LessonPage`.

use std::cell::Cell;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext as _, Context, Entity, SharedString, Subscription, Window};

use super::lesson::{Block, LessonPage};
use crate::reading::TeacherText;

/// Find in the lesson's reading column: the field in the head, every place found across the
/// teacher's passages as `(passage index, match index in that passage)`, and the current place.
pub(crate) struct Find {
	pub(crate) field: Entity<InputState>,
	pub(crate) places: Vec<(usize, usize)>,
	pub(crate) at: Option<usize>,
	_watch: Subscription,
}

/// Pending glide to an answered question: either waiting for the lesson to load (`id`) or waiting
/// for one unculled render frame (`scroll_to`), so the block glided to is the exact child.
pub(super) struct Reveal {
	id: Option<SharedString>,
	scroll_to: Cell<Option<usize>>,
}

impl Reveal {
	pub(super) fn new() -> Self {
		Self { id: None, scroll_to: Cell::new(None) }
	}

	pub(super) fn clear(&mut self) {
		self.id = None;
		self.scroll_to.set(None);
	}
}

impl LessonPage {
	/// Glides the reading column to the card of answer `tool_call_id`, now or once the lesson
	/// holds it: a done plan step and "Sure but wrong" on Progress go back to an answer this way.
	pub(crate) fn reveal_answer(&mut self, tool_call_id: SharedString, cx: &mut Context<Self>) {
		self.reveal.id = Some(tool_call_id);
		self.show_revealed(cx);
	}

	/// Takes the pending visible-block index for an unculled reveal frame.
	pub(crate) fn take_reveal_scroll(&self) -> Option<usize> {
		self.reveal.scroll_to.take()
	}

	pub(super) fn show_revealed(&mut self, cx: &mut Context<Self>) {
		let Some(id) = &self.reveal.id else { return };
		// The unculled column has one child per block, less the answer still held in Your turn.
		// Defer the glide to `reading_column` so culled >24-block lessons render unculled on that
		// frame and the child at `at` always matches the rendered block order 1:1.
		let in_turn = self.in_turn_id();
		let mut shown = self.blocks.iter().filter(|block| !matches!(block, Block::Answered(done) if Some(&done.tool_call_id) == in_turn));
		let Some(at) = shown.position(|block| matches!(block, Block::Answered(done) if &done.tool_call_id == id)) else { return };
		self.reveal.id = None;
		self.following = false;
		self.homework.scrolled_up = true;
		self.reveal.scroll_to.set(Some(at));
		cx.notify();
	}

	/// Opens Find in the lesson's head, or closes it and clears its marks.
	pub(crate) fn toggle_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.find.is_some() {
			return self.close_find(cx);
		}
		let field = cx.new(|cx| InputState::new(window, cx).placeholder("Find in lesson"));
		let watch = cx.subscribe(&field, |page, field, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				let word = field.read(cx).value().to_string();
				page.mark_find(&word, cx);
			}
		});
		field.update(cx, |field, cx| field.focus(window, cx));
		self.find = Some(Find { field, places: Vec::new(), at: None, _watch: watch });
		cx.notify();
	}

	pub(crate) fn close_find(&mut self, cx: &mut Context<Self>) {
		if self.find.take().is_none() {
			return;
		}
		for passage in self.passages() {
			passage.update(cx, |passage, cx| passage.mark("", cx));
		}
		cx.notify();
	}

	pub(crate) fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
		let Some(find) = &mut self.find else { return };
		let count = find.places.len();
		if count == 0 {
			return;
		}
		let next = match (find.at, forward) {
			(None, true) => 0,
			(None, false) => count - 1,
			(Some(at), true) => (at + 1) % count,
			(Some(at), false) => (at + count - 1) % count,
		};
		find.at = Some(next);
		self.show_found(cx);
		cx.notify();
	}

	pub(super) fn refresh_find(&mut self, cx: &mut Context<Self>) {
		let Some(word) = self.find.as_ref().map(|find| find.field.read(cx).value().to_string()) else { return };
		if !word.is_empty() {
			self.mark_find(&word, cx);
		}
	}

	fn mark_find(&mut self, word: &str, cx: &mut Context<Self>) {
		let mut places = Vec::new();
		for (index, passage) in self.passages().into_iter().enumerate() {
			let found = passage.update(cx, |passage, cx| {
				passage.mark(word, cx);
				passage.found()
			});
			for place in 0..found {
				places.push((index, place));
			}
		}
		if let Some(find) = &mut self.find {
			find.at = (!places.is_empty()).then_some(0);
			find.places = places;
		}
		self.show_found(cx);
		cx.notify();
	}

	/// Marks the place Find is at strongly and glides to it. The learner asked to look there, so the
	/// chat stops following its end at once, however near the place is.
	fn show_found(&mut self, cx: &mut Context<Self>) {
		let target = self.find.as_ref().and_then(|find| find.at.and_then(|at| find.places.get(at).copied()));
		if target.is_some() {
			self.set_scrolled_up(true, cx);
		}
		for (index, passage) in self.passages().into_iter().enumerate() {
			let show = target.filter(|(which, _)| *which == index).map(|(_, place)| place);
			passage.update(cx, |passage, cx| passage.show(show, cx));
		}
	}

	fn passages(&self) -> Vec<Entity<TeacherText>> {
		self.blocks.iter().filter_map(|block| if let Block::Passage { text, .. } = block { Some(text.clone()) } else { None }).collect()
	}
}
