//! The lesson's sheets: their widths, the motion between layouts (`240ms` slide, `220ms` rise), the
//! reading column's one scroll, and the turn panel over the writing row.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, Pixels, ScrollEvent, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use super::end_notes::end_notes_block;
use super::figure::{figure, visual_figure};
use super::foot::foot;
use super::record::{answered, aside, concluded, filed_card, plate, step_block, thinking_row};
use super::seen::LessonSeen;
use super::turn::{TurnParts, above, stuck};
use super::wait::{WaitShow, wait_block};
use crate::derive::lesson_layout::{SHEETS_GAP, problem_card_w};
use crate::kit::corner_room;
use crate::kit::cull::{BlockHeightCache, ViewportBand, ViewportSlot, plan_viewport};
use crate::kit::demo_card::demo_block;
use crate::kit::{reg, reg_fills};
use crate::kit::scroll_edges::{EndRoom, SCROLL_GUTTER, with_edge_fades, with_edge_fades_past};
use crate::kit::words::{Role, in_role};
use crate::look::ActiveLook as _;
use crate::look::compose::is_short;
use crate::look::moves::{Curve, Move};
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::pages::lesson::{Block, LessonModel, LessonPage};

pub(crate) const MEASURE: f32 = 760.;
const STEPS_APART: f32 = 40.;
pub(super) const BLOCKS_APART: f32 = 20.;
/// What waits over the writing row keeps at least this much of itself in sight.
const ASKED_MIN_H: f32 = 120.;

/// Widest the lesson's sheets run together (`--lh-page-w`).
pub(crate) const PAIR_MAX_W: f32 = 1460.;
/// The turn's sheet beside the reading sheet, at its narrowest and widest.
const TURN_MIN_W: f32 = 420.;
const TURN_MAX_W: f32 = 640.;
/// Horizontal slide duration for opening/shutting the book and sliding a problem in.
pub(crate) const SLIDE_MS: u64 = 240;
/// The turn's sheet rises after the slide, or sinks before it.
pub(crate) const RISE_MS: u64 = 220;

/// The side sheets' widths for the lesson's room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BookGeometry {
	/// The width the sheets share, gaps included.
	pub(crate) pair_w: f32,
	/// The turn's sheet beside the reading sheet while an unfolded question waits.
	pub(crate) turn_w: f32,
	/// The problem card left of the conversation sheet.
	pub(crate) card_w: f32,
}

/// The sheets' widths for a room `room_w` wide with `side` empty on each side; a printed problem
/// page takes the widest card.
pub(crate) fn book_geometry(room_w: f32, side: f32, printed_page: bool) -> BookGeometry {
	let pair_w = (room_w - 2. * side).clamp(320., PAIR_MAX_W);
	let avail = (pair_w - SHEETS_GAP).max(320.);
	let turn_w = (avail * 0.45).round().clamp(TURN_MIN_W, TURN_MAX_W).min(avail);
	BookGeometry { pair_w, turn_w, card_w: problem_card_w(pair_w, printed_page) }
}

/// Which wide layout the lesson is currently in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BookMode {
	/// Single-column / shut book: centered reading column with writing row pinned beneath.
	Shut,
	/// Wide open book: reading left sheet + full-height Your turn right sheet.
	OpenBook,
	/// Wide homework split: open problem card on the left, conversation sheet on the right.
	LeftSplit,
}

/// Persisted transition anchor across renders of one lesson window.
#[derive(Clone, Copy, Debug)]
struct LayoutTrack {
	mode: BookMode,
	prev_mode: BookMode,
	room_bucket: i32,
	changed: Option<Moment>,
}

/// Sampled progress (`0.0..=1.0`) for open-book / shut-book and left-split motion this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BookMotion {
	/// Horizontal slide progress (`240ms` ease-out).
	pub(crate) slide: f32,
	/// Right-page vertical rise progress (`220ms` ease-out after `240ms` slide).
	pub(crate) rise: f32,
	/// The problem card's slide-in progress (`240ms` ease-out).
	pub(crate) left_slide: f32,
	/// Previous layout before the active transition (equals current mode once settled).
	pub(crate) from: BookMode,
}

impl BookMotion {
	pub(crate) const SETTLED: BookMotion = BookMotion { slide: 1., rise: 1., left_slide: 1., from: BookMode::Shut };
}

/// Tracks layout mode transitions for the lesson room and returns eased motion factors.
/// Resizing the window snaps immediately (no slide), and `cx.reduce_motion()` completes at once.
pub(crate) fn book_motion(mode: BookMode, room_w: f32, window: &mut Window, cx: &mut App) -> BookMotion {
	let bucket = room_w.round() as i32;
	let track = window.use_keyed_state("lesson:book-transition", cx, |_, _| LayoutTrack { mode, prev_mode: mode, room_bucket: bucket, changed: None });
	let current = *track.read(cx);
	let updated = if current.room_bucket != bucket {
		// Window resize lays out immediately with no slide.
		LayoutTrack { mode, prev_mode: mode, room_bucket: bucket, changed: None }
	} else if current.mode != mode {
		LayoutTrack { mode, prev_mode: current.mode, room_bucket: bucket, changed: Some(Moment::now(cx)) }
	} else {
		current
	};
	if updated.mode != current.mode || updated.room_bucket != current.room_bucket {
		track.update(cx, |slot, _| *slot = updated);
	}
	let Some(moment) = updated.changed else {
		return BookMotion { from: mode, ..BookMotion::SETTLED };
	};
	if cx.reduce_motion() {
		return BookMotion { from: mode, ..BookMotion::SETTLED };
	}
	let slide_mv = Move::ms(SLIDE_MS, Curve::EASE_OUT);
	let rise_mv = Move::ms(RISE_MS, Curve::EASE_OUT);
	match (updated.prev_mode, mode) {
		(BookMode::Shut, BookMode::OpenBook) => {
			let slide = moment.at(slide_mv, Duration::ZERO, Travel::Place, window, cx);
			let rise = moment.at(rise_mv, Duration::from_millis(SLIDE_MS), Travel::Place, window, cx);
			BookMotion { slide, rise, left_slide: 1., from: updated.prev_mode }
		}
		(BookMode::OpenBook, BookMode::Shut) => {
			let rise = moment.at(rise_mv, Duration::ZERO, Travel::Place, window, cx);
			let slide = moment.at(slide_mv, Duration::from_millis(RISE_MS), Travel::Place, window, cx);
			BookMotion { slide, rise, left_slide: 1., from: updated.prev_mode }
		}
		(_, BookMode::LeftSplit) => {
			let left_slide = moment.at(slide_mv, Duration::ZERO, Travel::Place, window, cx);
			BookMotion { slide: left_slide, rise: 1., left_slide, from: updated.prev_mode }
		}
		_ => {
			let slide = moment.at(slide_mv, Duration::ZERO, Travel::Place, window, cx);
			BookMotion { slide, rise: 1., left_slide: 1., from: updated.prev_mode }
		}
	}
}

/// The reading column's scroll, the conversation's one, on a sheet: its scrollbar lies in the
/// sheet's right padding. Scrolling up from the end marks the page `scrolled_up`. While the page
/// follows, each layout rests the column at its end, so it stays there when the lesson opens, new
/// words or a late figure grow it, or the window changes size.
pub(crate) fn scrolling(handle: &ScrollHandle, page: &Entity<LessonPage>, items: Vec<AnyElement>, cx: &mut App) -> AnyElement {
	let (following, rested) = {
		let page = page.read(cx);
		(page.following, page.rested_at_end.replace(false))
	};
	if following {
		// The last layout rested the column at its end, so an offset above it now was moved with no
		// wheel (the scrollbar dragged, or a selection carried past the edge): stop following.
		if rested && handle.max_offset().y + handle.offset().y > px(8.) {
			let page = page.clone();
			cx.defer(move |cx| page.update(cx, |page, cx| page.set_scrolled_up(true, cx)));
		} else {
			handle.scroll_to_bottom();
			page.read(cx).rested_at_end.set(true);
		}
	}
	// The room at its top and foot sits in the first and last items, not on the scroller, so a very
	// short room can shrink the scroller to nothing while unculled frames (Find and answer reveals)
	// keep each block's exact index.
	let last = items.len().saturating_sub(1);
	let room = column_room(cx);
	let items = items.into_iter().enumerate().map(|(at, item)| div().w_full().when(at == 0, |item| item.pt(room.top)).when(at == last, |item| item.pb(room.bottom)).child(item).into_any_element());
	let page = page.clone();
	let watch_handle = handle.clone();
	let region = div()
		.id(reg("scroll:lesson:column"))
		.w_full()
		.flex_1()
		.min_h_0()
		.flex()
		.flex_col()
		.overflow_y_scroll()
		.track_scroll(handle)
		.on_scroll(move |event: &ScrollEvent, _, cx| {
			let dy = event.delta.pixel_delta(px(20.)).y;
			if dy > px(0.) {
				page.update(cx, |page, cx| page.set_scrolled_up(true, cx));
			} else if dy < px(0.) {
				let offset = -watch_handle.offset().y;
				let end = watch_handle.max_offset().y;
				if end - offset <= px(8.) {
					page.update(cx, |page, cx| page.set_scrolled_up(false, cx));
				}
			}
		})
		.children(items)
		.test_support();
	with_edge_fades_past(region, handle, cx.look().tokens.surface.sheet, room).flex_1().mr(px(-SCROLL_GUTTER)).into_any_element()
}

/// The room at the reading column's top and foot (the foot clears the corner card).
pub(crate) fn column_room(cx: &App) -> EndRoom {
	EndRoom { top: px(20.), bottom: px(16.) + corner_room::height(cx) }
}

/// How much of what waits over the writing row stays in sight in a short room, so the learner
/// always sees what is asked; the reading column gives way instead. From the last frame's scroll.
pub(crate) fn asked_floor(scroll: &ScrollHandle) -> Pixels {
	let whole = scroll.bounds().size.height + scroll.max_offset().y;
	whole.min(px(ASKED_MIN_H))
}

/// Your turn on its sheet: what waits over the writing row, scrolling there (a waiting question,
/// with its "Stuck?" row pinned under it), then the row. When `fill_sheet` is true (dedicated
/// right sheet in wide 2-column mode), the question starts cleanly near the top aligned with the
/// left reading column while `Stuck?` and the writing row anchor at the sheet's foot; when false
/// (docked in single-column mode), what waits shrinks to fit inside its cap.
pub(crate) fn turn_panel(parts: &TurnParts, fill_sheet: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let above = above(parts, window, cx);
	let stuck = stuck(parts, cx);
	let foot = foot(parts, window, cx);
	let sheet = cx.look().tokens.surface.sheet;
	let centered = |content: AnyElement| {
		if fill_sheet { content } else { div().w_full().max_w(px(MEASURE)).mx_auto().child(content).into_any_element() }
	};
	let above = above.map(|above| {
		let inner = if fill_sheet { div().w_full().pt(px(12.)).child(above).into_any_element() } else { centered(above) };
		let region = div()
			.id(reg("scroll:lesson:turn"))
			.w_full()
			.min_h_0()
			.when(fill_sheet, |el| el.flex_1())
			.when(!fill_sheet, |el| el.flex_shrink(1.))
			.overflow_y_scroll()
			.track_scroll(parts.scroll)
			.child(inner)
			.test_support();
		let faded = with_edge_fades(region, parts.scroll, sheet).mr(px(-SCROLL_GUTTER));
		if fill_sheet {
			faded.flex_1().min_h_0()
		} else {
			faded.flex_shrink(1.).min_h(asked_floor(parts.scroll))
		}
	});
	let stuck = stuck.map(&centered);
	let foot = centered(foot);
	let gap = if !fill_sheet || is_short(window) { px(12.) } else { px(20.) };
	let turn_id = if fill_sheet {
		reg_fills("lesson:turn", "pins Stuck and the writing row at the turn sheet's foot below the waiting question")
	} else {
		reg("lesson:turn")
	};
	v_flex()
		.id(turn_id)
		.w_full()
		.when(fill_sheet, |el| el.h_full())
		.min_h_0()
		.gap(gap)
		.children(above)
		.children(stuck)
		.child(foot)
		.test_support()
		.into_any_element()
}

/// Culling threshold for long lesson reading columns; short lessons render all blocks directly.
const CULL_BLOCKS_OVER: usize = 24;
const BLOCK_CULL_OVERSCAN: f32 = 600.0;

fn estimated_block_height(block: &Block) -> f32 {
	match block {
		Block::Passage { .. } => 180.0,
		Block::Figure(_) | Block::Visual(_) | Block::Demo(_) => 260.0,
		Block::Plate(_, _) | Block::Answered(_) | Block::Concluded(_) | Block::Aside(_) | Block::Thinking { .. } => 72.0,
	}
}

fn render_lesson_block(
	model: &LessonModel,
	seen: &LessonSeen,
	block: &Block,
	(at, is_first, show_step_heads): (usize, bool, bool),
	color: Hsla,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (label, content, apart) = match block {
		Block::Passage { label, text } => {
			// A passage superseded by a later block has finished streaming; settle its cursor cleanly.
			if at + 1 < seen.blocks.len() && text.read(cx).is_streaming() {
				let passage = text.clone();
				window.defer(cx, move |_, cx| passage.update(cx, crate::reading::TeacherText::finish));
			}
			(
				label.clone(),
				in_role(Role::Reading, cx.look().tokens.text.body, cx).id(reg(&format!("lesson:passage-{at}"))).w_full().child(text.clone()).test_support().into_any_element(),
				if label.is_some() { STEPS_APART } else { BLOCKS_APART },
			)
		}
		Block::Figure(data) => (None, figure(&model.page, data, seen.printed, cx), BLOCKS_APART),
		Block::Visual(fig) => (None, visual_figure(&model.page, fig, &format!("visual-{at}"), color, cx), BLOCKS_APART),
		Block::Demo(demo) => (None, demo_block(model, demo, at, !seen.work.as_ref().is_some_and(|w| w.turn_live), cx), BLOCKS_APART),
		Block::Plate(words, files) => (None, plate(words, files, at, window, cx), BLOCKS_APART),
		Block::Answered(block) => {
			let released = seen.filed_moments.get(&block.tool_call_id).copied();
			let card = filed_card(&block.tool_call_id, released, answered(&model.page, block, at, released, window, cx), window, cx);
			(None, card, BLOCKS_APART)
		}
		Block::Concluded(block) => (None, concluded(&model.page, block, at, window, cx), BLOCKS_APART),
		Block::Aside(line) => (None, aside(line, at, cx), BLOCKS_APART),
		Block::Thinking { id, text } => (None, thinking_row(&model.page, id, &format!("thinking-{at}"), text, (true, false), window, cx), BLOCKS_APART),
	};
	let apart = if is_first { 0. } else { apart };
	let head_label = show_step_heads.then_some(label).flatten();
	step_block(head_label.as_ref(), &seen.plan_steps, content, (MEASURE, color), cx).pt(px(apart)).into_any_element()
}

fn wrap_measured_block(built: AnyElement, at: usize, cache: Rc<RefCell<BlockHeightCache>>) -> AnyElement {
	div()
		.w_full()
		.on_children_prepainted(move |children, _, _| {
			if let Some(first) = children.first() {
				cache.borrow_mut().record(at, f32::from(first.size.height));
			}
		})
		.child(built)
		.into_any_element()
}

/// The blocks of the lesson, then the wait while the teacher works.
pub(crate) fn reading_column(model: &LessonModel, seen: &LessonSeen, (_space_color, color): (Option<usize>, Hsla), show_reading_paper: bool, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let labeled_steps = seen.blocks.iter().filter(|b| matches!(b, Block::Passage { label: Some(_), .. })).count() + usize::from(seen.work.as_ref().and_then(|w| w.number).is_some());
	let show_step_heads = labeled_steps > 1;
	let visible_indices: Vec<usize> = seen
		.blocks
		.iter()
		.enumerate()
		.filter(|(_, block)| !matches!(block, Block::Answered(done) if seen.in_turn_id.as_ref() == Some(&done.tool_call_id)))
		.map(|(at, _)| at)
		.collect();

	let (chat_id, find_open, reveal_target) = {
		let page = model.page.read(cx);
		(page.chat_id.clone(), page.find.is_some(), page.take_reveal_scroll())
	};
	let width_bucket = (f32::from(seen.column.bounds().size.width) / 16.0).round() as i32;
	let height_cache: Rc<RefCell<BlockHeightCache>> = window.use_keyed_state("lesson:block-heights", cx, |_, _| Rc::new(RefCell::new(BlockHeightCache::default()))).read(cx).clone();
	height_cache.borrow_mut().sync(chat_id.as_ref(), width_bucket);

	let cull_band = (!find_open && reveal_target.is_none() && visible_indices.len() > CULL_BLOCKS_OVER)
		.then(|| ViewportBand::from_scroll(&seen.column, BLOCK_CULL_OVERSCAN))
		.flatten();
	let mut items = Vec::new();
	if let Some(band) = cull_band {
		let count = visible_indices.len();
		let top_pad = f32::from(column_room(cx).top);
		let plan = {
			let cache = height_cache.borrow();
			plan_viewport(count, top_pad, band, |pos| {
				let at = visible_indices[pos];
				let h = cache.height_or(at, estimated_block_height(&seen.blocks[at]));
				let pinned = pos == 0 || pos + 2 >= count || matches!(&seen.blocks[at], Block::Passage { text, .. } if text.read(cx).is_streaming());
				(h, pinned)
			})
		};
		for slot in plan {
			match slot {
				ViewportSlot::Gap(h) => items.push(div().w_full().h(px(h)).flex_none().into_any_element()),
				ViewportSlot::Item(pos) => {
					let at = visible_indices[pos];
					let built = render_lesson_block(model, seen, &seen.blocks[at], (at, pos == 0, show_step_heads), color, window, cx);
					items.push(wrap_measured_block(built, at, height_cache.clone()));
				}
			}
		}
	} else {
		for (pos, &at) in visible_indices.iter().enumerate() {
			let built = render_lesson_block(model, seen, &seen.blocks[at], (at, pos == 0, show_step_heads), color, window, cx);
			items.push(wrap_measured_block(built, at, height_cache.clone()));
		}
		if let Some(target) = reveal_target {
			seen.column.scroll_to_top_of_item(target);
		}
	}
	let wait_label = seen.work.as_ref().and_then(|work| work.number.map(|n| SharedString::from(n.to_string())));
	let wait_apart = if items.is_empty() { 0. } else if wait_label.is_some() { STEPS_APART } else { BLOCKS_APART };
	let wait = wait_block(&model.page, seen.work.as_ref(), &seen.steps, &model.teacher, WaitShow { steps_here: !model.activity_open, show_reading: show_reading_paper }, window, cx);
	let wait_head = show_step_heads.then_some(wait_label).flatten();
	items.push(step_block(wait_head.as_ref(), &seen.plan_steps, wait, (MEASURE, color), cx).pt(px(if seen.work.is_some() { wait_apart } else { 0. })).into_any_element());
	let notes_strip = end_notes_block(&model.page, seen.end_notes.as_ref(), seen.end_notes_arrived, color, window, cx);
	items.push(div().w_full().max_w(px(MEASURE)).child(notes_strip).into_any_element());
	items
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn book_geometry_sizes_the_turn_and_problem_sheets() {
		let mid = book_geometry(1072., 12., false);
		assert_eq!((mid.pair_w, mid.turn_w, mid.card_w), (1048., 464., 377.));
		let wide = book_geometry(1412., 12., false);
		assert_eq!((wide.pair_w, wide.turn_w, wide.card_w), (1388., 617., 500.));
		let vwide = book_geometry(2172., 12., true);
		assert_eq!((vwide.pair_w, vwide.turn_w, vwide.card_w), (1460., 640., 520.));
	}
}
