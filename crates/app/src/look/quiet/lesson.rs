//! Quiet's Chat-first lesson sheet (sizes at the usual text size): elevated `668 pt` middle sheet with wide (`>= 960 pt`) chat
//! header (`ctl:head:title` / `ctl:head:rename-field` + `ctl:head:more`), narrow (`< 960 pt`)
//! fixed-height flex chat with compact 1-line `Plan` bar (the open problem with Open, or
//! `Step N of M`, title, `Map`) while no right column shows,
//! in-stream active checks and Up next cards, and pinned always-chat foot composer.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, Hsla, MouseButton, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::lesson::{folder_line, hide_duplicate_chat_title};
use crate::derive::lesson_dock::{dock_first_width, dock_width};
use crate::kit::ctl;
use crate::kit::field;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::lesson::book::{check_gliding, measure, place_column, reading_column, scrolling, turn_panel};
use crate::kit::lesson::doc_panel::{DocPanelView, doc_panel};
use crate::kit::lesson::more::lesson_sheet_more;
use crate::kit::lesson::plan::narrow_plan_bar;
use crate::kit::lesson::problem::problem_over;
use crate::kit::lesson::record::jump_to_end_row;
use crate::kit::lesson::seen::LessonSeen;
use crate::kit::lesson::wait::{background_job_rows, visible_background_jobs};
use crate::kit::one_window::page_pad;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, TipPlace, Words, tip};
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::motion::{self, Travel};
use crate::motion::glide::glide_open_held;
use crate::motion::moment::Moment;
use crate::motion::room::Presence;
use crate::pages::lesson::LessonModel;

const SHEET_SIDE_WIDE: f32 = 28.;
const SHEET_SIDE_NARROW: f32 = 16.;
const SHEET_TOP: f32 = 8.;
const SHEET_FOOT: f32 = 20.;
/// The title key's room beside its words. The key hangs out of the column by as much, so the title
/// starts on the lesson text's left edge.
const TITLE_KEY_PX: f32 = 8.;

/// The shortest reading line a chat's column keeps to leave the sky room beside its pair, at the usual
/// text size: about 45 letters, where comfortable reading starts.
const LEAST_MEASURE: f32 = 464.;

/// The widest a chat's column of a space stands: its reading measure with the sheet's padding.
pub(crate) fn chat_widest(cx: &App) -> f32 {
	measure(cx) + 2. * SHEET_SIDE_WIDE
}

/// The narrowest a chat's column of a space stands to leave the sky room beside its pair:
/// `LEAST_MEASURE`, wider with a larger text size, with the sheet's padding.
pub(crate) fn chat_least(cx: &App) -> f32 {
	cx.look().tokens.widen(LEAST_MEASURE) + 2. * SHEET_SIDE_WIDE
}

/// The lesson, with an enlarged diagram, figure or the open problem over it while one is open.
pub(crate) fn lesson(model: &LessonModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let over = model.page.update(cx, |page, cx| page.enlarged_over(room.size.height, window, cx));
	let accent = cx.look().tokens.spot(model.space.as_ref().map(|space| space.color_index));
	let over = over.or_else(|| problem_over(&model.page, accent, room.size.height, window, cx));
	let lesson = lesson_room(model, room, window, cx);
	div().relative().size_full().child(lesson).children(over).into_any_element()
}

/// The elevated middle chat sheet (`reg_fills("lesson:sheet", ...)`) of a chat in a space, ready to
/// mount directly inside `chat_columns`'s middle slot. In a page that fits two columns (`wide`) the
/// chat opens its documents in the right column; while that column has nothing
/// (`right_has_something` false), the plan bar stands over the chat. Under `TWO_COL_AT`, while the
/// right column glides out, the chat already stands alone, as it will once the column has gone.
pub(crate) fn lesson_middle_sheet(model: &LessonModel, room: Room, right_has_something: bool, wide: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	model.page.read(cx).in_wide_workspace.set(wide);
	lesson_sheet_element(model, room, Beside { alone: !wide, plan_bar: !right_has_something }, window, cx)
}

/// What stands beside the chat's sheet.
#[derive(Clone, Copy)]
struct Beside {
	/// The chat stands alone: its page is under 960 wide, or it is in no space.
	alone: bool,
	/// No right column shows, so the plan bar stands over the chat.
	plan_bar: bool,
}

fn lesson_sheet_element(model: &LessonModel, room: Room, beside: Beside, window: &mut Window, cx: &mut App) -> AnyElement {
	let seen = LessonSeen::of(model, cx);
	let changed = seen.waits_changed;
	let space_color = model.space.as_ref().map(|space| space.color_index);
	let accent = {
		let tokens = &cx.look().tokens;
		space_color.map_or(tokens.text.one, |i| tokens.spaces[i % tokens.spaces.len()].fill)
	};
	let side_pad = if room.size.width < px(520.) { SHEET_SIDE_NARROW } else { SHEET_SIDE_WIDE };
	let column_w = px((f32::from(room.size.width) - 2. * side_pad).clamp(260., measure(cx)));
	let parts = Parts { model, seen: &seen, changed, space_color, accent, column_w, side_pad, beside };
	// What a chat's parts keep from frame to frame is its own, so another chat opened in its place
	// starts at rest rather than finishing this one's moves.
	let chat = ElementId::Name(format!("chat:{}", model.page.read(cx).chat_id.clone().unwrap_or_default()).into());
	let content = window.with_element_namespace(chat, |window| reading_sheet(&parts, window, cx).id(sheet_id()).size_full().test_support());
	div().size_full().min_w_0().min_h_0().child(content).into_any_element()
}

fn lesson_room(model: &LessonModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	model.page.read(cx).in_wide_workspace.set(false);
	let document_open = model.page.read(cx).panels.document_open();
	let space_color = model.space.as_ref().map(|space| space.color_index);
	let color = {
		let tokens = &cx.look().tokens;
		space_color.map_or(tokens.text.one, |i| tokens.spaces[i % tokens.spaces.len()].fill)
	};
	if document_open {
		let room_w = f32::from(room.size.width);
		// One width for the whole frame: the saved one, or the one a double-click glides through.
		let dock_w = model.page.update(cx, |page, cx| page.panels.dock_width_gliding(window, cx)).or(model.dock_width);
		let dock = doc_panel(DocPanelView { frame: &model.frame, page: &model.page, accent: color, saved_width: dock_w, window_w: room_w }, window, cx);
		if let Some(dock) = dock {
			let outer_id = reg_fills(&format!("lesson:{}", room.width.name()), "holds the lesson beside its docked panel");
			if room.size.width < px(820.) {
				return h_flex().id(outer_id).size_full().justify_center().p(px(8.)).child(dock).test_support().into_any_element();
			}
			let used = dock_width(dock_w.unwrap_or_else(|| dock_first_width(room_w)), room_w).min((room_w - 480. - 12.).max(260.)) + 12.;
			let mut inner_size = room.size;
			inner_size.width = (room.size.width - px(used)).max(px(480.));
			let body = lesson_body(model, Room::of(inner_size), false, px(0.), window, cx);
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
	let beside = window.viewport_size().width - room.size.width;
	lesson_body(model, room, true, beside, window, cx)
}

/// `beside` is how much narrower than the window the room is: what stands beside the page, which
/// is the sidebar (`page_pad`).
fn lesson_body(model: &LessonModel, room: Room, tag_outer: bool, beside: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let outer = page_pad(room.size.width, beside, window, cx);
	// A chat in a space stands at reading width in the middle of its page, as it does beside its
	// right column, so it keeps its width as the page crosses `TWO_COL_AT`.
	let widest = model.space.is_some().then(|| px(chat_widest(cx)));
	let mut inner_size = room.size;
	inner_size.width = (room.size.width - px(2. * outer)).max(px(280.));
	if let Some(widest) = widest {
		inner_size.width = inner_size.width.min(widest);
	}
	let content = lesson_sheet_element(model, Room::of(inner_size), Beside { alone: true, plan_bar: true }, window, cx);
	let suffix = if tag_outer { room.width.name() } else { "inner" };
	v_flex()
		.id(reg_fills(&format!("lesson:{suffix}"), "holds the lesson's full-window sheet down to the page's foot"))
		.size_full()
		.min_h_0()
		.items_center()
		.pl(px(outer))
		.pr(px(outer))
		.py(px(outer))
		.child(div().w_full().when_some(widest, |sheet, widest| sheet.max_w(widest)).flex_1().min_h_0().child(content))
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
	column_w: Pixels,
	side_pad: f32,
	beside: Beside,
}

/// The lesson's sheet: the panel's glass around the reading column.
fn lesson_sheet(side_pad: f32, cx: &App) -> Div {
	sheet(cx).min_w_0().min_h_0().flex().flex_col().px(px(side_pad)).pt(px(SHEET_TOP)).pb(px(SHEET_FOOT))
}

/// Wide (`>= 960 pt`) chat sheet header: live clickable title (`ctl:head:title` / inline
/// `ctl:head:rename-field`) on the left and floating More menu (`ctl:head:more`) on the right.
/// While the title matches the open space's name (or the space is still unnamed), the duplicate
/// title is omitted and `ctl:head:more` sits right-aligned on a compact row so `⋮` stays steady
/// when a distinct topic title fades in.
fn sheet_header(model: &LessonModel, seen: &LessonSeen, window: &mut Window, cx: &mut App) -> AnyElement {
	let hidden = model.space.as_ref().is_some_and(|space| hide_duplicate_chat_title(&seen.title, &space.name, space.unnamed));
	let title_op = motion::to("lesson:sheet-title-op", if hidden { 0. } else { 1. }, cx.look().moves.key, Travel::Tone, window, cx);
	let held_title = motion::held("lesson:sheet-title", (!hidden).then(|| seen.title.clone()), window, cx);
	let left: Option<AnyElement> = if let Some((rename_field, error)) = &seen.renaming {
		Some(
			div()
				.flex_1()
				.max_w(px(320.))
				.min_w_0()
				.flex()
				.items_center()
				.occlude()
				.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
				.child(field::in_sheet_header("head", "rename-field", "Lesson title", rename_field, error.clone(), window, cx))
				.into_any_element(),
		)
	} else if title_op > 0.001
		&& let Some(title) = held_title
	{
		let tokens = &cx.look().tokens;
		if hidden {
			let words = Words::new(title, Role::Section, tokens.text.one).medium().cut().no_tip();
			let leaving = div().min_w_0().flex_shrink(1.).h(tokens.size.key).ml(px(-TITLE_KEY_PX)).px(px(TITLE_KEY_PX)).flex().items_center().opacity(title_op).child(words);
			Some(motion::inert(leaving).into_any_element())
		} else {
			let rename_page = model.page.clone();
			let words = Words::new(title.clone(), Role::Section, tokens.text.one).named("head", "where").medium().cut().publish_cut();
			let key = Key::new(ctl("head", "title"), KeyKind::Row)
				.min_w_0()
				.flex_shrink(1.)
				.h(tokens.size.key)
				.px(px(TITLE_KEY_PX))
				.aria_label(title.clone())
				.cut_tip(title, "head:where", TipPlace::AboveWithin)
				.child(words)
				.on_click(move |_, window, cx| rename_page.update(cx, |p, cx| p.start_rename(window, cx)));
			let wrap = div().min_w_0().flex_shrink(1.).ml(px(-TITLE_KEY_PX)).flex().items_center().when(title_op < 1., |el| el.opacity(title_op)).child(key);
			Some(wrap.into_any_element())
		}
	} else {
		None
	};
	let more = seen.renaming.is_none().then(|| lesson_sheet_more(&model.page, window, cx));
	let compact = left.is_none();
	h_flex()
		.id(reg("lesson:sheet-head"))
		.w_full()
		.max_w(px(measure(cx)))
		.mx_auto()
		.flex_none()
		.items_center()
		.when(compact, |row| row.justify_end().pb(px(4.)))
		.when(!compact, |row| row.justify_between().pb(px(8.)))
		.gap(px(12.))
		.pt(px(4.))
		.children(left)
		.children(more)
		.test_support()
		.into_any_element()
}

/// A chat begun in a terminal says, under its title, which folder it works in, the whole path on
/// hover.
fn folder_row(folder: &SharedString, cx: &App) -> AnyElement {
	let path = folder.clone();
	let words = Words::new(folder_line(folder), Role::Ui, cx.look().tokens.text.two).named("lesson", "folder").cut().no_tip();
	let line = div().id("lesson-folder").min_w_0().child(words).tooltip(move |window, cx| tip(path.clone(), window, cx));
	h_flex().w_full().max_w(px(measure(cx))).mx_auto().flex_none().pb(px(8.)).child(line).into_any_element()
}

/// Fixed-height flex chat column: wide header and the compact plan bar while no right column
/// shows, scrolling reading column (`flex_1().min_h_0()`), optional "Latest" / background jobs,
/// and pinned foot composer (`flex_none()`).
fn reading_sheet(parts: &Parts<'_>, window: &mut Window, cx: &mut App) -> Div {
	let seen = parts.seen;
	let widest = px(measure(cx));
	let centered = |content: AnyElement| div().w_full().max_w(widest).mx_auto().child(content).into_any_element();
	// In step with `top_bar.rs` (`show_lesson_crumb`), so `head:title` and `head:more` mount in
	// exactly one place at every width: a chat that stands alone keeps them in the bar.
	let head_el = (!parts.beside.alone).then(|| sheet_header(parts.model, seen, window, cx));
	let folder_el = seen.folder.as_ref().map(|folder| folder_row(folder, cx));
	// With no right column showing, a compact 1-line plan bar sits pinned above the scrolling chat
	// while a problem is open or a study plan or homework problem list is active.
	let narrow_plan = parts
		.beside
		.plan_bar
		.then(|| narrow_plan_bar(&parts.model.page, seen.plan_at(), seen.plan_running, parts.accent, window, cx))
		.flatten()
		.map(|bar| div().w_full().max_w(widest).mx_auto().flex_none().pb(px(8.)).child(bar));

	// The Latest key comes and goes as the sidebar's rows do: its room opens before it fades in, and it
	// fades out before its room shuts. While the room shuts, the column aims where its end will be.
	let jump_id = ElementId::Name("room:lesson:jump-end".into());
	let jump_room = Presence::of(&jump_id, seen.scrolled_up, window, cx);
	let jump_height = window.use_keyed_state("lesson:jump-end-height", cx, |_, _| Rc::new(Cell::new(px(0.)))).read(cx).clone();
	let shutting = if jump_room.drawn() && !seen.scrolled_up { jump_height.get() } else { px(0.) };
	let gliding = check_gliding(seen, window, cx);
	place_column(&seen.column, &parts.model.page, gliding, shutting, window, cx);
	let mut draw = reading_column(parts.model, seen, gliding, parts.accent, parts.column_w, window, cx);
	draw.items = draw.items.into_iter().map(centered).collect();
	let jump = jump_room.drawn().then(|| centered(jump_to_end_row(&parts.model.page, cx))).and_then(|row| jump_room.row(&jump_id, px(0.), row, window, cx));
	let jump = div().w_full().flex_none().on_children_prepainted(move |rooms, _, _| jump_height.set(rooms.first().map_or(px(0.), |room| room.size.height))).children(jump);

	let panel_el = turn_panel(&seen.turn(&parts.model.page, parts.changed, parts.space_color, parts.column_w), window, cx);
	let panel = v_flex().w_full().max_w(widest).mx_auto().flex_none().pt(px(10.)).child(panel_el);
	let reading = v_flex().w_full().flex_1().min_h_0().child(scrolling(&seen.column, &parts.model.page, draw, window, cx));
	// Folding, the bar keeps the jobs it last showed. Suppress jobs whose inline tool row is live.
	let jobs = seen.work.as_ref().and_then(|work| {
		let filtered = visible_background_jobs(&work.jobs, work.turn_live, &seen.running_inline_tools);
		(!filtered.is_empty()).then_some((filtered, work.opened))
	});
	let page = &parts.model.page;
	let bg_jobs = glide_open_held(
		"lesson:bg-jobs-bar",
		jobs,
		|(jobs, opened), window, cx| div().w_full().max_w(px(measure(cx))).mx_auto().pt(px(10.)).child(background_job_rows(page, &jobs, opened, window, cx)).into_any_element(),
		window,
		cx,
	);
	lesson_sheet(parts.side_pad, cx)
		.children(head_el)
		.children(folder_el)
		.children(narrow_plan)
		.child(reading)
		.child(jump)
		.child(bg_jobs)
		.child(panel)
}

/// The lesson sheet, filling the window below the top bar.
fn sheet_id() -> gpui_kit::ElementId {
	reg_fills("lesson:sheet", "reaches the room's foot, where its writing row sits")
}
