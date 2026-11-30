//! Renders `AskedOn::Sheet` Permission and Plan approval cards inside `SheetChat` by reusing
//! `kit::lesson::approvals::approval_card_with`.

use std::rc::Rc;

use gpui_kit::{AnyElement, App, Entity, Window};

use super::PAGE;
use crate::kit::lesson::approvals::{ApprovalActions, ApprovalCardState, approval_card_with};
use crate::pages::cheat_sheet::CheatSheetPage;
use crate::records::lesson_approvals::{ApprovalItem, ApprovalKind};

/// Draws one waiting approval card (`Permission` or `Plan` with steering) for `CheatSheetPage`.
pub(crate) fn sheet_approval_card(page: &Entity<CheatSheetPage>, item: &ApprovalItem, at: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let state = {
		let read = page.read(cx);
		let checked = match &item.kind {
			ApprovalKind::Plan { items, .. } => items.iter().map(|s| read.is_plan_item_checked(&item.id, &s.id)).collect(),
			ApprovalKind::Permission { .. } => Vec::new(),
		};
		let steering = read.approval_steer.as_ref().filter(|s| s.id == item.id).map(|s| s.field.clone());
		ApprovalCardState { checked, steering }
	};
	let actions = ApprovalActions {
		on_allow: {
			let p = page.clone();
			Rc::new(move |id, allow, cx| p.update(cx, |page, cx| page.answer_allow(id, allow, cx)))
		},
		on_approve_plan: {
			let p = page.clone();
			Rc::new(move |id, cx| p.update(cx, |page, cx| page.approve_plan(id, cx)))
		},
		on_toggle_item: {
			let p = page.clone();
			Rc::new(move |aid, sid, cx| p.update(cx, |page, cx| page.toggle_plan_item(aid, sid, cx)))
		},
		on_open_steer: {
			let p = page.clone();
			Rc::new(move |id, hint, window, cx| p.update(cx, |page, cx| page.open_approval_steer(id, hint, window, cx)))
		},
		on_close_steer: {
			let p = page.clone();
			Rc::new(move |window, cx| p.update(cx, |page, cx| page.close_approval_steer(window, cx)))
		},
		on_submit_steer: {
			let p = page.clone();
			Rc::new(move |window, cx| p.update(cx, |page, cx| page.submit_approval_steer(window, cx)))
		},
	};
	approval_card_with(PAGE, item, at, state, actions, window, cx)
}
