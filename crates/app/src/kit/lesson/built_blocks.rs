//! Which blocks of a long chat are built: those near the view, those that keep something going out
//! of sight, and every block from one end of the text selection to the other, as a text that is not
//! built can be neither selected nor copied.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::rc::Rc;

use gpui_kit::base::TextSelection;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Pixels, SharedString, Window, div};

use super::book::{StreamSlot, column_room};
use super::seen::LessonSeen;
use crate::kit::cull::{BlockHeightCache, ViewportBand, ViewportSlot, plan_viewport};
use crate::pages::lesson::Block;

/// Culling threshold for long lesson reading columns; short lessons render all blocks directly.
pub(super) const CULL_BLOCKS_OVER: usize = 24;
pub(super) const BLOCK_CULL_OVERSCAN: f32 = 600.0;
/// Reserved `BuiltBlocks` key for the pinned active check card slot.
const ACTIVE_CHECK_CACHE_KEY: usize = usize::MAX;

impl StreamSlot {
	/// What `BuiltBlocks` knows the slot's block by.
	pub(super) fn key(self) -> usize {
		match self {
			StreamSlot::Block(at) => at,
			StreamSlot::ActiveCheck => ACTIVE_CHECK_CACHE_KEY,
		}
	}
}

/// What the layout found of the chat's blocks: how tall each one was when it was last built, and
/// where in the window the last draw laid those it built.
#[derive(Default)]
pub(super) struct BuiltBlocks {
	heights: BlockHeightCache,
	laid: HashMap<usize, Bounds<Pixels>>,
}

impl BuiltBlocks {
	/// Ensures the blocks are those of chat `chat_id`, forgetting another chat's.
	pub(super) fn sync(&mut self, chat_id: Option<&SharedString>) {
		if self.heights.sync(chat_id) {
			self.laid.clear();
		}
	}

	/// Takes where the last draw laid its blocks, so this draw notes only its own, and gives the
	/// `slots` from the first one that holds an end of the window's text selection to the last, and
	/// whether the last draw left any of them out.
	pub(super) fn take_selected(&mut self, slots: &[StreamSlot], window: &Window, cx: &App) -> Option<(RangeInclusive<usize>, bool)> {
		let laid = std::mem::take(&mut self.laid);
		let ends = TextSelection::end_bounds(window, cx);
		if ends.is_empty() {
			return None;
		}
		// A long output scrolls inside its block, so its text may reach past the block's edges.
		let holds_end = |slot: &StreamSlot| laid.get(&slot.key()).is_some_and(|block| ends.iter().any(|end| end.intersects(block)));
		let first = slots.iter().position(holds_end)?;
		let selected = first..=slots.iter().rposition(holds_end)?;
		let grew = slots[selected.clone()].iter().any(|slot| !laid.contains_key(&slot.key()));
		Some((selected, grew))
	}
}

/// `built`, noting in `blocks` where it is laid out and, unless a card is `gliding`, its height.
pub(super) fn wrap_measured_block(built: AnyElement, key: usize, blocks: Rc<RefCell<BuiltBlocks>>, gliding: bool) -> AnyElement {
	div()
		.w_full()
		.on_children_prepainted(move |children, _, _| {
			if let Some(first) = children.first() {
				let mut blocks = blocks.borrow_mut();
				blocks.laid.insert(key, *first);
				if !gliding {
					blocks.heights.record(key, f32::from(first.size.height));
				}
			}
		})
		.child(built)
		.into_any_element()
}

fn estimated_block_height(block: &Block) -> f32 {
	match block {
		Block::Passage { .. } | Block::FromEarlier { .. } => 180.0,
		Block::Figure(_) | Block::Visual(_) | Block::Demo(_) | Block::Problem(_) => 260.0,
		Block::UpNext { .. } | Block::PlanEnded { .. } => 64.0,
		Block::ToolGroup(_) => 48.0,
		Block::Plate(_, _) | Block::Answered(_) | Block::Concluded(_) | Block::Aside(_) | Block::Thinking { .. } => 72.0,
	}
}

/// Builds the culled viewport plan for a long lesson stream, always pinning the first item, tail,
/// streaming passages, gliding answered cards, the block of Find's place (`found`), the `selected`
/// slots, and the active in-stream check card.
pub(super) fn plan_stream_viewport(
	slots: &[StreamSlot],
	seen: &LessonSeen,
	band: ViewportBand,
	blocks: &BuiltBlocks,
	(gliding, found): (bool, Option<usize>),
	selected: Option<&RangeInclusive<usize>>,
	cx: &App,
) -> Vec<ViewportSlot> {
	let count = slots.len();
	let top_pad = f32::from(column_room(cx).top);
	plan_viewport(count, top_pad, band, |pos| match slots[pos] {
		StreamSlot::ActiveCheck => {
			// Always pin the active check card so scrolling 50+ blocks up never unmounts
			// `written_input`, `CodeEditorBox`, or `How sure?` state.
			(blocks.heights.height_or(ACTIVE_CHECK_CACHE_KEY, 340.0), true)
		}
		StreamSlot::Block(at) => {
			let h = blocks.heights.height_or(at, estimated_block_height(&seen.blocks[at]));
			let is_streaming = matches!(&seen.blocks[at], Block::Passage { text, .. } if text.read(cx).is_streaming());
			let is_gliding_card = gliding && matches!(&seen.blocks[at], Block::Answered(b) if seen.filed_moments.contains_key(&b.tool_call_id));
			let is_selected = selected.is_some_and(|selected| selected.contains(&pos));
			// The block of Find's place is built wherever it is, so its place can be glided to.
			let pinned = pos == 0 || pos + 2 >= count || is_streaming || is_gliding_card || is_selected || Some(at) == found;
			(h, pinned)
		}
	})
}
