//! Unified Study hub (`max_w 1460`, `pt 40`, `gap 32`) with Sessions sheet card beside centered
//! `820 px` column: centered New Session composer (Space picker always offering No space, Start
//! from facts, attachments, model/effort picker, plain `Ask` + primary bright `Study` keys, and
//! Try asking / All ideas below) or active quick Talk chat thread with pinned `WritingRow`.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, SharedString, TestSupportExt as _, Window, div, px, relative};

use super::ask_chats::chats_column;
use super::ask_ideas::{send_idea, try_asking};
use super::ask_setup::setup_foot;
use crate::derive::learner_files::LearnerFile;
use crate::derive::talk::SKIP_LINE;
use crate::frame::go_to;
use crate::kit::ask::PAGE;
use crate::kit::ask::approval::desk_block;
use crate::kit::ask::quick_check::quick_check_card;
use crate::kit::ask::writing::writing_row;
use crate::kit::corner_room;
use crate::kit::ideas_card::ideas_card;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::message_files::message_files;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::scroll_edges::{EndRoom, SCROLL_GUTTER, with_edge_fades_past};
use crate::kit::settings::page_title;
use crate::kit::sheet::sheet;
use crate::kit::space_pick::space_pick;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::look::tokens::TWO_COL_AT;
use crate::motion::row_glide::{measure_from, measure_rest, offset, row_glide};
use crate::pages::Place;
use crate::pages::ask::{AskModel, AskThreadItem};

pub(super) const WIDE_SIDE_AT: f32 = 1200.;
pub(super) const SIDE_STANDARD: f32 = 280.;
pub(super) const SIDE_WIDE: f32 = 340.;
const THREAD_MAX_W: f32 = 820.;
/// The room at the thread's top and over the corner card at its foot.
const THREAD_TOP: f32 = 20.;
const THREAD_FOOT: f32 = 16.;
/// The least of a new session's ideas kept in sight under the writing row.
const IDEAS_LEAST: f32 = 120.;
/// The writing row's glide from a new session's middle to the thread's foot.
const GLIDE: &str = "study:writing-glide";

/// Renders the Study hub (`Place::Study(_)`) for `room`.
pub(crate) fn ask(model: &AskModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	row_glide(GLIDE, model.chat_id.is_none(), window, cx);
	let tokens = &cx.look().tokens;
	let narrow = room.size.width < px(TWO_COL_AT);
	let side_w = if room.size.width >= px(WIDE_SIDE_AT) { px(SIDE_WIDE) } else { px(SIDE_STANDARD) };
	let side_pad = tokens.space.page_side.at(room.width);
	let page_max_w = tokens.size.page_max_w + side_pad * 2.;
	let wide_ideas = !narrow && room.size.width >= px(1060.);

	let inner: AnyElement = if narrow {
		if model.chat_id.is_some() {
			room_sheet(chat_column(model, true, window, cx), cx)
		} else {
			v_flex()
				.size_full()
				.gap(px(20.))
				.child(chats_column(model, None, None, false, window, cx))
				.child(room_sheet(new_chat_column(model, false, window, cx), cx))
				.into_any_element()
		}
	} else {
		let right = if model.chat_id.is_some() {
			chat_column(model, false, window, cx)
		} else {
			new_chat_column(model, wide_ideas, window, cx)
		};
		h_flex()
			.size_full()
			.gap(px(24.))
			.child(chats_column(model, Some(side_w), None, false, window, cx))
			.child(room_sheet(right, cx))
			.into_any_element()
	};
	let body = v_flex().size_full().gap(px(32.)).child(page_head(model, narrow, cx)).child(div().flex_1().min_h_0().w_full().child(inner));

	let page = div()
		.id(reg_fills(&format!("study:{}", room.width.name()), "pins the Study writing row at the foot"))
		.size_full()
		.max_w(page_max_w)
		.mx_auto()
		.px(side_pad)
		.pt(px(40.))
		.pb(px(18.))
		.child(body)
		.test_support();
	div().size_full().child(page).into_any_element()
}

/// The page title, "Study", with the italic sessions line beside it.
fn page_head(model: &AskModel, narrow: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let line = (!model.line.is_empty()).then(|| div().flex_1().min_w_0().flex().child(Words::new(model.line.clone(), Role::Ui, tokens.text.two).italic().named(PAGE, "line").cut()));
	h_flex()
		.id(reg("study:head"))
		.w_full()
		.flex_none()
		.items_baseline()
		.gap(px(22.))
		.child(page_title(PAGE, "title", "Study", narrow, cx))
		.children(line)
		.test_support()
		.into_any_element()
}

/// A chat sheet's padding at its sides, top and foot, shared by Study's sheet and the lesson's sheets.
pub(crate) const SHEET_SIDE: f32 = 32.;
pub(crate) const SHEET_TOP: f32 = 8.;
pub(crate) const SHEET_FOOT: f32 = 24.;

fn room_sheet(content: AnyElement, cx: &App) -> AnyElement {
	sheet(None, cx)
		.id(reg_fills("study:room", "holds the Study composer or chat beside the Sessions card, top to bottom"))
		.flex_1()
		.min_w_0()
		.min_h_0()
		.h_full()
		.flex()
		.flex_col()
		.px(px(SHEET_SIDE))
		.pt(px(SHEET_TOP))
		.pb(px(SHEET_FOOT))
		.child(content)
		.test_support()
		.into_any_element()
}

/// Centered New Session view: title + setup card + shared composer (`Space` + `Model` + `Ask` +
/// `Study`) + `"Start from facts"` row + `"Try asking"` / `"All ideas"` below.
fn new_chat_column(model: &AskModel, two_col_ideas: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let setup = setup_foot(model, window, cx);
	let glide = row_glide(GLIDE, true, window, cx);
	let box_el = div()
		.w_full()
		.on_children_prepainted(measure_from(&glide))
		.child(writing_row(model, space_key(model, window, cx), window, cx));
	let facts_row = composer_chips(model, cx);
	let quick_card = quick_check_card(model, cx);
	let ideas = try_asking(model, two_col_ideas, window, cx);
	let title = Words::new("What do you want to study?", Role::Display, cx.look().tokens.text.one).named(PAGE, "new-chat-title");

	let ideas = div().id(ideas_scroll()).w_full().min_h(px(IDEAS_LEAST)).overflow_y_scroll().child(ideas).test_support();

	let group = v_flex()
		.w_full()
		.max_w(px(THREAD_MAX_W))
		.max_h_full()
		.mx_auto()
		.my_auto()
		.gap(px(14.))
		.children(setup.map(|setup| div().flex_none().child(setup)))
		.child(div().flex_none().child(title))
		.child(box_el.flex_none())
		.children(facts_row.map(|row| div().flex_none().child(row)))
		.children(quick_card.map(|card| div().flex_none().child(card)))
		.child(div().pt(px(12.)).min_h_0().flex().flex_col().child(ideas));

	let padded = v_flex().w_full().h_full().pt(px(20.)).pb(px(20.) + corner_room::height(cx)).child(group);

	let scroll = div()
		.id(reg_fills("scroll:study:new", "scrolls a new Study composer too tall for its room"))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.child(padded)
		.test_support();

	v_flex().flex_1().min_w_0().min_h_0().h_full().child(scroll).into_any_element()
}

/// Quiet chips under the Study composer: `"Start from facts"` (when the space has facts) and
/// `"Quick check (N due)"` (when spaced-repetition review questions are due).
fn composer_chips(model: &AskModel, cx: &App) -> Option<AnyElement> {
	let show_quick = model.quick_check_due > 0 && !model.quick_check_open;
	if !model.has_facts && !show_quick {
		return None;
	}
	let mut row = h_flex().w_full().flex_wrap().items_center().gap(px(8.)).ml(px(-10.));
	if model.has_facts {
		let pick_count = model.pick_count;
		let label: SharedString = match pick_count {
			0 => "Start from facts".into(),
			1 => "1 fact picked".into(),
			n => format!("{n} facts picked").into(),
		};
		let ask_open = model.ask.clone();
		let chip = keys::quiet(PAGE, "facts-chip", label, cx).small().on_click(move |_, window, cx| ask_open.update(cx, |p, cx| p.open_picker(window, cx)));
		row = row.child(chip);
		if pick_count > 0 {
			let ask_clear = model.ask.clone();
			row = row.child(keys::quiet(PAGE, "facts-clear", "Clear", cx).small().on_click(move |_, _, cx| ask_clear.update(cx, crate::pages::ask::AskPage::clear_picks)));
		}
	}
	if show_quick {
		let label = format!("Quick check ({} due)", model.quick_check_due);
		let ask_qc = model.ask.clone();
		row = row.child(keys::quiet(PAGE, "quick-check", label, cx).small().on_click(move |_, _, cx| ask_qc.update(cx, crate::pages::ask::AskPage::open_quick_check)));
	}
	Some(row.into_any_element())
}

/// The region that scrolls a new session's ideas under its writing row.
pub(crate) fn ideas_scroll() -> ElementId {
	reg_fills("scroll:study:ideas", "scrolls the starter ideas under the Study composer")
}

/// The space a new session is about, always offering "No space" whenever any space is open.
fn space_key(model: &AskModel, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if model.open.is_empty() {
		return None;
	}
	let ask = model.ask.clone();
	let chosen = model.space.as_ref().map(|space| (space.name.clone(), space.color_index));
	Some(space_pick(PAGE, chosen, &model.open, move |space, _, cx| ask.update(cx, |page, cx| page.choose_space(space, cx)), window, cx))
}

/// Active quick chat column: optional narrow `< Sessions` back key, scrollable thread, and pinned
/// writing row.
fn chat_column(model: &AskModel, narrow: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let back_row = narrow.then(|| {
		let tokens = &cx.look().tokens;
		h_flex().w_full().flex_none().pb(px(8.)).child(
			Key::new(ctl(PAGE, "back-sessions"), KeyKind::Flat)
				.h(tokens.size.small_key)
				.pl(px(0.))
				.pr(px(8.))
				.gap(px(4.))
				.child(PixelIcon::new(PixelGlyph::Chevron).rotate(180).color(tokens.text.two))
				.child(Words::new("Sessions", Role::Key, tokens.text.two).named(PAGE, "back-sessions"))
				.on_click(go_to(&model.frame, Place::Study(None), window)),
		)
	});

	let messages: Vec<AnyElement> = model
		.thread
		.iter()
		.enumerate()
		.map(|(at, item)| match item {
			AskThreadItem::You { text, files } => learner_plate(text, files, at, window, cx),
			AskThreadItem::Teacher { text } => in_role(Role::Reading, cx.look().tokens.text.body, cx)
				.id(reg(&format!("study:teacher-{at}")))
				.w_full()
				.min_w_0()
				.pl(px(12.))
				.child(text.clone())
				.test_support()
				.into_any_element(),
		})
		.collect();

	let desk_el = model.desk.as_ref().map(|desk| desk_block(model, desk, window, cx));

	let skip_el = (!model.running && model.asks_date).then(|| {
		let ask = model.ask.clone();
		let askable = model.health.askable;
		let tokens = &cx.look().tokens;
		h_flex().w_full().pl(px(12.)).child(
			Key::new(ctl(PAGE, "skip-date"), KeyKind::Plain)
				.h(tokens.size.key)
				.px(tokens.space.key_side)
				.disabled(!askable)
				.child(Words::new(SKIP_LINE, Role::Key, tokens.text.one).named(PAGE, "skip-date"))
				.on_click(move |_, _, cx| {
					ask.update(cx, |page, cx| page.skip_date_question(cx));
				}),
		)
	});

	let thread_inner = v_flex()
		.w_full()
		.max_w(px(THREAD_MAX_W))
		.mx_auto()
		.pt(px(THREAD_TOP))
		.pb(px(THREAD_FOOT))
		.gap(px(16.))
		.children(messages)
		.children(desk_el)
		.children(skip_el);

	let surface = cx.look().tokens.surface.sheet;
	let scroll = div()
		.id(reg_fills("scroll:study:thread", "scrolls the Study quick chat thread"))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.track_scroll(&model.thread_scroll)
		.child(thread_inner)
		.child(corner_room::foot(cx))
		.test_support();
	let room = EndRoom { top: px(THREAD_TOP), bottom: px(THREAD_FOOT) + corner_room::height(cx) };
	let thread_area = with_edge_fades_past(scroll, &model.thread_scroll, surface, room).flex_1().mr(px(-SCROLL_GUTTER));

	let foot = gliding_foot(model, window, cx);

	v_flex()
		.flex_1()
		.min_w_0()
		.min_h_0()
		.h_full()
		.children(back_row)
		.child(thread_area)
		.child(foot)
		.into_any_element()
}

fn gliding_foot(model: &AskModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let setup = setup_foot(model, window, cx);
	let ideas_trigger = ideas_card(PAGE, model.all_ideas.clone(), send_idea(model), window, cx);
	let box_el = writing_row(model, Some(ideas_trigger), window, cx);

	let glide = row_glide(GLIDE, false, window, cx);
	let glide_offset = offset(&glide, window, cx);
	v_flex()
		.w_full()
		.max_w(px(THREAD_MAX_W))
		.mx_auto()
		.flex_none()
		.relative()
		.top(glide_offset)
		.pt(px(10.))
		.gap(px(10.))
		.on_children_prepainted(measure_rest(&glide, glide_offset, <[_]>::last))
		.children(setup)
		.child(box_el)
		.into_any_element()
}

/// Learner message sheet plate aligned to the right edge (`<= 82%` of the column).
fn learner_plate(text: &gpui_kit::SharedString, files: &[LearnerFile], at: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let files_row = message_files(PAGE, at, files, window, cx);
	let tokens = &cx.look().tokens;
	let plate = sheet(None, cx)
		.id(reg(&format!("study:you-{at}")))
		.max_w(relative(0.82))
		.flex()
		.flex_col()
		.px(px(16.))
		.py(px(12.))
		.gap(px(8.))
		.when(!text.is_empty(), |col| col.child(Words::new(text.clone(), Role::Talk, tokens.text.one).named(PAGE, &format!("you-{at}")).wraps().selectable()))
		.children(files_row)
		.test_support();
	h_flex().w_full().justify_end().child(plate).into_any_element()
}
