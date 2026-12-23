//! The lesson's reading column scroll, block rendering (including in-stream active check cards and
//! Up next cards), cull-pinning, shared height glide, and foot turn panel.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Entity, Hsla, Pixels, ScrollEvent, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px, size};

use super::check_card::check_card;
use super::closed::{closed_problem, concluded};
use super::up_next::up_next_card;
use super::end_notes::end_notes_block;
use super::figure::{figure, visual_figure};
use super::foot::foot;
use super::plan_ended::plan_ended_card;
use super::record::{answered, aside, plate, step_block, thinking_row};
use super::review::filed_card;
use super::seen::LessonSeen;
use super::tool_row::tool_group_row;
use super::turn::TurnParts;
use super::move_offer::move_offer_card;
use super::wait::wait_block;
use crate::derive::learner_files::LearnerFile;
use crate::kit::corner_room;
use crate::kit::cull::{BlockHeightCache, ViewportBand, ViewportSlot, plan_viewport};
use crate::kit::demo_card::demo_block;
use crate::kit::message_files::message_files;
use crate::kit::reg;
use crate::kit::rise_in::rise_from;
use crate::kit::scroll_edges::{EndRoom, SCROLL_GUTTER, with_sheet_fades_past};
use crate::kit::words::{Role, in_role};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::glide::{glide, glide_card, glide_open_held};
use crate::pages::lesson::{Block, LessonModel, LessonPage, Waits, Work, shown_words};
use crate::reading::Reveal;

/// The reading column's widest at the usual text size: about 65 letters of reading text a line.
const MEASURE: f32 = 668.;

/// The reading column's widest: `MEASURE`, wider by as much as a larger text size grows its words,
/// so a line holds as many letters at every size.
pub(crate) fn measure(cx: &App) -> f32 {
	cx.look().tokens.widen(MEASURE)
}
const STEPS_APART: f32 = 40.;
pub(super) const BLOCKS_APART: f32 = 20.;
/// Short-window viewport threshold where a newly arrived check card aligns its prompt to the top.
const SHORT_CHECK_SCROLL_MAX_H: f32 = 760.;
/// Reserved `BlockHeightCache` key for the pinned active check card slot.
const ACTIVE_CHECK_CACHE_KEY: usize = usize::MAX;

/// Output of `reading_column`: items to scroll, and the block the view is asked to show.
pub(crate) struct ColumnDraw {
	pub(crate) items: Vec<AnyElement>,
	/// The item, and how far under its top the view is to start.
	pub(crate) scroll_to_item: Option<(usize, Pixels)>,
}

/// The view within this of the column's end is at the chat's end.
const AT_END: Pixels = px(8.);

/// True while a check card is mid height-glide (`220 ms` after `waits_changed` or a filed check's
/// release) so `place_column` suppresses false `scrolled_up` trips and height-cache writes wait.
pub(crate) fn check_gliding(seen: &LessonSeen, window: &mut Window, cx: &App) -> bool {
	if cx.reduce_motion() {
		return false;
	}
	let glide_mv = cx.look().moves.glide;
	let waits_moving = seen.waits_changed.is_some_and(|m| m.at(glide_mv, Duration::ZERO, Travel::Place, window, cx) < 1.);
	let filed_moving = seen.filed_moments.values().any(|m| m.at(glide_mv, Duration::ZERO, Travel::Place, window, cx) < 1.);
	let tool_moving = seen.tool_toggle_moments.values().any(|m| m.at(glide_mv, Duration::ZERO, Travel::Place, window, cx) < 1.);
	waits_moving || filed_moving || tool_moving
}

/// Moves the reading column's view for this draw, before the draw builds what it shows, so the
/// blocks it builds are the ones where the view will be. A block asked for last draw (an answer
/// gone back to, a check pinned to the top) has been laid out since, so the view glides to it
/// (`ColumnMoves::glide`), and the follow waits while that glide is on its way. While the page
/// follows, the view glides toward its end (`motion::scroll`), so it stays there when the lesson
/// opens, and new words or a late figure slide in from below; a room `shutting` points tall under
/// the column (the Latest key's) gives its height back to the view as it goes.
pub(crate) fn place_column(handle: &ScrollHandle, page: &Entity<LessonPage>, gliding: bool, shutting: Pixels, window: &mut Window, cx: &mut App) {
	// Taken each draw, so a caret not painted since the last one is not followed.
	let caret_foot = page.read(cx).blocks.iter().rev().find_map(|block| if let Block::Passage { text, .. } = block { Some(text) } else { None }).and_then(|text| text.read(cx).take_caret_foot(cx));
	let page_now = page.read(cx);
	let (moves, following) = (&page_now.moves, page_now.following);
	let mut follow = moves.follow.get();
	let placed = follow.let_go() && !gliding;
	moves.follow.set(follow);
	if let Some((block, under)) = moves.to_block.take().and_then(|(at, under)| Some((handle.bounds_for_item(at)?, under))) {
		moves.glide.to(block.top() + under - handle.bounds().top());
	}
	if !following {
		moves.glide.drive(handle, window, cx);
		moves.find.drive(handle, window, cx);
		return;
	}
	// The chat follows its end again (the Latest key, a message sent), so the follow takes the view
	// over from a glide still on its way, on this draw.
	moves.glide.stop();
	moves.find.stop();
	// The last draw placed the view, so a view above that place now was moved with no wheel
	// (the scrollbar dragged, or a selection carried past the edge): stop following.
	if placed && follow.placed(handle) + handle.offset().y > AT_END {
		let page = page.clone();
		cx.defer(move |cx| page.update(cx, |page, cx| page.set_scrolled_up(true, cx)));
		return;
	}
	if follow.toward_end(handle, caret_foot, shutting, cx.reduce_motion(), cx.background_executor().now()) {
		window.request_animation_frame();
	}
	follow.hold(!gliding);
	moves.follow.set(follow);
}

/// The reading column's scroll, the conversation's one, on a sheet: its scrollbar lies in the
/// sheet's right padding. Scrolling up from the end marks the page `scrolled_up`. A block the draw
/// asks for is noted for `place_column` to glide to once it is laid out, and the page stops
/// following.
pub(crate) fn scrolling(handle: &ScrollHandle, page: &Entity<LessonPage>, draw: ColumnDraw, window: &mut Window, cx: &mut App) -> AnyElement {
	let ColumnDraw { items, scroll_to_item } = draw;
	if let Some(target) = scroll_to_item {
		let page_now = page.read(cx);
		page_now.moves.to_block.set(Some(target));
		window.request_animation_frame();
		if page_now.following {
			let page = page.clone();
			cx.defer(move |cx| page.update(cx, |page, _| page.following = false));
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
	let (laid_page, laid_handle) = (page.clone(), handle.clone());
	let region = div()
		.on_children_prepainted(move |_, _, cx| laid_page.read(cx).moves.reading.laid(&laid_handle))
		.id(reg("scroll:lesson:column"))
		.w_full()
		.flex_1()
		.min_h_0()
		.flex()
		.flex_col()
		.overflow_y_scroll()
		.track_scroll(handle)
		.on_scroll(move |event: &ScrollEvent, _, cx| {
			page.read(cx).moves.reading.wheeled();
			let dy = event.delta.pixel_delta(px(20.)).y;
			if dy > px(0.) {
				page.update(cx, |page, cx| page.set_scrolled_up(true, cx));
			} else if dy < px(0.) {
				let offset = -watch_handle.offset().y;
				let end = watch_handle.max_offset().y;
				if end - offset <= AT_END {
					page.update(cx, |page, cx| page.set_scrolled_up(false, cx));
				}
			}
		})
		.children(items)
		.test_support();
	with_sheet_fades_past(region, handle, room).flex_1().mr(px(-SCROLL_GUTTER)).into_any_element()
}

/// The room at the reading column's top and foot (the foot clears the corner card).
pub(crate) fn column_room(cx: &App) -> EndRoom {
	EndRoom { top: px(20.), bottom: px(16.) + corner_room::height(cx) }
}

/// The pinned foot composer at the bottom of the chat sheet.
pub(crate) fn turn_panel(parts: &TurnParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let foot = foot(parts, window, cx);
	v_flex().id(reg("lesson:turn")).w_full().min_h_0().child(foot).test_support().into_any_element()
}

/// Culling threshold for long lesson reading columns; short lessons render all blocks directly.
const CULL_BLOCKS_OVER: usize = 24;
const BLOCK_CULL_OVERSCAN: f32 = 600.0;
/// How much of a block's top Find shows, as it shows a line of a passage, when it finds a place in
/// the block's words.
const FOUND_ROOM: f32 = 48.;

/// A block holding the place Find is at, outside the teacher's text, glided to by its top once it
/// is laid out; a passage glides to its own line.
fn shown_by_find(built: AnyElement, reveal: Option<&Reveal>) -> AnyElement {
	let Some(reveal) = reveal.cloned() else { return built };
	div()
		.w_full()
		.on_children_prepainted(move |shown, window, _| {
			if let Some(block) = shown.first() {
				reveal.show(Bounds::new(block.origin, size(block.size.width, block.size.height.min(px(FOUND_ROOM)))), window);
			}
		})
		.child(built)
		.into_any_element()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StreamSlot {
	Block(usize),
	ActiveCheck,
}

/// Maps `blocks` and the optional active check card into their rendered reading-column order.
/// When the answered block matching `in_turn_id` is already in `blocks`, `ActiveCheck` replaces it
/// in place; when `place_before_live` is true (a non-review check already sent) and live reply
/// blocks have begun at `live_blocks_start`, `ActiveCheck` sits directly before those live blocks.
/// A block that does not show (`Block::shows`) has no slot.
pub(crate) fn stream_slots(
	blocks: &[Block],
	in_turn_id: Option<&SharedString>,
	has_active_check: bool,
	place_before_live: bool,
	live_blocks_start: Option<usize>,
) -> Vec<StreamSlot> {
	let mut slots = Vec::with_capacity(blocks.len() + usize::from(has_active_check));
	let mut active_placed = false;
	for (at, block) in blocks.iter().enumerate() {
		if has_active_check && matches!(block, Block::Answered(done) if in_turn_id == Some(&done.tool_call_id)) {
			slots.push(StreamSlot::ActiveCheck);
			active_placed = true;
		} else if block.shows() {
			slots.push(StreamSlot::Block(at));
		}
	}
	if has_active_check && !active_placed {
		if place_before_live && let Some(start) = live_blocks_start {
			let first_live = slots.iter().position(|slot| matches!(slot, StreamSlot::Block(at) if *at >= start));
			slots.insert(first_live.unwrap_or(slots.len()), StreamSlot::ActiveCheck);
		} else {
			slots.push(StreamSlot::ActiveCheck);
		}
	}
	slots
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

/// A block's `row` with the learner's `files` under it, `at` in the column. They stand outside the
/// row, so a folded answer that was only a picture still shows.
fn with_files(page: &Entity<LessonPage>, row: Option<AnyElement>, files: &[LearnerFile], at: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let files = message_files(page, at, files, window, cx);
	v_flex().w_full().gap(px(8.)).children(row).children(files).into_any_element()
}

fn render_lesson_block(
	model: &LessonModel,
	seen: &LessonSeen,
	block: &Block,
	(at, is_first, show_step_heads): (usize, bool, bool),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let space_color = model.space.as_ref().map(|s| s.color_index);
	// Find lights its places in the words a block shows outside the teacher's text.
	let (lit, going) = model
		.page
		.read(cx)
		.find
		.as_ref()
		.map(|find| {
			let words = shown_words(block, &model.page.read(cx).homework);
			let going = match block {
				Block::Answered(done) => find.going_to(at, &done.tool_call_id, &words),
				_ => None,
			};
			(find.lights(at, &words, cx), going)
		})
		.unwrap_or_default();
	let mut lit = lit.into_iter();
	let (label, content, apart) = match block {
		Block::Passage { label, text } => {
			// A passage superseded by a later block has finished streaming: its last word shows,
			// hurried as every passage with something below it is.
			if seen.blocks.iter().skip(at + 1).any(Block::shows) && text.read(cx).is_streaming() {
				let passage = text.clone();
				window.defer(cx, move |_, cx| {
					passage.update(cx, |text, cx| {
						text.finish(cx);
						text.hurry(cx);
					});
				});
			}
			(
				label.clone(),
				in_role(Role::Reading, cx.look().tokens.text.body, cx).id(reg(&format!("lesson:passage-{at}"))).w_full().child(text.clone()).test_support().into_any_element(),
				if label.is_some() { STEPS_APART } else { BLOCKS_APART },
			)
		}
		Block::Figure(data) => (None, figure(&model.page, data, seen.printed, cx), BLOCKS_APART),
		Block::Visual(fig) => {
			let spot = cx.look().tokens.spot(space_color);
			(None, visual_figure(&model.page, fig, &format!("visual-{at}"), spot, cx), BLOCKS_APART)
		}
		Block::Demo(demo) => (None, demo_block(model, demo, at, !seen.work.as_ref().is_some_and(|w| w.turn_live), cx), BLOCKS_APART),
		Block::Plate(words, files) => (None, plate(&model.page, words, files, at, lit.next().unwrap_or_default(), window, cx), BLOCKS_APART),
		Block::Answered(block) => {
			let released = seen.filed_moments.get(&block.tool_call_id).copied();
			let (card_bg, card) = answered(&model.page, block, at, released, (lit.collect(), going), window, cx);
			// Shares the exact `check:{tool_call_id}` glide key with the active check card so
			// submitting or skipping smoothly collapses `340 pt -> 44 pt` with a full card fill.
			let glided = glide_card(&format!("check:{}", block.tool_call_id), card_bg, card, window, cx);
			(None, with_files(&model.page, Some(glided), &block.files, at, window, cx), BLOCKS_APART)
		}
		Block::Problem(posed) => {
			let spot = cx.look().tokens.spot(space_color);
			(None, closed_problem(&model.page, posed, at, (seen.printed, spot), lit.collect(), window, cx), BLOCKS_APART)
		}
		Block::Concluded(block) => (None, concluded(&model.page, block, at, window, cx), BLOCKS_APART),
		Block::Aside(line) => (None, aside(line, at, lit.next().unwrap_or_default(), cx), BLOCKS_APART),
		Block::FromEarlier { id, row, .. } => {
			let card = filed_card(&model.page, id, row, (at, lit.next().unwrap_or_default()), window, cx);
			(None, glide(&format!("from-earlier:{id}"), card, window, cx), BLOCKS_APART)
		}
		Block::Thinking { id, text, files } => {
			let row = if text.is_empty() { None } else { Some(thinking_row(&model.page, id, &format!("thinking-{at}"), text, (true, false), window, cx)) };
			(None, with_files(&model.page, row, files, at, window, cx), BLOCKS_APART)
		}
		Block::UpNext { title } => (None, up_next_card(title, at, lit.next().unwrap_or_default(), cx), STEPS_APART),
		Block::ToolGroup(group) => (None, tool_group_row(&model.page, group, at, seen.has_approval, window, cx), BLOCKS_APART),
		Block::PlanEnded { id, can_resume } => (
			None,
			plan_ended_card(&model.page, id, *can_resume, at, seen.keys_rest() || seen.resuming_plan, window, cx),
			BLOCKS_APART,
		),
	};
	// A block that came during this visit rises in. A passage shows letter by letter instead, and a
	// check's answer and a problem's close keep their own motion.
	let rises = matches!(
		block,
		Block::Plate(..) | Block::Problem(_) | Block::Figure(_) | Block::Visual(_) | Block::Demo(_) | Block::Aside(_) | Block::Thinking { .. } | Block::UpNext { .. } | Block::ToolGroup(_) | Block::PlanEnded { .. }
	);
	let content = match seen.arrivals.of(at) {
		Some(arrived) if rises => rise_from(div().w_full().child(content), arrived, window, cx).into_any_element(),
		_ => content,
	};
	let apart = if is_first { 0. } else { apart };
	let head_label = show_step_heads.then_some(label).flatten();
	step_block(head_label.as_ref(), &seen.plan_steps, content, measure(cx), cx).pt(px(apart)).into_any_element()
}

fn wrap_measured_block(built: AnyElement, key: usize, cache: Rc<RefCell<BlockHeightCache>>, defer_record: bool) -> AnyElement {
	if defer_record {
		return built;
	}
	div()
		.w_full()
		.on_children_prepainted(move |children, _, _| {
			if let Some(first) = children.first() {
				cache.borrow_mut().record(key, f32::from(first.size.height));
			}
		})
		.child(built)
		.into_any_element()
}

/// Builds the culled viewport plan for a long lesson stream, always pinning the first item, tail,
/// streaming passages, gliding answered cards, and the active in-stream check card.
fn plan_stream_viewport(
	slots: &[StreamSlot],
	seen: &LessonSeen,
	band: ViewportBand,
	height_cache: &BlockHeightCache,
	(gliding, found): (bool, Option<usize>),
	cx: &App,
) -> Vec<ViewportSlot> {
	let count = slots.len();
	let top_pad = f32::from(column_room(cx).top);
	plan_viewport(count, top_pad, band, |pos| match slots[pos] {
		StreamSlot::ActiveCheck => {
			// Always pin the active check card so scrolling 50+ blocks up never unmounts
			// `written_input`, `CodeEditorBox`, or `How sure?` state.
			(height_cache.height_or(ACTIVE_CHECK_CACHE_KEY, 340.0), true)
		}
		StreamSlot::Block(at) => {
			let h = height_cache.height_or(at, estimated_block_height(&seen.blocks[at]));
			let is_streaming = matches!(&seen.blocks[at], Block::Passage { text, .. } if text.read(cx).is_streaming());
			let is_gliding_card = gliding && matches!(&seen.blocks[at], Block::Answered(b) if seen.filed_moments.contains_key(&b.tool_call_id));
			// The block of Find's place is built wherever it is, so its place can be glided to.
			let pinned = pos == 0 || pos + 2 >= count || is_streaming || is_gliding_card || Some(at) == found;
			(h, pinned)
		}
	})
}

/// The blocks of the lesson, the active in-stream check card (cull-pinned), then the wait while
/// the teacher works and optional end notes.
pub(crate) fn reading_column(
	model: &LessonModel,
	seen: &LessonSeen,
	gliding: bool,
	color: Hsla,
	column_w: Pixels,
	window: &mut Window,
	cx: &mut App,
) -> ColumnDraw {
	let labeled_steps = seen.blocks.iter().filter(|b| matches!(b, Block::Passage { label: Some(_), .. })).count() + usize::from(seen.work.as_ref().and_then(|w| w.number).is_some());
	let show_step_heads = labeled_steps > 1;
	let active_asking = match &seen.waits {
		Waits::Asking(asking) => Some(asking.as_ref()),
		Waits::Nothing(_) => None,
	};
	let place_before_live = active_asking.is_some_and(|a| a.sent.is_some() && !a.question.is_review());
	let slots = stream_slots(&seen.blocks, seen.in_turn_id.as_ref(), active_asking.is_some(), place_before_live, seen.live_blocks_start);

	let (chat_id, found, reveal_target, pending_check_scroll) = {
		let page = model.page.read(cx);
		let found = page.find.as_ref().and_then(|find| Some((find.block()?, find.reveal.clone())));
		(page.chat_id.clone(), found, page.take_reveal_scroll(), page.pending_check_scroll.get())
	};
	let short_check_scroll = pending_check_scroll && active_asking.is_some() && window.viewport_size().height <= px(SHORT_CHECK_SCROLL_MAX_H);
	// Keep pinning the active check to the top across its 220 ms height glide so short windows
	// finish with the prompt and first choice in view once the glide settles.
	if pending_check_scroll && (!short_check_scroll || !gliding) {
		model.page.read(cx).pending_check_scroll.set(false);
	}
	let space_color = model.space.as_ref().map(|s| s.color_index);

	let height_cache: Rc<RefCell<BlockHeightCache>> = window.use_keyed_state("lesson:block-heights", cx, |_, _| Rc::new(RefCell::new(BlockHeightCache::default()))).read(cx).clone();
	height_cache.borrow_mut().sync(chat_id.as_ref());

	let render_slot = |slot: StreamSlot, pos: usize, window: &mut Window, cx: &mut App| -> (AnyElement, usize) {
		match slot {
			StreamSlot::Block(at) => {
				let built = render_lesson_block(model, seen, &seen.blocks[at], (at, pos == 0, show_step_heads), window, cx);
				let reveal = found.as_ref().filter(|(block, _)| *block == at && !matches!(seen.blocks[at], Block::Passage { .. })).map(|(_, reveal)| reveal);
				(shown_by_find(built, reveal), at)
			}
			StreamSlot::ActiveCheck => {
				let Some(asking) = active_asking else {
					return (div().into_any_element(), ACTIVE_CHECK_CACHE_KEY);
				};
				let card = check_card(&model.page, asking, seen, space_color, column_w, window, cx);
				let glided = glide(&format!("check:{}", asking.question.tool_call_id), card, window, cx);
				let apart = if pos == 0 { 0. } else { BLOCKS_APART };
				(step_block(None, &seen.plan_steps, glided, measure(cx), cx).pt(px(apart)).into_any_element(), ACTIVE_CHECK_CACHE_KEY)
			}
		}
	};

	let cull_band = (reveal_target.is_none() && !short_check_scroll && slots.len() > CULL_BLOCKS_OVER)
		.then(|| ViewportBand::from_scroll(&seen.column, BLOCK_CULL_OVERSCAN))
		.flatten();
	let mut items = Vec::new();
	// The block each item shows, or none for a gap.
	let mut shown = Vec::new();
	let mut active_item_index = None;
	if let Some(band) = cull_band {
		let plan = {
			let cache = height_cache.borrow();
			plan_stream_viewport(&slots, seen, band, &cache, (gliding, found.as_ref().map(|(block, _)| *block)), cx)
		};
		for slot in plan {
			match slot {
				ViewportSlot::Gap(h) => {
					shown.push(None);
					items.push(div().w_full().h(px(h)).flex_none().into_any_element());
				}
				ViewportSlot::Item(pos) => {
					let stream_slot = slots[pos];
					let (built, key) = render_slot(stream_slot, pos, window, cx);
					if matches!(stream_slot, StreamSlot::ActiveCheck) {
						active_item_index = Some(items.len());
					}
					shown.push(Some(key));
					items.push(wrap_measured_block(built, key, height_cache.clone(), gliding));
				}
			}
		}
	} else {
		for (pos, &stream_slot) in slots.iter().enumerate() {
			let (built, key) = render_slot(stream_slot, pos, window, cx);
			if matches!(stream_slot, StreamSlot::ActiveCheck) {
				active_item_index = Some(items.len());
			}
			shown.push(Some(key));
			items.push(wrap_measured_block(built, key, height_cache.clone(), gliding));
		}
	}

	let wait_label = seen.work.as_ref().and_then(|work| work.number.map(|n| SharedString::from(n.to_string())));
	let wait_apart = if items.is_empty() { 0. } else if wait_label.is_some() { STEPS_APART } else { BLOCKS_APART };
	let wait = wait_block(&model.page, seen.work.as_ref(), seen.has_steps, seen.has_running_tool_group, &model.teacher, window, cx);
	let wait_head = show_step_heads.then_some(wait_label).flatten();
	items.push(step_block(wait_head.as_ref(), &seen.plan_steps, wait, measure(cx), cx).pt(px(if seen.work.is_some() { wait_apart } else { 0. })).into_any_element());
	// The offer waits for the teacher to be done, as the reply it stands under does.
	let at_work = seen.work.as_ref().is_some_and(Work::is_waited_for);
	// Folding, it keeps the space it last offered.
	let offer = model.move_offer.clone().filter(|_| !at_work && !model.page.read(cx).homework.stays_with_deadline);
	let offer = glide_open_held("lesson:move-offer", offer, |to, _, cx| div().w_full().pt(px(BLOCKS_APART)).child(move_offer_card(&model.page, &to, cx)).into_any_element(), window, cx);
	items.push(div().w_full().max_w(px(measure(cx))).child(offer).into_any_element());
	let notes_strip = end_notes_block(&model.page, seen.end_notes.as_ref(), seen.end_notes_arrived, color, window, cx);
	items.push(div().w_full().max_w(px(measure(cx))).child(notes_strip).into_any_element());

	// The room over a check's card is inside its item, as is the column's own room over the first
	// item. The view starts at the card, so a short window has room for the keys at its foot.
	let pinned_check = active_item_index.filter(|_| short_check_scroll).map(|at| (at, px(BLOCKS_APART)));
	let scroll_to_item = reveal_target.map(|at| (at, px(0.))).or(pinned_check);
	let page = model.page.read(cx);
	let moves = &page.moves;
	// Find's glide turns with its place only while the view is where it put it.
	let placed_by_find = moves.find.gliding() || (page.find.is_some() && moves.find.holds(&seen.column));
	let free = !page.following && scroll_to_item.is_none() && !moves.glide.gliding() && !placed_by_find;
	moves.reading.keep(&seen.column, shown, free);
	ColumnDraw { items, scroll_to_item }
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::pages::lesson::AnsweredBlock;
	use crate::records::lesson_sheets::PosedProblem;

	fn aside_block(line: &str) -> Block {
		Block::Aside(SharedString::from(line))
	}

	fn answered_block(id: &str) -> Block {
		Block::Answered(AnsweredBlock {
			tool_call_id: SharedString::from(id),
			question: SharedString::from("Q"),
			options: Vec::new(),
			answer_text: None,
			typed_answer: None,
			dont_know: false,
			verdict: None,
			right_text: None,
			typed_right: None,
			thinking: None,
			files: Vec::new(),
			more: None,
		})
	}

	#[test]
	fn a_problem_has_a_slot_only_once_closed_and_the_check_keeps_its_place_before_the_reply() {
		let posed = |closed| {
			Block::Problem(Box::new(PosedProblem { tool_call_id: "p1".into(), statement: "Prove it.".into(), piece: None, choices: None, figure: None, closed }))
		};
		let turn_id = SharedString::from("q1");
		let slots = |closed| stream_slots(&[aside_block("intro"), posed(closed), aside_block("learner"), aside_block("reply")], Some(&turn_id), true, true, Some(3));
		assert_eq!(slots(false), vec![StreamSlot::Block(0), StreamSlot::Block(2), StreamSlot::ActiveCheck, StreamSlot::Block(3)]);
		assert_eq!(slots(true), vec![StreamSlot::Block(0), StreamSlot::Block(1), StreamSlot::Block(2), StreamSlot::ActiveCheck, StreamSlot::Block(3)]);
	}

	#[test]
	fn stream_slots_keeps_active_check_above_streaming_reply_blocks() {
		let turn_id = SharedString::from("q1");
		// Case 1: Answered block is already present -> ActiveCheck replaces it in place.
		let blocks = vec![aside_block("intro"), answered_block("q1"), aside_block("reply")];
		assert_eq!(
			stream_slots(&blocks, Some(&turn_id), true, true, Some(2)),
			vec![StreamSlot::Block(0), StreamSlot::ActiveCheck, StreamSlot::Block(2)]
		);

		// Case 2: Check sent, answered block not persisted yet, live reply started at index 1.
		let blocks = vec![aside_block("intro"), aside_block("reply")];
		assert_eq!(
			stream_slots(&blocks, Some(&turn_id), true, true, Some(1)),
			vec![StreamSlot::Block(0), StreamSlot::ActiveCheck, StreamSlot::Block(1)]
		);

		// Case 3: Active check not yet sent -> stays at the end even if live_blocks_start is set.
		assert_eq!(
			stream_slots(&blocks, Some(&turn_id), true, false, Some(1)),
			vec![StreamSlot::Block(0), StreamSlot::Block(1), StreamSlot::ActiveCheck]
		);

		// Case 4: Sent review card (`place_before_live == false`) stays at end after later messages.
		let with_plate = vec![aside_block("intro"), aside_block("learner follow-up"), aside_block("reply")];
		assert_eq!(
			stream_slots(&with_plate, Some(&turn_id), true, false, Some(2)),
			vec![StreamSlot::Block(0), StreamSlot::Block(1), StreamSlot::Block(2), StreamSlot::ActiveCheck]
		);

		// Case 5: Out-of-bounds live_blocks_start clamps cleanly to end.
		assert_eq!(
			stream_slots(&blocks, Some(&turn_id), true, true, Some(99)),
			vec![StreamSlot::Block(0), StreamSlot::Block(1), StreamSlot::ActiveCheck]
		);
	}
}
