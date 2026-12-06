//! Approval card interaction state for `LessonPage`: per-Plan-Card checkbox toggles, inline
//! "Instead…" / "Do it differently" steering field, and dispatch to `send_approval`.

use std::collections::{HashMap, HashSet};

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Context, Entity, FocusHandle, SharedString, Subscription, Window};
use gs_services::turns::turn_runs::answer_approval;

use super::lesson::LessonPage;
use crate::bridge;
use crate::records::lesson_approvals::{ApprovalItem, ApprovalKind, PlanApprovalItem};

/// Page owning an `ApprovalUi` and a list of waiting desk approvals (`LessonPage` and `AskPage`).
pub(crate) trait ApprovalHost: Sized + 'static {
	fn approvals_ui(&self) -> &ApprovalUi;
	fn approvals_ui_mut(&mut self) -> &mut ApprovalUi;
	fn approval_items(&self) -> &[ApprovalItem];
	fn send_approval_answer(&mut self, approval_id: SharedString, allow: bool, message: Option<String>, selected_ids: Option<Vec<String>>, cx: &mut Context<Self>);

	/// Toggles one checkable step on a waiting Plan Card.
	fn toggle_approval_item(&mut self, approval_id: SharedString, item_id: SharedString, cx: &mut Context<Self>) {
		self.approvals_ui_mut().toggle_item(approval_id, item_id);
		cx.notify();
	}

	/// Opens the inline steering input for `approval_id` and focuses it.
	fn open_approval_steer(&mut self, approval_id: SharedString, placeholder: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		self.approvals_ui_mut().open_steer(approval_id, placeholder, window, cx, Self::submit_approval_steer);
		cx.notify();
	}

	/// Closes the inline steering input without sending and returns focus.
	fn close_approval_steer_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.approvals_ui_mut().close_steer(window, cx) {
			cx.notify();
		}
	}

	/// Sends the learner's steering note as `{ allow: false, message }` and closes the inline box.
	fn submit_approval_steer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some((id, message)) = self.approvals_ui_mut().take_steer_message(window, cx) else { return };
		self.send_approval_answer(id, false, Some(message), None, cx);
	}

	/// Approves a Plan Card with its checked step ids (refusing when items exist and none are checked).
	fn approve_plan_card(&mut self, approval_id: SharedString, cx: &mut Context<Self>) {
		let selected = match self.approval_items().iter().find(|a| a.id == approval_id).map(|c| &c.kind) {
			Some(ApprovalKind::Plan { items, .. }) if !items.is_empty() => Some(self.approvals_ui().selected_ids(&approval_id, items)),
			Some(ApprovalKind::Plan { .. }) => None,
			_ => return,
		};
		if selected.as_ref().is_some_and(Vec::is_empty) {
			return;
		}
		self.approvals_ui_mut().clear_card(&approval_id);
		self.send_approval_answer(approval_id, true, None, selected, cx);
	}

	/// Answers a permission approval card with plain Allow or Deny, or cancels a Plan Card.
	fn answer_approval_allow(&mut self, approval_id: SharedString, allow: bool, cx: &mut Context<Self>) {
		self.approvals_ui_mut().clear_card(&approval_id);
		self.send_approval_answer(approval_id, allow, None, None, cx);
	}
}

/// Active inline steering box ("Instead…" / "Do it differently") for one waiting approval card.
pub(crate) struct ApprovalSteer {
	pub(crate) id: SharedString,
	pub(crate) field: Entity<InputState>,
	back_to: FocusHandle,
	_sub: Subscription,
}

/// Interactive UI state for waiting permission and Plan approval cards (shared by `LessonPage`,
/// `CheatSheetPage`, and `AskPage`).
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

	/// Drops UI state for one answered approval card.
	pub(crate) fn clear_card(&mut self, approval_id: &SharedString) {
		self.unchecked.remove(approval_id);
		if self.steer.as_ref().is_some_and(|s| &s.id == approval_id) {
			self.steer = None;
		}
	}

	pub(crate) fn is_steering(&self) -> bool {
		self.steer.is_some()
	}

	/// True unless the learner explicitly unchecked `item_id` on `approval_id`.
	pub(crate) fn is_item_checked(&self, approval_id: &SharedString, item_id: &SharedString) -> bool {
		self.unchecked.get(approval_id).is_none_or(|off| !off.contains(item_id))
	}

	/// Toggles one checkable step on a waiting Plan Card.
	pub(crate) fn toggle_item(&mut self, approval_id: SharedString, item_id: SharedString) {
		let off = self.unchecked.entry(approval_id).or_default();
		if !off.remove(&item_id) {
			off.insert(item_id);
		}
	}

	/// Ordered list of currently checked item ids for `approval_id`.
	pub(crate) fn selected_ids(&self, approval_id: &SharedString, items: &[PlanApprovalItem]) -> Vec<String> {
		items.iter().filter(|item| self.is_item_checked(approval_id, &item.id)).map(|item| item.id.to_string()).collect()
	}

	/// Active steering field if `approval_id` currently has its inline steering box open.
	pub(crate) fn steering_field(&self, approval_id: &SharedString) -> Option<&Entity<InputState>> {
		self.steer.as_ref().filter(|s| &s.id == approval_id).map(|s| &s.field)
	}

	/// Opens and focuses the inline steering input for `approval_id`, calling `on_submit` on Enter.
	pub(crate) fn open_steer<T: 'static>(
		&mut self,
		approval_id: SharedString,
		placeholder: SharedString,
		window: &mut Window,
		cx: &mut Context<T>,
		on_submit: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
	) {
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		let field = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
		field.update(cx, |input, cx| input.focus(window, cx));
		let _sub = cx.subscribe_in(&field, window, move |page, _, event: &InputEvent, window, cx| match event {
			InputEvent::PressEnter { .. } => on_submit(page, window, cx),
			InputEvent::Change => cx.notify(),
			_ => {}
		});
		self.steer = Some(ApprovalSteer { id: approval_id, field, back_to, _sub });
	}

	/// Closes the inline steering input without sending and restores keyboard focus.
	pub(crate) fn close_steer(&mut self, window: &mut Window, cx: &mut App) -> bool {
		let Some(steer) = self.steer.take() else { return false };
		window.focus(&steer.back_to, cx);
		true
	}

	/// Extracts the trimmed steering note if non-empty, closes the box, and restores focus.
	pub(crate) fn take_steer_message(&mut self, window: &mut Window, cx: &mut App) -> Option<(SharedString, String)> {
		let (id, message) = self.steer.as_ref().map(|steer| {
			let text = steer.field.read(cx).value().trim().to_owned();
			(steer.id.clone(), text)
		})?;
		if message.is_empty() {
			return None;
		}
		if let Some(steer) = self.steer.take() {
			window.focus(&steer.back_to, cx);
		}
		Some((id, message))
	}
}

impl ApprovalHost for LessonPage {
	fn approvals_ui(&self) -> &ApprovalUi {
		&self.approvals
	}

	fn approvals_ui_mut(&mut self) -> &mut ApprovalUi {
		&mut self.approvals
	}

	fn approval_items(&self) -> &[ApprovalItem] {
		self.work.as_ref().map_or(&[], |work| work.approvals.as_slice())
	}

	fn send_approval_answer(&mut self, approval_id: SharedString, allow: bool, message: Option<String>, selected_ids: Option<Vec<String>>, cx: &mut Context<Self>) {
		self.send_approval(approval_id, allow, message, selected_ids, cx);
	}
}

impl LessonPage {
	/// True while an approval card's inline "Instead…" / "Do it differently" box is open.
	pub(crate) fn is_steering_approval(&self) -> bool {
		self.approvals.is_steering()
	}

	/// Closes the inline steering input without sending and returns focus.
	pub(crate) fn close_approval_steer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.close_approval_steer_box(window, cx);
	}

	/// Approves a Plan Card with its currently checked step ids (refusing when items exist and none are checked).
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn approve_plan(&mut self, approval_id: SharedString, cx: &mut Context<Self>) {
		self.approve_plan_card(approval_id, cx);
	}

	pub(super) fn send_approval(&mut self, approval_id: SharedString, allow: bool, message: Option<String>, selected_ids: Option<Vec<String>>, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else {
			if let Some(work) = &mut self.work {
				work.approvals.retain(|item| item.id != approval_id);
				if !work.turn_live && work.approvals.is_empty() && work.jobs.is_empty() {
					self.work = None;
				}
			}
			let step = if allow && selected_ids.is_some() {
				SharedString::from("Approved the plan")
			} else if allow {
				SharedString::from("Allowed the request")
			} else if message.is_some() {
				SharedString::from("Sent an alternative")
			} else {
				SharedString::from("Didn't run the request")
			};
			self.steps.push(step);
			self.tell_frame_work(cx);
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		if let Some(work) = &mut self.work {
			work.approvals.retain(|item| item.id != approval_id);
			if !work.turn_live && work.approvals.is_empty() && work.jobs.is_empty() {
				self.work = None;
			}
		}
		cx.notify();
		let (chat, id) = (chat_id.to_string(), approval_id.to_string());
		let _task = bridge::read(
			cx,
			"lesson-approval",
			move || answer_approval(&app, &chat, &id, allow, message, selected_ids),
			move |page, result, cx| match result {
				Ok(true) => {}
				Ok(false) => {
					eprintln!("[lesson] answer_approval returned false for {approval_id}; reloading work");
					page.reload_work(chat_id, cx);
				}
				Err(why) => {
					eprintln!("[lesson] answer_approval failed: {why}");
					page.reload_work(chat_id, cx);
				}
			},
		);
		_task.detach();
	}
}
