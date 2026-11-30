//! Quiet's Mock Exam head and page composition: deadline breadcrumb and live countdown clock in
//! the head, and Waiting / Running / Paused / Grading / Results layouts in the page area.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px, relative};
use gs_core::mocks::mock::MockState;

use super::sparse;
use crate::derive::mock::clock_text;
use crate::frame::{Frame, go_to};
use crate::kit::ctl;
use crate::kit::error_line::error_line;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::mock::results::mock_results;
use crate::kit::mock::run::{mock_paused, mock_run};
use crate::kit::mock::waiting::mock_waiting;
use crate::kit::placeholder::block;
use crate::kit::{reg, reg_fills};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::pages::mock::MockPage;
use crate::records::Read;
use crate::records::spaces::Space;

/// Mock exam head: space square + deadline link, slash, "Mock N", and the live countdown clock
/// when a timed mock is running or paused.
pub(super) fn mock_head(
	frame: &Entity<Frame>,
	space: Option<&Space>,
	page: &Entity<MockPage>,
	width: Width,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (back_place, deadline_name, mock_n, clock_left, is_running) = {
		let state = page.read(cx);
		let ready = state.view.ready();
		(
			state.back_place(),
			ready.and_then(|v| v.deadline_name.clone()),
			ready.map(|v| v.mock.n),
			state.clock_left,
			ready.is_some_and(|v| v.mock.state == MockState::Running),
		)
	};
	let tokens = &cx.look().tokens;
	let narrow = width == Width::Narrow;
	let crumb = deadline_name.map(|name| {
		let sq = space.map(|s| square(s.color_index, cx));
		let label = Words::new(name, Role::Body, tokens.text.two).named("head", "mock-deadline").cut();
		let link = Key::new(ctl("head", "mock-deadline"), KeyKind::Flat)
			.flex_shrink(1.)
			.min_w_0()
			.h(tokens.size.bar_key)
			.px(px(6.))
			.gap(px(8.))
			.children(sq)
			.child(label)
			.on_click(go_to(frame, back_place, window));
		h_flex()
			.min_w_0()
			.max_w(relative(if narrow { 0.42 } else { 0.48 }))
			.flex_shrink(1.)
			.gap(px(4.))
			.child(link)
			.child(Words::new("/", Role::Body, tokens.text.four).named("head", "mock-slash"))
	});
	let title_text = match mock_n {
		Some(n) => format!("Mock {n}"),
		None => "Mock".to_owned(),
	};
	let title = Words::new(title_text, Role::Body, tokens.text.one).named("head", "where").medium().cut();
	let clock_el = clock_left.map(|secs| {
		let color = if is_running && secs < 300 { tokens.status.soon } else { tokens.text.two };
		Words::new(format!("{} left", clock_text(secs)), Role::Code, color).named("head", "mock-clock")
	});
	h_flex()
		.flex_1()
		.min_w_0()
		.items_center()
		.gap(px(6.))
		.children(crumb)
		.child(div().min_w_0().child(title))
		.child(div().flex_1())
		.children(clock_el)
		.into_any_element()
}

/// Composes the Mock Exam page for `room`.
pub(crate) fn mock(page: &Entity<MockPage>, frame: &Entity<Frame>, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	page.update(cx, |state, cx| state.apply_pending_inputs(window, cx));
	let (teacher, lesson_start) = {
		let f = frame.read(cx);
		(f.feed().read(cx).data().teacher_name(), f.lesson_start_state().clone())
	};
	let view = page.read(cx).view.clone();
	match view {
		Read::Waiting { .. } => {
			let side = cx.look().tokens.space.page_side.at(room.width);
			let blocks = v_flex()
				.id(reg("mock:waiting-blocks"))
				.w_full()
				.max_w(px(520.))
				.gap(px(14.))
				.child(block(px(220.), px(24.), cx))
				.child(block(px(360.), px(16.), cx))
				.child(block(px(160.), px(36.), cx))
				.test_support();
			sparse(v_flex().size_full().items_center().px(side), blocks, px(24.), cx)
				.id(reg_fills(&format!("mock:{}", room.width.name()), "waiting placeholders fill the mock page"))
				.test_support()
				.into_any_element()
		}
		Read::Failed(_) => {
			let side = cx.look().tokens.space.page_side.at(room.width);
			let retry_page = page.clone();
			let err = error_line("mock", "load", "This mock couldn't load.", move |_, cx| retry_page.update(cx, MockPage::reload), cx);
			sparse(v_flex().size_full().items_center().px(side), err, px(24.), cx)
				.id(reg_fills(&format!("mock:{}", room.width.name()), "load error fills the mock page"))
				.test_support()
				.into_any_element()
		}
		Read::Ready(ready) => match ready.mock.state {
			MockState::Writing | MockState::Ready | MockState::Grading => centered_scroll(page, room, mock_waiting(page, &ready, &teacher, cx), cx),
			MockState::Paused => centered_scroll(page, room, mock_paused(page, &ready, cx), cx),
			MockState::Running => mock_run(page, &ready, &teacher, room, window, cx),
			MockState::Graded => mock_results(page, &ready, &teacher, &lesson_start, room, window, cx),
		},
	}
}

fn centered_scroll(page: &Entity<MockPage>, room: Room, card: AnyElement, cx: &App) -> AnyElement {
	let side = cx.look().tokens.space.page_side.at(room.width);
	let scroll = page.read(cx).page_scroll.clone();
	let col = sparse(v_flex().w_full().min_h(room.size.height).items_center().px(side), card, px(28.), cx);
	div()
		.id(reg(&format!("scroll:mock:{}", room.width.name())))
		.size_full()
		.min_h_0()
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.child(col)
		.test_support()
		.into_any_element()
}
