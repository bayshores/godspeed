//! Quiet's One Window lesson: a single centered reading and turn column (`760 px` measure) at
//! every window width inside a full-window sheet (with a `2 px` space-color bottom accent line on
//! dark themes, plain on Paper). The segmented step progress bar + `Plan map` plate sit at the top
//! of the centered column; an open homework problem glides in as a strip over the reading column.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, Entity, Hsla, Pixels, TestSupportExt as _, Window, div, px};

use super::ask::{SHEET_FOOT, SHEET_SIDE, SHEET_TOP};
use crate::derive::lesson::is_warm_up;
use crate::derive::lesson_dock::{DOCK_DEFAULT_W, DOCUMENT_DEFAULT_W, DockPanelKind, dock_max_width, dock_width};
use crate::derive::lesson_layout::{TurnPlace, excerpt_lines, strip_open_cap, turn_place};
use crate::derive::talk_floor::TALK_MIN_H;
use crate::kit::lesson::book::{MEASURE, asked_floor, reading_column, scrolling, turn_panel};
use crate::kit::lesson::doc_panel::{DocPanelView, doc_panel};
use crate::kit::lesson::plan::plan;
use crate::kit::lesson::problem::{ProblemPane, STRIP_FOOT, STRIP_GAP, STRIP_TOP, StripFold, open_problem_pane};
use crate::kit::lesson::record::jump_to_end_row;
use crate::kit::lesson::seen::LessonSeen;
use crate::kit::lesson::sheet_panel::{SheetPanelView, sheet_panel};
use crate::kit::lesson::wait::background_job_rows;
use crate::kit::reg_fills;
use crate::kit::sheet::sheet;
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, is_short};
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::motion::row_glide::{measure_from, measure_rest, offset, row_glide};
use crate::pages::lesson::{LessonModel, Waits};
use crate::records::lesson::QuestionKind;
use crate::records::lesson_sheets::OpenProblem;

/// The writing row's glide from an unstarted lesson's middle to the sheet's foot.
const START_GLIDE: &str = "lesson:start-glide";
/// The room between the problem strip and the reading column under it.
const STRIP_APART: f32 = 16.;
/// Outer margin around the full-window lesson sheet.
const OUTER_PAD: f32 = 12.;

/// What the strip's cap leaves out besides the writing row: the strip's head row, its paddings and
/// the gap under the head, the room under the strip, and the lesson sheet's edges.
fn strip_chrome(cx: &App) -> f32 {
	f32::from(cx.look().tokens.size.small_key) + STRIP_TOP + STRIP_FOOT + STRIP_GAP + STRIP_APART + SHEET_EDGES
}

/// The lesson, with an enlarged diagram or figure over it while one is open.
pub(crate) fn lesson(model: &LessonModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let over = model.page.update(cx, |page, cx| page.enlarged_over(room.size.height, window, cx));
	let lesson = lesson_room(model, room, window, cx);
	div().relative().size_full().child(lesson).children(over).into_any_element()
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
		let room_w = f32::from(room.size.width);
		let dock = match kind {
			DockPanelKind::Document => doc_panel(DocPanelView { frame: &model.frame, page: &model.page, accent: color, saved_width: model.dock_width, window_w: room_w }, window, cx),
			DockPanelKind::Sheet => sheet_panel(SheetPanelView { frame: &model.frame, page: &model.page, saved_width: model.dock_width, window_w: room_w }, window, cx),
		};
		if let Some(dock) = dock {
			let outer_id = reg_fills(&format!("lesson:{}", room.width.name()), "holds the lesson beside its docked panel");
			if room.size.width < px(820.) {
				return h_flex().id(outer_id).size_full().justify_center().p(px(8.)).child(dock).test_support().into_any_element();
			}
			let max_w = dock_max_width(room_w);
			let default_w = match kind {
				DockPanelKind::Document => DOCUMENT_DEFAULT_W.min(max_w).max(DOCK_DEFAULT_W),
				DockPanelKind::Sheet => DOCK_DEFAULT_W,
			};
			let used = dock_width(model.dock_width.unwrap_or(default_w), room_w).min((room_w - 480. - 12.).max(260.)) + 12.;
			let mut inner_size = room.size;
			inner_size.width = (room.size.width - px(used)).max(px(480.));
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

/// What the single-column lesson layout draws from.
struct Parts<'a> {
	model: &'a LessonModel,
	seen: &'a LessonSeen,
	changed: Option<Moment>,
	space_color: Option<usize>,
	accent: Hsla,
	place: TurnPlace,
	/// Available inner measure for the centered column.
	column_w: Pixels,
	/// The sheet's room as the last frame measured it.
	measured: Entity<SheetsRoom>,
}

/// Measured on the last frame: the height inside the sheet, and the turn panel's height, for the
/// caps of what waits above the writing row.
#[derive(Clone, Copy, Default, PartialEq)]
struct SheetsRoom {
	area: f32,
	foot: f32,
}

/// The lesson sheet's top and foot padding; the foot's holds the sheet's lip.
const SHEET_EDGES: f32 = SHEET_TOP + SHEET_FOOT;

/// Full-window lesson sheet holding one centered `MEASURE`-wide column: step bar on top, optional
/// open problem strip, scrollable reading column, and docked turn + writing row at the foot.
fn lesson_body(
	model: &LessonModel,
	seen: &LessonSeen,
	changed: Option<Moment>,
	(space_color, accent): (Option<usize>, Hsla),
	(room, tag_outer): (Room, bool),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let outer = if matches!(room.width, crate::look::compose::Width::Narrow) { 0. } else { OUTER_PAD };
	let room_w = f32::from(room.size.width);
	let column_w = px((room_w - 2. * outer - 2. * SHEET_SIDE).clamp(280., MEASURE));
	let place = turn_place(seen.open_problem.is_some());
	let unstarted = seen.unstarted();
	// On Start the writing row glides from the sheet's middle to its foot.
	row_glide(START_GLIDE, unstarted, window, cx);
	let plan_el = plan(&model.page, seen.plan_at(), accent, window, cx);
	let (step_plan, middle_plan) = if unstarted { (None, plan_el) } else { (plan_el, None) };
	let step_line = glide(
		"lesson:step-line",
		match step_plan {
			Some(plan) => div().w_full().max_w(px(MEASURE)).mx_auto().pb(px(16.)).child(plan),
			None => div().w_full().h(px(0.)),
		},
		window,
		cx,
	);
	let measured = window.use_keyed_state("lesson:sheets-room", cx, |_, _| SheetsRoom::default());
	let area_measure = measured.clone();
	let parts = Parts { model, seen, changed, space_color, accent, place, column_w, measured };
	let content = if unstarted {
		unstarted_sheet(&parts, middle_plan, window, cx)
	} else {
		one_column(&parts, step_line, window, cx)
	};
	let suffix = if tag_outer { room.width.name() } else { "inner" };
	v_flex()
		.id(reg_fills(&format!("lesson:{suffix}"), "holds the lesson's full-window sheet down to the page's foot"))
		.size_full()
		.pl(px(outer))
		.pr(px(outer))
		.py(px(outer))
		.child(
			div()
				.w_full()
				.flex_1()
				.min_h_0()
				.on_children_prepainted(move |children, window, cx| {
					let Some(area) = children.first().map(|sheets| f32::from(sheets.size.height)) else { return };
					if area_measure.read(cx).area != area {
						area_measure.update(cx, |room, _| {
							room.area = area;
						});
						crate::motion::redraw_next_frame(window);
					}
				})
				.child(content),
		)
		.test_support()
		.into_any_element()
}

/// Full-window lesson sheet: elevated surface (`surface.sheet`), smooth corners, and a `2 px`
/// space-color bottom accent line on dark themes (plain on Paper).
fn lesson_sheet(space_color: Option<usize>, cx: &App) -> Div {
	sheet(space_color, cx).min_w_0().min_h_0().flex().flex_col().px(px(SHEET_SIDE)).pt(px(SHEET_TOP)).pb(px(SHEET_FOOT))
}

/// The reading column, centered at most `MEASURE` wide, with step bar at top, "Latest" under it
/// while the learner reads back, and the turn panel docked cleanly at the foot.
fn reading_sheet(parts: &Parts<'_>, step_line: AnyElement, strip: AnyElement, window: &mut Window, cx: &mut App) -> Div {
	let seen = parts.seen;
	let centered = |content: AnyElement| div().w_full().max_w(px(MEASURE)).mx_auto().child(content).into_any_element();
	let show_paper = parts.place != TurnPlace::Pinned;
	let items = reading_column(parts.model, seen, (parts.space_color, parts.accent), show_paper, window, cx).into_iter().map(centered).collect();
	let jump = seen.scrolled_up.then(|| centered(jump_to_end_row(&parts.model.page, cx)));
	// What waits above the writing row stops where the conversation would keep under `TALK_MIN_H`,
	// but never hides what is asked: in a short room the conversation gives way instead.
	let room = *parts.measured.read(cx);
	let asking = matches!(seen.waits, Waits::Asking(_));
	let floor = if asking { room.foot - f32::from(seen.turn_scroll.bounds().size.height) + f32::from(asked_floor(&seen.turn_scroll)) } else { room.foot };
	let alone = question_alone(seen, window).is_some();
	let talk_min = if alone { 0. } else { TALK_MIN_H };
	let cap = (room.area - SHEET_EDGES - talk_min).max(floor);
	let panel_el = turn_panel(&seen.turn(&parts.model.page, parts.changed, parts.space_color, parts.column_w), window, cx);
	let glide_state = row_glide(START_GLIDE, false, window, cx);
	let row_offset = offset(&glide_state, window, cx);
	let panel = v_flex()
		.w_full()
		.max_w(px(MEASURE))
		.mx_auto()
		.min_h_0()
		.when(!alone, |el| el.pt(px(10.)))
		.when(room.area > 0., |el| el.max_h(px(cap)))
		.relative()
		.top(row_offset)
		.on_children_prepainted(measure_rest(&glide_state, row_offset, <[_]>::first))
		.child(panel_el);
	let reading = v_flex().w_full().flex_1().min_h_0().child(scrolling(&seen.column, &parts.model.page, items, cx));
	let bg_jobs = seen.work.as_ref().filter(|work| !work.jobs.is_empty()).map(|work| {
		div()
			.w_full()
			.max_w(px(MEASURE))
			.mx_auto()
			.pt(px(10.))
			.child(background_job_rows(&parts.model.page, &work.jobs, work.opened, window, cx))
	});
	let bg_jobs = glide("lesson:bg-jobs-bar", div().w_full().children(bg_jobs), window, cx);
	let measured = parts.measured.clone();
	lesson_sheet(parts.space_color, cx)
		.on_children_prepainted(move |children, window, cx| {
			let Some(foot) = children.last().map(|panel| f32::from(panel.size.height)) else { return };
			if measured.read(cx).foot != foot {
				measured.update(cx, |room, _| {
					room.foot = foot;
				});
				crate::motion::redraw_next_frame(window);
			}
		})
		.child(step_line)
		.child(strip)
		.child(reading)
		.children(jump)
		.child(bg_jobs)
		.child(panel)
}

/// A lesson not started yet: in one full-window sheet, the open plan and the writing row with
/// Start together in the middle of the room.
fn unstarted_sheet(parts: &Parts<'_>, plan: Option<AnyElement>, window: &mut Window, cx: &mut App) -> AnyElement {
	let panel = turn_panel(&parts.seen.turn(&parts.model.page, parts.changed, parts.space_color, parts.column_w), window, cx);
	let glide_state = row_glide(START_GLIDE, true, window, cx);
	let row = div().w_full().on_children_prepainted(measure_from(&glide_state)).child(panel);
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

/// How much of the column a waiting question takes in a short window.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Alone {
	/// A written or code question: the conversation steps aside, and the problem stays.
	Writing,
	/// A choice question: the problem strip steps aside too, so the first choice shows.
	WithChoices,
}

/// In a short window an unfolded waiting question takes the column; `None` when no question waits,
/// the learner folded it to look back, or the window is tall enough for both.
fn question_alone(seen: &LessonSeen, window: &Window) -> Option<Alone> {
	let Waits::Asking(asking) = &seen.waits else { return None };
	if !is_short(window) || seen.folded {
		return None;
	}
	Some(if matches!(asking.question.kind, QuestionKind::MultiChoice(_)) { Alone::WithChoices } else { Alone::Writing })
}

/// Single-column lesson layout used at every window width: step bar + optional gliding problem
/// strip + reading column + docked turn/composer, all inside one full-window elevated sheet.
fn one_column(parts: &Parts<'_>, step_line: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let measured = parts.measured.clone();
	let strip = parts
		.seen
		.open_problem
		.as_ref()
		.filter(|_| parts.place == TurnPlace::Pinned && question_alone(parts.seen, window) != Some(Alone::WithChoices))
		.map(|problem| {
			let room = *measured.read(cx);
			let chrome = strip_chrome(cx);
			let open_cap = strip_open_cap(room.area, room.foot, chrome);
			let line_h = f32::from(cx.look().tokens.type_.reading.line);
			let lines = excerpt_lines(room.area, room.foot, chrome, line_h);
			let fold = StripFold { folded: parts.seen.problem_folded, open_cap, lines };
			div().w_full().max_w(px(MEASURE)).mx_auto().pb(px(STRIP_APART)).child(problem_sheet(parts, problem, fold, window, cx))
		});
	let strip = glide("lesson:strip", div().w_full().children(strip), window, cx);
	reading_sheet(parts, step_line, strip, window, cx)
		.id(sheet_id())
		.size_full()
		.test_support()
		.into_any_element()
}

/// The lesson sheet, filling the window below the top bar.
fn sheet_id() -> gpui_kit::ElementId {
	reg_fills("lesson:sheet", "reaches the room's foot, where its writing row sits")
}

/// The open problem's strip pinned above the reading column inside the single-column sheet.
fn problem_sheet(parts: &Parts<'_>, problem: &OpenProblem, fold: StripFold, window: &mut Window, cx: &mut App) -> AnyElement {
	let seen = parts.seen;
	let pane = ProblemPane {
		page: &parts.model.page,
		problem,
		scroll: &seen.problem_scroll,
		printed: seen.printed,
		picked: (&seen.problem_picked, seen.problem_walked),
		space_color: parts.space_color,
		strip: fold,
		warm_up: is_warm_up(problem.number.as_deref(), seen.problem_list.is_some()),
	};
	open_problem_pane(&pane, window, cx)
}
