//! Quiet's Mock Exam head and page composition: deadline breadcrumb and live countdown clock in
//! the head, and Waiting / Running / Paused / Grading / Results layouts in the page area.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, TestSupportExt as _, Window, div, px};
use gs_core::mocks::mock::MockState;

use crate::kit::corner_room;
use super::sparse;
use super::top_bar::between_looks;
use crate::derive::mock::clock_text;
use crate::frame::{Frame, go_to};
use crate::kit::{bar_tile, ctl};
use crate::kit::error_line::error_line;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::mock::results::mock_results;
use crate::kit::mock::run::{mock_paused, mock_run};
use crate::kit::mock::waiting::mock_waiting;
use crate::kit::placeholder::block;
use crate::kit::{reg, reg_fills};
use crate::kit::words::{Role, TipPlace, Words, bar_width_of};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::mock::MockPage;
use crate::records::Read;

/// The room a mock's crumb parts that cannot shrink take: all but the link, which gives way first.
pub(super) fn mock_bar_crumb_fixed(page: &Entity<MockPage>, window: &Window, cx: &App) -> f32 {
	let (has_deadline, mock_n) = {
		let state = page.read(cx);
		let ready = state.view.ready();
		(ready.and_then(|v| v.deadline_name.as_ref()).is_some(), ready.map(|v| v.mock.n))
	};
	let link_parts = if has_deadline { 2. * 6. + f32::from(bar_width_of("›", Role::Ui, false, window, cx)) } else { 0. };
	let title_text = match mock_n {
		Some(n) => format!("Mock {n}"),
		None => "Mock".to_owned(),
	};
	link_parts + 8. + f32::from(bar_width_of(&title_text, Role::Ui, true, window, cx)).ceil()
}

/// Mock exam Top Bar crumb: optional `<deadline> › ` link plus `Mock N` on the active space block.
pub(super) fn mock_bar_crumb(
	frame: &Entity<Frame>,
	page: &Entity<MockPage>,
	ink: Hsla,
	wide: f32,
	window: &Window,
	cx: &App,
) -> AnyElement {
	let (back_place, deadline_name, mock_n) = {
		let state = page.read(cx);
		let ready = state.view.ready();
		(state.back_place(), ready.and_then(|v| v.deadline_name.clone()), ready.map(|v| v.mock.n))
	};
	let word_h = cx.look().tokens.size.bar_tile_h();
	let crumb = deadline_name.map(|name| {
		let label = Words::new(name.clone(), Role::Ui, ink).fixed().named("head", "mock-deadline").cut().publish_cut();
		let link = Key::new(ctl("head", "mock-deadline"), KeyKind::Bar)
			.flex_shrink(1.)
			.min_w_0()
			.max_w(px(between_looks(110., 180., wide)))
			.h(word_h)
			.px(px(8.))
			.corner(cx.look().tokens.radius.key)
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
	let title = Words::new(title_text, Role::Ui, ink).fixed().named("head", "where").medium().in_bar();
	h_flex().min_w_0().items_center().gap(px(6.)).children(crumb).child(div().flex_none().pl(px(8.)).child(title)).into_any_element()
}

/// Mock exam Top Bar actions: live `<MM:SS> left` clock (when timed), and the `Pause`/`Resume` and
/// `End mock` tiles while running or paused.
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
	let word_h = tokens.size.bar_tile_h();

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
		let mut key = bar_tile::words("mock", thing, label, cx);
		if busy {
			key = key.disabled(true);
		} else {
			key = key.on_click(move |_, _, cx| pause_page.update(cx, MockPage::toggle_pause));
		}
		key
	});

	let end_el = (is_running || is_paused).then(|| {
		let end_page = page.clone();
		let mut key = bar_tile::words("mock", "end", "End mock", cx);
		if busy {
			key = key.disabled(true);
		} else {
			key = key.on_click(move |_, window, cx| end_page.update(cx, |m, cx| m.open_end_confirm(window, cx)));
		}
		key
	});

	Some(h_flex().flex_none().items_center().gap(px(bar_tile::GAP)).children(clock_el).children(pause_el).children(end_el).into_any_element())
}

/// Composes the Mock Exam page for `room`.
pub(crate) fn mock(page: &Entity<MockPage>, frame: &Entity<Frame>, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	page.update(cx, |state, cx| state.apply_pending_inputs(window, cx));
	let (teacher, lesson_start) = {
		let f = frame.read(cx);
		let data = f.feed().read(cx).data();
		(data.teacher_name(), f.lesson_start_state().clone())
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
			match ready.mock.state {
				MockState::Writing | MockState::Ready | MockState::Grading => centered_scroll(page, room, mock_waiting(page, &ready, &teacher, cx), cx),
				MockState::Paused => centered_scroll(page, room, mock_paused(page, &ready, cx), cx),
				MockState::Running => mock_run(page, &ready, &teacher, room, window, cx),
				MockState::Graded => mock_results(page, &ready, &teacher, &lesson_start, room, window, cx),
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
