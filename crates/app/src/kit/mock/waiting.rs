//! Mock waiting states (`Writing`, `Ready`, `Grading`): Quiet centered cards with a spinner while
//! the teacher writes or grades, "Start the mock" when ready, and "Try again" / "Remove this mock"
//! when writing or grading stopped with an error.

use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Sizable as _, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, div, px};
use gs_core::mocks::mock::MockState;

use super::run::space_action_key;
use crate::derive::mock::{ended_by_time, format_line};
use crate::kit::ctl;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::reg;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::mock::MockPage;
use crate::records::mock::MockViewRecord;

/// Draws `Writing`, `Ready`, or `Grading` inside a centered `.lh-sheet` card.
pub(crate) fn mock_waiting(page: &Entity<MockPage>, view: &MockViewRecord, teacher: &str, space_color: Option<usize>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let mock = &view.mock;
	let (busy, action_error, confirm_remove) = {
		let state = page.read(cx);
		(state.action_busy, state.action_error.clone(), state.confirm_remove)
	};
	let card_body = match mock.state {
		MockState::Ready => ready_body(page, view, teacher, space_color, busy, confirm_remove, cx),
		MockState::Writing => working_or_failed_body(page, view, teacher, space_color, true, busy, confirm_remove, cx),
		MockState::Grading => working_or_failed_body(page, view, teacher, space_color, false, busy, confirm_remove, cx),
		_ => Vec::new(),
	};
	let err = action_error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named("mock", "waiting-error").wraps());
	sheet(space_color, cx)
		.id(reg("mock:waiting"))
		.w_full()
		.max_w(px(540.))
		.flex()
		.flex_col()
		.p(px(28.))
		.gap(px(14.))
		.children(card_body)
		.children(err)
		.test_support()
		.into_any_element()
}

fn ready_body(page: &Entity<MockPage>, view: &MockViewRecord, teacher: &str, space_color: Option<usize>, busy: bool, confirm_remove: bool, cx: &App) -> Vec<AnyElement> {
	let tokens = &cx.look().tokens;
	let mock = &view.mock;
	let title = Words::new(format!("Mock {} is ready", mock.n), Role::Display, tokens.text.one).named("mock", "ready-title").wraps();
	let format = Words::new(format_line(mock.questions.len(), mock.format_minutes), Role::Body, tokens.text.two).named("mock", "ready-format").wraps();
	let rule_text = if mock.format_minutes.is_some() {
		format!("You can pause while it runs. {teacher} stays quiet until it ends.")
	} else {
		format!("No time limit. {teacher} stays quiet until it ends.")
	};
	let rule = Words::new(rule_text, Role::Body, tokens.text.two).named("mock", "ready-rule").wraps();
	let from_about = mock.from_about.then(|| {
		Words::new("Written from what this deadline is like, without study notes.", Role::Ui, tokens.text.three)
			.named("mock", "from-about")
			.wraps()
			.into_any_element()
	});
	let start_page = page.clone();
	let mut start_key = space_action_key("start", if busy { "Starting..." } else { "Start the mock" }, space_color, false, cx);
	if busy {
		start_key = start_key.disabled(true);
	} else {
		start_key = start_key.on_click(move |_, _, cx| start_page.update(cx, MockPage::start_mock));
	}
	let actions = h_flex().w_full().flex_wrap().items_center().gap(px(10.)).pt(px(6.)).child(start_key).child(remove_controls(page, busy, confirm_remove, cx));
	let mut out = vec![title.into_any_element(), format.into_any_element()];
	out.extend(from_about);
	out.push(rule.into_any_element());
	out.push(actions.into_any_element());
	out
}

#[expect(clippy::too_many_arguments, reason = "renders working or failed mock waiting card")]
fn working_or_failed_body(
	page: &Entity<MockPage>,
	view: &MockViewRecord,
	teacher: &str,
	space_color: Option<usize>,
	writing: bool,
	busy: bool,
	confirm_remove: bool,
	cx: &App,
) -> Vec<AnyElement> {
	let tokens = &cx.look().tokens;
	let mock = &view.mock;
	if view.working {
		let mut out = Vec::new();
		if !writing && ended_by_time(mock.started_at_ms, mock.ended_at_ms, mock.format_minutes, mock.paused_ms) {
			out.push(Words::new("The time is up.", Role::Body, tokens.status.soon).named("mock", "time-up").wraps().into_any_element());
		}
		let spin = (!cx.reduce_motion()).then(|| Spinner::new().color(tokens.text.one).with_size(px(16.)).into_any_element());
		let heading_text = if writing { format!("{teacher} is writing Mock {}", mock.n) } else { format!("{teacher} is grading Mock {}", mock.n) };
		let head = h_flex()
			.w_full()
			.items_center()
			.gap(px(10.))
			.children(spin)
			.child(div().flex_1().min_w_0().child(Words::new(heading_text, Role::Title, tokens.text.one).named("mock", "working-title").wraps()));
		out.push(head.into_any_element());
		if writing {
			out.push(Words::new(format_line(mock.format_questions, mock.format_minutes), Role::Body, tokens.text.two).named("mock", "working-format").wraps().into_any_element());
		}
		let note = if writing {
			"The questions will appear here as soon as they're ready."
		} else {
			"Results will appear here as soon as grading finishes."
		};
		out.push(Words::new(note, Role::Ui, tokens.text.three).named("mock", "working-note").wraps().into_any_element());
		return out;
	}
	let heading_text = if writing { format!("Mock {} wasn't finished", mock.n) } else { format!("Mock {} wasn't graded", mock.n) };
	let mut out = vec![Words::new(heading_text, Role::Title, tokens.text.one).named("mock", "failed-title").wraps().into_any_element()];
	if let Some(error) = &view.error {
		out.push(Words::new(error.clone(), Role::Body, tokens.status.wrong).named("mock", "server-error").wraps().into_any_element());
	}
	let retry_page = page.clone();
	let mut retry_key = space_action_key("retry", if busy { "Retrying..." } else { "Try again" }, space_color, false, cx);
	if busy {
		retry_key = retry_key.disabled(true);
	} else {
		retry_key = retry_key.on_click(move |_, _, cx| retry_page.update(cx, MockPage::retry_mock));
	}
	let actions = h_flex().w_full().flex_wrap().items_center().gap(px(10.)).pt(px(4.)).child(retry_key).child(remove_controls(page, busy, confirm_remove, cx));
	out.push(actions.into_any_element());
	out
}

fn remove_controls(page: &Entity<MockPage>, busy: bool, confirm: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	if confirm {
		let yes_page = page.clone();
		let keep_page = page.clone();
		let mut yes = keys::danger("mock", "remove-yes", "Remove", cx);
		let mut keep = Key::new(ctl("mock", "remove-keep"), KeyKind::OnRaised)
			.h(tokens.size.key)
			.px(px(14.))
			.child(Words::new("Keep", Role::Key, tokens.text.one).named("mock", "remove-keep"));
		if busy {
			yes = yes.disabled(true);
			keep = keep.disabled(true);
		} else {
			yes = yes.on_click(move |_, _, cx| yes_page.update(cx, MockPage::remove_mock));
			keep = keep.on_click(move |_, _, cx| keep_page.update(cx, |m, cx| m.set_confirm_remove(false, cx)));
		}
		return h_flex()
			.flex_wrap()
			.items_center()
			.gap(px(8.))
			.child(Words::new(SharedString::from("Remove this mock?"), Role::Ui, tokens.text.two).named("mock", "remove-ask"))
			.child(yes)
			.child(keep)
			.into_any_element();
	}
	let open_page = page.clone();
	let mut remove = Key::new(ctl("mock", "remove"), KeyKind::OnRaised)
		.h(tokens.size.key)
		.px(px(14.))
		.child(Words::new("Remove this mock", Role::Key, tokens.text.one).named("mock", "remove"));
	if busy {
		remove = remove.disabled(true);
	} else {
		remove = remove.on_click(move |_, _, cx| open_page.update(cx, |m, cx| m.set_confirm_remove(true, cx)));
	}
	remove.into_any_element()
}
