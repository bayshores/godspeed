//! Find-in-lesson state for `LessonPage`: the places of a word across every word the chat writes,
//! marked in the teacher's passages and glided to.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Context, Entity, SharedString, Subscription, Window};

use super::lesson::{Block, LessonPage, Waits};
use super::lesson_homework::LessonHomework;
use crate::kit::lesson::book::{StreamSlot, stream_slots};
use crate::kit::lesson::up_next::up_next_words;
use crate::kit::tool_words::is_plain;
use crate::reading::{self, places, reveal_in};

/// Find in the lesson's reading column: the field in the head, the word it looks for, every place
/// found across the words the chat shows as `(block index, place in that block)`, the current
/// place, and the glide to a place found outside the teacher's text.
pub(crate) struct Find {
	pub(crate) field: Entity<InputState>,
	word: String,
	pub(crate) places: Vec<(usize, usize)>,
	pub(crate) at: Option<usize>,
	pub(crate) reveal: reading::Reveal,
	/// The check card (`tool_call_id`) Find has just gone to: if its folded line cuts the place
	/// off, that card opens, once, so every place Find counts shows (`kit::lesson::unfold`). Going
	/// anywhere else, or a count that moves Find to another place or card, clears it.
	pub(crate) unfold: RefCell<Option<SharedString>>,
	_watch: Subscription,
}

impl Find {
	/// The block of the place Find is at.
	pub(crate) fn block(&self) -> Option<usize> {
		self.at.and_then(|at| self.places.get(at)).map(|(block, _)| *block)
	}

	/// How Find lights `words`, the words block `at` shows outside the teacher's text
	/// (`shown_words`), each place lit and the one Find is at lit strongly.
	pub(crate) fn lights(&self, at: usize, words: &[SharedString], cx: &App) -> reading::Lights {
		let shown = self.at.and_then(|place| self.places.get(place)).filter(|(block, _)| *block == at).map(|(_, place)| *place);
		reading::lights(words, &self.word, shown, cx)
	}

	/// Which of `words`, the words check card `card_id` at block `at` shows, holds the place Find
	/// has just gone to, and where in them; none once that card has opened for it or let it be
	/// (`unfold`).
	pub(crate) fn going_to(&self, at: usize, card_id: &SharedString, words: &[SharedString]) -> Option<(usize, Range<usize>)> {
		let shown = self
			.at
			.and_then(|place| self.places.get(place))
			.filter(|(block, _)| *block == at && self.unfold.borrow().as_ref() == Some(card_id))
			.map(|(_, place)| *place)?;
		words.iter().enumerate().flat_map(|(which, text)| places(text, &self.word).into_iter().map(move |range| (which, range))).nth(shown)
	}
}

/// The words a block other than the teacher's passage shows, as Find looks through them, in
/// reading order: the learner's message, a check's question and the learner's answer, a closed
/// problem's words and choices, a question from earlier, an aside and an Up next card's title. The
/// words of a question or a problem with math or markup in them (`is_plain`) are drawn, not written,
/// so Find leaves them out, as it does a problem shown as its printed page, and they stand in the
/// list as empty words to keep the others in their places. An answer the learner typed shows its
/// signs as they were typed, so Find reads it whatever they are.
pub(crate) fn shown_words(block: &Block, homework: &LessonHomework) -> Vec<SharedString> {
	let written = |words: SharedString| if is_plain(&words) { words } else { SharedString::default() };
	match block {
		Block::Plate(words, _) => vec![words.clone()],
		Block::Answered(done) => {
			let answer = done.answer_words().map(|words| if done.typed_answer.is_some() { words } else { written(words) });
			std::iter::once(written(done.question.clone())).chain(answer).collect()
		}
		Block::Problem(posed) if posed.closed => {
			let statement = if homework.closed_page(posed).is_none() { posed.statement.clone() } else { SharedString::default() };
			let choices = posed.choices.iter().flat_map(|choices| choices.labels.iter().cloned());
			std::iter::once(statement).chain(choices).map(written).collect()
		}
		Block::FromEarlier { row, .. } => vec![written(row.question.clone())],
		Block::Aside(line) => vec![line.clone()],
		Block::UpNext { title } => vec![up_next_words(title)],
		_ => Vec::new(),
	}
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
		// Use `stream_slots` so the unculled reveal index matches `reading_column` 1:1 even when
		// `ActiveCheck` sits before live reply blocks.
		let in_turn = self.in_turn_id();
		let (has_active, place_before_live) = match &self.waits {
			Waits::Asking(asking) => (true, asking.sent.is_some() && !asking.question.is_review()),
			Waits::Nothing(_) => (false, false),
		};
		let slots = stream_slots(&self.blocks, in_turn, has_active, place_before_live, self.live_blocks_start);
		let Some(at) = slots.iter().position(|slot| {
			matches!(slot, StreamSlot::Block(index) if matches!(&self.blocks[*index], Block::Answered(done) if &done.tool_call_id == id))
		}) else {
			return;
		};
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
		let reveal = reveal_in(self.column.clone(), self.moves.find.clone());
		let watch = cx.subscribe(&field, |page, field, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				let word = field.read(cx).value().to_string();
				page.mark_find(&word, cx);
			}
		});
		// Find searches the chat, so the view that covers it closes first, and gives its keys back
		// before the field takes them.
		self.close_enlarged(window, cx);
		field.update(cx, |field, cx| field.focus(window, cx));
		self.find = Some(Find { field, word: String::new(), places: Vec::new(), at: None, reveal, unfold: RefCell::new(None), _watch: watch });
		cx.notify();
	}

	pub(crate) fn close_find(&mut self, cx: &mut Context<Self>) {
		if self.find.take().is_none() {
			return;
		}
		for block in self.blocks.iter() {
			if let Block::Passage { text, .. } = block {
				text.update(cx, |passage, cx| passage.mark("", cx));
			}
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

	/// The chat changed while Find is open (a reply streams in, a block is added or taken away):
	/// Find counts again and stays on the same place, the block and the place in its words, or the
	/// next one after it when that one is gone, and lights it where it is. The view does not move
	/// and the chat keeps following its end: only the learner moves Find.
	pub(super) fn refresh_find(&mut self, cx: &mut Context<Self>) {
		let Some(find) = &self.find else { return };
		if find.word.is_empty() {
			return;
		}
		let (word, was) = (find.word.clone(), find.at.and_then(|at| find.places.get(at).copied()));
		let found = self.count_find(&word, cx);
		let at = match was {
			Some(was) => found.iter().position(|place| *place >= was).or(found.len().checked_sub(1)),
			None => (!found.is_empty()).then_some(0),
		};
		let target = at.and_then(|at| found.get(at).copied());
		let target_card = self.answered_card(target);
		if let Some(find) = &mut self.find {
			(find.at, find.places) = (at, found);
			// A card opens only for the exact card and place the learner went to: one the count
			// moved Find to (including a different card shifted into the same index) opens nothing.
			let same_card = target == was && target_card.is_some() && *find.unfold.borrow() == target_card;
			if !same_card {
				*find.unfold.borrow_mut() = None;
			}
		}
		for (index, block) in self.blocks.iter().enumerate() {
			if let Block::Passage { text, .. } = block {
				let shown = target.filter(|(which, _)| *which == index).map(|(_, place)| place);
				text.update(cx, |passage, cx| passage.light(shown, cx));
			}
		}
		cx.notify();
	}

	/// Adds `block` at the chat's end before the record has it, and Find counts it at once.
	pub(crate) fn push_block(&mut self, block: Block, cx: &mut Context<Self>) {
		Rc::make_mut(&mut self.blocks).push(block);
		self.refresh_find(cx);
	}

	/// The learner typed: Find counts the new word's places and goes to the first.
	fn mark_find(&mut self, word: &str, cx: &mut Context<Self>) {
		let found = self.count_find(word, cx);
		if let Some(find) = &mut self.find {
			find.at = (!found.is_empty()).then_some(0);
			find.places = found;
			find.word = word.to_owned();
		}
		self.show_found(cx);
		cx.notify();
	}

	/// Every place `word` shows in the chat's words, as `(block, place in its words)`, with the
	/// passages marked for it.
	fn count_find(&mut self, word: &str, cx: &mut Context<Self>) -> Vec<(usize, usize)> {
		let mut found = Vec::new();
		// The answer held in Your turn is drawn there, not in the column Find glides through.
		let in_turn = self.in_turn_id();
		for (index, block) in self.blocks.iter().enumerate() {
			let count = match block {
				Block::Answered(done) if Some(&done.tool_call_id) == in_turn => 0,
				Block::Passage { text, .. } => text.update(cx, |passage, cx| {
					passage.mark(word, cx);
					passage.found()
				}),
				_ => shown_words(block, &self.homework).iter().map(|words| places(words, word).len()).sum(),
			};
			found.extend((0..count).map(|place| (index, place)));
		}
		found
	}

	fn answered_card(&self, target: Option<(usize, usize)>) -> Option<SharedString> {
		target.and_then(|(block, _)| match self.blocks.get(block) {
			Some(Block::Answered(done)) => Some(done.tool_call_id.clone()),
			_ => None,
		})
	}

	/// Marks the place Find is at strongly and glides to it. The learner asked to look there, so the
	/// chat stops following its end at once, however near the place is. A place in a passage is
	/// glided to by its line; one in other words, by its block (`Find::reveal`).
	fn show_found(&mut self, cx: &mut Context<Self>) {
		let target = self.find.as_ref().and_then(|find| find.at.and_then(|at| find.places.get(at).copied()));
		if target.is_some() {
			self.set_scrolled_up(true, cx);
		}
		let in_words = target.is_some_and(|(block, _)| !matches!(self.blocks.get(block), Some(Block::Passage { .. })));
		let target_card = self.answered_card(target);
		if let Some(find) = &self.find {
			if in_words { find.reveal.seek() } else { find.reveal.rest() }
			*find.unfold.borrow_mut() = target_card;
		}
		for (index, block) in self.blocks.iter().enumerate() {
			if let Block::Passage { text, .. } = block {
				let show = target.filter(|(which, _)| *which == index).map(|(_, place)| place);
				text.update(cx, |passage, cx| passage.show(show, cx));
			}
		}
	}
}
