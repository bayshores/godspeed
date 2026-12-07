//! Quiet's One Window adaptive lesson:
//! - On wide windows (`>= 1080 px` when no side dock is open):
//!   - Open homework problem: two full-height side-by-side sheets (full Problem card on the left,
//!     Conversation + writing row on the right).
//!   - Waiting unfolded question (no open problem): two full-height side-by-side sheets (Reading +
//!     figures + code on the left, Your Turn on the right).
//!   - Neither active (pure reading / between steps / teacher working / folded): one clean centered
//!     `760 px` reading column inside a full-window sheet.
//! - On narrow windows (`< 1080 px` or beside a Document/Cheat-sheet dock):
//!   - Single column with strict height caps so any pinned problem strip or docked quiz leaves at
//!     least 46% of the sheet area height for scrollable reading/chat on normal-height windows.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, Entity, Hsla, Pixels, TestSupportExt as _, Window, div, px};

use super::ask::{SHEET_FOOT, SHEET_SIDE, SHEET_TOP};
use crate::derive::lesson::is_warm_up;
use crate::derive::lesson_dock::{DOCK_DEFAULT_W, DOCUMENT_DEFAULT_W, DockPanelKind, dock_max_width, dock_width};
use crate::derive::lesson_layout::{SHEETS_GAP, TurnPlace, WIDE_ROOM, excerpt_lines, reading_floor, strip_open_cap, turn_place};
use crate::kit::lesson::book::{BookGeometry, BookMode, BookMotion, MEASURE, PAIR_MAX_W, asked_floor, book_geometry, book_motion, reading_column, scrolling, turn_panel};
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
use crate::look::compose::{Room, Width, is_short};
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::motion::row_glide::{measure_from, measure_rest, offset, row_glide};
use crate::pages::lesson::{LessonModel, Waits};
use crate::records::lesson::QuestionKind;
use crate::records::lesson_sheets::OpenProblem;

/// The writing row's glide from an unstarted lesson's middle to the sheet's foot.
const START_GLIDE: &str = "lesson:start-glide";
/// The room between the pinned problem strip and the reading sheet under it.
const STRIP_APART: f32 = 16.;
/// Outer margin around the lesson workspace (matches One Window's `12 px` shell padding).
const OUTER_PAD: f32 = 12.;
/// Vertical top breathing room above the docked turn panel inside a single-column reading sheet.
const PANEL_GAP: f32 = 10.;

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
			let body = lesson_body(model, &seen, changed, (space_color, color), (Room::of(inner_size), false, true), window, cx);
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
	lesson_body(model, &seen, changed, (space_color, color), (room, true, false), window, cx)
}

/// What every lesson layout draws from.
struct Parts<'a> {
	model: &'a LessonModel,
	seen: &'a LessonSeen,
	changed: Option<Moment>,
	space_color: Option<usize>,
	accent: Hsla,
	place: TurnPlace,
	/// True when narrow (`< WIDE_ROOM`) or beside a docked panel: one column, where questions fold.
	narrow: bool,
	geom: BookGeometry,
	motion: BookMotion,
	/// The sheets' room as the last frame measured it.
	measured: Entity<SheetsRoom>,
}

/// Measured on the last frame: the height under the step line that the sheets fill, the pinned
/// strip's height (in narrow mode), and the docked turn panel's height, for reading-floor caps.
#[derive(Clone, Copy, Default, PartialEq)]
struct SheetsRoom {
	area: f32,
	strip_h: f32,
	foot: f32,
}

/// The lesson sheet's top and foot padding; the foot holds the sheet's bottom accent room.
const SHEET_EDGES: f32 = SHEET_TOP + SHEET_FOOT;

/// Adaptive lesson frame: step bar on top, then either side-by-side full-height sheets on wide
/// windows (`Left` problem card or `Beside` Your Turn) or a single column on narrow / docked rooms.
fn lesson_body(
	model: &LessonModel,
	seen: &LessonSeen,
	changed: Option<Moment>,
	(space_color, accent): (Option<usize>, Hsla),
	(room, tag_outer, dock_open): (Room, bool, bool),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let is_narrow_width = matches!(room.width, Width::Narrow);
	let (outer_x, outer_y) = if dock_open {
		(f32::from(cx.look().tokens.space.page_side.at(room.width)), 8.)
	} else if is_narrow_width {
		(0., 0.)
	} else {
		(OUTER_PAD, OUTER_PAD)
	};
	let room_w = f32::from(room.size.width);
	let place = turn_place(room_w, dock_open, seen.open_problem.is_some(), seen.asking_unfolded());
	let mode = match place {
		TurnPlace::Left => BookMode::LeftSplit,
		TurnPlace::Beside => BookMode::OpenBook,
		TurnPlace::Pinned | TurnPlace::Under => BookMode::Shut,
	};
	let motion = book_motion(mode, room_w, window, cx);
	let geom = book_geometry(room_w, outer_x, seen.has_printed_problem);
	let narrow = dock_open || room_w < WIDE_ROOM;
	let unstarted = seen.unstarted();
	// On Start the writing row glides from the sheet's middle to its foot.
	row_glide(START_GLIDE, unstarted, window, cx);
	let plan_el = plan(&model.page, seen.plan_at(), accent, window, cx);
	let (step_plan, middle_plan) = if unstarted { (None, plan_el) } else { (plan_el, None) };
	let step_line = glide(
		"lesson:step-line",
		match step_plan {
			Some(plan) => div()
				.w_full()
				.when(is_narrow_width && !dock_open, |d| d.px(px(12.)).pt(px(8.)))
				.pb(px(12.))
				.child(plan),
			None => div().w_full().h(px(0.)),
		},
		window,
		cx,
	);
	let measured = window.use_keyed_state("lesson:sheets-room", cx, |_, _| SheetsRoom::default());
	let area_measure = measured.clone();
	let parts = Parts { model, seen, changed, space_color, accent, place, narrow, geom, motion, measured };
	let content = if unstarted {
		unstarted_sheet(&parts, middle_plan, window, cx)
	} else if !parts.narrow {
		side_by_side(&parts, window, cx)
	} else {
		one_column(&parts, window, cx)
	};
	let suffix = if tag_outer { room.width.name() } else { "inner" };
	let frame_max_w = px(PAIR_MAX_W + 2. * outer_x);
	v_flex()
		.id(reg_fills(&format!("lesson:{suffix}"), "holds the lesson's full-window sheet down to the page's foot"))
		.size_full()
		.max_w(frame_max_w)
		.mx_auto()
		.pl(px(outer_x))
		.pr(px(outer_x))
		.py(px(outer_y))
		.child(step_line)
		.child(
			div()
				.w_full()
				.flex_1()
				.min_h_0()
				.on_children_prepainted(move |children, window, cx| {
					let Some(area) = children.first().map(|sheets| f32::from(sheets.size.height)) else { return };
					if (area_measure.read(cx).area - area).abs() > 0.5 {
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

/// Elevated lesson sheet (`surface.sheet`), smooth corners, and `2 px` space-color bottom accent
/// line on dark themes (plain on Paper).
fn lesson_sheet(space_color: Option<usize>, cx: &App) -> Div {
	sheet(space_color, cx).min_w_0().min_h_0().flex().flex_col().px(px(SHEET_SIDE)).pt(px(SHEET_TOP)).pb(px(SHEET_FOOT))
}

/// The reading column, centered at most `MEASURE` wide, with "Latest" under it while the learner
/// reads back, and the turn panel docked at its foot whenever Your Turn does not hold its own sheet.
fn reading_sheet(parts: &Parts<'_>, turn_w: Option<Pixels>, window: &mut Window, cx: &mut App) -> Div {
	let seen = parts.seen;
	let centered = |content: AnyElement| div().w_full().max_w(px(MEASURE)).mx_auto().child(content).into_any_element();
	let show_paper = !matches!(parts.place, TurnPlace::Left | TurnPlace::Pinned);
	let items = reading_column(parts.model, seen, (parts.space_color, parts.accent), show_paper, window, cx).into_iter().map(centered).collect();
	let jump = seen.scrolled_up.then(|| centered(jump_to_end_row(&parts.model.page, cx)));
	// Cap any docked turn panel so the scrollable reading/chat viewport keeps at least 46% of the
	// sheet area on normal-height windows (while short windows still show the active question).
	let room = *parts.measured.read(cx);
	let asking = matches!(seen.waits, Waits::Asking(_));
	let floor = if asking { room.foot - f32::from(seen.turn_scroll.bounds().size.height) + f32::from(asked_floor(&seen.turn_scroll)) } else { room.foot };
	let alone = question_alone(seen, window).is_some();
	let min_reading = reading_floor(room.area, is_short(window), alone);
	let strip_used = if parts.narrow { room.strip_h } else { 0. };
	let panel_gap = if alone { 0. } else { PANEL_GAP };
	let cap = (room.area - strip_used - SHEET_EDGES - panel_gap - min_reading).max(floor);
	let panel = turn_w.map(|width| {
		let panel_el = turn_panel(&seen.turn(&parts.model.page, true, parts.changed, parts.space_color, width), false, window, cx);
		let glide_state = row_glide(START_GLIDE, false, window, cx);
		let row_offset = offset(&glide_state, window, cx);
		v_flex()
			.w_full()
			.min_h_0()
			.when(!alone, |el| el.pt(px(PANEL_GAP)))
			.when(room.area > 0., |el| el.max_h(px(cap)))
			.relative()
			.top(row_offset)
			.on_children_prepainted(measure_rest(&glide_state, row_offset, <[_]>::first))
			.child(panel_el)
	});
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
		.when(panel.is_some(), |sheet| {
			sheet.on_children_prepainted(move |children, window, cx| {
				let Some(foot) = children.last().map(|panel| f32::from(panel.size.height)) else { return };
				if (measured.read(cx).foot - foot).abs() > 0.5 {
					measured.update(cx, |room, _| {
						room.foot = foot;
					});
					crate::motion::redraw_next_frame(window);
				}
			})
		})
		.child(reading)
		.children(jump)
		.child(bg_jobs)
		.children(panel)
}

/// A lesson not started yet: in one full-window sheet, the open plan and the writing row with
/// Start together in the middle of the room.
fn unstarted_sheet(parts: &Parts<'_>, plan: Option<AnyElement>, window: &mut Window, cx: &mut App) -> AnyElement {
	let column_w = px((parts.geom.pair_w - 2. * SHEET_SIDE).clamp(280., MEASURE));
	let panel = turn_panel(&parts.seen.turn(&parts.model.page, parts.narrow, parts.changed, parts.space_color, column_w), false, window, cx);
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

/// Wide adaptive layout: two full-height side-by-side sheets when a problem is open (`Left`) or a
/// question waits (`Beside`), gliding smoothly back into one centered `760 px` reading sheet (`Under`)
/// when neither is active.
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
		let shift = -(card_w + SHEETS_GAP) * (1. - card_share);
		div()
			.flex_none()
			.h_full()
			.w(px((card_w + SHEETS_GAP) * card_share))
			.overflow_hidden()
			.child(div().relative().left(px(shift)).w(px(card_w)).h_full().child(content))
	});
	let lesson_w = pair_w
		- if parts.place == TurnPlace::Left { card_w + SHEETS_GAP } else { 0. }
		- if parts.place == TurnPlace::Beside { turn_w + SHEETS_GAP } else { 0. };
	let column_w = px((lesson_w - 2. * SHEET_SIDE).clamp(280., MEASURE));
	let reading = reading_sheet(parts, (parts.place != TurnPlace::Beside).then_some(column_w), window, cx)
		.id(sheet_id())
		.flex_1()
		.h_full()
		.test_support();
	let turn = (turn_share > 0.).then(|| {
		let content = if parts.place == TurnPlace::Beside {
			let panel = turn_panel(
				&parts.seen.turn(&parts.model.page, false, parts.changed, parts.space_color, px((turn_w - 2. * SHEET_SIDE).max(280.))),
				true,
				window,
				cx,
			);
			let risen = if motion.from == BookMode::Shut { motion.rise } else { 1. };
			lesson_sheet(parts.space_color, cx)
				.id(reg_fills("lesson:turn-sheet", "reaches the lesson sheet's foot beside it"))
				.size_full()
				.child(v_flex().size_full().min_h_0().relative().top(px(20. * (1. - risen))).opacity(risen).child(panel))
				.test_support()
				.into_any_element()
		} else {
			sheet(parts.space_color, cx).size_full().opacity(1. - motion.rise).into_any_element()
		};
		div()
			.flex_none()
			.h_full()
			.w(px((turn_w + SHEETS_GAP) * turn_share))
			.overflow_hidden()
			.child(div().w(px(turn_w)).h_full().ml(px(SHEETS_GAP)).child(content))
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

/// Narrow / docked single-column layout: optional gliding problem strip stacked cleanly over the
/// full-height reading sheet, with both strip and docked turn panel capped to keep the conversation
/// readable (`>= 46%` of the sheet area on normal-height windows).
fn one_column(parts: &Parts<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let measured = parts.measured.clone();
	let column_w = px((parts.geom.pair_w - 2. * SHEET_SIDE).clamp(280., MEASURE));
	let alone = question_alone(parts.seen, window).is_some();
	let strip = parts
		.seen
		.open_problem
		.as_ref()
		.filter(|_| parts.place == TurnPlace::Pinned && question_alone(parts.seen, window) != Some(Alone::WithChoices))
		.map(|problem| {
			let room = *measured.read(cx);
			let chrome = strip_chrome(cx);
			let min_reading = reading_floor(room.area, is_short(window), alone);
			let open_cap = strip_open_cap(room.area, room.foot, chrome, min_reading);
			let line_h = f32::from(cx.look().tokens.type_.reading.line);
			let lines = excerpt_lines(room.area, room.foot, chrome, line_h, min_reading);
			let fold = StripFold { folded: parts.seen.problem_folded, open_cap, lines };
			div().w_full().pb(px(STRIP_APART)).child(problem_sheet(parts, problem, Some(fold), window, cx))
		});
	let strip = glide("lesson:strip", div().w_full().children(strip), window, cx);
	let reading = reading_sheet(parts, Some(column_w), window, cx)
		.id(sheet_id())
		.flex_1()
		.w_full()
		.test_support();
	v_flex()
		.size_full()
		.on_children_prepainted(move |children, window, cx| {
			let strip_h = children.first().map_or(0., |s| f32::from(s.size.height));
			if (measured.read(cx).strip_h - strip_h).abs() > 0.5 {
				measured.update(cx, |room, _| {
					room.strip_h = strip_h;
				});
				crate::motion::redraw_next_frame(window);
			}
		})
		.id(reg_fills("lesson:column", "stacks the problem strip over the lesson sheet down to the page's foot"))
		.child(strip)
		.child(reading)
		.test_support()
		.into_any_element()
}

/// The lesson sheet, filling the window below the step bar.
fn sheet_id() -> gpui_kit::ElementId {
	reg_fills("lesson:sheet", "reaches the room's foot, where its writing row sits")
}

/// The open problem's sheet: full-height side card on wide rooms, or pinned strip when narrow.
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
		warm_up: is_warm_up(problem.number.as_deref(), seen.problem_list.is_some()),
	};
	open_problem_pane(&pane, window, cx)
}
