//! Quiet's Mock Exam head and page composition: deadline breadcrumb and live countdown clock in
//! the head, and Waiting / Running / Paused / Grading / Results layouts in the page area.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, TestSupportExt as _, Window, div, px};
use gs_core::mocks::mock::MockState;

use crate::kit::corner_room;
use super::sparse;
use crate::derive::mock::clock_text;
use crate::frame::{Frame, go_to};
use crate::kit::ctl;
use crate::kit::error_line::error_line;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::mock::results::mock_results;
use crate::kit::mock::run::{mock_paused, mock_run};
use crate::kit::mock::waiting::mock_waiting;
use crate::kit::placeholder::block;
use crate::kit::{reg, reg_fills};
use crate::kit::words::{Role, TipPlace, Words};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::mock::MockPage;
use crate::records::Read;

/// Mock exam Top Bar crumb: optional `<deadline> › ` link plus `Mock N` on the active space block.
pub(super) fn mock_bar_crumb(
	frame: &Entity<Frame>,
	page: &Entity<MockPage>,
	(ink, bg): (Hsla, Hsla),
	narrow: bool,
	window: &Window,
	cx: &App,
) -> AnyElement {
	let (back_place, deadline_name, mock_n) = {
		let state = page.read(cx);
		let ready = state.view.ready();
		(state.back_place(), ready.and_then(|v| v.deadline_name.clone()), ready.map(|v| v.mock.n))
	};
	let word_h = cx.look().tokens.size.bar_word_h();
	let crumb = deadline_name.map(|name| {
		let label = Words::new(name.clone(), Role::Ui, ink).fixed().named("head", "mock-deadline").cut().publish_cut();
		let link = Key::new(ctl("head", "mock-deadline"), KeyKind::Bar)
			.on_lit(ink, bg)
			.flex_shrink(1.)
			.min_w_0()
			.max_w(px(if narrow { 110. } else { 180. }))
			.h(word_h)
			.px(px(8.))
			.corner(px(0.))
			.aria_label(name.clone())
			.cut_tip(name, "head:mock-deadline", TipPlace::BelowBarAuto)
			.child(label)
			.on_click(go_to(frame, back_place, window));
		h_flex()
			.min_w_0()
			.flex_shrink(1.)
			.items_center()
			.gap(px(6.))
			.child(link)
			.child(Words::new("›", Role::Ui, ink).fixed().named("head", "mock-slash"))
	});
	let title_text = match mock_n {
		Some(n) => format!("Mock {n}"),
		None => "Mock".to_owned(),
	};
	let title = Words::new(title_text, Role::Ui, ink).fixed().named("head", "where").medium().cut().in_bar();
	h_flex().min_w_0().items_center().gap(px(6.)).children(crumb).child(div().min_w_0().pl(px(8.)).child(title)).into_any_element()
}

/// Mock exam Top Bar actions: live `<MM:SS> left` clock (when timed), flat bar `Pause`/`Resume`,
/// and flat bar `End mock` while running or paused.
pub(super) fn mock_bar_actions(page: &Entity<MockPage>, cx: &App) -> Option<AnyElement> {
	let (clock_left, state, timed, busy) = {
		let s = page.read(cx);
		let ready = s.view.ready();
		(s.clock_left, ready.map(|v| v.mock.state), ready.is_some_and(|v| v.mock.format_minutes.is_some()), s.action_busy)
	};
	let is_running = state == Some(MockState::Running);
	let is_paused = state == Some(MockState::Paused);
	if clock_left.is_none() && !is_running && !is_paused {
		return None;
	}
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let word_h = tokens.size.bar_word_h();

	let clock_el = clock_left.map(|secs| {
		let color = if is_running && secs < 300 { bar.soon } else { bar.ink };
		div()
			.flex_none()
			.h(word_h)
			.px(px(10.))
			.flex()
			.items_center()
			.child(Words::new(format!("{} left", clock_text(secs)), Role::Count, color).fixed().named("head", "mock-clock"))
	});

	let pause_el = (timed && (is_running || is_paused)).then(|| {
		let pause_page = page.clone();
		let thing = if is_paused { "resume-bar" } else { "pause" };
		let label = if is_paused { "Resume" } else { "Pause" };
		let mut key = Key::new(ctl("mock", thing), KeyKind::Bar)
			.h(word_h)
			.px(px(10.))
			.corner(px(0.))
			.child(Words::new(label, Role::Ui, bar.ink).fixed().named("mock", thing));
		if busy {
			key = key.disabled(true);
		} else {
			key = key.on_click(move |_, _, cx| pause_page.update(cx, MockPage::toggle_pause));
		}
		key
	});

	let end_el = (is_running || is_paused).then(|| {
		let end_page = page.clone();
		let mut key = Key::new(ctl("mock", "end"), KeyKind::Bar)
			.h(word_h)
			.px(px(10.))
			.corner(px(0.))
			.child(Words::new("End mock", Role::Ui, bar.ink).fixed().named("mock", "end"));
		if busy {
			key = key.disabled(true);
		} else {
			key = key.on_click(move |_, window, cx| end_page.update(cx, |m, cx| m.open_end_confirm(window, cx)));
		}
		key
	});

	Some(h_flex().flex_none().items_center().children(clock_el).children(pause_el).children(end_el).into_any_element())
}

/// Composes the Mock Exam page for `room`.
pub(crate) fn mock(page: &Entity<MockPage>, frame: &Entity<Frame>, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	page.update(cx, |state, cx| state.apply_pending_inputs(window, cx));
	let (teacher, lesson_start, spaces) = {
		let f = frame.read(cx);
		let data = f.feed().read(cx).data();
		(data.teacher_name(), f.lesson_start_state().clone(), data.spaces.clone())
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
			let err = error_line("mock", "load", "This mock couldn't load.", move |_, cx| retry_page.update(cx, MockPage::reload), window, cx);
			sparse(v_flex().size_full().items_center().px(side), err, px(24.), cx)
				.id(reg_fills(&format!("mock:{}", room.width.name()), "load error fills the mock page"))
				.test_support()
				.into_any_element()
		}
		Read::Ready(ready) => {
			let space_color = spaces.ready().and_then(|list| list.iter().find(|s| s.id == ready.space_id)).map(|s| s.color_index);
			match ready.mock.state {
				MockState::Writing | MockState::Ready | MockState::Grading => centered_scroll(page, room, mock_waiting(page, &ready, &teacher, space_color, cx), cx),
				MockState::Paused => centered_scroll(page, room, mock_paused(page, &ready, space_color, cx), cx),
				MockState::Running => mock_run(page, &ready, &teacher, space_color, room, window, cx),
				MockState::Graded => mock_results(page, &ready, (&teacher, space_color), &lesson_start, room, window, cx),
			}
		}
	}
}

fn centered_scroll(page: &Entity<MockPage>, room: Room, card: AnyElement, cx: &App) -> AnyElement {
	let side = cx.look().tokens.space.page_side.at(room.width);
	let scroll = page.read(cx).page_scroll.clone();
	// The room goes inside the column's least height, so a short card does not scroll.
	let col = sparse(v_flex().w_full().min_h(room.size.height).items_center().px(side).pb(corner_room::height(cx)), card, px(28.), cx);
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
