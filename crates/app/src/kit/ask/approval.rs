//! `v0.6.83` Ask desk: what the teacher is doing during a turn (steps list), plus `.lh-sheet`
//! permission and interactive Plan Cards with sharp `2 px` checkboxes, tier chips, DotGothic16
//! scope tags, and inline steering.

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use super::PAGE;
use crate::kit::field::field;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::ask::AskModel;
use crate::records::ask::{ApprovalCardKind, AskApproval, AskDesk, PlanApprovalItem, SubjectKind};

/// Renders the Ask desk: heading sentence, live tool steps, and any waiting `.lh-sheet` approval
/// or Plan Cards.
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
		.map(|(at, card)| approval_card(model, card, at, window, cx))
		.collect();

	v_flex()
		.id(reg("ask:desk"))
		.w_full()
		.gap(px(10.))
		.children(head)
		.when(!steps.is_empty(), |col| col.child(v_flex().w_full().gap(px(4.)).children(steps)))
		.when(!approvals.is_empty(), |col| col.child(v_flex().w_full().gap(px(12.)).children(approvals)))
		.test_support()
		.into_any_element()
}

fn approval_card(model: &AskModel, approval: &AskApproval, at: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let body = match &approval.kind {
		ApprovalCardKind::Permission { text, subject } => permission_body(model, &approval.id, text, subject.as_ref(), at, window, cx),
		ApprovalCardKind::Plan { title, summary, tier, scope, items } => {
			plan_body(model, PlanCardView { approval_id: &approval.id, title, summary, tier, scope, items, at }, window, cx)
		}
	};
	sheet(None, cx)
		.id(reg(&format!("ask:approval-{at}")))
		.w_full()
		.flex()
		.flex_col()
		.px(px(20.))
		.py(px(18.))
		.gap(px(12.))
		.child(body)
		.test_support()
		.into_any_element()
}

fn permission_body(
	model: &AskModel,
	approval_id: &SharedString,
	text: &SharedString,
	subject: Option<&(SubjectKind, SharedString)>,
	at: usize,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let steering = model.steering_approval.as_ref() == Some(approval_id);
	let steer_row = steering.then(|| steer_box(model, approval_id, at, window, cx));

	let tokens = &cx.look().tokens;
	let subject_el = subject.map(|(kind, body)| {
		let role = if *kind == SubjectKind::Command { Role::Code } else { Role::Ui };
		div()
			.w_full()
			.px(px(12.))
			.py(px(10.))
			.rounded(tokens.radius.field)
			.bg(tokens.surface.page)
			.border_1()
			.border_color(tokens.surface.border)
			.child(Words::new(body.clone(), role, tokens.text.one).named(PAGE, &format!("approval-subject-{at}")).clamped(4))
	});

	let buttons = (!steering).then(|| {
		let (ask_deny, id_deny) = (model.ask.clone(), approval_id.clone());
		let (ask_steer, id_steer) = (model.ask.clone(), approval_id.clone());
		let (ask_allow, id_allow) = (model.ask.clone(), approval_id.clone());
		let tokens = &cx.look().tokens;
		h_flex()
			.w_full()
			.flex_wrap()
			.justify_end()
			.gap(px(8.))
			.child(
				Key::new(ctl(PAGE, &format!("approval-deny-{at}")), KeyKind::Flat)
					.h(tokens.size.key)
					.px(tokens.space.key_side)
					.child(Words::new("Deny", Role::Key, tokens.text.two).named(PAGE, &format!("approval-deny-{at}")))
					.on_click(move |_, _, cx| ask_deny.update(cx, |page, cx| page.send_approval(id_deny.clone(), false, None, None, cx))),
			)
			.child(
				Key::new(ctl(PAGE, &format!("approval-instead-{at}")), KeyKind::Plain)
					.h(tokens.size.key)
					.px(tokens.space.key_side)
					.child(Words::new("Instead...", Role::Key, tokens.text.one).named(PAGE, &format!("approval-instead-{at}")))
					.on_click(move |_, window, cx| {
						ask_steer.update(cx, |page, cx| page.open_approval_steer(id_steer.clone(), "Tell the teacher what to do instead...".into(), window, cx))
					}),
			)
			.child(
				Key::new(ctl(PAGE, &format!("approval-allow-{at}")), KeyKind::Main)
					.h(tokens.size.key)
					.px(tokens.space.key_side)
					.child(Words::new("Allow", Role::MainKey, tokens.text.on_main).named(PAGE, &format!("approval-allow-{at}")))
					.on_click(move |_, _, cx| ask_allow.update(cx, |page, cx| page.send_approval(id_allow.clone(), true, None, None, cx))),
			)
	});

	let tokens = &cx.look().tokens;
	v_flex()
		.w_full()
		.gap(px(10.))
		.child(Words::new(text.clone(), Role::Section, tokens.text.one).named(PAGE, &format!("approval-text-{at}")).wraps())
		.children(subject_el)
		.children(steer_row)
		.children(buttons)
		.into_any_element()
}

struct PlanCardView<'a> {
	approval_id: &'a SharedString,
	title: &'a SharedString,
	summary: &'a SharedString,
	tier: &'a SharedString,
	scope: &'a SharedString,
	items: &'a [PlanApprovalItem],
	at: usize,
}

fn plan_body(model: &AskModel, plan: PlanCardView<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let PlanCardView { approval_id, title, summary, tier, scope, items, at } = plan;
	let steering = model.steering_approval.as_ref() == Some(approval_id);
	let checked_set = model.plan_checked.get(approval_id);
	let total = items.len();
	let chosen = items.iter().filter(|item| checked_set.is_none_or(|s| s.contains(&item.id))).count();
	let steer_row = steering.then(|| steer_box(model, approval_id, at, window, cx));

	let tokens = &cx.look().tokens;
	let (weight_word, weight_bg, weight_fg) = match tier.as_ref() {
		"heavy" => ("Heavy", tokens.surface.highlight, tokens.text.one),
		"medium" => ("Medium", tokens.surface.hover, tokens.text.one),
		_ => ("Light", tokens.surface.hover, tokens.text.two),
	};
	let badge = div()
		.px(px(8.))
		.py(px(2.))
		.rounded(tokens.radius.block)
		.bg(weight_bg)
		.child(Words::new(weight_word, Role::Small, weight_fg).named(PAGE, &format!("plan-weight-{at}")).medium());
	let scope_el = (!scope.is_empty()).then(|| Words::new(scope.clone(), Role::Count, tokens.text.two).named(PAGE, &format!("plan-scope-{at}")));
	let head = h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(8.))
		.child(Words::new(title.clone(), Role::Section, tokens.text.one).named(PAGE, &format!("plan-title-{at}")).medium())
		.child(badge)
		.children(scope_el);
	let summary_el = (!summary.is_empty()).then(|| Words::new(summary.clone(), Role::Ui, tokens.text.two).named(PAGE, &format!("plan-summary-{at}")).wraps());
	let rows: Vec<AnyElement> = items
		.iter()
		.enumerate()
		.map(|(idx, item)| plan_item_row(model, approval_id, item, checked_set.is_none_or(|s| s.contains(&item.id)), at, idx, cx))
		.collect();
	let buttons = (!steering).then(|| plan_buttons(model, approval_id, chosen, total, at, cx));

	v_flex()
		.w_full()
		.gap(px(12.))
		.child(v_flex().w_full().gap(px(4.)).child(head).children(summary_el))
		.when(!rows.is_empty(), |col| col.child(v_flex().w_full().gap(px(4.)).children(rows)))
		.children(steer_row)
		.children(buttons)
		.into_any_element()
}

fn plan_item_row(model: &AskModel, approval_id: &SharedString, item: &PlanApprovalItem, checked: bool, at: usize, idx: usize, cx: &App) -> AnyElement {
	let (ask_toggle, app_id, item_id) = (model.ask.clone(), approval_id.clone(), item.id.clone());
	let tokens = &cx.look().tokens;
	let check_box = div()
		.size(px(16.))
		.mt(px(2.))
		.flex_none()
		.flex()
		.items_center()
		.justify_center()
		.rounded(tokens.radius.mark_key)
		.bg(if checked { tokens.text.one } else { tokens.surface.track })
		.children(checked.then(|| Icon::new(IconName::Check).size(px(11.)).text_color(tokens.text.on_main)));
	let detail = item.detail.as_ref().map(|d| Words::new(d.clone(), Role::Ui, tokens.text.two).named(PAGE, &format!("plan-detail-{at}-{idx}")).wraps());
	Key::new(ctl(PAGE, &format!("plan-item-{at}-{idx}")), KeyKind::Flat)
		.fill(tokens.surface.hover)
		.w_full()
		.px(px(10.))
		.py(px(8.))
		.gap(px(10.))
		.corner(tokens.radius.row)
		.child(check_box)
		.child(
			v_flex()
				.flex_1()
				.min_w_0()
				.gap(px(2.))
				.child(Words::new(item.label.clone(), Role::Ui, if checked { tokens.text.one } else { tokens.text.two }).named(PAGE, &format!("plan-label-{at}-{idx}")).wraps())
				.children(detail),
		)
		.on_click(move |_, _, cx| ask_toggle.update(cx, |page, cx| page.toggle_plan_item(&app_id, &item_id, cx)))
		.into_any_element()
}

fn plan_buttons(model: &AskModel, approval_id: &SharedString, chosen: usize, total: usize, at: usize, cx: &App) -> AnyElement {
	let approve_label: SharedString = if chosen == total { "Approve".into() } else { format!("Approve {chosen} of {total}").into() };
	let can_approve = total == 0 || chosen > 0;
	let has_items = total > 0;
	let (ask_cancel, id_cancel) = (model.ask.clone(), approval_id.clone());
	let (ask_diff, id_diff) = (model.ask.clone(), approval_id.clone());
	let (ask_ok, id_ok) = (model.ask.clone(), approval_id.clone());
	let tokens = &cx.look().tokens;
	h_flex()
		.w_full()
		.flex_wrap()
		.justify_end()
		.gap(px(8.))
		.child(
			Key::new(ctl(PAGE, &format!("plan-cancel-{at}")), KeyKind::Flat)
				.h(tokens.size.key)
				.px(tokens.space.key_side)
				.child(Words::new("Cancel", Role::Key, tokens.text.two).named(PAGE, &format!("plan-cancel-{at}")))
				.on_click(move |_, _, cx| ask_cancel.update(cx, |page, cx| page.submit_plan_approval(id_cancel.clone(), false, has_items, cx))),
		)
		.child(
			Key::new(ctl(PAGE, &format!("plan-instead-{at}")), KeyKind::Plain)
				.h(tokens.size.key)
				.px(tokens.space.key_side)
				.child(Words::new("Do it differently", Role::Key, tokens.text.one).named(PAGE, &format!("plan-instead-{at}")))
				.on_click(move |_, window, cx| {
					ask_diff.update(cx, |page, cx| page.open_approval_steer(id_diff.clone(), "How should the teacher do this instead?".into(), window, cx))
				}),
		)
		.child(
			Key::new(ctl(PAGE, &format!("plan-approve-{at}")), KeyKind::Main)
				.h(tokens.size.key)
				.px(tokens.space.key_side)
				.when(!can_approve, |k| k.opacity(0.45))
				.child(Words::new(approve_label, Role::MainKey, tokens.text.on_main).named(PAGE, &format!("plan-approve-{at}")))
				.on_click(move |_, _, cx| {
					if can_approve {
						ask_ok.update(cx, |page, cx| page.submit_plan_approval(id_ok.clone(), true, has_items, cx));
					}
				}),
		)
		.into_any_element()
}

fn steer_box(model: &AskModel, approval_id: &SharedString, at: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let input = field(PAGE, &format!("steer-input-{at}"), &model.steer_input, None, window, cx);
	let ask_back = model.ask.clone();
	let (ask_send, id_send) = (model.ask.clone(), approval_id.clone());
	let can_send = !model.steer_input.read(cx).value().trim().is_empty();
	let tokens = &cx.look().tokens;
	h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(8.))
		.child(div().flex_1().min_w(px(180.)).child(input))
		.child(
			Key::new(ctl(PAGE, &format!("steer-back-{at}")), KeyKind::Flat)
				.h(tokens.size.key)
				.px(tokens.space.key_side)
				.child(Words::new("Back", Role::Key, tokens.text.two).named(PAGE, &format!("steer-back-{at}")))
				.on_click(move |_, _, cx| ask_back.update(cx, |page, cx| page.close_approval_steer(cx))),
		)
		.child(
			Key::new(ctl(PAGE, &format!("steer-send-{at}")), KeyKind::Main)
				.h(tokens.size.key)
				.px(tokens.space.key_side)
				.when(!can_send, |k| k.opacity(0.45))
				.child(Words::new("Send", Role::MainKey, tokens.text.on_main).named(PAGE, &format!("steer-send-{at}")))
				.on_click(move |_, _, cx| {
					if can_send {
						ask_send.update(cx, |page, cx| page.submit_approval_steer(id_send.clone(), cx));
					}
				}),
		)
		.into_any_element()
}
