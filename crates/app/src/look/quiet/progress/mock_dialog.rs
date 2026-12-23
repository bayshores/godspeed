//! The space's Take a mock dialog: how many questions, and whether it is timed.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Window, px};

use super::PAGE;
use crate::kit::choice::{ChoiceOption, segmented};
use crate::kit::deadlines::model::{MINUTES_RANGE, QUESTIONS_RANGE};
use crate::kit::dialog::{self, Card};
use crate::kit::keys;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::progress::{NewMockDialogView, ProgressModel};

pub(super) fn draw_new_mock_dialog(model: &ProgressModel, view: &NewMockDialogView, window: &mut Window, cx: &mut App) -> AnyElement {
	let (questions, limited, minutes, busy) = (view.questions, view.limited, view.minutes, view.busy);
	let page = &model.page;
	let (p_qm, p_qp, p_lim, p_mm, p_mp) = (page.clone(), page.clone(), page.clone(), page.clone(), page.clone());
	let (p_close, p_cancel, p_start) = (page.clone(), page.clone(), page.clone());
	let time_pick = segmented(
		"mock-time",
		PAGE,
		vec![
			ChoiceOption { id: "mock-untimed".into(), label: "No limit".into() },
			ChoiceOption { id: "mock-timed".into(), label: "Timed".into() },
		],
		usize::from(limited),
		Rc::new(move |idx, _, cx| p_lim.update(cx, |p, cx| p.set_mock_limited(idx == 1, cx))),
		window,
		cx,
	);
	let bar = cx.look().tokens.bar;
	let q_row = h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(Words::new("Questions", Role::Body, bar.ink).named(PAGE, "mock-q-lbl"))
		.child(
			h_flex()
				.items_center()
				.gap(px(8.))
				.child(keys::sign(PAGE, "mock-q-dec", "−", cx).aria_label("Fewer questions").disabled(busy || questions <= QUESTIONS_RANGE.min).on_click(move |_, _, cx| p_qm.update(cx, |p, cx| p.step_mock_questions(-1, cx))))
				.child(Words::new(questions.to_string(), Role::Count, bar.ink).named(PAGE, "mock-q-val"))
				.child(keys::sign(PAGE, "mock-q-inc", "+", cx).aria_label("More questions").disabled(busy || questions >= QUESTIONS_RANGE.max).on_click(move |_, _, cx| p_qp.update(cx, |p, cx| p.step_mock_questions(1, cx)))),
		);
	let time_row = h_flex().w_full().items_center().justify_between().gap(px(12.)).child(Words::new("Time limit", Role::Body, bar.ink).named(PAGE, "mock-time-lbl")).child(time_pick);
	let min_row = limited.then(|| {
		h_flex()
			.w_full()
			.items_center()
			.justify_between()
			.gap(px(12.))
			.child(Words::new("Minutes", Role::Body, bar.ink).named(PAGE, "mock-m-lbl"))
			.child(
				h_flex()
					.items_center()
					.gap(px(8.))
					.child(keys::sign(PAGE, "mock-m-dec", "−", cx).aria_label("Fewer minutes").disabled(busy || minutes <= MINUTES_RANGE.min).on_click(move |_, _, cx| p_mm.update(cx, |p, cx| p.step_mock_minutes(-1, cx))))
					.child(Words::new(format!("{minutes} min"), Role::Count, bar.ink).named(PAGE, "mock-m-val"))
					.child(keys::sign(PAGE, "mock-m-inc", "+", cx).aria_label("More minutes").disabled(busy || minutes >= MINUTES_RANGE.max).on_click(move |_, _, cx| p_mp.update(cx, |p, cx| p.step_mock_minutes(1, cx)))),
			)
	});
	let err_el = view.error.clone().map(|msg| Words::new(msg, Role::Ui, cx.look().tokens.error_ink()).named(PAGE, "mock-err").wraps());
	let foot = h_flex()
		.w_full()
		.items_center()
		.justify_end()
		.gap(px(8.))
		.child(keys::plain(PAGE, "mock-cancel", "Cancel", cx).disabled(busy).on_click(move |_, window, cx| p_cancel.update(cx, |p, cx| p.close_mock_dialog(window, cx))))
		.child(keys::main(PAGE, "mock-start", if busy { "Writing…" } else { "Write the mock" }, cx).disabled(busy).on_click(move |_, window, cx| p_start.update(cx, |p, cx| p.confirm_mock_dialog(window, cx))));
	let content = v_flex()
		.w_full()
		.gap(px(14.))
		.child(Words::new("Write a practice mock from your weakest topics in this space.", Role::Ui, bar.muted).named(PAGE, "mock-desc").wraps())
		.child(q_row)
		.child(time_row)
		.children(min_row)
		.children(err_el)
		.child(foot)
		.into_any_element();
	let card = Card { name: "new-mock", title: "Take a mock".into(), width: dialog::width(px(440.), window, cx), body: content, has_cancel: true };
	dialog::draw(&view.open, card, move |window, cx| p_close.update(cx, |p, cx| p.close_mock_dialog(window, cx)), window, cx)
}
