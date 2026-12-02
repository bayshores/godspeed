//! Quiet's lesson: `v0.6.83` open-book geometry (`--lh-pair` up to `1460px`, `48px` gap, turn
//! column clamped `420–688px`, bottom-aligned `justify_end` over the writing row), 58% / 42%
//! homework split with smooth `240ms` left-slide, `240ms + 220ms` open/shut-book transition, and
//! single-column pinned/docked layouts below `1000px`.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Hsla, Pixels, TestSupportExt as _, Window, div, px};

use crate::derive::lesson_dock::{DOCK_DEFAULT_W, DOCUMENT_DEFAULT_W, DockPanelKind, dock_max_width, dock_width};
use crate::derive::lesson_layout::{FOLD_MIN, TurnPlace, TurnPlaceInput, WIDE_ROOM, fold_room, turn_place};
use crate::kit::lesson::book::{BookGeometry, BookMode, BookMotion, LessonSeen, MEASURE, book_geometry, book_motion, reading_column, scrolling, turn_panel};
use crate::kit::lesson::doc_panel::{DocPanelView, doc_panel};
use crate::kit::lesson::plan::plan;
use crate::kit::lesson::problem::{PinnedFold, ProblemPane, open_problem_pane, problem_exceeds_fold};
use crate::kit::lesson::record::jump_to_end_row;
use crate::kit::lesson::sheet_panel::{SheetPanelView, sheet_panel};
use crate::kit::reg_fills;
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::motion::moment::Moment;
use crate::pages::lesson::{LessonModel, Waits};
use crate::records::lesson_sheets::OpenProblem;

/// The lesson, with an enlarged diagram or figure over it while one is open.
pub(crate) fn lesson(model: &LessonModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let over = model.page.update(cx, |page, cx| page.enlarged_over(room.size.height, window, cx));
	let lesson = lesson_room(model, room, window, cx);
	match over {
		Some(over) => div().relative().size_full().child(lesson).child(over).into_any_element(),
		None => lesson,
	}
}

fn lesson_room(model: &LessonModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let seen = LessonSeen::of(model, cx);
	let changed = model.page.read(cx).waits_changed;
	let active_dock = model.page.read(cx).panels.active_dock();
	let space_color = model.space.as_ref().map(|space| space.color_index);
	let color = {
		let tokens = &cx.look().tokens;
		space_color.map_or(tokens.text.one, |i| tokens.spaces[i % tokens.spaces.len()].fill)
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
			let body = lesson_body(model, &seen, changed, (space_color, color), (Room::of(inner_size), false), window, cx);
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
	lesson_body(model, &seen, changed, (space_color, color), (room, true), window, cx)
}

fn lesson_body(model: &LessonModel, seen: &LessonSeen, changed: Option<Moment>, (space_color, color): (Option<usize>, Hsla), (room, tag_outer): (Room, bool), window: &mut Window, cx: &mut App) -> AnyElement {
	let side = cx.look().tokens.space.page_side.at(room.width);
	let room_w = f32::from(room.size.width);
	let plan_height = if seen.plan_steps.is_empty() { 0.0 } else { 56.0 };
	let book_open = matches!(seen.waits, Waits::Asking(_));
	let place = turn_place(TurnPlaceInput {
		room_width: room_w,
		room_height: (f32::from(room.size.height) - plan_height).max(0.0),
		pin_problem: seen.pin_problem,
		has_text: !seen.blocks.is_empty(),
		book_open,
	});
	let mode = match place {
		TurnPlace::Left => BookMode::LeftSplit,
		TurnPlace::Beside | TurnPlace::Tight | TurnPlace::Alone => BookMode::OpenBook,
		TurnPlace::Pinned | TurnPlace::Under => BookMode::Shut,
	};
	let motion = book_motion(mode, room_w, window, cx);
	let geom = book_geometry(room_w, f32::from(side));
	let show_reading_paper = !matches!(place, TurnPlace::Left | TurnPlace::Pinned);
	let plan_el = plan(&model.page, seen.plan_at(seen.pin_problem), color, window, cx);
	let items = reading_column(model, seen, (space_color, color), show_reading_paper, window, cx);
	let jump = seen.scrolled_up.then(|| jump_to_end_row(&model.page, side, cx));
	let suffix = if tag_outer { room.width.name() } else { "inner" };

	if let Some(problem) = seen.open_problem.as_ref().filter(|_| seen.pin_problem) {
		let ctx = ProblemCtx { model, seen, problem, plan_el, items, jump, room, side, space_color, accent: color, changed, geom, motion, suffix };
		return match place {
			TurnPlace::Left => left_split(ctx, window, cx),
			_ => pinned_layout(ctx, window, cx),
		};
	}

	if room_w >= WIDE_ROOM && book_open {
		let panel = turn_panel(&seen.turn(&model.page, false, changed, (space_color, color), px(geom.turn_w)), room.size.height - px(48.), px(0.), false, window, cx);
		let bottom = cx.look().tokens.space.section;
		let reading = v_flex()
			.w(px(geom.text_w))
			.h_full()
			.min_w_0()
			.flex_none()
			.children(plan_el.map(|p| div().pt(px(20.)).child(p)))
			.child(scrolling(&seen.column, &model.page, items, (px(0.), bottom), cx))
			.children(jump);
		let shift_x = if motion.from == BookMode::Shut { (geom.turn_w + geom.gap) * 0.5 * (1. - motion.slide) } else { 0. };
		let turn_rise = px(20. * (1. - motion.rise));
		let turn_col = v_flex()
			.w(px(geom.turn_w))
			.h_full()
			.flex_none()
			.justify_end()
			.py(px(24.))
			.pt(px(24.) + turn_rise)
			.opacity(if motion.from == BookMode::Shut { motion.rise } else { 1. })
			.child(panel);
		let pair = h_flex().w(px(geom.pair_w)).h_full().items_stretch().gap(px(geom.gap)).pl(px(shift_x)).child(reading).child(turn_col);
		return div()
			.id(reg_fills(&format!("lesson:{suffix}"), "centers the open-book lesson pair with bottom-aligned Your turn"))
			.size_full()
			.flex()
			.justify_center()
			.overflow_hidden()
			.child(pair)
			.test_support()
			.into_any_element();
	}

	let col_w = if room_w >= WIDE_ROOM { px(geom.text_w) } else { (room.size.width - side * 2.).min(px(MEASURE)) };
	let docked = room_w < WIDE_ROOM;
	let centred = |content: AnyElement| div().w_full().max_w(col_w).mx_auto().child(content).into_any_element();
	let plan_row = plan_el.map(|p| div().w_full().px(side).pt(px(20.)).child(centred(p)));
	let items = items.into_iter().map(centred).collect();
	let shut_shift = if room_w >= WIDE_ROOM && motion.from == BookMode::OpenBook { -(geom.turn_w + geom.gap) * 0.5 * (1. - motion.slide) } else { 0. };
	let reading = v_flex()
		.w_full()
		.flex_1()
		.min_h_0()
		.ml(px(shut_shift))
		.children(plan_row)
		.child(scrolling(&seen.column, &model.page, items, (side, px(24.)), cx))
		.children(jump);
	let padding = px(if room.width == Width::Narrow { 14. } else { 18. });
	let panel = turn_panel(&seen.turn(&model.page, docked, changed, (space_color, color), col_w - if docked { padding * 2. } else { px(0.) }), room.size.height * 0.5, if docked { padding } else { px(12.) }, docked, window, cx);
	let dock = div()
		.w_full()
		.flex_none()
		.flex()
		.justify_center()
		.px(side)
		.when(docked, |el| el.border_t_2().border_color(cx.look().tokens.surface.border))
		.bg(cx.look().tokens.surface.page)
		.child(div().w(col_w).child(panel));
	v_flex()
		.id(reg_fills(&format!("lesson:{suffix}"), "docks Your turn at the foot while the lesson grows"))
		.size_full()
		.child(reading)
		.child(dock)
		.test_support()
		.into_any_element()
}

struct ProblemCtx<'a> {
	model: &'a LessonModel,
	seen: &'a LessonSeen,
	problem: &'a OpenProblem,
	plan_el: Option<AnyElement>,
	items: Vec<AnyElement>,
	jump: Option<AnyElement>,
	room: Room,
	side: Pixels,
	space_color: Option<usize>,
	accent: Hsla,
	changed: Option<Moment>,
	geom: BookGeometry,
	motion: BookMotion,
	suffix: &'a str,
}

/// Wide (`>= 1000` pt) open homework problem: 58% left `.lh-sheet` split beside 42% talk + writing row.
fn left_split(ctx: ProblemCtx<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let pane = open_problem_pane(
		&ProblemPane {
			page: &ctx.model.page,
			problem: ctx.problem,
			scroll: &ctx.seen.problem_scroll,
			printed: ctx.seen.printed,
			printed_in_step_line: ctx.plan_el.is_some(),
			picked: (&ctx.seen.problem_picked, ctx.seen.problem_walked),
			space_color: ctx.space_color,
			pinned_fold: None,
		},
		window,
		cx,
	);
	let foot_panel = turn_panel(&ctx.seen.turn(&ctx.model.page, false, ctx.changed, (ctx.space_color, ctx.accent), px(ctx.geom.split_right_w)), ctx.room.size.height * 0.42, px(0.), false, window, cx);
	let right = v_flex()
		.w(px(ctx.geom.split_right_w))
		.min_w_0()
		.h_full()
		.min_h_0()
		.gap(px(8.))
		.child(scrolling(&ctx.seen.column, &ctx.model.page, ctx.items, (px(0.), px(16.)), cx))
		.children(ctx.jump)
		.child(div().w_full().flex_none().child(foot_panel));
	let slide_x = -(ctx.geom.split_left_w + ctx.geom.gap) * (1. - ctx.motion.left_slide);
	let split = h_flex()
		.id(reg_fills("lesson:left-split", "splits the wide room into a 58% open problem column and the reading column"))
		.w(px(ctx.geom.pair_w))
		.mx_auto()
		.flex_1()
		.min_h_0()
		.pb(px(16.))
		.pt(px(20.))
		.gap(px(ctx.geom.gap))
		// A relative offset, since a left margin would replace `mx_auto` and pin the split to the edge.
		.relative()
		.left(px(slide_x))
		.child(div().w(px(ctx.geom.split_left_w)).h_full().min_h_0().flex_none().child(pane))
		.child(right)
		.test_support();
	v_flex()
		.id(reg_fills(&format!("lesson:{}", ctx.suffix), "splits the wide room into a 58% open problem column and the reading column"))
		.size_full()
		.overflow_hidden()
		.children(ctx.plan_el.map(|p| div().w(px(ctx.geom.pair_w)).mx_auto().pt(px(20.)).child(p)))
		.child(split)
		.test_support()
		.into_any_element()
}

/// Single-column (`< 1000` pt) open homework problem: pinned under step line with Whole problem/Less.
fn pinned_layout(ctx: ProblemCtx<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let measure = px(MEASURE);
	let centred = |content: AnyElement| div().w_full().max_w(measure).mx_auto().child(content).into_any_element();
	let room_h = f32::from(ctx.room.size.height) - if ctx.plan_el.is_some() { 56.0 } else { 0.0 };
	let fold_height = fold_room(room_h, 240.0);
	let open_height = (room_h * 0.36).max(FOLD_MIN + 60.0);
	let overflows = problem_exceeds_fold(ctx.problem, fold_height);
	let pane = open_problem_pane(
		&ProblemPane {
			page: &ctx.model.page,
			problem: ctx.problem,
			scroll: &ctx.seen.problem_scroll,
			printed: ctx.seen.printed,
			printed_in_step_line: ctx.plan_el.is_some(),
			picked: (&ctx.seen.problem_picked, ctx.seen.problem_walked),
			space_color: ctx.space_color,
			pinned_fold: Some(PinnedFold { folded: ctx.seen.problem_folded, fold_height, open_height, overflows }),
		},
		window,
		cx,
	);
	let plan_row = ctx.plan_el.map(|p| div().w_full().px(ctx.side).pt(px(20.)).child(centred(p)));
	let pin_row = div().w_full().flex_none().px(ctx.side).pt(px(12.)).child(centred(pane));
	let items = ctx.items.into_iter().map(centred).collect();
	let reading = v_flex()
		.w_full()
		.flex_1()
		.min_h_0()
		.overflow_hidden()
		.child(scrolling(&ctx.seen.column, &ctx.model.page, items, (ctx.side, px(16.)), cx))
		.children(ctx.jump);
	let padding = px(if ctx.room.width == Width::Narrow { 14. } else { 18. });
	let dock_width = (ctx.room.size.width - ctx.side * 2.).min(measure);
	let dock_panel = turn_panel(&ctx.seen.turn(&ctx.model.page, true, ctx.changed, (ctx.space_color, ctx.accent), dock_width - padding * 2.), ctx.room.size.height * 0.36, padding, true, window, cx);
	let dock = div()
		.w_full()
		.flex_none()
		.flex()
		.justify_center()
		.px(ctx.side)
		.border_t_2()
		.border_color(cx.look().tokens.surface.border)
		.bg(cx.look().tokens.surface.page)
		.child(div().w(dock_width).child(dock_panel));
	v_flex()
		.id(reg_fills(&format!("lesson:{}", ctx.suffix), "pins the open problem under the step line and docks the writing row at the foot"))
		.size_full()
		.children(plan_row)
		.child(pin_row)
		.child(reading)
		.child(dock)
		.test_support()
		.into_any_element()
}
