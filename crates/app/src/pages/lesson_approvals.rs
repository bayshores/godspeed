//! Approval card interaction state for `LessonPage`: per-Plan-Card checkbox toggles, inline
//! "Instead…" / "Do it differently" steering field, and dispatch to `send_approval`.

use std::collections::{HashMap, HashSet};

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext as _, Context, Entity, FocusHandle, SharedString, Subscription, Window};

use super::lesson::LessonPage;
use crate::records::lesson_approvals::{ApprovalKind, PlanApprovalItem};

/// Active inline steering box ("Instead…" / "Do it differently") for one waiting approval card.
pub(crate) struct ApprovalSteer {
	pub(crate) id: SharedString,
	pub(crate) field: Entity<InputState>,
	back_to: FocusHandle,
	_sub: Subscription,
}

/// Interactive UI state for waiting permission and Plan approval cards on `LessonPage`.
pub(crate) struct ApprovalUi {
	/// Item ids unchecked by the learner per plan approval id (items default to checked).
	unchecked: HashMap<SharedString, HashSet<SharedString>>,
	pub(crate) steer: Option<ApprovalSteer>,
}

impl ApprovalUi {
	pub(crate) fn new() -> Self {
		Self { unchecked: HashMap::new(), steer: None }
	}

	pub(crate) fn reset(&mut self) {
		self.unchecked.clear();
		self.steer = None;
	}

	/// Drops UI state for approval cards that are no longer waiting on the desk.
	pub(crate) fn prune(&mut self, live_ids: &[SharedString]) {
		self.unchecked.retain(|id, _| live_ids.contains(id));
		if self.steer.as_ref().is_some_and(|s| !live_ids.contains(&s.id)) {
			self.steer = None;
		}
	}

	/// True unless the learner explicitly unchecked `item_id` on `approval_id`.
	pub(crate) fn is_item_checked(&self, approval_id: &SharedString, item_id: &SharedString) -> bool {
		self.unchecked.get(approval_id).is_none_or(|off| !off.contains(item_id))
	}

	/// Ordered list of currently checked item ids for `approval_id`.
	pub(crate) fn selected_ids(&self, approval_id: &SharedString, items: &[PlanApprovalItem]) -> Vec<String> {
		items.iter().filter(|item| self.is_item_checked(approval_id, &item.id)).map(|item| item.id.to_string()).collect()
	}

	/// Active steering field if `approval_id` currently has its inline steering box open.
	pub(crate) fn steering_field(&self, approval_id: &SharedString) -> Option<&Entity<InputState>> {
		self.steer.as_ref().filter(|s| &s.id == approval_id).map(|s| &s.field)
	}
}

impl LessonPage {
	/// True while an approval card's inline "Instead…" / "Do it differently" box is open.
	pub(crate) fn is_steering_approval(&self) -> bool {
		self.approvals.steer.is_some()
	}

	/// Toggles one checkable step on a waiting Plan Card.
	pub(crate) fn toggle_plan_item(&mut self, approval_id: SharedString, item_id: SharedString, cx: &mut Context<Self>) {
		let off = self.approvals.unchecked.entry(approval_id).or_default();
		if !off.remove(&item_id) {
			off.insert(item_id);
		}
		cx.notify();
	}

	/// Opens the inline steering input for `approval_id` and focuses it.
	pub(crate) fn open_approval_steer(&mut self, approval_id: SharedString, placeholder: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		let field = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
		field.update(cx, |input, cx| input.focus(window, cx));
		let _sub = cx.subscribe_in(&field, window, |page, _, event: &InputEvent, window, cx| match event {
			InputEvent::PressEnter { .. } => page.submit_approval_steer(window, cx),
			InputEvent::Change => cx.notify(),
			_ => {}
		});
		self.approvals.steer = Some(ApprovalSteer { id: approval_id, field, back_to, _sub });
		cx.notify();
	}

	/// Closes the inline steering input without sending and returns focus.
	pub(crate) fn close_approval_steer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(steer) = self.approvals.steer.take() else { return };
		window.focus(&steer.back_to, cx);
		cx.notify();
	}

	/// Sends the learner's steering note as `{ allow: false, message }` and closes the inline box.
	pub(crate) fn submit_approval_steer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some((id, message)) = self.approvals.steer.as_ref().map(|steer| {
			let text = steer.field.read(cx).value().trim().to_owned();
			(steer.id.clone(), text)
		}) else {
			return;
		};
		if message.is_empty() {
			return;
		}
		if let Some(steer) = self.approvals.steer.take() {
			window.focus(&steer.back_to, cx);
		}
		self.send_approval(id, false, Some(message), None, cx);
	}

	/// Approves a Plan Card with its currently checked step ids (refusing when items exist and none are checked).
	pub(crate) fn approve_plan(&mut self, approval_id: SharedString, cx: &mut Context<Self>) {
		let selected = self.work.as_ref().and_then(|work| {
			let card = work.approvals.iter().find(|a| a.id == approval_id)?;
			match &card.kind {
				ApprovalKind::Plan { items, .. } if !items.is_empty() => {
					let chosen = self.approvals.selected_ids(&approval_id, items);
					Some(Some(chosen))
				}
				ApprovalKind::Plan { .. } => Some(None),
				ApprovalKind::Permission { .. } => None,
			}
		});
		let Some(selected_ids) = selected else { return };
		if selected_ids.as_ref().is_some_and(Vec::is_empty) {
			return;
		}
		self.approvals.unchecked.remove(&approval_id);
		if self.approvals.steer.as_ref().is_some_and(|s| s.id == approval_id) {
			self.approvals.steer = None;
		}
		self.send_approval(approval_id, true, None, selected_ids, cx);
	}

	/// Answers a permission approval card with plain Allow or Deny, or cancels a Plan Card.
	pub(crate) fn answer_allow(&mut self, approval_id: SharedString, allow: bool, cx: &mut Context<Self>) {
		self.approvals.unchecked.remove(&approval_id);
		if self.approvals.steer.as_ref().is_some_and(|s| s.id == approval_id) {
			self.approvals.steer = None;
		}
		self.send_approval(approval_id, allow, None, None, cx);
	}
}
