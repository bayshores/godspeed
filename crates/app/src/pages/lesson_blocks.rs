//! The reading column's blocks, made from the saved record's items for `LessonPage`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use gpui_kit::{Context, Entity, EntityId, SharedString};

use super::lesson::{AnsweredBlock, Block, LessonPage};
use crate::derive::lesson_layout::SheetLabel;
use crate::kit::lesson::review::from_earlier_row;
use crate::reading::TeacherText;
use crate::records::lesson_items::RecordItem;
use crate::records::lesson_questions::review_key;

impl Block {
	/// Whether the column draws it. A problem that is open or was discarded holds its place only, so
	/// the blocks after it keep theirs when it closes.
	pub(crate) fn shows(&self) -> bool {
		!matches!(self, Block::Problem(posed) if !posed.closed)
	}
}

impl LessonPage {
	/// Rebuilds the reading column from `items`, reusing unchanged `TeacherText` entities so
	/// selections, Find highlights, parsed math, and subscriptions survive reloads. Returns the
	/// indices of newly gained blocks (excluding live `ToolGroup`s already shown before settle), a
	/// problem that just closed among them.
	pub(crate) fn rebuild_blocks(&mut self, mut items: Vec<RecordItem>, sheet_labels: &HashMap<usize, SheetLabel>, running: bool, cx: &mut Context<Self>) -> Vec<usize> {
		self.keep_shown_files(&mut items);
		let mut old_blocks = std::mem::take(Rc::make_mut(&mut self.blocks));
		let prev_len = old_blocks.len();
		let live_tail = self.live_blocks_start.take().map_or_else(Vec::new, |start| old_blocks.split_off(start.min(old_blocks.len())));
		let known = old_blocks.len();
		let hidden: Vec<usize> = old_blocks.iter().enumerate().filter(|(_, block)| !block.shows()).map(|(ix, _)| ix).collect();
		let shown_live_groups: HashSet<SharedString> = live_tail
			.iter()
			.filter_map(|b| match b {
				Block::ToolGroup(group) => Some(group.first_call_id.clone()),
				_ => None,
			})
			.collect();
		let mut reusable: HashMap<String, VecDeque<Entity<TeacherText>>> = HashMap::new();
		let pool = if running {
			old_blocks.into_iter().chain(Vec::new())
		} else {
			old_blocks.into_iter().chain(live_tail.clone())
		};
		for block in pool {
			if let Block::Passage { text, .. } = block {
				let written = text.read(cx).written().to_owned();
				reusable.entry(written).or_default().push_back(text);
			}
		}
		let mut next_blocks = Vec::with_capacity(items.len() + live_tail.len() + 1);
		let mut added_passage = false;
		let mut passage_idx: usize = 0;
		for item in items {
			match item {
				RecordItem::Teacher(text) => {
					let passage = self.reuse_or_new_passage(&mut reusable, &text, &mut added_passage, cx);
					let label = sheet_labels.get(&passage_idx).cloned();
					passage_idx += 1;
					next_blocks.push(Block::Passage { label, text: passage });
				}
				// A lead is no step of its own, so it takes no step label.
				RecordItem::Lead(text) => {
					let passage = self.reuse_or_new_passage(&mut reusable, &text, &mut added_passage, cx);
					next_blocks.push(Block::Passage { label: None, text: passage });
				}
				RecordItem::UpNext(title) => next_blocks.push(Block::UpNext { title }),
				RecordItem::Learner(text, files) => next_blocks.push(Block::Plate(text, files)),
				RecordItem::Problem(posed) => next_blocks.push(Block::Problem(posed)),
				RecordItem::Concluded(concluded) => next_blocks.push(Block::Concluded(concluded)),
				RecordItem::Aside(line) => next_blocks.push(Block::Aside(line)),
				RecordItem::Answered(answered) => next_blocks.push(Block::Answered(AnsweredBlock::from_record(answered))),
				RecordItem::FromEarlier { id, details } => {
					next_blocks.push(Block::FromEarlier { id, asked: review_key(&details["of"]), row: Box::new(from_earlier_row(&details)) });
				}
				RecordItem::Thinking { id, text, files } => next_blocks.push(Block::Thinking { id, text, files }),
				RecordItem::Figure(figure) => next_blocks.push(Block::Figure(figure)),
				RecordItem::Visual(visual) => next_blocks.push(Block::Visual(visual)),
				RecordItem::Demo(demo) => next_blocks.push(Block::Demo(demo)),
				RecordItem::ToolGroup(group) => next_blocks.push(Block::ToolGroup(group)),
				RecordItem::PlanEnded { id, can_resume } => next_blocks.push(Block::PlanEnded { id, can_resume }),
			}
		}
		let persisted_len = next_blocks.len();
		let closed_now: Vec<usize> = hidden.into_iter().filter(|&ix| next_blocks.get(ix).is_some_and(Block::shows)).collect();
		let problem_closed = !closed_now.is_empty();
		let gained: Vec<usize> = (known..persisted_len)
			.filter(|&ix| !matches!(&next_blocks[ix], Block::ToolGroup(group) if shown_live_groups.contains(&group.first_call_id)))
			.chain(closed_now)
			.collect();
		if running && !live_tail.is_empty() {
			self.live_blocks_start = Some(persisted_len);
			next_blocks.extend(live_tail);
		}
		// Find's places are counted by block, in every block's words, so a block more or less counts them again.
		self.blocks = Rc::new(next_blocks);
		self.moves.arrivals.trim(self.blocks.len());
		self.sync_played_verdicts(!self.record_loaded, cx);
		let live_passages: HashSet<EntityId> = self
			.blocks
			.iter()
			.filter_map(|b| match b {
				Block::Passage { text, .. } => Some(text.entity_id()),
				_ => None,
			})
			.chain(self.stream_passage.iter().map(|(text, _)| text.entity_id()))
			.collect();
		self._opened.retain(|id, _| live_passages.contains(id));
		let removed_passage = reusable.values().any(|q| !q.is_empty());
		if (added_passage || removed_passage || problem_closed || self.blocks.len() != prev_len) && self.find.is_some() {
			self.refresh_find(cx);
		}
		self.load_closed_pieces(cx);
		gained
	}

	fn reuse_or_new_passage(
		&mut self,
		reusable: &mut HashMap<String, VecDeque<Entity<TeacherText>>>,
		text: &str,
		added: &mut bool,
		cx: &mut Context<Self>,
	) -> Entity<TeacherText> {
		if let Some(existing) = reusable.get_mut(text).and_then(VecDeque::pop_front) {
			if existing.read(cx).is_streaming() {
				existing.update(cx, TeacherText::finish);
			}
			return existing;
		}
		*added = true;
		self.new_passage(text, cx)
	}
}
