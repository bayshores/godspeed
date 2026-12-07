//! Quick Talk chat page (`Place::Study(id)`): single centered `760 px` reading column inside
//! one full-window elevated sheet (matching Lesson's single-column rhythm) with scrollable thread,
//! live desk steps/approvals, and pinned `WritingRow` at the foot.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px, relative};

use super::ask_setup::setup_foot;
use crate::derive::learner_files::LearnerFile;
use crate::derive::talk::SKIP_LINE;
use crate::kit::ask::PAGE;
use crate::kit::ask::approval::desk_block;
use crate::kit::ask::writing::writing_row;
use crate::kit::corner_room;
use crate::kit::ideas_card::ideas_card;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::message_files::message_files;
use crate::kit::scroll_edges::{EndRoom, SCROLL_GUTTER, with_edge_fades_past};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::ask::{AskModel, AskThreadItem};

const THREAD_MAX_W: f32 = 760.;
const THREAD_TOP: f32 = 20.;
const THREAD_FOOT: f32 = 16.;

/// A chat sheet's padding at its sides, top and foot, shared by quick chats and lessons.
pub(crate) const SHEET_SIDE: f32 = 32.;
pub(crate) const SHEET_TOP: f32 = 8.;
pub(crate) const SHEET_FOOT: f32 = 24.;

/// Renders an open quick Talk chat (`Place::Study(id)`) in one centered column.
pub(crate) fn ask(model: &AskModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let side_pad = tokens.space.page_side.at(room.width);
	let space_color = model.space.as_ref().map(|s| s.color_index);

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
			Key::new(ctl(PAGE, "skip-date"), KeyKind::OnRaised)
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
		.id(reg_fills("scroll:study:thread", "scrolls the quick chat thread"))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.track_scroll(&model.thread_scroll)
		.child(thread_inner)
		.child(corner_room::foot(cx))
		.test_support();
	let end_room = EndRoom { top: px(THREAD_TOP), bottom: px(THREAD_FOOT) + corner_room::height(cx) };
	let thread_area = with_edge_fades_past(scroll, &model.thread_scroll, surface, end_room).flex_1().mr(px(-SCROLL_GUTTER));

	let setup = setup_foot(model, window, cx);
	let ask_send = model.ask.clone();
	let on_idea = Rc::new(move |text: SharedString, _window: &mut Window, cx: &mut App| {
		ask_send.update(cx, |page, cx| page.send_line(text, cx));
	});
	let ideas_trigger = ideas_card(PAGE, model.all_ideas.clone(), on_idea, window, cx);
	let box_el = writing_row(model, Some(ideas_trigger), window, cx);
	let foot = v_flex()
		.w_full()
		.max_w(px(THREAD_MAX_W))
		.mx_auto()
		.flex_none()
		.pt(px(10.))
		.gap(px(10.))
		.children(setup)
		.child(box_el);

	let column = v_flex().flex_1().min_w_0().min_h_0().h_full().child(thread_area).child(foot);
	let card = sheet(space_color, cx)
		.id(reg_fills("study:room", "holds the quick chat column top to bottom"))
		.flex_1()
		.min_w_0()
		.min_h_0()
		.h_full()
		.flex()
		.flex_col()
		.px(px(SHEET_SIDE))
		.pt(px(SHEET_TOP))
		.pb(px(SHEET_FOOT))
		.child(column)
		.test_support();

	div()
		.id(reg_fills(&format!("study:{}", room.width.name()), "pins the quick chat writing row at the foot"))
		.size_full()
		.px(side_pad)
		.pt(px(16.))
		.pb(px(18.))
		.flex()
		.flex_col()
		.child(card)
		.test_support()
		.into_any_element()
}

/// Learner message bubble aligned to the right edge (`<= 82%` of the column), using a distinct
/// elevated tonal fill against `surface.sheet` on both dark and Paper light themes.
fn learner_plate(text: &SharedString, files: &[LearnerFile], at: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let files_row = message_files(PAGE, at, files, window, cx);
	let tokens = &cx.look().tokens;
	let plate = div()
		.id(reg(&format!("study:you-{at}")))
		.max_w(relative(0.82))
		.rounded(tokens.radius.raised)
		.bg(tokens.user_bubble_fill())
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
