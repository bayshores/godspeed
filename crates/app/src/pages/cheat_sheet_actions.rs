//! Cheat Sheet Studio user actions: sending messages (with attachments and pointed region),
//! retrying, stopping, removing saved rules, remaking older sheets, Show in Finder / Print, and
//! answering `AskedOn::Sheet` Permission / Plan approval cards with inline steering.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext as _, Context, SharedString, Window};
use gs_base::base64;
use gs_core::messages::attachments::ChatAttachment;

use super::cheat_sheet::{CheatSheetPage, SheetApprovalSteer};
use crate::bridge;
use crate::derive::cheat_sheet::REMAKE_PROMPT;
use crate::records::cheat_sheet::{
	SheetMessageRecord, SheetStudioView, answer_sheet_approval, ask_sheet, remove_sheet_rule, retry_sheet, reveal_sheet_pdf, sheet_pdf_path, stop_sheet,
};
use crate::records::lesson_approvals::{ApprovalKind, PlanApprovalItem};

impl CheatSheetPage {
	/// Submits the writing box text, any attached files, and any pointed region to the sheet's agent.
	pub(crate) fn submit_box(&mut self, cx: &mut Context<Self>) {
		let Some(view) = self.view.ready().cloned() else { return };
		if self.busy_send || view.running.is_some() || view.newer {
			return;
		}
		let typed = self.writing.read(cx).text(cx).to_string();
		let trimmed = typed.trim().to_owned();
		let drafts = self.writing.update(cx, |box_, cx| box_.take_drafts(cx));
		let pointed = self.pointed.take();
		if trimmed.is_empty() && drafts.is_empty() && pointed.is_none() {
			return;
		}
		self.writing.update(cx, |box_, cx| box_.clear(cx));
		self.action_error = None;

		let Some(app) = self.app.clone() else {
			self.apply_local_ask(view, trimmed, pointed, cx);
			return;
		};

		let mut attachments: Vec<ChatAttachment> = Vec::with_capacity(drafts.len() + usize::from(pointed.is_some()));
		let region = if let Some(ref p) = pointed {
			attachments.push(ChatAttachment {
				name: p.file_name.to_string(),
				mime_type: "image/png".to_owned(),
				data: base64::encode(&p.png),
			});
			Some(p.region)
		} else {
			None
		};
		attachments.extend(drafts.iter().map(|d| d.attachment.clone()));

		let (sp, dl, expected_dl) = (view.space_id.to_string(), view.deadline_id.to_string(), view.deadline_id.clone());
		let restore_text = typed;
		self.busy_send = true;
		cx.notify();
		self._action = bridge::read(
			cx,
			"cheat-sheet-ask",
			move || ask_sheet(&app, &sp, &dl, trimmed, attachments, region),
			move |page, result, cx| {
				if page.deadline_id.as_ref() != Some(&expected_dl) {
					return;
				}
				page.busy_send = false;
				match result.and_then(|r| r) {
					Ok(()) => page.reload(cx),
					Err(why) => {
						eprintln!("[cheat-sheet] ask failed: {why}");
						page.action_error = Some(SharedString::from(why));
						if page.writing.read(cx).text(cx).trim().is_empty() && !restore_text.is_empty() {
							page.writing.update(cx, |box_, cx| box_.set_text(restore_text, cx));
						}
						if !drafts.is_empty() {
							page.writing.update(cx, |box_, cx| box_.restore_drafts(drafts, cx));
						}
						if page.pointed.is_none() {
							page.pointed = pointed;
						}
						cx.notify();
					}
				}
			},
		);
	}

	/// Fixed-snapshot fallback when submitting in headless tests.
	fn apply_local_ask(&mut self, mut view: SheetStudioView, text: String, pointed: Option<crate::derive::cheat_sheet::PointedRegion>, cx: &mut Context<Self>) {
		let id = SharedString::from(format!("local_{}", view.messages.len() + 1));
		view.messages.push(SheetMessageRecord::You {
			id: id.clone(),
			text: SharedString::from(text),
			files: Vec::new(),
			region: pointed.map(|p| p.region),
		});
		view.running = Some(id);
		view.error = None;
		self.view = crate::records::Read::Ready(view);
		self.chat_scroll.scroll_to_bottom();
		cx.notify();
	}

	/// Sends `REMAKE_PROMPT` for a sheet made by an older godspeed format (`OlderSheet`).
	pub(crate) fn remake_older(&mut self, cx: &mut Context<Self>) {
		let Some(view) = self.view.ready().cloned() else { return };
		if self.busy_send || view.running.is_some() || view.newer {
			return;
		}
		self.action_error = None;
		let Some(app) = self.app.clone() else {
			self.apply_local_ask(view, REMAKE_PROMPT.to_owned(), None, cx);
			return;
		};
		let (sp, dl, expected_dl) = (view.space_id.to_string(), view.deadline_id.to_string(), view.deadline_id.clone());
		self.busy_send = true;
		cx.notify();
		self._action = bridge::read(
			cx,
			"cheat-sheet-remake",
			move || ask_sheet(&app, &sp, &dl, REMAKE_PROMPT.to_owned(), Vec::new(), None),
			move |page, result, cx| {
				if page.deadline_id.as_ref() != Some(&expected_dl) {
					return;
				}
				page.busy_send = false;
				match result.and_then(|r| r) {
					Ok(()) => page.reload(cx),
					Err(why) => {
						eprintln!("[cheat-sheet] remake failed: {why}");
						page.action_error = Some(SharedString::from(why));
						cx.notify();
					}
				}
			},
		);
	}

	/// Retries the failed sheet run (`Try again`).
	pub(crate) fn retry_run(&mut self, cx: &mut Context<Self>) {
		let Some(view) = self.view.ready().cloned() else { return };
		if self.busy_send || view.running.is_some() {
			return;
		}
		self.action_error = None;
		let Some(app) = self.app.clone() else {
			let mut next = view;
			next.error = None;
			next.running = Some(SharedString::from("retry"));
			self.view = crate::records::Read::Ready(next);
			cx.notify();
			return;
		};
		let (sp, dl, expected_dl) = (view.space_id.to_string(), view.deadline_id.to_string(), view.deadline_id.clone());
		self.busy_send = true;
		cx.notify();
		self._action = bridge::read(
			cx,
			"cheat-sheet-retry",
			move || retry_sheet(&app, &sp, &dl),
			move |page, result, cx| {
				if page.deadline_id.as_ref() != Some(&expected_dl) {
					return;
				}
				page.busy_send = false;
				match result.and_then(|r| r) {
					Ok(()) => page.reload(cx),
					Err(why) => {
						eprintln!("[cheat-sheet] retry failed: {why}");
						page.action_error = Some(SharedString::from(why));
						cx.notify();
					}
				}
			},
		);
	}

	/// Stops the currently running sheet agent job.
	pub(crate) fn stop_run(&mut self, cx: &mut Context<Self>) {
		let Some(view) = self.view.ready().cloned() else { return };
		let Some(app) = self.app.clone() else {
			let mut next = view;
			next.running = None;
			next.approvals.clear();
			self.view = crate::records::Read::Ready(next);
			cx.notify();
			return;
		};
		let (dl, expected_dl) = (view.deadline_id.to_string(), view.deadline_id.clone());
		bridge::read(
			cx,
			"cheat-sheet-stop",
			move || stop_sheet(&app, &dl),
			move |page, result, cx| {
				if let Err(why) = result {
					eprintln!("[cheat-sheet] stop failed: {why}");
				}
				if page.deadline_id.as_ref() == Some(&expected_dl) {
					page.reload(cx);
				}
			},
		)
		.detach();
	}

	/// Removes one saved rule chip from this cheat sheet.
	pub(crate) fn remove_rule(&mut self, rule_text: SharedString, cx: &mut Context<Self>) {
		let Some(view) = self.view.ready().cloned() else { return };
		self.action_error = None;
		let Some(app) = self.app.clone() else {
			let mut next = view;
			next.rules.retain(|r| r.text != rule_text);
			self.view = crate::records::Read::Ready(next);
			cx.notify();
			return;
		};
		let (sp, dl, expected_dl, text) = (view.space_id.to_string(), view.deadline_id.to_string(), view.deadline_id.clone(), rule_text.to_string());
		bridge::read(
			cx,
			"cheat-sheet-remove-rule",
			move || remove_sheet_rule(&app, &sp, &dl, &text),
			move |page, result, cx| {
				if page.deadline_id.as_ref() != Some(&expected_dl) {
					return;
				}
				match result.and_then(|r| r) {
					Ok(()) => page.reload(cx),
					Err(why) => {
						eprintln!("[cheat-sheet] remove rule failed: {why}");
						page.action_error = Some(SharedString::from(why));
						cx.notify();
					}
				}
			},
		)
		.detach();
	}

	/// Reveals the current sheet PDF in the OS file manager (`Show in Finder`).
	pub(crate) fn reveal_current(&mut self, cx: &mut Context<Self>) {
		let Some(view) = self.view.ready() else { return };
		let Some(current) = view.current() else { return };
		let Some(app) = self.app.clone() else { return };
		let (sp, dl, expected_dl, n) = (view.space_id.to_string(), view.deadline_id.to_string(), view.deadline_id.clone(), current.n);
		self.action_error = None;
		bridge::read(
			cx,
			"cheat-sheet-reveal",
			move || reveal_sheet_pdf(&app, &sp, &dl, n),
			move |page, result, cx| {
				if page.deadline_id.as_ref() != Some(&expected_dl) {
					return;
				}
				if let Err(why) = result.and_then(|r| r) {
					eprintln!("[cheat-sheet] reveal failed: {why}");
					page.action_error = Some(SharedString::from(why));
					cx.notify();
				}
			},
		)
		.detach();
	}

	/// Prints the current sheet PDF via the native PDFKit print sheet (Mac) or OS PDF viewer.
	pub(crate) fn print_current(&mut self, window: &Window, cx: &mut Context<Self>) {
		if self.printing {
			return;
		}
		let Some(view) = self.view.ready() else { return };
		let Some(current) = view.current() else { return };
		let Some(app) = self.app.clone() else { return };
		let (sp, dl, expected_dl, n) = (view.space_id.to_string(), view.deadline_id.to_string(), view.deadline_id.clone(), current.n);
		let window_handle = window.window_handle();
		self.printing = true;
		self.action_error = None;
		cx.notify();
		bridge::read(
			cx,
			"cheat-sheet-print",
			move || sheet_pdf_path(&app, &sp, &dl, n),
			move |page, result, cx| {
				if page.deadline_id.as_ref() != Some(&expected_dl) {
					return;
				}
				page.printing = false;
				let printed = result.and_then(|r| r).and_then(|path| {
					window_handle
						.update(cx, |_, window, _| crate::os::print::print_pdf(window, &path))
						.map_err(|err| format!("The window is no longer open: {err}"))?
				});
				if let Err(why) = printed {
					eprintln!("[cheat-sheet] print failed: {why}");
					page.action_error = Some(SharedString::from(format!("Couldn't print: {why}")));
				}
				cx.notify();
			},
		)
		.detach();
	}

	/// True while an approval card's inline steering input is open.
	pub(crate) fn is_steering_approval(&self) -> bool {
		self.approval_steer.is_some()
	}

	pub(crate) fn is_plan_item_checked(&self, approval_id: &SharedString, item_id: &SharedString) -> bool {
		self.plan_unchecked.get(approval_id).is_none_or(|off| !off.contains(item_id))
	}

	pub(crate) fn toggle_plan_item(&mut self, approval_id: SharedString, item_id: SharedString, cx: &mut Context<Self>) {
		let off = self.plan_unchecked.entry(approval_id).or_default();
		if !off.remove(&item_id) {
			off.insert(item_id);
		}
		cx.notify();
	}

	pub(crate) fn open_approval_steer(&mut self, approval_id: SharedString, placeholder: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		let field = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
		field.update(cx, |input, cx| input.focus(window, cx));
		let _sub = cx.subscribe_in(&field, window, |page, _, event: &InputEvent, window, cx| match event {
			InputEvent::PressEnter { .. } => page.submit_approval_steer(window, cx),
			InputEvent::Change => cx.notify(),
			_ => {}
		});
		self.approval_steer = Some(SheetApprovalSteer { id: approval_id, field, back_to, _sub });
		cx.notify();
	}

	pub(crate) fn close_approval_steer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(steer) = self.approval_steer.take() else { return };
		window.focus(&steer.back_to, cx);
		cx.notify();
	}

	pub(crate) fn submit_approval_steer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some((id, message)) = self.approval_steer.as_ref().map(|steer| (steer.id.clone(), steer.field.read(cx).value().trim().to_owned())) else {
			return;
		};
		if message.is_empty() {
			return;
		}
		if let Some(steer) = self.approval_steer.take() {
			window.focus(&steer.back_to, cx);
		}
		self.send_approval(id, false, Some(message), cx);
	}

	pub(crate) fn approve_plan(&mut self, approval_id: SharedString, cx: &mut Context<Self>) {
		let items: Option<Vec<PlanApprovalItem>> = self.view.ready().and_then(|view| {
			let card = view.approvals.iter().find(|a| a.id == approval_id)?;
			match &card.kind {
				ApprovalKind::Plan { items, .. } => Some(items.clone()),
				ApprovalKind::Permission { .. } => None,
			}
		});
		let Some(items) = items else { return };
		let chosen: Vec<&str> = items.iter().filter(|s| self.is_plan_item_checked(&approval_id, &s.id)).map(|s| s.label.as_ref()).collect();
		if !items.is_empty() && chosen.is_empty() {
			return;
		}
		let note = (!items.is_empty() && chosen.len() < items.len()).then(|| format!("Proceed only with: {}", chosen.join(", ")));
		self.plan_unchecked.remove(&approval_id);
		if self.approval_steer.as_ref().is_some_and(|s| s.id == approval_id) {
			self.approval_steer = None;
		}
		self.send_approval(approval_id, true, note, cx);
	}

	pub(crate) fn answer_allow(&mut self, approval_id: SharedString, allow: bool, cx: &mut Context<Self>) {
		self.plan_unchecked.remove(&approval_id);
		if self.approval_steer.as_ref().is_some_and(|s| s.id == approval_id) {
			self.approval_steer = None;
		}
		self.send_approval(approval_id, allow, None, cx);
	}

	fn send_approval(&mut self, approval_id: SharedString, allow: bool, message: Option<String>, cx: &mut Context<Self>) {
		let Some(mut view) = self.view.ready().cloned() else { return };
		view.approvals.retain(|a| a.id != approval_id);
		let deadline_id = view.deadline_id.clone();
		self.view = crate::records::Read::Ready(view);
		cx.notify();

		let Some(app) = self.app.clone() else { return };
		let (dl, expected_dl, id) = (deadline_id.to_string(), deadline_id, approval_id.to_string());
		bridge::read(
			cx,
			"cheat-sheet-approval",
			move || answer_sheet_approval(&app, &dl, &id, allow, message),
			move |page, result, cx| {
				if page.deadline_id.as_ref() != Some(&expected_dl) {
					return;
				}
				match result {
					Ok(true) => {}
					Ok(false) => {
						eprintln!("[cheat-sheet] approval {approval_id} no longer waiting; reloading");
						page.reload(cx);
					}
					Err(why) => {
						eprintln!("[cheat-sheet] approval failed: {why}");
						page.reload(cx);
					}
				}
			},
		)
		.detach();
	}
}
