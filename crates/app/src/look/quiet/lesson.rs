//! Quiet's Chat-first lesson sheet: elevated `668 pt` middle sheet with wide (`>= 960 pt`) chat
//! header (`ctl:head:title` / `ctl:head:rename-field` + `ctl:head:more`), narrow (`< 960 pt`)
//! fixed-height flex chat with compact 1-line `Plan` bar (`Step N of M`, title, `Map`, `End plan`),
//! in-stream active checks & checkpoints, and pinned always-chat foot composer.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, Entity, Hsla, MouseButton, Pixels, TestSupportExt as _, Window, div, px};

use crate::derive::lesson::is_warm_up;
use crate::derive::lesson_dock::{DOCK_DEFAULT_W, DOCUMENT_DEFAULT_W, DockPanelKind, dock_max_width, dock_width};
use crate::derive::lesson_layout::{TurnPlace, excerpt_lines, strip_open_cap, turn_place};
use crate::kit::ctl;
use crate::kit::field;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::lesson::book::{MEASURE, reading_column, scrolling, turn_panel};
use crate::kit::lesson::doc_panel::{DocPanelView, doc_panel};
use crate::kit::lesson::more::lesson_sheet_more;
use crate::kit::lesson::plan::narrow_plan_bar;
use crate::kit::lesson::problem::{ProblemPane, STRIP_FOOT, STRIP_GAP, STRIP_TOP, StripFold, open_problem_pane};
use crate::kit::lesson::record::jump_to_end_row;
use crate::kit::lesson::seen::LessonSeen;
use crate::kit::lesson::sheet_panel::{SheetPanelView, sheet_panel};
use crate::kit::lesson::wait::background_job_rows;
use crate::kit::one_window::TWO_COL_AT;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, TipPlace, Words};
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, is_short};
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::pages::lesson::{LessonModel, Waits};
use crate::records::lesson_sheets::OpenProblem;

const SHEET_SIDE_WIDE: f32 = 28.;
const SHEET_SIDE_NARROW: f32 = 16.;
const SHEET_TOP: f32 = 8.;
const SHEET_FOOT: f32 = 20.;
/// The room between the problem strip and the reading column under it.
const STRIP_APART: f32 = 16.;
/// Outer margin around the standalone lesson sheet.
const OUTER_PAD: f32 = 12.;
/// The lesson sheet's top and foot padding; the foot's holds the sheet's lip.
const SHEET_EDGES: f32 = SHEET_TOP + SHEET_FOOT;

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

/// The elevated middle chat sheet (`reg_fills("lesson:sheet", ...)`), ready to mount directly
/// inside `three_column_shell`'s middle slot. Renders an active `Cheat sheet` dock (or an unspaced
/// Home chat's `Document` dock) when opened.
pub(crate) fn lesson_middle_sheet(model: &LessonModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	model.page.read(cx).in_wide_workspace.set(true);
	let active_dock = model
		.page
		.read(cx)
		.panels
		.active_dock()
		.filter(|kind| *kind == DockPanelKind::Sheet || model.space.is_none());
	if let Some(kind) = active_dock {
		let space_color = model.space.as_ref().map(|space| space.color_index);
		let color = {
			let tokens = &cx.look().tokens;
			space_color.map_or(tokens.text.one, |i| tokens.spaces[i % tokens.spaces.len()].fill)
		};
		let room_w = f32::from(room.size.width);
		let dock = match kind {
			DockPanelKind::Document => doc_panel(DocPanelView { frame: &model.frame, page: &model.page, accent: color, saved_width: model.dock_width, window_w: room_w }, window, cx),
			DockPanelKind::Sheet => sheet_panel(SheetPanelView { frame: &model.frame, page: &model.page, saved_width: model.dock_width, window_w: room_w }, window, cx),
		};
		if let Some(dock) = dock {
			let host_id = reg_fills("lesson:dock-host", "holds the chat's docked panel inside the workspace");
			if room.size.width < px(820.) {
				return h_flex().id(host_id).size_full().justify_center().child(dock).test_support().into_any_element();
			}
			let max_w = dock_max_width(room_w);
			let default_w = match kind {
				DockPanelKind::Document => DOCUMENT_DEFAULT_W.min(max_w).max(DOCK_DEFAULT_W),
				DockPanelKind::Sheet => DOCK_DEFAULT_W,
			};
			let used = dock_width(model.dock_width.unwrap_or(default_w), room_w).min((room_w - 480. - 12.).max(260.)) + 12.;
			let mut inner_size = room.size;
			inner_size.width = (room.size.width - px(used)).max(px(480.));
			let body = lesson_sheet_element(model, Room::of(inner_size), false, window, cx);
			return h_flex()
				.id(host_id)
				.size_full()
				.min_w_0()
				.gap(px(12.))
				.child(div().flex_1().min_w_0().h_full().child(body))
				.child(div().flex_none().h_full().child(dock))
				.test_support()
				.into_any_element();
		}
	}
	lesson_sheet_element(model, room, false, window, cx)
}

fn lesson_sheet_element(model: &LessonModel, room: Room, show_narrow_plan: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let seen = LessonSeen::of(model, cx);
	let changed = seen.waits_changed;
	let space_color = model.space.as_ref().map(|space| space.color_index);
	let accent = {
		let tokens = &cx.look().tokens;
		space_color.map_or(tokens.text.one, |i| tokens.spaces[i % tokens.spaces.len()].fill)
	};
	let side_pad = if room.size.width < px(520.) { SHEET_SIDE_NARROW } else { SHEET_SIDE_WIDE };
	let column_w = px((f32::from(room.size.width) - 2. * side_pad).clamp(260., MEASURE));
	let place = turn_place(seen.open_problem.is_some());
	let measured = window.use_keyed_state("lesson:sheets-room", cx, |_, _| SheetsRoom::default());
	let area_measure = measured.clone();
	let parts = Parts { model, seen: &seen, changed, space_color, accent, place, column_w, side_pad, show_narrow_plan, measured };
	let content = one_column(&parts, window, cx);
	div()
		.size_full()
		.min_w_0()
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
		.child(content)
		.into_any_element()
}

fn lesson_room(model: &LessonModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	model.page.read(cx).in_wide_workspace.set(false);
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
			let body = lesson_body(model, Room::of(inner_size), false, window, cx);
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
	lesson_body(model, room, true, window, cx)
}

fn lesson_body(model: &LessonModel, room: Room, tag_outer: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let outer = if room.size.width < px(TWO_COL_AT) { 8. } else { OUTER_PAD };
	let mut inner_size = room.size;
	inner_size.width = (room.size.width - px(2. * outer)).max(px(280.));
	let content = lesson_sheet_element(model, Room::of(inner_size), true, window, cx);
	let suffix = if tag_outer { room.width.name() } else { "inner" };
	v_flex()
		.id(reg_fills(&format!("lesson:{suffix}"), "holds the lesson's full-window sheet down to the page's foot"))
		.size_full()
		.min_h_0()
		.pl(px(outer))
		.pr(px(outer))
		.py(px(outer))
		.child(div().w_full().flex_1().min_h_0().child(content))
		.test_support()
		.into_any_element()
}

/// What the single-column lesson sheet draws from.
struct Parts<'a> {
	model: &'a LessonModel,
	seen: &'a LessonSeen,
	changed: Option<Moment>,
	space_color: Option<usize>,
	accent: Hsla,
	place: TurnPlace,
	column_w: Pixels,
	side_pad: f32,
	show_narrow_plan: bool,
	measured: Entity<SheetsRoom>,
}

/// Measured on the last frame: the height inside the sheet, and the foot composer's height, for
/// open homework problem strip sizing.
#[derive(Clone, Copy, Default, PartialEq)]
struct SheetsRoom {
	area: f32,
	foot: f32,
}

/// Elevated lesson sheet (`surface.sheet`), smooth corners, and a `2 px` space-color bottom accent
/// line on dark themes (plain on Paper and `No space`).
fn lesson_sheet(space_color: Option<usize>, side_pad: f32, cx: &App) -> Div {
	sheet(space_color, cx).min_w_0().min_h_0().flex().flex_col().px(px(side_pad)).pt(px(SHEET_TOP)).pb(px(SHEET_FOOT))
}

/// Wide (`>= 960 pt`) chat sheet header: live clickable title (`ctl:head:title` / inline
/// `ctl:head:rename-field`) on the left and floating More menu (`ctl:head:more`) on the right.
fn sheet_header(model: &LessonModel, seen: &LessonSeen, window: &mut Window, cx: &mut App) -> AnyElement {
	let left: AnyElement = if let Some((rename_field, error)) = &seen.renaming {
		div()
			.flex_1()
			.max_w(px(320.))
			.min_w_0()
			.flex()
			.items_center()
			.occlude()
			.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
			.child(field::in_bar("head", "rename-field", rename_field, error.clone(), window, cx))
			.into_any_element()
	} else {
		let tokens = &cx.look().tokens;
		let title = seen.title.clone();
		let rename_page = model.page.clone();
		let words = Words::new(title.clone(), Role::Section, tokens.text.one).named("head", "where").medium().cut().publish_cut();
		Key::new(ctl("head", "title"), KeyKind::Flat)
			.min_w_0()
			.flex_shrink(1.)
			.h(px(34.))
			.px(px(8.))
			.aria_label(title.clone())
			.cut_tip(title, "head:where", TipPlace::AboveWithin)
			.child(words)
			.on_click(move |_, window, cx| rename_page.update(cx, |p, cx| p.start_rename(window, cx)))
			.into_any_element()
	};
	let more = seen.renaming.is_none().then(|| lesson_sheet_more(&model.page, window, cx));
	h_flex()
		.id(reg("lesson:sheet-head"))
		.w_full()
		.max_w(px(MEASURE))
		.mx_auto()
		.flex_none()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.pt(px(4.))
		.pb(px(8.))
		.child(left)
		.children(more)
		.test_support()
		.into_any_element()
}

/// Fixed-height flex chat column: wide header or narrow compact plan bar, optional gliding problem
/// strip, scrolling reading column (`flex_1().min_h_0()`), optional "Latest" / background jobs,
/// and pinned foot composer (`flex_none()`).
fn reading_sheet(parts: &Parts<'_>, strip: AnyElement, window: &mut Window, cx: &mut App) -> Div {
	let seen = parts.seen;
	let centered = |content: AnyElement| div().w_full().max_w(px(MEASURE)).mx_auto().child(content).into_any_element();
	// Synchronized with `top_bar.rs` (`show_lesson_crumb = viewport_w < TWO_COL_AT`) so `head:title`
	// and `head:more` mount in exactly one place at every viewport width.
	let viewport_w = window.viewport_size().width;
	let show_sheet_head = viewport_w >= px(TWO_COL_AT);
	let head_el = show_sheet_head.then(|| sheet_header(parts.model, seen, window, cx));
	// Narrow (< 960 pt) has no right workspace column, so a compact 1-line plan bar sits pinned
	// above the scrolling chat when a study plan or homework problem list is active.
	let narrow_plan = parts
		.show_narrow_plan
		.then(|| narrow_plan_bar(&parts.model.page, seen.plan_at(), seen.plan_running, seen.view.busy, parts.accent, window, cx))
		.flatten()
		.map(|bar| div().w_full().max_w(px(MEASURE)).mx_auto().flex_none().pb(px(8.)).child(bar));

	let show_paper = parts.place != TurnPlace::Pinned;
	let mut draw = reading_column(parts.model, seen, parts.accent, show_paper, parts.column_w, window, cx);
	draw.items = draw.items.into_iter().map(centered).collect();
	let jump = seen.scrolled_up.then(|| centered(jump_to_end_row(&parts.model.page, cx)));

	let panel_el = turn_panel(&seen.turn(&parts.model.page, parts.changed, parts.space_color, parts.column_w), window, cx);
	let panel = v_flex().w_full().max_w(px(MEASURE)).mx_auto().flex_none().pt(px(10.)).child(panel_el);
	let reading = v_flex().w_full().flex_1().min_h_0().child(scrolling(&seen.column, &parts.model.page, draw, cx));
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
	lesson_sheet(parts.space_color, parts.side_pad, cx)
		.on_children_prepainted(move |children, window, cx| {
			let Some(foot) = children.last().map(|panel| f32::from(panel.size.height)) else { return };
			if measured.read(cx).foot != foot {
				measured.update(cx, |room, _| {
					room.foot = foot;
				});
				crate::motion::redraw_next_frame(window);
			}
		})
		.children(head_el)
		.children(narrow_plan)
		.child(strip)
		.child(reading)
		.children(jump)
		.child(bg_jobs)
		.child(panel)
}

/// In a short window (`< 700 pt` tall) a waiting choice check needs the vertical room so its
/// prompt and first choice stay visible; the pinned problem strip glides aside until it clears.
/// Written and code checks keep the problem strip because their answers often reference it.
fn strip_steps_aside_for_choice(seen: &LessonSeen, window: &Window) -> bool {
	is_short(window) && matches!(&seen.waits, Waits::Asking(asking) if asking.question.is_choice() && !asking.question.is_code())
}

fn one_column(parts: &Parts<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let measured = parts.measured.clone();
	let strip = parts
		.seen
		.open_problem
		.as_ref()
		.filter(|_| parts.place == TurnPlace::Pinned && !strip_steps_aside_for_choice(parts.seen, window))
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
	reading_sheet(parts, strip, window, cx).id(sheet_id()).size_full().test_support().into_any_element()
}

/// The lesson sheet, filling the window below the top bar.
fn sheet_id() -> gpui_kit::ElementId {
	reg_fills("lesson:sheet", "reaches the room's foot, where its writing row sits")
}

/// The open problem's strip pinned above the reading column inside the lesson sheet.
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
