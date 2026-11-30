//! Permission and interactive Plan approval cards rendered under the lesson wait block:
//! - Permission cards: sentence, optional subject well, Deny / Instead… / Allow, inline steering box
//! - Plan cards (`propose_plan`): title, weight tier chip (`Light` / `Medium` / `Heavy`), scope
//!   label, summary, checkable steps, Cancel / Do it differently / Approve (`Approve X of Y`), and
//!   inline steering box.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::spaces::work_weight::WeightTier;

use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::lesson::LessonPage;
use crate::records::lesson_approvals::{ApprovalItem, ApprovalKind, ApprovalSubject, ApprovalSubjectKind, PlanApprovalItem};

const PERMISSION_STEER_HINT: &str = "Tell the teacher what to do instead…";
const PLAN_STEER_HINT: &str = "How should the teacher do this instead?";

/// Weight badge label matching `weightTitle` in `proposals-model.ts`.
pub(crate) fn weight_title(tier: WeightTier) -> &'static str {
	match tier {
		WeightTier::Light => "Light",
		WeightTier::Medium => "Medium",
		WeightTier::Heavy => "Heavy",
	}
}

/// Primary approve button label matching `PlanCardBody` in `approval-card.tsx`.
pub(crate) fn approve_label(total: usize, chosen: usize) -> String {
	if total == 0 || chosen == total {
		"Approve".to_owned()
	} else {
		format!("Approve {chosen} of {total}")
	}
}

/// Draws one waiting approval card (`Permission` or `Plan`) inside the wait block.
pub(crate) fn approval_card(page: &Entity<LessonPage>, item: &ApprovalItem, at: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let suffix = if at == 0 { String::new() } else { format!("-{at}") };
	let steering = page.read(cx).approvals.steering_field(&item.id).cloned();
	let inner = match &item.kind {
		ApprovalKind::Permission { subject } => permission_body(page, item, subject.as_ref(), &suffix, steering.as_ref(), window, cx),
		ApprovalKind::Plan { title, summary, weight_tier, weight_label, items } => {
			plan_body(page, item, title, summary.as_ref(), *weight_tier, weight_label.as_ref(), items, &suffix, steering.as_ref(), window, cx)
		}
	};
	let tokens = &cx.look().tokens;
	v_flex()
		.id(reg(&format!("lesson:allow{suffix}")))
		.w_full()
		.p(px(16.))
		.gap(px(12.))
		.rounded(tokens.radius.raised)
		.bg(tokens.surface.raised)
		.shadow(tokens.shadow.raised.clone())
		.children(inner)
		.test_support()
		.into_any_element()
}

fn permission_body(
	page: &Entity<LessonPage>,
	item: &ApprovalItem,
	subject: Option<&ApprovalSubject>,
	suffix: &str,
	steering: Option<&Entity<InputState>>,
	window: &mut Window,
	cx: &mut App,
) -> Vec<AnyElement> {
	let tokens = &cx.look().tokens;
	let mut out = vec![Words::new(item.text.clone(), Role::Body, tokens.text.one).named("lesson", &format!("allow-ask{suffix}")).wraps().into_any_element()];
	if let Some(subject) = subject {
		let role = if subject.kind == ApprovalSubjectKind::Command { Role::Code } else { Role::Body };
		out.push(
			div()
				.w_full()
				.px(px(12.))
				.py(px(8.))
				.rounded(tokens.radius.block)
				.bg(tokens.surface.page)
				.child(Words::new(subject.text.clone(), role, tokens.text.one).named("lesson", &format!("allow-subject{suffix}")).wraps())
				.into_any_element(),
		);
	}
	if let Some(input) = steering {
		out.push(instead_box(page, input, suffix, window, cx));
		return out;
	}
	let (deny_page, deny_id) = (page.clone(), item.id.clone());
	let deny = keys::quiet("lesson", &format!("deny{suffix}"), "Deny", cx).on_click(move |_, _, cx| deny_page.update(cx, |page, cx| page.answer_allow(deny_id.clone(), false, cx)));
	let (instead_page, instead_id) = (page.clone(), item.id.clone());
	let instead = keys::plain("lesson", &format!("instead{suffix}"), "Instead…", cx)
		.on_click(move |_, window, cx| instead_page.update(cx, |page, cx| page.open_approval_steer(instead_id.clone(), SharedString::from(PERMISSION_STEER_HINT), window, cx)));
	let (allow_page, allow_id) = (page.clone(), item.id.clone());
	let allow = keys::main("lesson", &format!("allow{suffix}"), "Allow", cx).on_click(move |_, _, cx| allow_page.update(cx, |page, cx| page.answer_allow(allow_id.clone(), true, cx)));
	out.push(h_flex().w_full().flex_wrap().gap(px(8.)).justify_end().child(deny).child(instead).child(allow).into_any_element());
	out
}

#[expect(clippy::too_many_arguments, reason = "renders the typed fields of a Plan approval card without rebuilding an intermediate struct")]
fn plan_body(
	page: &Entity<LessonPage>,
	item: &ApprovalItem,
	title: &SharedString,
	summary: Option<&SharedString>,
	weight_tier: WeightTier,
	weight_label: Option<&SharedString>,
	items: &[PlanApprovalItem],
	suffix: &str,
	steering: Option<&Entity<InputState>>,
	window: &mut Window,
	cx: &mut App,
) -> Vec<AnyElement> {
	let tokens = &cx.look().tokens;
	let badge = weight_chip(weight_tier, suffix, cx);
	let scope = weight_label.map(|label| Words::new(label.clone(), Role::Ui, tokens.text.two).named("lesson", &format!("plan-scope{suffix}")));
	let head = h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(8.))
		.child(Words::new(title.clone(), Role::Section, tokens.text.one).named("lesson", &format!("plan-title{suffix}")))
		.child(badge)
		.children(scope);
	let summary_el = summary.map(|text| Words::new(text.clone(), Role::Ui, tokens.text.two).named("lesson", &format!("plan-summary{suffix}")).wraps());
	let mut out = vec![v_flex().w_full().gap(px(4.)).child(head).children(summary_el).into_any_element()];

	let checked_flags: Vec<bool> = {
		let state = page.read(cx);
		items.iter().map(|step| state.approvals.is_item_checked(&item.id, &step.id)).collect()
	};
	let total = items.len();
	let chosen = checked_flags.iter().filter(|&&on| on).count();

	if total > 0 {
		let rows = items.iter().zip(checked_flags).map(|(step, checked)| plan_item_row(page, &item.id, step, checked, suffix, cx));
		out.push(v_flex().id(reg(&format!("lesson:plan-items{suffix}"))).w_full().gap(px(4.)).children(rows).test_support().into_any_element());
	}

	if let Some(input) = steering {
		out.push(instead_box(page, input, suffix, window, cx));
		return out;
	}

	let (cancel_page, cancel_id) = (page.clone(), item.id.clone());
	let cancel = keys::quiet("lesson", &format!("deny{suffix}"), "Cancel", cx).on_click(move |_, _, cx| cancel_page.update(cx, |page, cx| page.answer_allow(cancel_id.clone(), false, cx)));
	let (diff_page, diff_id) = (page.clone(), item.id.clone());
	let differently = keys::plain("lesson", &format!("instead{suffix}"), "Do it differently", cx)
		.on_click(move |_, window, cx| diff_page.update(cx, |page, cx| page.open_approval_steer(diff_id.clone(), SharedString::from(PLAN_STEER_HINT), window, cx)));
	let label = approve_label(total, chosen);
	let disabled = total > 0 && chosen == 0;
	let approve = keys::main("lesson", &format!("allow{suffix}"), label, cx);
	let approve_el: AnyElement = if disabled {
		div().opacity(0.5).child(approve).into_any_element()
	} else {
		let (ok_page, ok_id) = (page.clone(), item.id.clone());
		approve.on_click(move |_, _, cx| ok_page.update(cx, |page, cx| page.approve_plan(ok_id.clone(), cx))).into_any_element()
	};
	out.push(h_flex().w_full().flex_wrap().gap(px(8.)).justify_end().child(cancel).child(differently).child(approve_el).into_any_element());
	out
}

fn weight_chip(tier: WeightTier, suffix: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (fill, ink): (Hsla, Hsla) = match tier {
		WeightTier::Heavy => (tokens.status.wrong_wash, tokens.status.wrong),
		WeightTier::Medium => (tokens.surface.selected, tokens.text.one),
		WeightTier::Light => (tokens.surface.page, tokens.text.two),
	};
	div()
		.px(px(8.))
		.py(px(2.))
		.rounded(tokens.radius.row)
		.bg(fill)
		.child(Words::new(weight_title(tier), Role::Key, ink).named("lesson", &format!("plan-weight{suffix}")))
		.into_any_element()
}

fn plan_item_row(page: &Entity<LessonPage>, approval_id: &SharedString, step: &PlanApprovalItem, checked: bool, suffix: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (box_fill, box_mark) = if checked {
		(tokens.text.one, Some(Icon::new(IconName::Check).size(px(12.)).text_color(tokens.text.on_main)))
	} else {
		(tokens.surface.track, None)
	};
	let checkbox = div().size(px(18.)).mt(px(2.)).flex_none().flex().items_center().justify_center().rounded(px(5.)).bg(box_fill).children(box_mark);
	let label_color = if checked { tokens.text.one } else { tokens.text.two };
	let detail = step.detail.as_ref().map(|d| Words::new(d.clone(), Role::Ui, tokens.text.two).named("lesson", &format!("plan-detail-{}{suffix}", step.id)).wraps());
	let text_col = v_flex()
		.flex_1()
		.min_w_0()
		.gap(px(2.))
		.child(Words::new(step.label.clone(), Role::Body, label_color).named("lesson", &format!("plan-label-{}{suffix}", step.id)).wraps())
		.children(detail);
	let (p, aid, sid) = (page.clone(), approval_id.clone(), step.id.clone());
	Key::new(ctl("lesson", &format!("plan-item-{}{suffix}", step.id)), KeyKind::Flat)
		.w_full()
		.px(px(8.))
		.py(px(6.))
		.gap(px(10.))
		.items_start()
		.corner(tokens.radius.row)
		.child(checkbox)
		.child(text_col)
		.on_click(move |_, _, cx| p.update(cx, |page, cx| page.toggle_plan_item(aid.clone(), sid.clone(), cx)))
		.into_any_element()
}

fn instead_box(page: &Entity<LessonPage>, input: &Entity<InputState>, suffix: &str, window: &mut Window, cx: &mut App) -> AnyElement {
	let can_send = !input.read(cx).value().trim().is_empty();
	let field_el = field("lesson", &format!("instead-input{suffix}"), input, None, window, cx);
	let cancel_page = page.clone();
	let back = keys::quiet("lesson", &format!("instead-cancel{suffix}"), "Back", cx).on_click(move |_, window, cx| cancel_page.update(cx, |page, cx| page.close_approval_steer(window, cx)));
	let send_key = keys::main("lesson", &format!("instead-send{suffix}"), "Send", cx);
	let send_el: AnyElement = if can_send {
		let send_page = page.clone();
		send_key.on_click(move |_, window, cx| send_page.update(cx, |page, cx| page.submit_approval_steer(window, cx))).into_any_element()
	} else {
		div().opacity(0.5).child(send_key).into_any_element()
	};
	h_flex()
		.id(reg(&format!("lesson:instead{suffix}")))
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(8.))
		.child(div().flex_1().min_w(px(180.)).child(field_el))
		.child(back)
		.child(send_el)
		.test_support()
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn approve_label_and_weight_titles_match_today_words() {
		assert_eq!(approve_label(0, 0), "Approve");
		assert_eq!(approve_label(3, 3), "Approve");
		assert_eq!(approve_label(3, 2), "Approve 2 of 3");
		assert_eq!(approve_label(3, 0), "Approve 0 of 3");
		assert_eq!(weight_title(WeightTier::Light), "Light");
		assert_eq!(weight_title(WeightTier::Medium), "Medium");
		assert_eq!(weight_title(WeightTier::Heavy), "Heavy");
	}
}
