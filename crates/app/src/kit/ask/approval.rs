//! Ask desk: what the teacher is doing during a turn (steps list), plus waiting permission and
//! interactive Plan approval cards delegated to `kit::lesson::approvals::approval_card_for`.

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, TestSupportExt as _, Window, div, px};

use super::PAGE;
use crate::kit::lesson::approvals::approval_card_for;
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::ask::AskModel;
use crate::records::ask::AskDesk;

/// Renders the Ask desk: heading sentence, live tool steps, and any waiting approval or Plan Cards.
pub(crate) fn desk_block(model: &AskModel, desk: &AskDesk, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let head = desk.live.then(|| {
		let line = if desk.steps.is_empty() {
			format!("{} is working on it.", model.teacher)
		} else {
			format!("{} is working on your request.", model.teacher)
		};
		div().pl(px(12.)).child(Words::new(line, Role::Ui, tokens.text.two).named(PAGE, "desk-head").wraps())
	});

	let last_step = desk.steps.len().saturating_sub(1);
	let steps: Vec<AnyElement> = desk
		.steps
		.iter()
		.enumerate()
		.map(|(at, text)| {
			let active = desk.live && at == last_step;
			let mark = if active {
				Spinner::new().color(tokens.text.two).with_size(px(12.)).into_any_element()
			} else {
				Icon::new(IconName::Check).size(px(12.)).text_color(tokens.text.three).into_any_element()
			};
			h_flex()
				.w_full()
				.px(px(12.))
				.py(px(6.))
				.rounded(tokens.radius.row)
				.bg(tokens.surface.sheet)
				.items_center()
				.gap(px(8.))
				.child(div().size(px(14.)).flex_none().flex().items_center().justify_center().child(mark))
				.child(div().flex_1().min_w_0().child(Words::new(text.clone(), Role::Ui, if active { tokens.text.one } else { tokens.text.two }).named(PAGE, &format!("desk-step-{at}")).wraps()))
				.into_any_element()
		})
		.collect();

	let approvals: Vec<AnyElement> = desk
		.approvals
		.iter()
		.enumerate()
		.map(|(at, card)| approval_card_for(PAGE, &model.ask, card, at, window, cx))
		.collect();

	v_flex()
		.id(reg("study:desk"))
		.w_full()
		.gap(px(10.))
		.children(head)
		.when(!steps.is_empty(), |col| col.child(v_flex().w_full().gap(px(4.)).children(steps)))
		.when(!approvals.is_empty(), |col| col.child(v_flex().w_full().gap(px(12.)).children(approvals)))
		.test_support()
		.into_any_element()
}
