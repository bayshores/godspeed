//! Open-book lesson geometry and `240ms + 220ms` smooth split transitions (`globals.css:1050-1215`,
//! `use-book-move.ts`, `use-left-slide.ts`). Keeps `look/quiet/lesson.rs` concise and testable.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, Pixels, ScrollEvent, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use super::figure::{figure, visual_figure};
use crate::kit::corner_room;
use super::plan::{PlanAt, ProblemsAt};
use super::record::{answered, filed_card, plate, step_block, thinking_row};
use super::foot::foot;
use super::turn::{TurnParts, above, stuck};
use super::wait::{WaitShow, wait_block};
use crate::derive::lesson_layout::LEFT_SHARE;
use crate::kit::demo_card::demo_block;
use crate::kit::reg;
use crate::kit::scroll_edges::{SCROLL_GUTTER, with_edge_fades};
use crate::kit::words::{Role, in_role};
use crate::look::ActiveLook as _;
use crate::look::moves::{Curve, Move};
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::pages::lesson::{Block, LessonModel, LessonPage, Waits, Work};
use crate::pages::lesson_state::BoxView;
use crate::records::lesson::StepJump;
use crate::records::lesson_sheets::{EndNotesData, OpenProblem, ProblemListItem};
use crate::writing::WritingBox;

pub(crate) const MEASURE: f32 = 760.;
const STEPS_APART: f32 = 40.;
const BLOCKS_APART: f32 = 20.;

/// Maximum width of the centered lesson pair (`--lh-page-w`, `globals.css:1055`).
pub(crate) const PAIR_MAX_W: f32 = 1460.;
/// Gap between open-book pages and between the 58% problem sheet and 42% talk column (`--lh-pair-gap`).
pub(crate) const PAIR_GAP: f32 = 48.;
/// Turn column minimum and maximum widths (`globals.css:1063`).
const TURN_MIN_W: f32 = 420.;
const TURN_MAX_W: f32 = 688.;
/// Horizontal slide duration for opening/shutting the book and left-sliding a problem (`use-book-move.ts`).
pub(crate) const SLIDE_MS: u64 = 240;
/// Right-page rise/sink duration following the horizontal slide (`use-book-move.ts`).
pub(crate) const RISE_MS: u64 = 220;

/// Column widths derived from the lesson's room width and side inset (`globals.css:1054-1065`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BookGeometry {
	pub(crate) pair_w: f32,
	pub(crate) gap: f32,
	pub(crate) turn_w: f32,
	pub(crate) text_w: f32,
	pub(crate) split_left_w: f32,
	pub(crate) split_right_w: f32,
}

/// Computes exact `v0.6.83` open-book and 58%/42% homework split widths for `room_w` and `side`.
pub(crate) fn book_geometry(room_w: f32, side: f32) -> BookGeometry {
	let pair_w = (room_w - 2. * side).clamp(320., PAIR_MAX_W);
	let gap = PAIR_GAP;
	let avail = (pair_w - gap).max(320.);
	let turn_w = (avail * 0.5).clamp(TURN_MIN_W, TURN_MAX_W).min(avail);
	let text_w = (avail - turn_w).max(320.);
	let split_left_w = (avail * LEFT_SHARE).round().max(320.);
	let split_right_w = (avail - split_left_w).max(300.);
	BookGeometry { pair_w, gap, turn_w, text_w, split_left_w, split_right_w }
}

/// Which wide layout the lesson is currently in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BookMode {
	/// Single-column / shut book: centered reading column with writing row pinned beneath.
	Shut,
	/// Wide open book (`>= 1000` pt): reading left page + bottom-aligned Your turn right page.
	OpenBook,
	/// Wide 58% / 42% homework split: open problem left sheet + reading/writing right column.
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
	/// Left 58% problem sheet slide-in progress (`240ms` ease-out).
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

/// The reading column's scrolling region, updating `scrolled_up` when the learner scrolls above rest.
pub(crate) fn scrolling(handle: &ScrollHandle, page: &Entity<LessonPage>, items: Vec<AnyElement>, (side, bottom): (Pixels, Pixels), cx: &App) -> AnyElement {
	let page = page.clone();
	let watch_handle = handle.clone();
	// The scrollbar's gutter comes out of the right padding, or out of the room beside a column with none.
	let from_pad = side.min(px(SCROLL_GUTTER));
	let region = div()
		.id(reg("scroll:lesson:column"))
		.w_full()
		.flex_1()
		.min_h_0()
		.flex()
		.flex_col()
		.pl(side)
		.pr(side - from_pad)
		.pt(px(24.))
		.pb(bottom + corner_room::height(cx))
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
	with_edge_fades(region, handle, cx.look().tokens.surface.page).flex_1().mr(from_pad - px(SCROLL_GUTTER)).into_any_element()
}

/// Your turn: what waits over the writing row, scrolling there: a waiting question, with its
/// "Stuck?" row pinned under it, or the end notes. With neither, the row stands alone.
pub(crate) fn turn_panel(parts: &TurnParts, max_height: Pixels, padding: Pixels, docked: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let above = above(parts, window, cx);
	let stuck = stuck(parts, cx);
	let foot = foot(parts, window, cx);
	let page = cx.look().tokens.surface.page;
	let above = above.map(|above| {
		let region = div().id(reg("scroll:lesson:turn")).w_full().min_h_0().flex_shrink(1.).overflow_y_scroll().track_scroll(parts.scroll).child(above).test_support();
		with_edge_fades(region, parts.scroll, page).flex_shrink(1.).mr(px(-SCROLL_GUTTER))
	});
	v_flex()
		.id(reg("lesson:turn"))
		.w_full()
		.max_h(max_height)
		.py(padding)
		.when(!docked, |el| el.px(padding))
		.gap(px(20.))
		.bg(page)
		.children(above)
		.children(stuck)
		.child(foot)
		.test_support()
		.into_any_element()
}

/// What the lesson page shows this frame, taken from `LessonPage` in one read.
pub(crate) struct LessonSeen {
	pub(crate) blocks: Vec<Block>,
	pub(crate) waits: Waits,
	pub(crate) work: Option<Work>,
	pub(crate) steps: Vec<SharedString>,
	pub(crate) plan_steps: Vec<SharedString>,
	pub(crate) plan_jumps: Vec<Option<StepJump>>,
	pub(crate) plan_links: Vec<(usize, usize)>,
	pub(crate) plan_visited: Vec<bool>,
	pub(crate) plan_done: usize,
	pub(crate) plan_current: Option<usize>,
	pub(crate) plan_lit: Option<(usize, Moment)>,
	pub(crate) plan_open: bool,
	/// The problem list, when the lesson works through one, and why no problem can open yet.
	pub(crate) problem_list: Option<Vec<ProblemListItem>>,
	pub(crate) problem_blocked: Option<&'static str>,
	pub(crate) failure: Option<SharedString>,
	pub(crate) folded: bool,
	pub(crate) printed: bool,
	pub(crate) open_problem: Option<OpenProblem>,
	pub(crate) pin_problem: bool,
	pub(crate) has_printed_problem: bool,
	pub(crate) problem_folded: bool,
	pub(crate) problem_picked: Vec<usize>,
	pub(crate) problem_walked: Option<usize>,
	pub(crate) problem_scroll: ScrollHandle,
	pub(crate) end_notes: Option<EndNotesData>,
	pub(crate) in_turn_id: Option<SharedString>,
	pub(crate) filed_moments: HashMap<SharedString, Moment>,
	pub(crate) scrolled_up: bool,
	pub(crate) column: ScrollHandle,
	pub(crate) turn_scroll: ScrollHandle,
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) view: BoxView,
}

impl LessonSeen {
	pub(crate) fn of(model: &LessonModel, cx: &App) -> Self {
		let page = model.page.read(cx);
		Self {
			blocks: page.blocks.clone(),
			waits: page.waits.clone(),
			work: page.work.clone(),
			steps: page.steps.clone(),
			plan_steps: page.plan_steps.clone(),
			plan_jumps: page.plan_jumps.clone(),
			plan_links: page.plan_links.clone(),
			plan_visited: page.plan_visited.clone(),
			plan_done: page.done,
			plan_current: page.current,
			plan_lit: page.lit,
			plan_open: page.plan_open,
			problem_list: page.has_problem_list().then(|| page.homework.problem_list.clone()),
			problem_blocked: page.problem_blocked(),
			failure: page.failure.clone(),
			folded: page.folded,
			printed: page.printed,
			open_problem: page.homework.open_problem.clone(),
			pin_problem: page.homework.has_pinned_problem(&page.waits),
			has_printed_problem: page.homework.has_printed_problem(),
			problem_folded: page.homework.is_problem_folded(),
			problem_picked: page.homework.problem_picked.clone(),
			problem_walked: page.homework.problem_walked,
			problem_scroll: page.homework.problem_scroll.clone(),
			end_notes: page.homework.end_notes.clone(),
			in_turn_id: page.in_turn_id().cloned(),
			filed_moments: page.homework.filed_moments.clone(),
			scrolled_up: page.homework.scrolled_up,
			column: page.column.clone(),
			turn_scroll: page.turn_scroll.clone(),
			writing: page.writing.clone(),
			view: page.box_view(&model.teacher, cx),
		}
	}

	pub(crate) fn plan_at(&self, show_printed_toggle: bool) -> PlanAt<'_> {
		PlanAt {
			steps: &self.plan_steps,
			jumps: &self.plan_jumps,
			links: &self.plan_links,
			visited: &self.plan_visited,
			done: self.plan_done,
			current: self.plan_current,
			lit: self.plan_lit,
			open: self.plan_open,
			printed_toggle: (show_printed_toggle && self.has_printed_problem).then_some(self.printed),
			problems: self.problem_list.as_deref().map(|list| ProblemsAt { list, open: self.open_problem.as_ref().and_then(|p| p.number.as_deref()), blocked: self.problem_blocked }),
		}
	}

	pub(crate) fn turn<'a>(&'a self, page: &'a Entity<LessonPage>, docked: bool, changed: Option<Moment>, (space_color, accent): (Option<usize>, Hsla), width: Pixels) -> TurnParts<'a> {
		let allow = self.work.as_ref().is_some_and(|work| !work.approvals.is_empty());
		TurnParts {
			page,
			scroll: &self.turn_scroll,
			waits: &self.waits,
			busy: self.work.is_some(),
			allow,
			failure: self.failure.as_ref(),
			end_notes: self.end_notes.as_ref(),
			space_color,
			accent,
			view: self.view.clone(),
			writing: &self.writing,
			docked: docked.then_some(self.folded),
			changed,
			width,
		}
	}
}

/// The blocks of the lesson, then the wait while the teacher works.
pub(crate) fn reading_column(model: &LessonModel, seen: &LessonSeen, (space_color, color): (Option<usize>, Hsla), show_reading_paper: bool, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let labeled_steps = seen.blocks.iter().filter(|b| matches!(b, Block::Passage { label: Some(_), .. })).count() + usize::from(seen.work.as_ref().and_then(|w| w.number).is_some());
	let show_step_heads = labeled_steps > 1;
	let mut items = Vec::new();
	for (at, block) in seen.blocks.iter().enumerate() {
		if let Block::Answered(done) = block
			&& seen.in_turn_id.as_ref() == Some(&done.tool_call_id)
		{
			continue;
		}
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
			Block::Visual(fig) => (None, visual_figure(&model.page, fig, at, color, cx), BLOCKS_APART),
			Block::Demo(demo) => (None, demo_block(model, demo, at, seen.work.is_none(), cx), BLOCKS_APART),
			Block::Plate(words, files) => (None, plate(words, files, at, space_color, window, cx), BLOCKS_APART),
			Block::Answered(block) => {
				let released = seen.filed_moments.get(&block.tool_call_id).copied();
				let card = filed_card(&block.tool_call_id, released, answered(&model.page, block, at, released, window, cx), window, cx);
				(None, card, BLOCKS_APART)
			}
			Block::Thinking { id, text } => (None, thinking_row(&model.page, id, &format!("thinking-{at}"), text, (true, false), window, cx), BLOCKS_APART),
		};
		let apart = if items.is_empty() { 0. } else { apart };
		let head_label = show_step_heads.then_some(label).flatten();
		items.push(step_block(head_label.as_ref(), &seen.plan_steps, content, (MEASURE, color), cx).pt(px(apart)).into_any_element());
	}
	let wait_label = seen.work.as_ref().and_then(|work| work.number.map(|n| SharedString::from(n.to_string())));
	let wait_apart = if items.is_empty() { 0. } else if wait_label.is_some() { STEPS_APART } else { BLOCKS_APART };
	let wait = wait_block(&model.page, seen.work.as_ref(), &seen.steps, &model.teacher, WaitShow { steps_here: !model.activity_open, show_reading: show_reading_paper }, window, cx);
	let wait_head = show_step_heads.then_some(wait_label).flatten();
	items.push(step_block(wait_head.as_ref(), &seen.plan_steps, wait, (MEASURE, color), cx).pt(px(if seen.work.is_some() { wait_apart } else { 0. })).into_any_element());
	items
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn book_geometry_matches_v0683_clamps_and_58_42_split() {
		// Medium/wide threshold (1100 window -> 1072 room, 32 side).
		let mid = book_geometry(1072., 32.);
		assert_eq!(mid.pair_w, 1008.);
		assert_eq!(mid.gap, 48.);
		assert_eq!(mid.turn_w, 480.);
		assert_eq!(mid.text_w, 480.);
		assert!((mid.split_left_w / mid.pair_w - 0.553).abs() < 0.01);

		// 1500 window -> 1472 room, 32 side.
		let wide = book_geometry(1472., 32.);
		assert_eq!(wide.pair_w, 1408.);
		assert_eq!(wide.turn_w, 680.);
		assert_eq!(wide.text_w, 680.);

		// 2200 window -> 2172 room: capped at 1460 pair, turn clamped at 688.
		let vwide = book_geometry(2172., 32.);
		assert_eq!(vwide.pair_w, 1460.);
		assert_eq!(vwide.turn_w, 688.);
		assert_eq!(vwide.text_w, 724.);
		assert!((vwide.split_left_w / vwide.pair_w - 0.561).abs() < 0.01);
	}
}
