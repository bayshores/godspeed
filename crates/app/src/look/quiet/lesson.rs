//! Quiet's lesson: the plan under the head, the reading column with hanging step numbers, the wait
//! at its end, open homework problems in the 58% `Left` split on wide rooms (`>= 1000` pt) or
//! `Pinned` + folded on single-column rooms, Your turn (right column on wide, docked at foot on
//! narrow/medium), and the jump-to-end key when scrolled above rest.

use std::collections::HashMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, Pixels, ScrollEvent, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::lesson_dock::{DOCK_DEFAULT_W, DOCUMENT_DEFAULT_W, DockPanelKind, dock_max_width, dock_width};
use crate::derive::lesson_layout::{FOLD_MIN, TurnPlace, TurnPlaceInput, fold_room, turn_place};
use crate::kit::demo_card::demo_block;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::lesson::doc_panel::{DocPanelView, doc_panel};
use crate::kit::lesson::figure::{figure, visual_figure};
use crate::kit::lesson::plan::{PlanAt, plan};
use crate::kit::lesson::problem::{PinnedFold, ProblemPane, left_split_width, open_problem_pane, problem_exceeds_fold};
use crate::kit::lesson::record::{answered, filed_card, plate};
use crate::kit::lesson::sheet_panel::{SheetPanelView, sheet_panel};
use crate::kit::lesson::turn::{TurnParts, above, well};
use crate::kit::lesson::wait::{WaitShow, wait_block};
use crate::kit::scroll_edges::with_edge_fades;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::motion::moment::Moment;
use crate::pages::lesson::{Block, LessonModel, LessonPage, Waits, Work};
use crate::pages::lesson_state::BoxView;
use crate::records::lesson_sheets::{EndNotesData, OpenProblem};
use crate::writing::WritingBox;

const MEASURE: f32 = 680.;
/// The gutter the step numbers hang in, and a narrow page's.
const GUTTER: f32 = 48.;
const GUTTER_NARROW: f32 = 40.;
/// Your turn's column on a wide page, and on a very wide one.
const TURN: f32 = 380.;
const TURN_VERY_WIDE: f32 = 440.;
/// Steps apart in the column, and the other blocks of a step.
const STEPS_APART: f32 = 48.;
const BLOCKS_APART: f32 = 24.;
/// A step number's drop from the top of its step's first line, to sit on that line's baseline.
const NUMBER_DROP: f32 = 5.;

/// What the page shows this frame, taken from the lesson page in one read.
struct Seen {
	blocks: Vec<Block>,
	waits: Waits,
	work: Option<Work>,
	steps: Vec<SharedString>,
	plan_steps: Vec<SharedString>,
	plan_done: usize,
	plan_current: Option<usize>,
	plan_lit: Option<(usize, Moment)>,
	plan_open: bool,
	failure: Option<SharedString>,
	folded: bool,
	printed: bool,
	open_problem: Option<OpenProblem>,
	pin_problem: bool,
	has_printed_problem: bool,
	problem_folded: bool,
	problem_picked: Vec<usize>,
	problem_scroll: ScrollHandle,
	end_notes: Option<EndNotesData>,
	in_turn_id: Option<SharedString>,
	filed_moments: HashMap<SharedString, Moment>,
	scrolled_up: bool,
	column: ScrollHandle,
	turn_scroll: ScrollHandle,
	writing: Entity<WritingBox>,
	view: BoxView,
}

impl Seen {
	fn of(model: &LessonModel, cx: &App) -> Seen {
		let page = model.page.read(cx);
		Seen {
			blocks: page.blocks.clone(),
			waits: page.waits.clone(),
			work: page.work.clone(),
			steps: page.steps.clone(),
			plan_steps: page.plan_steps.clone(),
			plan_done: page.done,
			plan_current: page.current,
			plan_lit: page.lit,
			plan_open: page.plan_open,
			failure: page.failure.clone(),
			folded: page.folded,
			printed: page.printed,
			open_problem: page.homework.open_problem.clone(),
			pin_problem: page.homework.has_pinned_problem(&page.waits),
			has_printed_problem: page.homework.has_printed_problem(),
			problem_folded: page.homework.is_problem_folded(),
			problem_picked: page.homework.problem_picked.clone(),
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

	fn plan_at(&self, show_printed_toggle: bool) -> PlanAt<'_> {
		PlanAt {
			steps: &self.plan_steps,
			done: self.plan_done,
			current: self.plan_current,
			lit: self.plan_lit,
			open: self.plan_open,
			printed_toggle: (show_printed_toggle && self.has_printed_problem).then_some(self.printed),
		}
	}

	fn turn<'a>(&'a self, page: &'a Entity<LessonPage>, docked: bool, changed: Option<Moment>, accent: Hsla, width: Pixels) -> TurnParts<'a> {
		let allow = self.work.as_ref().is_some_and(|work| !work.approvals.is_empty());
		TurnParts {
			page,
			scroll: &self.turn_scroll,
			waits: &self.waits,
			busy: self.work.is_some(),
			allow,
			failure: self.failure.as_ref(),
			end_notes: self.end_notes.as_ref(),
			accent,
			view: self.view.clone(),
			writing: &self.writing,
			docked: docked.then_some(self.folded),
			changed,
			width,
		}
	}
}

pub(crate) fn lesson(model: &LessonModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let seen = Seen::of(model, cx);
	let changed = model.page.read(cx).waits_changed;
	let active_dock = model.page.read(cx).panels.active_dock();
	let color = {
		let tokens = &cx.look().tokens;
		model.space.as_ref().map_or(tokens.text.one, |space| tokens.spaces[space.color_index].fill)
	};
	if let Some(kind) = active_dock {
		let window_w = f32::from(window.viewport_size().width);
		let dock = match kind {
			DockPanelKind::Document => doc_panel(DocPanelView { frame: &model.frame, page: &model.page, accent: color, saved_width: model.dock_width, window_w }, window, cx),
			DockPanelKind::Sheet => sheet_panel(SheetPanelView { frame: &model.frame, page: &model.page, saved_width: model.dock_width, window_w }, window, cx),
		};
		if let Some(dock) = dock {
			let outer_id = reg_fills(&format!("lesson:{}", room.width.name()), "holds the lesson beside its docked panel");
			if room.size.width < px(820.) {
				return h_flex().id(outer_id).size_full().justify_center().p(px(8.)).child(dock).test_support().into_any_element();
			}
			let max_w = dock_max_width(window_w);
			let default_w = match kind {
				DockPanelKind::Document => DOCUMENT_DEFAULT_W.min(max_w).max(DOCK_DEFAULT_W),
				DockPanelKind::Sheet => DOCK_DEFAULT_W,
			};
			let used = dock_width(model.dock_width.unwrap_or(default_w), window_w) + 12.;
			let mut inner_size = room.size;
			inner_size.width = (room.size.width - px(used)).max(px(360.));
			let inner_room = Room::of(inner_size);
			let body = lesson_body(model, &seen, changed, color, (inner_room, false), window, cx);
			return h_flex()
				.id(outer_id)
				.size_full()
				.min_w_0()
				.child(div().flex_1().min_w_0().h_full().child(body))
				.child(div().flex_none().h_full().py(px(8.)).pr(px(12.)).child(dock))
				.test_support()
				.into_any_element();
		}
	}
	lesson_body(model, &seen, changed, color, (room, true), window, cx)
}

fn lesson_body(model: &LessonModel, seen: &Seen, changed: Option<Moment>, color: Hsla, (room, tag_outer): (Room, bool), window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let side = tokens.space.page_side.at(room.width);
	let gutter = px(if room.width == Width::Narrow { GUTTER_NARROW } else { GUTTER });
	let has_plan = !seen.plan_steps.is_empty();
	let plan_height = if has_plan { 44.0 } else { 0.0 };
	let place = turn_place(TurnPlaceInput {
		room_width: f32::from(room.size.width),
		room_height: (f32::from(room.size.height) - plan_height).max(0.0),
		pin_problem: seen.pin_problem,
		has_text: !seen.blocks.is_empty(),
		book_open: true,
	});
	let show_reading_paper = !matches!(place, TurnPlace::Left | TurnPlace::Pinned);
	let plan_el = plan(&model.page, seen.plan_at(seen.pin_problem), color, window, cx);
	let items = column(model, seen, gutter, color, show_reading_paper, window, cx);
	let jump = seen.scrolled_up.then(|| jump_to_end_row(&model.page, side, cx));

	if let Some(problem) = seen.open_problem.as_ref().filter(|_| seen.pin_problem) {
		let ctx = ProblemCtx { model, seen, problem, plan_el, items, jump, room, side, gutter, accent: color, changed };
		return match place {
			TurnPlace::Left => left_split(ctx, window, cx),
			_ => pinned_layout(ctx, window, cx),
		};
	}

	let suffix = if tag_outer { room.width.name() } else { "inner" };
	let id = match room.width {
		Width::Narrow | Width::Medium => reg_fills(&format!("lesson:{suffix}"), "docks Your turn at the foot while the lesson grows"),
		Width::Wide | Width::VeryWide => reg(&format!("lesson:{suffix}")),
	};
	match room.width {
		Width::Wide | Width::VeryWide => {
			let wide = room.width == Width::Wide;
			let turn_width = px(if wide { TURN } else { TURN_VERY_WIDE });
			let card = card(&seen.turn(&model.page, false, changed, color, turn_width - px(40.)), room.size.height - px(24.), px(20.), false, window, cx);
			let bottom = cx.look().tokens.space.section;
			let reading = v_flex()
				.h_full()
				.min_w_0()
				.children(plan_el.map(|p| div().pl(side + gutter - px(8.)).pr(side).pt(px(8.)).child(p)))
				.child(scrolling(&seen.column, &model.page, items, (side, bottom), cx))
				.children(jump);
			let turn = div().w(turn_width).flex_none().pt(px(8.)).pb(px(8.)).pr(px(16.)).child(card);
			let group = if wide {
				h_flex().size_full().items_start().child(reading.flex_1()).child(turn)
			} else {
				// The reading column and Your turn centre together as one group.
				let reading = reading.w(side * 2. + gutter + px(MEASURE)).flex_none();
				h_flex().size_full().items_start().justify_center().gap(px(16.)).child(reading).child(turn)
			};
			group.id(id).test_support().into_any_element()
		}
		Width::Narrow | Width::Medium => {
			let measure = gutter + px(MEASURE);
			let centred = |content: AnyElement| div().w_full().max_w(measure).mx_auto().child(content).into_any_element();
			let plan_row = plan_el.map(|p| div().w_full().px(side).child(centred(div().pl(gutter - px(8.)).pt(px(8.)).child(p).into_any_element())));
			let items = items.into_iter().map(centred).collect();
			let reading = v_flex()
				.w_full()
				.flex_1()
				.min_h_0()
				.children(plan_row)
				.child(scrolling(&seen.column, &model.page, items, (side, px(24.)), cx))
				.children(jump);
			let padding = px(if room.width == Width::Narrow { 16. } else { 20. });
			let dock_width = (room.size.width - px(12.)).min(measure + side * 2.);
			let card = card(&seen.turn(&model.page, true, changed, color, dock_width - padding * 2.), room.size.height * 0.5, padding, true, window, cx);
			let dock = div().w_full().flex_none().flex().justify_center().px(px(6.)).child(div().w(dock_width).child(card));
			v_flex().id(id).size_full().child(reading).child(dock).test_support().into_any_element()
		}
	}
}

struct ProblemCtx<'a> {
	model: &'a LessonModel,
	seen: &'a Seen,
	problem: &'a OpenProblem,
	plan_el: Option<AnyElement>,
	items: Vec<AnyElement>,
	jump: Option<AnyElement>,
	room: Room,
	side: Pixels,
	gutter: Pixels,
	accent: Hsla,
	changed: Option<Moment>,
}

/// Wide (`>= 1000` pt) open homework problem: 58% left split beside the reading column + writing row.
fn left_split(ctx: ProblemCtx<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let printed_in_step_line = ctx.plan_el.is_some();
	let gap = px(16.);
	let inner_w = (ctx.room.size.width - px(32.)).max(px(640.));
	let left_w = left_split_width(inner_w, gap);
	let right_w = (inner_w - left_w - gap).max(px(300.));
	let pane = open_problem_pane(
		&ProblemPane {
			page: &ctx.model.page,
			problem: ctx.problem,
			scroll: &ctx.seen.problem_scroll,
			printed: ctx.seen.printed,
			printed_in_step_line,
			picked: &ctx.seen.problem_picked,
			accent: ctx.accent,
			pinned_fold: None,
		},
		window,
		cx,
	);
	let foot_card = card(&ctx.seen.turn(&ctx.model.page, false, ctx.changed, ctx.accent, right_w - px(32.)), ctx.room.size.height * 0.42, px(16.), false, window, cx);
	let right = v_flex()
		.flex_1()
		.min_w_0()
		.h_full()
		.min_h_0()
		.gap(px(8.))
		.child(scrolling(&ctx.seen.column, &ctx.model.page, ctx.items, (px(8.), px(16.)), cx))
		.children(ctx.jump)
		.child(div().w_full().flex_none().child(foot_card));
	let split = h_flex()
		.id(reg_fills("lesson:left-split", "splits the wide room into a 58% open problem column and the reading column"))
		.w_full()
		.flex_1()
		.min_h_0()
		.px(px(16.))
		.pb(px(12.))
		.pt(px(8.))
		.gap(gap)
		.child(div().w(left_w).h_full().min_h_0().flex_none().child(pane))
		.child(right)
		.test_support();
	v_flex()
		.id(reg_fills(&format!("lesson:{}", ctx.room.width.name()), "splits the wide room into a 58% open problem column and the reading column"))
		.size_full()
		.children(ctx.plan_el.map(|p| div().w_full().px(ctx.side).pt(px(8.)).child(p)))
		.child(split)
		.test_support()
		.into_any_element()
}

/// Single-column (`< 1000` pt) open homework problem: pinned under step line with Whole problem/Less.
fn pinned_layout(ctx: ProblemCtx<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let printed_in_step_line = ctx.plan_el.is_some();
	let measure = ctx.gutter + px(MEASURE);
	let centred = |content: AnyElement| div().w_full().max_w(measure).mx_auto().child(content).into_any_element();
	let room_h = f32::from(ctx.room.size.height) - if ctx.plan_el.is_some() { 44.0 } else { 0.0 };
	let fold_height = fold_room(room_h, 240.0);
	let open_height = (room_h * 0.36).max(FOLD_MIN + 60.0);
	let overflows = problem_exceeds_fold(ctx.problem, fold_height);
	let pane = open_problem_pane(
		&ProblemPane {
			page: &ctx.model.page,
			problem: ctx.problem,
			scroll: &ctx.seen.problem_scroll,
			printed: ctx.seen.printed,
			printed_in_step_line,
			picked: &ctx.seen.problem_picked,
			accent: ctx.accent,
			pinned_fold: Some(PinnedFold { folded: ctx.seen.problem_folded, fold_height, open_height, overflows }),
		},
		window,
		cx,
	);
	let plan_row = ctx.plan_el.map(|p| div().w_full().px(ctx.side).pt(px(8.)).child(centred(p)));
	let pin_row = div().w_full().flex_none().px(ctx.side).pt(px(8.)).child(centred(pane));
	let items = ctx.items.into_iter().map(centred).collect();
	let reading = v_flex()
		.w_full()
		.flex_1()
		.min_h_0()
		.overflow_hidden()
		.child(scrolling(&ctx.seen.column, &ctx.model.page, items, (ctx.side, px(16.)), cx))
		.children(ctx.jump);
	let padding = px(if ctx.room.width == Width::Narrow { 16. } else { 20. });
	let dock_width = (ctx.room.size.width - px(12.)).min(measure + ctx.side * 2.);
	let dock_card = card(&ctx.seen.turn(&ctx.model.page, true, ctx.changed, ctx.accent, dock_width - padding * 2.), ctx.room.size.height * 0.36, padding, true, window, cx);
	let dock = div().w_full().flex_none().flex().justify_center().px(px(6.)).child(div().w(dock_width).child(dock_card));
	v_flex()
		.id(reg_fills(&format!("lesson:{}", ctx.room.width.name()), "pins the open problem under the step line and docks the writing row at the foot"))
		.size_full()
		.children(plan_row)
		.child(pin_row)
		.child(reading)
		.child(dock)
		.test_support()
		.into_any_element()
}

/// Quiet's jump-to-end key shown cleanly at the foot of the reading column when scrolled above rest.
fn jump_to_end_row(page: &Entity<LessonPage>, side: Pixels, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let page = page.clone();
	let key = Key::new(ctl("lesson", "jump-end"), KeyKind::Plain)
		.h(tokens.size.bar_key)
		.px(px(10.))
		.gap(px(6.))
		.tip("Jump to latest")
		.child(Icon::new(IconName::ArrowDown).size(px(14.)).text_color(tokens.text.one))
		.child(Words::new("Latest", Role::Key, tokens.text.one).named("lesson", "jump-end"))
		.on_click(move |_, _, cx| page.update(cx, LessonPage::jump_to_end));
	h_flex().w_full().flex_none().justify_end().px(side).py(px(4.)).child(key).into_any_element()
}

/// The reading column's scrolling region, `side` in from each side and `bottom` from its foot,
/// with the column's `items` as its own children, so a step can be scrolled to by its place.
/// Scrolled up by the learner, it stops following its end and shows the jump-to-end key.
fn scrolling(handle: &ScrollHandle, page: &Entity<LessonPage>, items: Vec<AnyElement>, (side, bottom): (Pixels, Pixels), cx: &App) -> AnyElement {
	let page = page.clone();
	let watch_handle = handle.clone();
	let region = div()
		.id(reg("scroll:lesson:column"))
		.w_full()
		.flex_1()
		.min_h_0()
		.flex()
		.flex_col()
		.px(side)
		.pt(px(16.))
		.pb(bottom)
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
	with_edge_fades(region, handle, cx.look().tokens.surface.page).flex_1().into_any_element()
}

/// The blocks of the lesson, then the wait while the teacher works.
fn column(model: &LessonModel, seen: &Seen, gutter: Pixels, color: Hsla, show_reading_paper: bool, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let newest: Option<SharedString> = seen
		.work
		.as_ref()
		.and_then(|work| work.number.map(|n| SharedString::from(n.to_string())))
		.or_else(|| seen.blocks.iter().rev().find_map(|block| if let Block::Passage { label, .. } = block { label.clone() } else { None }));
	let mut items = Vec::new();
	for (at, block) in seen.blocks.iter().enumerate() {
		// Deduplicate the task currently held in Your turn from the reading column (`inTurn`).
		if let Block::Answered(done) = block
			&& seen.in_turn_id.as_ref() == Some(&done.tool_call_id)
		{
			continue;
		}
		let (label, content, apart) = match block {
			Block::Passage { label, text } => (
				label.clone(),
				in_role(Role::Reading, cx.look().tokens.text.one, cx).id(reg(&format!("lesson:passage-{at}"))).w_full().child(text.clone()).test_support().into_any_element(),
				if label.is_some() { STEPS_APART } else { BLOCKS_APART },
			),
			Block::Figure(data) => (None, figure(&model.page, data, seen.printed, cx), BLOCKS_APART),
			Block::Visual(fig) => (None, visual_figure(fig, at, color, cx), BLOCKS_APART),
			Block::Demo(demo) => (None, demo_block(model, demo, at, seen.work.is_none(), cx), BLOCKS_APART),
			Block::Plate(words) => (None, plate(words, at, cx), BLOCKS_APART),
			Block::Answered(block) => {
				let released = seen.filed_moments.get(&block.tool_call_id).copied();
				let card = filed_card(&block.tool_call_id, released, answered(block, at, cx), window, cx);
				(None, card, BLOCKS_APART)
			}
		};
		let apart = if items.is_empty() { 0. } else { apart };
		items.push(hanging(label.as_ref(), newest.as_ref(), content, gutter, color, cx).pt(px(apart)).into_any_element());
	}
	// The wait stands where the step it writes will be, so it takes that step's room above it.
	let wait_label = seen.work.as_ref().and_then(|work| work.number.map(|n| SharedString::from(n.to_string())));
	let wait_apart = if items.is_empty() { 0. } else if wait_label.is_some() { STEPS_APART } else { BLOCKS_APART };
	let wait = wait_block(&model.page, seen.work.as_ref(), &seen.steps, &model.teacher, WaitShow { steps_here: !model.activity_open, show_reading: show_reading_paper }, window, cx);
	items.push(hanging(wait_label.as_ref(), newest.as_ref(), wait, gutter, color, cx).pt(px(if seen.work.is_some() { wait_apart } else { 0. })).into_any_element());
	items
}

/// `content` beside the gutter, with its step's `label` hanging there: the newest in the space's
/// color, the others quieter.
fn hanging(label: Option<&SharedString>, newest: Option<&SharedString>, content: AnyElement, gutter: Pixels, color: Hsla, cx: &App) -> gpui_kit::Div {
	let tokens = &cx.look().tokens;
	let numeral = label.map(|label| {
		let tone = if Some(label) == newest { color } else { tokens.text.three };
		div().pt(px(NUMBER_DROP)).child(Words::new(label.clone(), Role::Key, tone).named("lesson", &format!("step-number-{label}")))
	});
	h_flex().w_full().items_start().child(div().w(gutter).flex_none().children(numeral)).child(div().flex_1().min_w_0().max_w(px(MEASURE)).child(content))
}

/// Your turn as a raised card, `max_height` at most: what waits scrolls inside it while the well
/// stays at its foot. Docked, its top corners are round and it sits on the panel's foot.
fn card(parts: &TurnParts, max_height: Pixels, padding: Pixels, docked: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let above = above(parts, window, cx);
	let well = well(parts, cx);
	let tokens = &cx.look().tokens;
	let card = v_flex()
		.id(reg("lesson:turn"))
		.w_full()
		.max_h(max_height)
		.p(padding)
		.gap(px(16.))
		.bg(tokens.surface.raised)
		.shadow(tokens.shadow.raised.clone())
		.child(with_edge_fades(div().id(reg("scroll:lesson:turn")).w_full().min_h_0().flex_shrink(1.).overflow_y_scroll().track_scroll(parts.scroll).child(above).test_support(), parts.scroll, tokens.surface.raised).flex_shrink(1.))
		.child(well);
	let card = if docked { card.rounded_t(tokens.radius.raised) } else { card.rounded(tokens.radius.raised) };
	card.test_support().into_any_element()
}
