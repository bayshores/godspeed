//! Permission and interactive Plan approval cards rendered under the lesson wait block:
//! - Permission cards: sentence, optional subject well, Deny / Instead… / Allow, inline steering box
//! - Plan cards (`propose_plan`): title, weight tier chip (`Light` / `Medium` / `Heavy`), scope
//!   label, summary, checkable steps, Cancel / Do it differently / Approve (`Approve X of Y`), and
//!   inline steering box.

use std::rc::Rc;

use gpui_kit::component::input::InputState;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, ElementId, Entity, Hsla, Role as A11yRole, SharedString, TestSupportExt as _, Toggled, Window, div, px};
use gs_core::spaces::work_weight::WeightTier;

use crate::kit::field::field;
use crate::kit::glass;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::bar_check_box;
use crate::kit::sheet::inset;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::lesson::LessonPage;
use crate::records::lesson_approvals::{ApprovalItem, ApprovalKind, ApprovalSubject, ApprovalSubjectKind, PlanApprovalItem};

const PERMISSION_STEER_HINT: &str = "Tell the teacher what to do instead…";
const PLAN_STEER_HINT: &str = "How should the teacher do this instead?";

type OnAllow = Rc<dyn Fn(SharedString, bool, &mut App)>;
type OnApprovePlan = Rc<dyn Fn(SharedString, &mut App)>;
type OnToggleItem = Rc<dyn Fn(SharedString, SharedString, &mut App)>;
type OnOpenSteer = Rc<dyn Fn(SharedString, SharedString, &mut Window, &mut App)>;
type OnSteer = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;

/// Interactive callbacks for rendering a shared Permission or Plan approval card on any page.
pub(crate) struct ApprovalActions {
	pub(crate) on_allow: OnAllow,
	pub(crate) on_approve_plan: OnApprovePlan,
	pub(crate) on_toggle_item: OnToggleItem,
	pub(crate) on_open_steer: OnOpenSteer,
	pub(crate) on_close_steer: OnSteer,
	pub(crate) on_submit_steer: OnSteer,
}

/// Current per-card UI state (checked flags for plan items and any open steering field).
pub(crate) struct ApprovalCardState {
	pub(crate) checked: Vec<bool>,
	pub(crate) steering: Option<Entity<InputState>>,
}

/// Weight badge label for a plan card's tier.
pub(crate) fn weight_title(tier: WeightTier) -> &'static str {
	match tier {
		WeightTier::Light => "Light",
		WeightTier::Medium => "Medium",
		WeightTier::Heavy => "Heavy",
	}
}

/// Primary approve button label for a plan card.
pub(crate) fn approve_label(total: usize, chosen: usize) -> String {
	if total == 0 || chosen == total {
		"Approve".to_owned()
	} else {
		format!("Approve {chosen} of {total}")
	}
}

/// Draws one waiting approval card (`Permission` or `Plan`) inside the lesson wait block.
pub(crate) fn approval_card(page: &Entity<LessonPage>, item: &ApprovalItem, at: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let state = {
		let ui = &page.read(cx).approvals;
		let checked = match &item.kind {
			ApprovalKind::Plan { items, .. } => items.iter().map(|s| ui.is_item_checked(&item.id, &s.id)).collect(),
			ApprovalKind::Permission { .. } => Vec::new(),
		};
		ApprovalCardState { checked, steering: ui.steering_field(&item.id).cloned() }
	};
	let actions = ApprovalActions {
		on_allow: {
			let p = page.clone();
			Rc::new(move |id, allow, cx| p.update(cx, |page, cx| page.answer_approval_allow(id, allow, cx)))
		},
		on_approve_plan: {
			let p = page.clone();
			Rc::new(move |id, cx| p.update(cx, |page, cx| page.approve_plan(id, cx)))
		},
		on_toggle_item: {
			let p = page.clone();
			Rc::new(move |aid, sid, cx| p.update(cx, |page, cx| page.toggle_approval_item(aid, sid, cx)))
		},
		on_open_steer: {
			let p = page.clone();
			Rc::new(move |id, hint, window, cx| p.update(cx, |page, cx| page.open_approval_steer(id, hint, window, cx)))
		},
		on_close_steer: {
			let p = page.clone();
			Rc::new(move |id, window, cx| p.update(cx, |page, cx| page.close_approval_steer(id, window, cx)))
		},
		on_submit_steer: {
			let p = page.clone();
			Rc::new(move |id, window, cx| p.update(cx, |page, cx| page.submit_approval_steer(id, window, cx)))
		},
	};
	approval_card_with("lesson", item, at, state, actions, window, cx)
}

/// The Quiet approval card of a lesson.
pub(crate) fn approval_card_with(
	page_name: &'static str,
	item: &ApprovalItem,
	at: usize,
	state: ApprovalCardState,
	actions: ApprovalActions,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let suffix = if at == 0 { String::new() } else { format!("-{at}") };
	let inner = match &item.kind {
		ApprovalKind::Permission { subject } => permission_body(page_name, (item, subject.as_ref()), &suffix, state.steering.as_ref(), &actions, window, cx),
		ApprovalKind::Plan { title, summary, weight_tier, weight_label, items } => {
			plan_body(page_name, item, title, summary.as_ref(), *weight_tier, weight_label.as_ref(), items, &state.checked, &suffix, state.steering.as_ref(), &actions, window, cx)
		}
	};
	inset(cx)
		.id(reg(&format!("{page_name}:allow{suffix}")))
		.w_full()
		.flex()
		.flex_col()
		.p(px(16.))
		.gap(px(12.))
		.children(inner)
		.test_support()
		.into_any_element()
}

fn permission_body(
	page_name: &'static str,
	(item, subject): (&ApprovalItem, Option<&ApprovalSubject>),
	suffix: &str,
	steering: Option<&Entity<InputState>>,
	actions: &ApprovalActions,
	window: &mut Window,
	cx: &mut App,
) -> Vec<AnyElement> {
	let tokens = &cx.look().tokens;
	let mut out = vec![Words::new(item.text.clone(), Role::Body, tokens.text.one).named(page_name, &format!("allow-ask{suffix}")).wraps().into_any_element()];
	if let Some(subject) = subject {
		let role = if subject.kind == ApprovalSubjectKind::Command { Role::Code } else { Role::Body };
		out.push(
			div()
				.w_full()
				.px(px(12.))
				.py(px(8.))
				.relative()
				.child(glass::backdrop(tokens.glass.card))
				.child(Words::new(subject.text.clone(), role, tokens.text.one).named(page_name, &format!("allow-subject{suffix}")).wraps())
				.into_any_element(),
		);
	}
	if let Some(input) = steering {
		out.push(instead_box(page_name, actions, &item.id, input, suffix, window, cx));
		return out;
	}
	let (on_deny, deny_id) = (actions.on_allow.clone(), item.id.clone());
	let deny = keys::quiet(page_name, &format!("deny{suffix}"), "Deny", cx).on_click(once(move |_, cx| on_deny(deny_id.clone(), false, cx)));
	let (on_steer, instead_id) = (actions.on_open_steer.clone(), item.id.clone());
	let instead = keys::plain(page_name, &format!("instead{suffix}"), "Instead…", cx)
		.on_click(move |_, window, cx| on_steer(instead_id.clone(), SharedString::from(PERMISSION_STEER_HINT), window, cx));
	let (on_allow, allow_id) = (actions.on_allow.clone(), item.id.clone());
	let allow = if suffix.is_empty() {
		keys::main(page_name, &format!("allow{suffix}"), "Allow", cx)
	} else {
		keys::plain(page_name, &format!("allow{suffix}"), "Allow", cx)
	}
	.on_click(once(move |_, cx| on_allow(allow_id.clone(), true, cx)));
	out.push(h_flex().w_full().flex_wrap().gap(px(8.)).justify_end().child(deny).child(instead).child(allow).into_any_element());
	out
}

/// Runs `act` on a press, but not on a double-click's second one: the next request or question may
/// stand in this one's place by then.
pub(super) fn once(act: impl Fn(&mut Window, &mut App) + 'static) -> impl Fn(&ClickEvent, &mut Window, &mut App) {
	move |event, window, cx| {
		if event.click_count() < 2 {
			act(window, cx);
		}
	}
}

#[expect(clippy::too_many_arguments, reason = "renders the typed fields of a Plan approval card without rebuilding an intermediate struct")]
fn plan_body(
	page_name: &'static str,
	item: &ApprovalItem,
	title: &SharedString,
	summary: Option<&SharedString>,
	weight_tier: WeightTier,
	weight_label: Option<&SharedString>,
	items: &[PlanApprovalItem],
	checked_flags: &[bool],
	suffix: &str,
	steering: Option<&Entity<InputState>>,
	actions: &ApprovalActions,
	window: &mut Window,
	cx: &mut App,
) -> Vec<AnyElement> {
	let tokens = &cx.look().tokens;
	let badge = weight_chip(page_name, weight_tier, suffix, cx);
	// Each keeps its own width beside the others and wraps once it is wider than the card.
	let wrapped = |words: Words| div().min_w_0().max_w_full().child(words.wraps());
	let scope = weight_label.map(|label| wrapped(Words::new(label.clone(), Role::Ui, tokens.text.two).named(page_name, &format!("plan-scope{suffix}"))));
	let head = h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(8.))
		.child(wrapped(Words::new(title.clone(), Role::Section, tokens.text.one).named(page_name, &format!("plan-title{suffix}"))))
		.child(badge)
		.children(scope);
	let summary_el = summary.map(|text| Words::new(text.clone(), Role::Ui, tokens.text.two).named(page_name, &format!("plan-summary{suffix}")).wraps());
	let mut out = vec![v_flex().w_full().gap(px(4.)).child(head).children(summary_el).into_any_element()];

	let total = items.len();
	let chosen = checked_flags.iter().filter(|&&on| on).count();

	if total > 0 {
		let rows = items.iter().enumerate().map(|(i, step)| {
			let checked = checked_flags.get(i).copied().unwrap_or(true);
			plan_item_row((page_name, suffix), actions.on_toggle_item.clone(), &item.id, step, checked, window, cx)
		});
		out.push(v_flex().id(reg(&format!("{page_name}:plan-items{suffix}"))).w_full().gap(px(4.)).children(rows).test_support().into_any_element());
	}

	if let Some(input) = steering {
		out.push(instead_box(page_name, actions, &item.id, input, suffix, window, cx));
		return out;
	}

	let (on_cancel, cancel_id) = (actions.on_allow.clone(), item.id.clone());
	let cancel = keys::quiet(page_name, &format!("deny{suffix}"), "Cancel", cx).on_click(once(move |_, cx| on_cancel(cancel_id.clone(), false, cx)));
	let (on_diff, diff_id) = (actions.on_open_steer.clone(), item.id.clone());
	let differently = keys::plain(page_name, &format!("instead{suffix}"), "Do it differently", cx)
		.on_click(move |_, window, cx| on_diff(diff_id.clone(), SharedString::from(PLAN_STEER_HINT), window, cx));
	let label = approve_label(total, chosen);
	let disabled = total > 0 && chosen == 0;
	let approve = if suffix.is_empty() {
		keys::main(page_name, &format!("allow{suffix}"), label, cx)
	} else {
		keys::plain(page_name, &format!("allow{suffix}"), label, cx)
	};
	let approve_el: AnyElement = if disabled {
		approve.disabled(true).into_any_element()
	} else {
		let (on_ok, ok_id) = (actions.on_approve_plan.clone(), item.id.clone());
		approve.on_click(once(move |_, cx| on_ok(ok_id.clone(), cx))).into_any_element()
	};
	out.push(h_flex().w_full().flex_wrap().gap(px(8.)).justify_end().child(cancel).child(differently).child(approve_el).into_any_element());
	out
}

fn weight_chip(page_name: &'static str, tier: WeightTier, suffix: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (fill, ink): (Hsla, Hsla) = match tier {
		WeightTier::Heavy => (tokens.status.wrong_wash, tokens.status.wrong),
		WeightTier::Medium => (tokens.surface.selected, tokens.text.one),
		WeightTier::Light => (tokens.surface.track, tokens.text.two),
	};
	div()
		.px(px(8.))
		.py(px(2.))
		.rounded(tokens.radius.row)
		.bg(fill)
		.child(Words::new(weight_title(tier), Role::Key, ink).named(page_name, &format!("plan-weight{suffix}")))
		.into_any_element()
}

fn plan_item_row(
	(page_name, suffix): (&'static str, &str),
	on_toggle: OnToggleItem,
	approval_id: &SharedString,
	step: &PlanApprovalItem,
	checked: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let check_box = bar_check_box(ElementId::Name(format!("check-box:plan:{approval_id}:{}{suffix}", step.id).into()), checked, window, cx).mt(px(3.));
	let tokens = &cx.look().tokens;
	let label_color = if checked { tokens.text.one } else { tokens.text.two };
	let detail = step.detail.as_ref().map(|d| Words::new(d.clone(), Role::Ui, tokens.text.two).named(page_name, &format!("plan-detail-{}{suffix}", step.id)).wraps());
	let text_col = v_flex()
		.flex_1()
		.min_w_0()
		.gap(px(2.))
		.child(Words::new(step.label.clone(), Role::Body, label_color).named(page_name, &format!("plan-label-{}{suffix}", step.id)).wraps())
		.children(detail);
	let (aid, sid) = (approval_id.clone(), step.id.clone());
	Key::new(ctl(page_name, &format!("plan-item-{}{suffix}", step.id)), KeyKind::Row)
		.role(A11yRole::CheckBox)
		.aria_toggled(if checked { Toggled::True } else { Toggled::False })
		.w_full()
		.px(px(8.))
		.py(px(6.))
		.gap(px(10.))
		.items_start()
		.corner(tokens.radius.row)
		.child(check_box)
		.child(text_col)
		.on_click(move |_, _, cx| on_toggle(aid.clone(), sid.clone(), cx))
		.into_any_element()
}

/// The open steering box of the card `approval_id`.
fn instead_box(
	page_name: &'static str,
	actions: &ApprovalActions,
	approval_id: &SharedString,
	input: &Entity<InputState>,
	suffix: &str,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let can_send = !input.read(cx).value().trim().is_empty();
	let field_el = field(page_name, &format!("instead-input{suffix}"), "What to do instead", input, None, window, cx);
	let (on_close, back_id) = (actions.on_close_steer.clone(), approval_id.clone());
	let back = keys::quiet(page_name, &format!("instead-cancel{suffix}"), "Back", cx).on_click(move |_, window, cx| on_close(&back_id, window, cx));
	let send_key = if suffix.is_empty() {
		keys::main(page_name, &format!("instead-send{suffix}"), "Send", cx)
	} else {
		keys::plain(page_name, &format!("instead-send{suffix}"), "Send", cx)
	};
	let send_el: AnyElement = if can_send {
		let (on_submit, send_id) = (actions.on_submit_steer.clone(), approval_id.clone());
		send_key.on_click(once(move |window, cx| on_submit(&send_id, window, cx))).into_any_element()
	} else {
		send_key.disabled(true).into_any_element()
	};
	h_flex()
		.id(reg(&format!("{page_name}:instead{suffix}")))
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
