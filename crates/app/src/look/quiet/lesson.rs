//! Quiet's lesson: sheets on the dot grid, framed as the Ask page is. One lesson sheet holds the
//! reading column, its one scroll, and the writing row at its foot. From 1000 points of room an open
//! problem is a card left of it and a waiting question takes its own sheet at the right, each
//! sliding in; in one column the problem is a strip pinned over it.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, Entity, Hsla, Pixels, TestSupportExt as _, Window, div, px};

use crate::derive::lesson_dock::{DOCK_DEFAULT_W, DOCUMENT_DEFAULT_W, DockPanelKind, dock_max_width, dock_width};
use crate::derive::lesson_layout::{SHEETS_GAP, TALK_MIN_H, TurnPlace, WIDE_ROOM, excerpt_lines, strip_open_cap, turn_place};
use crate::kit::lesson::book::{BookGeometry, BookMode, BookMotion, MEASURE, asked_floor, book_geometry, book_motion, reading_column, scrolling, turn_panel};
use crate::kit::lesson::doc_panel::{DocPanelView, doc_panel};
use crate::kit::lesson::plan::plan;
use crate::kit::lesson::problem::{ProblemPane, StripFold, open_problem_pane};
use crate::kit::lesson::record::jump_to_end_row;
use crate::kit::lesson::seen::LessonSeen;
use crate::kit::lesson::sheet_panel::{SheetPanelView, sheet_panel};
use crate::kit::sheet::sheet;
use super::ask::{glide_duration_ms, row_glide_offset};
use crate::kit::reg_fills;
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::pages::lesson::{LessonModel, Waits};
use crate::records::lesson_sheets::OpenProblem;

/// A sheet's sides, as the Ask page's chat sheet has them.
const SHEET_SIDE: f32 = 32.;
/// What the strip's cap leaves out besides the writing row: the strip's head, paddings and the gap
/// under it, and the lesson sheet's edges.
const STRIP_CHROME: f32 = 78. + 20. + SHEET_EDGES;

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

/// What every layout draws from.
struct Parts<'a> {
	model: &'a LessonModel,
	seen: &'a LessonSeen,
	changed: Option<Moment>,
	space_color: Option<usize>,
	accent: Hsla,
	place: TurnPlace,
	/// Under 1000 points of room: one column, where a waiting question folds.
	narrow: bool,
	geom: BookGeometry,
	motion: BookMotion,
	/// The sheets' room as the last frame measured it.
	measured: Entity<SheetsRoom>,
}

/// Measured on the last frame: the height under the step line the sheets fill, and the lesson
/// sheet's turn panel, for the caps of what waits above the writing row.
#[derive(Clone, Copy, Default, PartialEq)]
struct SheetsRoom {
	area: f32,
	foot: f32,
}

/// The writing row's trip from the middle of an unstarted lesson to the lesson sheet's foot when
/// Start is pressed, as the Ask page's row travels from a new chat to its foot.
#[derive(Clone, Copy, Default)]
struct StartGlide {
	unstarted: bool,
	/// Where the row stood in the unstarted lesson, on the last frame drawn.
	row_top: Option<f32>,
	/// Start was pressed; the glide begins once the row's rest at the foot is measured.
	pending: bool,
	active: Option<(f32, Moment, u64)>,
}

fn start_glide(window: &mut Window, cx: &mut App) -> Entity<StartGlide> {
	window.use_keyed_state("lesson:start-glide", cx, |_, _| StartGlide::default())
}

/// The lesson sheet's top and bottom padding with its lip.
const SHEET_EDGES: f32 = 8. + 24. + 4.;

/// The page's frame, as Ask's: centered at most `page_max_w` wide, the step line across it, and the
/// sheets under it down to the page's foot.
fn lesson_body(model: &LessonModel, seen: &LessonSeen, changed: Option<Moment>, (space_color, accent): (Option<usize>, Hsla), (room, tag_outer): (Room, bool), window: &mut Window, cx: &mut App) -> AnyElement {
	let side = cx.look().tokens.space.page_side.at(room.width);
	let page_max_w = cx.look().tokens.size.page_max_w + side * 2.;
	let room_w = f32::from(room.size.width);
	let place = turn_place(room_w, seen.pin_problem, matches!(seen.waits, Waits::Asking(_)));
	let mode = match place {
		TurnPlace::Left => BookMode::LeftSplit,
		TurnPlace::Beside => BookMode::OpenBook,
		TurnPlace::Pinned | TurnPlace::Under => BookMode::Shut,
	};
	let motion = book_motion(mode, room_w, window, cx);
	let geom = book_geometry(room_w, f32::from(side), seen.has_printed_problem);
	let unstarted = seen.unstarted();
	start_glide(window, cx).update(cx, |glide, _| {
		if unstarted {
			*glide = StartGlide { unstarted: true, row_top: glide.row_top, ..StartGlide::default() };
		} else if glide.unstarted {
			(glide.unstarted, glide.pending) = (false, true);
		}
	});
	// Before Start the plan lies in the sheet's middle over the writing row, and the step line is
	// empty; after it the plan glides back into the step line.
	let plan_el = plan(&model.page, seen.plan_at(), accent, window, cx);
	let (step_plan, middle_plan) = if unstarted { (None, plan_el) } else { (plan_el, None) };
	let step_line = glide("lesson:step-line", match step_plan {
		Some(plan) => div().w_full().pb(px(20.)).child(plan),
		None => div().w_full().h(px(4.)),
	}, window, cx);
	let measured = window.use_keyed_state("lesson:sheets-room", cx, |_, _| SheetsRoom::default());
	let area_measure = measured.clone();
	let parts = Parts { model, seen, changed, space_color, accent, place, narrow: room_w < WIDE_ROOM, geom, motion, measured };
	let sheets = if unstarted {
		unstarted_sheet(&parts, middle_plan, window, cx)
	} else if !parts.narrow {
		side_by_side(&parts, window, cx)
	} else {
		one_column(&parts, window, cx)
	};
	let suffix = if tag_outer { room.width.name() } else { "inner" };
	v_flex()
		.id(reg_fills(&format!("lesson:{suffix}"), "holds the lesson's sheets down to the page's foot"))
		.size_full()
		.max_w(page_max_w)
		.mx_auto()
		.px(side)
		.pt(px(20.))
		.pb(px(18.))
		.child(step_line)
		.child(
			div()
				.w_full()
				.flex_1()
				.min_h_0()
				.on_children_prepainted(move |children, _, cx| {
					let Some(area) = children.first().map(|sheets| f32::from(sheets.size.height)) else { return };
					if area_measure.read(cx).area != area {
						area_measure.update(cx, |room, cx| {
							room.area = area;
							cx.notify();
						});
					}
				})
				.child(sheets),
		)
		.test_support()
		.into_any_element()
}

/// A lesson sheet's frame: Ask's chat sheet, reaching the foot of the room it is in.
fn lesson_sheet(space_color: Option<usize>, cx: &App) -> Div {
	sheet(space_color, cx).min_w_0().min_h_0().flex().flex_col().px(px(SHEET_SIDE)).pt(px(8.)).pb(px(24.))
}

/// The reading column, centered at most `MEASURE` wide, with "Latest" under it while the learner
/// reads back, and the turn panel at the foot when it is on this sheet.
fn reading_sheet(parts: &Parts<'_>, turn_w: Option<Pixels>, window: &mut Window, cx: &mut App) -> Div {
	let seen = parts.seen;
	let centered = |content: AnyElement| div().w_full().max_w(px(MEASURE)).mx_auto().child(content).into_any_element();
	let show_paper = !matches!(parts.place, TurnPlace::Left | TurnPlace::Pinned);
	let items = reading_column(parts.model, seen, (parts.space_color, parts.accent), show_paper, window, cx).into_iter().map(centered).collect();
	let jump = seen.scrolled_up.then(|| centered(jump_to_end_row(&parts.model.page, cx)));
	// What waits above the writing row stops where the conversation would keep under `TALK_MIN_H`,
	// but never hides what is asked: in a short room the conversation gives way instead.
	let room = *parts.measured.read(cx);
	let waits_above = matches!(seen.waits, Waits::Asking(_)) || seen.end_notes.is_some();
	let floor = if waits_above { room.foot - f32::from(seen.turn_scroll.bounds().size.height) + f32::from(asked_floor(&seen.turn_scroll)) } else { room.foot };
	let cap = (room.area - SHEET_EDGES - TALK_MIN_H).max(floor);
	let panel = turn_w.map(|width| {
		let panel = turn_panel(&seen.turn(&parts.model.page, parts.narrow, parts.changed, (parts.space_color, parts.accent), width), window, cx);
		let glide = start_glide(window, cx);
		let offset = match glide.read(cx).active.map(|active| row_glide_offset(active, window, cx)) {
			Some(Some(offset)) => offset,
			Some(None) => {
				glide.update(cx, |glide, _| glide.active = None);
				px(0.)
			}
			None => px(0.),
		};
		v_flex()
			.w_full()
			.max_w(px(MEASURE))
			.mx_auto()
			.min_h_0()
			.pt(px(10.))
			.when(room.area > 0., |el| el.max_h(px(cap)))
			.relative()
			.top(offset)
			.on_children_prepainted(move |children, _, cx| {
				let Some(rest) = children.first().map(|row| f32::from(row.origin.y - offset)) else { return };
				let (pending, from) = (glide.read(cx).pending, glide.read(cx).row_top);
				if let (true, Some(from)) = (pending, from) {
					glide.update(cx, |glide, cx| {
						glide.pending = false;
						let dy = from - rest;
						if dy.abs() > 2. {
							glide.active = Some((dy, Moment::now(cx), glide_duration_ms(dy)));
							cx.notify();
						}
					});
				}
			})
			.child(panel)
	});
	let reading = v_flex().w_full().flex_1().min_h_0().child(scrolling(&seen.column, &parts.model.page, items, cx));
	let measured = parts.measured.clone();
	lesson_sheet(parts.space_color, cx)
		.when(panel.is_some(), |sheet| {
			sheet.on_children_prepainted(move |children, _, cx| {
				let Some(foot) = children.last().map(|panel| f32::from(panel.size.height)) else { return };
				if measured.read(cx).foot != foot {
					measured.update(cx, |room, cx| {
						room.foot = foot;
						cx.notify();
					});
				}
			})
		})
		.child(reading)
		.children(jump)
		.children(panel)
}

/// A lesson not started yet, composed as the Ask page's new chat: in one sheet, the open plan and
/// the writing row with Start together in the middle of the room.
fn unstarted_sheet(parts: &Parts<'_>, plan: Option<AnyElement>, window: &mut Window, cx: &mut App) -> AnyElement {
	let column_w = px((parts.geom.pair_w - 2. * SHEET_SIDE).min(MEASURE));
	let panel = turn_panel(&parts.seen.turn(&parts.model.page, parts.narrow, parts.changed, (parts.space_color, parts.accent), column_w), window, cx);
	let glide = start_glide(window, cx);
	let row = div()
		.w_full()
		.on_children_prepainted(move |children, _, cx| {
			let Some(top) = children.first().map(|row| f32::from(row.origin.y)) else { return };
			if glide.read(cx).row_top != Some(top) {
				glide.update(cx, |glide, _| glide.row_top = Some(top));
			}
		})
		.child(panel);
	let group = v_flex().w_full().max_w(px(MEASURE)).mx_auto().gap(px(24.)).children(plan).child(row);
	let centered = v_flex().w_full().min_h_full().justify_center().pt(px(20.)).pb(px(20.)).child(group);
	let scroll = div()
		.id(reg_fills("scroll:lesson:start", "holds an unstarted lesson's plan and writing row in the middle of its sheet"))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.child(centered)
		.test_support();
	lesson_sheet(parts.space_color, cx).id(sheet_id()).size_full().child(scroll).test_support().into_any_element()
}

/// From 1000 points of room: the problem card, the lesson sheet and the turn's sheet side by side,
/// each side sheet sliding in or out with the book's motion, all ending on one line.
fn side_by_side(parts: &Parts<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let BookGeometry { pair_w, turn_w, card_w } = parts.geom;
	let motion = parts.motion;
	let leaving = |from: BookMode| motion.from == from && parts.place != place_of(from);
	let card_share = match parts.place {
		TurnPlace::Left => motion.left_slide,
		_ if leaving(BookMode::LeftSplit) => 1. - motion.slide,
		_ => 0.,
	};
	let turn_share = match parts.place {
		TurnPlace::Beside => motion.slide,
		_ if leaving(BookMode::OpenBook) => 1. - motion.slide,
		_ => 0.,
	};
	let card = (card_share > 0.).then(|| {
		let content = match parts.seen.open_problem.as_ref().filter(|_| parts.place == TurnPlace::Left) {
			Some(problem) => problem_sheet(parts, problem, None, window, cx),
			None => sheet(parts.space_color, cx).size_full().opacity(card_share).into_any_element(),
		};
		// The card slides in from the left; the slot holds the gap after it.
		let shift = -(card_w + SHEETS_GAP) * (1. - card_share);
		div().flex_none().h_full().w(px((card_w + SHEETS_GAP) * card_share)).overflow_hidden().child(div().relative().left(px(shift)).w(px(card_w)).h_full().child(content))
	});
	let lesson_w = pair_w - if parts.place == TurnPlace::Left { card_w + SHEETS_GAP } else { 0. } - if parts.place == TurnPlace::Beside { turn_w + SHEETS_GAP } else { 0. };
	let column_w = px((lesson_w - 2. * SHEET_SIDE).min(MEASURE));
	let reading = reading_sheet(parts, (parts.place != TurnPlace::Beside).then_some(column_w), window, cx).id(sheet_id()).flex_1().h_full().test_support();
	let turn = (turn_share > 0.).then(|| {
		let content = if parts.place == TurnPlace::Beside {
			let panel = turn_panel(&parts.seen.turn(&parts.model.page, false, parts.changed, (parts.space_color, parts.accent), px(turn_w - 2. * SHEET_SIDE)), window, cx);
			let risen = if motion.from == BookMode::Shut { motion.rise } else { 1. };
			lesson_sheet(parts.space_color, cx)
				.id(reg_fills("lesson:turn-sheet", "reaches the lesson sheet's foot beside it"))
				.size_full()
				.justify_end()
				.child(v_flex().w_full().min_h_0().relative().top(px(20. * (1. - risen))).opacity(risen).child(panel))
				.test_support()
				.into_any_element()
		} else {
			sheet(parts.space_color, cx).size_full().opacity(1. - motion.rise).into_any_element()
		};
		// The turn's sheet comes in from the right, after the gap.
		div().flex_none().h_full().w(px((turn_w + SHEETS_GAP) * turn_share)).overflow_hidden().child(div().w(px(turn_w)).h_full().ml(px(SHEETS_GAP)).child(content))
	});
	h_flex()
		.id(reg_fills("lesson:sheets", "lays the lesson's sheets side by side down to the page's foot"))
		.size_full()
		.items_stretch()
		.children(card)
		.child(reading)
		.children(turn)
		.test_support()
		.into_any_element()
}

/// The layout a book mode settles in, to tell a sheet that is leaving.
fn place_of(mode: BookMode) -> TurnPlace {
	match mode {
		BookMode::LeftSplit => TurnPlace::Left,
		BookMode::OpenBook => TurnPlace::Beside,
		BookMode::Shut => TurnPlace::Under,
	}
}

/// Under 1000 points of room: the problem strip, gliding in and out, over the lesson sheet, which
/// takes the rest of the height.
fn one_column(parts: &Parts<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let measured = parts.measured.clone();
	let column_w = px((parts.geom.pair_w - 2. * SHEET_SIDE).min(MEASURE));
	let strip = parts.seen.open_problem.as_ref().filter(|_| parts.place == TurnPlace::Pinned).map(|problem| {
		let room = *measured.read(cx);
		let open_cap = strip_open_cap(room.area, room.foot, STRIP_CHROME);
		// The excerpt also leaves the gap between the strip's head and its text.
		let line_h = f32::from(cx.look().tokens.type_.reading.line);
		let lines = excerpt_lines(room.area, room.foot, STRIP_CHROME + 12., line_h);
		let fold = StripFold { folded: parts.seen.problem_folded, open_cap, lines };
		div().w_full().pb(px(20.)).child(problem_sheet(parts, problem, Some(fold), window, cx))
	});
	// The strip comes and goes by gliding, so the lesson sheet under it grows and shrinks smoothly.
	let strip = glide("lesson:strip", div().w_full().children(strip), window, cx);
	let reading = reading_sheet(parts, Some(column_w), window, cx)
		.id(sheet_id())
		.flex_1()
		.w_full()
		.test_support();
	v_flex()
		.size_full()
		.id(reg_fills("lesson:column", "stacks the problem strip over the lesson sheet down to the page's foot"))
		.child(strip)
		.child(reading)
		.test_support()
		.into_any_element()
}

/// The lesson sheet, in every layout.
fn sheet_id() -> gpui_kit::ElementId {
	reg_fills("lesson:sheet", "reaches the room's foot, where its writing row sits")
}

/// The open problem's sheet: the card beside the lesson sheet, or with `fold` the strip over it.
fn problem_sheet(parts: &Parts<'_>, problem: &OpenProblem, fold: Option<StripFold>, window: &mut Window, cx: &mut App) -> AnyElement {
	let seen = parts.seen;
	let pane = ProblemPane {
		page: &parts.model.page,
		problem,
		scroll: &seen.problem_scroll,
		printed: seen.printed,
		picked: (&seen.problem_picked, seen.problem_walked),
		space_color: parts.space_color,
		strip: fold,
	};
	open_problem_pane(&pane, window, cx)
}
