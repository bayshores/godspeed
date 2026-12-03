//! `v0.6.83` Ask page: `.lh-page` (`max_w 1460`, `pt 24`, `pb 18`) with Chats `.lh-sheet` card
//! beside centered `820 px` chat column (aligned top & bottom), centered NewChat group (field +
//! Try asking notched chips + All ideas columns), right-aligned learner plates (`<= 82%`), open
//! teacher prose, desk steps & Plan Cards, `Skip, start the lesson`, and pinned `WritingRow`.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, TestSupportExt as _, Window, div, px, relative};

use super::ask_chats::chats_column;
use super::ask_ideas::{send_idea, try_asking};
use super::ask_setup::setup_foot;
use crate::derive::talk::SKIP_LINE;
use crate::kit::corner_room;
use crate::frame::go_to;
use crate::kit::ask::PAGE;
use crate::kit::ask::approval::desk_block;
use crate::kit::ask::writing::writing_row;
use crate::kit::ideas_card::ideas_card;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::scroll_edges::{EndRoom, SCROLL_GUTTER, with_edge_fades_past};
use crate::kit::settings::page_title;
use crate::kit::sheet::sheet;
use crate::kit::space_pick::space_pick;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::derive::learner_files::LearnerFile;
use crate::kit::message_files::message_files;
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::motion::row_glide::{measure_from, measure_rest, offset, row_glide};
use crate::pages::Place;
use crate::pages::ask::{AskModel, AskThreadItem};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};

const SPLIT_AT: f32 = 762.;
const WIDE_SIDE_AT: f32 = 1200.;
const SIDE_STANDARD: f32 = 280.;
const SIDE_WIDE: f32 = 340.;
const THREAD_MAX_W: f32 = 820.;
/// The room at the thread's top and over the corner card at its foot.
const THREAD_TOP: f32 = 20.;
const THREAD_FOOT: f32 = 16.;
/// The least of a new chat's ideas kept in sight under the writing row.
const IDEAS_LEAST: f32 = 120.;
/// The writing row's glide from a new chat's middle to the thread's foot.
const GLIDE: &str = "ask:writing-glide";

/// Renders the `v0.6.83` Ask page for `room`.
pub(crate) fn ask(model: &AskModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	row_glide(GLIDE, model.chat_id.is_none(), window, cx);
	let tokens = &cx.look().tokens;
	let narrow = room.size.width < px(SPLIT_AT);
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
				.child(chats_column(model, None, window, cx))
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
			.child(chats_column(model, Some(side_w), window, cx))
			.child(room_sheet(right, cx))
			.into_any_element()
	};
	let body = v_flex().size_full().gap(px(20.)).child(page_head(model, narrow, cx)).child(div().flex_1().min_h_0().w_full().child(inner));

	// The full-size root lets the page's auto margins centre it in a wide window.
	let page = div()
		.id(reg_fills(&format!("ask:{}", room.width.name()), "pins the Ask writing row at the foot"))
		.size_full()
		.max_w(page_max_w)
		.mx_auto()
		.px(side_pad)
		.pt(px(24.))
		.pb(px(18.))
		.child(body)
		.test_support();
	div().size_full().child(page).into_any_element()
}

/// The page title, "Ask", with the italic line beside it (the chats so far, or the open chat's name).
fn page_head(model: &AskModel, narrow: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	h_flex()
		.id(reg("ask:head"))
		.w_full()
		.flex_none()
		.items_baseline()
		.gap(px(22.))
		.child(page_title(PAGE, "title", "Ask", narrow, cx))
		.child(div().flex_1().min_w_0().flex().child(Words::new(model.line.clone(), Role::Ui, tokens.text.two).italic().named(PAGE, "line").cut()))
		.test_support()
		.into_any_element()
}

/// The sheet that holds a new chat or the open chat, beside the Chats card.
/// A chat sheet's padding at its sides, top and foot, shared by Ask's chat and the lesson's sheets.
pub(crate) const SHEET_SIDE: f32 = 32.;
pub(crate) const SHEET_TOP: f32 = 8.;
pub(crate) const SHEET_FOOT: f32 = 24.;

fn room_sheet(content: AnyElement, cx: &App) -> AnyElement {
	sheet(None, cx)
		.id(reg_fills("ask:room", "holds the Ask chat beside the Chats card, top to bottom"))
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

/// Centered NewChat view: `SetupFoot` + `WritingRow` + `TryAsking` ("All ideas" columns). In a room
/// too short for all of it, the ideas scroll under the title and the writing row.
fn new_chat_column(model: &AskModel, two_col_ideas: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let setup = setup_foot(model, window, cx);
	let glide = row_glide(GLIDE, true, window, cx);
	let box_el = div()
		.w_full()
		.on_children_prepainted(measure_from(&glide))
		.child(writing_row(model, space_key(model, window, cx), window, cx));
	let ideas = try_asking(model, two_col_ideas, window, cx);
	let title = Words::new("What do you want to ask?", Role::Display, cx.look().tokens.text.one).named(PAGE, "new-chat-title");

	// The ideas alone scroll, so the title and the writing row stay in sight in a short window.
	let ideas = div().id(ideas_scroll()).w_full().min_h(px(IDEAS_LEAST)).overflow_y_scroll().child(ideas).test_support();

	// Auto margins centre the group and, unlike a centred column, never push its top out of reach.
	let group = v_flex()
		.w_full()
		.max_w(px(THREAD_MAX_W))
		.max_h_full()
		.mx_auto()
		.my_auto()
		.gap(px(16.))
		.children(setup.map(|setup| div().flex_none().child(setup)))
		.child(div().flex_none().child(title))
		.child(box_el.flex_none())
		.child(div().pt(px(14.)).min_h_0().flex().flex_col().child(ideas));

	let padded = v_flex().w_full().h_full().pt(px(20.)).pb(px(20.) + corner_room::height(cx)).child(group);

	// In a room too short for the title, the writing row and a band of ideas, all of it scrolls.
	let scroll = div()
		.id(reg_fills("scroll:ask:new", "scrolls a new Ask chat too tall for its room"))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.child(padded)
		.test_support();

	v_flex().flex_1().min_w_0().min_h_0().h_full().child(scroll).into_any_element()
}

/// The region that scrolls a new chat's ideas under its writing row.
pub(crate) fn ideas_scroll() -> ElementId {
	reg_fills("scroll:ask:ideas", "scrolls the starter ideas under the new Ask chat")
}

/// The space a new chat is about, picked from the open spaces; none while no space is open.
fn space_key(model: &AskModel, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if model.open.is_empty() {
		return None;
	}
	let ask = model.ask.clone();
	let chosen = model.space.as_ref().map(|space| (space.name.clone(), space.color_index));
	Some(space_pick(PAGE, chosen, &model.open, true, move |space, _, cx| ask.update(cx, |page, cx| page.choose_space(space, cx)), window, cx))
}

/// Active Ask chat column: optional narrow `< Chats` back key, scrollable thread aligned with the
/// Chats card top, and pinned writing row aligned with the Chats card foot.
fn chat_column(model: &AskModel, narrow: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let back_row = narrow.then(|| {
		let tokens = &cx.look().tokens;
		h_flex().w_full().flex_none().pb(px(8.)).child(
			Key::new(ctl(PAGE, "back-chats"), KeyKind::Flat)
				.h(tokens.size.small_key)
				.pl(px(0.))
				.pr(px(8.))
				.gap(px(4.))
				.child(PixelIcon::new(PixelGlyph::Chevron).rotate(180).color(tokens.text.two))
				.child(Words::new("Chats", Role::Key, tokens.text.two).named(PAGE, "back-chats"))
				.on_click(go_to(&model.frame, Place::Ask(None), window)),
		)
	});

	let messages: Vec<AnyElement> = model
		.thread
		.iter()
		.enumerate()
		.map(|(at, item)| match item {
			AskThreadItem::You { text, files } => learner_plate(text, files, at, window, cx),
			AskThreadItem::Teacher { text } => div()
				.id(reg(&format!("ask:teacher-{at}")))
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
				.when(!askable, |k| k.opacity(0.45))
				.child(Words::new(SKIP_LINE, Role::Key, tokens.text.one).named(PAGE, "skip-date"))
				.on_click(move |_, _, cx| {
					if askable {
						ask.update(cx, |page, cx| page.skip_date_question(cx));
					}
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
		.id(reg_fills("scroll:ask:thread", "scrolls the Ask chat thread"))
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

/// Learner message `.lh-sheet` plate aligned to the right edge (`<= 82%` of the column).
fn learner_plate(text: &gpui_kit::SharedString, files: &[LearnerFile], at: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let files_row = message_files(PAGE, at, files, window, cx);
	let tokens = &cx.look().tokens;
	let plate = sheet(None, cx)
		.id(reg(&format!("ask:you-{at}")))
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
