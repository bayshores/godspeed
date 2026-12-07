//! Home middle sheet (`668 pt` reading measure): plain elevated sheet (no `2 px` bottom accent)
//! centering the single-chat `40 pt` `Resume Strip`
//! directly above the `Ask anything` composer. Narrow (`< 960 pt`) Home appends compact access to
//! recent chats below the composer.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::{PAGE, space_dot};
use crate::frame::{Frame, go_to};
use crate::kit::ask::quick_check::quick_check_card;
use crate::kit::corner_room;
use crate::kit::keys::KeyKind;
use crate::kit::one_window::chats_rail::{all_chats_key, chat_row};
use crate::kit::one_window::files_column::KeyCallback;
use crate::kit::one_window::middle_sheet::{MIDDLE_MAX_W, continue_action_key, one_window_composer};
use crate::kit::pixel;
use crate::kit::scroll_edges::{EndRoom, with_edge_fades_past};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::home::{HomeForm, HomeModel, HomeResume};

/// Renders Home's elevated middle sheet centering `Resume Strip` and `Ask anything`.
pub(super) fn home_middle_sheet(model: &HomeModel, two_col: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let welcome = (model.form == HomeForm::NewLearner).then(|| {
		let ink = cx.look().tokens.text.two;
		Words::new("Ask anything, or add a course folder with + above.", Role::Section, ink)
			.named(PAGE, "new-welcome")
			.wraps()
	});

	let quiet_continue = model.ask_model.can_send || model.ask_model.quick_check_open;
	let resume_el = model
		.resume
		.as_ref()
		.map(|resume| resume_strip(resume, quiet_continue, &model.frame, window, cx));
	let quick_card = quick_check_card(&model.ask_model, cx);
	let composer = one_window_composer(PAGE, &model.ask_model, !model.ask_model.all_ideas.is_empty(), window, cx);
	let narrow_chats = (!two_col && !model.chats.is_empty()).then(|| narrow_chats_section(model, cx));

	let group = v_flex()
		.w_full()
		.max_w(px(MIDDLE_MAX_W))
		.gap(if two_col { px(14.) } else { px(10.) })
		.children(welcome)
		.children(resume_el)
		.children(quick_card)
		.child(composer)
		.children(narrow_chats);

	let base = sheet(None, cx)
		.id(reg_fills("home:sheet", "centers Home chat composer to the foot"))
		.w_full()
		.flex()
		.flex_col()
		.overflow_hidden()
		.test_support();

	if two_col {
		let corner_h = corner_room::height(cx);
		let sheet_bg = cx.look().tokens.surface.sheet;
		let inner = v_flex()
			.w_full()
			.min_h_full()
			.items_center()
			.justify_center()
			.px(px(24.))
			.pt(px(24.))
			.pb(px(36.) + corner_h)
			.child(group);
		let scroller = div()
			.id(reg("scroll:ow-home-middle"))
			.flex_1()
			.min_h_0()
			.w_full()
			.overflow_y_scroll()
			.track_scroll(&model.middle_scroll)
			.child(inner)
			.test_support();
		let body = with_edge_fades_past(scroller, &model.middle_scroll, sheet_bg, EndRoom { top: px(0.), bottom: corner_h })
			.flex_1()
			.min_h_0();
		base.h_full().child(body).into_any_element()
	} else {
		let inner = v_flex().w_full().items_center().px(px(16.)).py(px(12.)).child(group);
		base.child(inner).into_any_element()
	}
}

/// Single-chat `40 pt` `Resume Strip` rendered directly above `Ask anything` when an unfinished
/// planned chat exists. `Continue` quiets smoothly in `110 ms` as soon as `can_send` or inline
/// `Quick check` is active.
fn resume_strip(resume: &HomeResume, quiet: bool, frame: &Entity<Frame>, window: &mut Window, cx: &mut App) -> AnyElement {
	let continue_btn = continue_action_key((PAGE, "continue", "Continue"), resume.space_color, quiet, true, window, cx)
		.on_click(go_to(frame, Place::SavedLesson(resume.chat_id.clone()), window));
	let tokens = &cx.look().tokens;
	let next_el = resume.next_step.as_ref().map(|step| {
		div()
			.min_w_0()
			.flex_shrink(2.)
			.flex()
			.child(Words::new(format!("Next: {step}"), Role::Ui, tokens.text.two).named(PAGE, "continue-next").cut())
	});

	let left = h_flex()
		.flex_1()
		.min_w_0()
		.items_center()
		.gap(px(10.))
		.child(space_dot(resume.space_color, cx))
		.child(
			div()
				.min_w_0()
				.flex_shrink(1.)
				.flex()
				.child(Words::new(resume.title.clone(), Role::Ui, tokens.text.one).named(PAGE, "continue-title").cut()),
		)
		.children(next_el);

	h_flex()
		.id(reg("home:resume-strip"))
		.relative()
		.w_full()
		.min_h(px(40.))
		.px(px(12.))
		.py(px(5.))
		.gap(px(12.))
		.items_center()
		.justify_between()
		.child(pixel::notched_backdrop(tokens.surface.well, None))
		.child(left)
		.child(continue_btn)
		.test_support()
		.into_any_element()
}

/// Compact recent chats list appended below the composer only on narrow (`< 960 pt`) Home overview
/// where the left column is not mounted inline.
fn narrow_chats_section(model: &HomeModel, cx: &mut App) -> AnyElement {
	let frame = model.frame.clone();
	let on_open: KeyCallback = Rc::new(move |chat_id: SharedString, _: &mut Window, cx: &mut App| frame.update(cx, |f, cx| f.go(Place::SavedLesson(chat_id), cx)));
	let spot = cx.look().tokens.text.two;
	let rows: Vec<AnyElement> = model.chats.iter().map(|row| chat_row(PAGE, row, false, spot, &on_open, cx)).collect();
	let page = model.page.clone();
	let on_toggle = Rc::new(move |_: &mut Window, cx: &mut App| {
		page.update(cx, |p, cx| {
			p.earlier.toggle(cx);
			cx.notify();
		});
	});
	let shows_toggle = model.total_chats > model.chats.len() || model.earlier_expanded;
	let toggle = shows_toggle.then(|| all_chats_key(PAGE, (model.total_chats, model.earlier_expanded), KeyKind::OnRaised, on_toggle, cx));
	let tokens = &cx.look().tokens;
	let head = h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(Words::new("Chats", Role::Body, tokens.text.two).named(PAGE, "narrow-chats-head"))
		.children(toggle);

	v_flex()
		.id(reg("home:narrow-chats"))
		.w_full()
		.pt(px(2.))
		.gap(px(4.))
		.child(head)
		.child(v_flex().w_full().gap(px(2.)).children(rows))
		.test_support()
		.into_any_element()
}
