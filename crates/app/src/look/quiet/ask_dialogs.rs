//! Modal dialogs owned by the unified Study hub: `"Start from facts"` graph picker, `"Move to
//! another space"` (`kit::move_lesson`), and `"Delete session?"` (`kit::delete_session`).

use std::rc::Rc;

use gpui_kit::{AnyElement, App, Entity, Window};

use crate::kit::ask::PAGE;
use crate::kit::ask::facts_picker::facts_picker_dialog;
use crate::kit::delete_session::{DeleteSession, DeleteSessionActions, delete_session_dialog};
use crate::kit::dialog;
use crate::kit::move_lesson::{MoveActions, MoveLesson, move_lesson_dialog};
use crate::pages::ask::AskPage;
use crate::pages::ask_actions::AskDialogKind;
use crate::records::spaces::Space;

/// Draws any open Study modal (`FactsPicker`, `MoveSession`, or `DeleteSession`) at the Frame layer.
pub(crate) fn study_modals(ask: &Entity<AskPage>, spaces: &[Space], window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if let Some(picker) = facts_picker_dialog(ask, window, cx) {
		return Some(picker);
	}
	ask.update(cx, |page, cx| dialog::Modal::prune_slot(&mut page.actions.dialog, window, cx));
	let state = ask.read(cx);
	let modal = state.actions.dialog.as_ref()?;
	let open = modal.open.clone();
	let busy = modal.busy;
	let error = modal.error.clone();
	let close_page = ask.clone();
	let on_close = Rc::new(move |window: &mut Window, cx: &mut App| {
		close_page.update(cx, |p, cx| {
			if dialog::Modal::close_slot(&mut p.actions.dialog, window, cx) {
				cx.notify();
			}
		});
	});

	match &modal.kind {
		AskDialogKind::MoveSession { title, is_lesson, from, target, .. } => {
			let view = MoveLesson { open: &open, title: title.clone(), is_lesson: *is_lesson, spaces, from: from.clone(), target: target.clone(), busy, error };
			let (pick_p, confirm_p) = (ask.clone(), ask.clone());
			let acts = MoveActions {
				pick: Rc::new(move |target, _, cx| pick_p.update(cx, |p, cx| p.set_move_target(target, cx))),
				cancel: on_close,
				confirm: Rc::new(move |window, cx| confirm_p.update(cx, |p, cx| p.confirm_dialog(window, cx))),
			};
			Some(move_lesson_dialog(view, acts, window, cx))
		}
		AskDialogKind::DeleteSession { title, is_lesson, remove_traces, .. } => {
			let view = DeleteSession { page: PAGE, open: &open, title: title.clone(), is_lesson: *is_lesson, remove_traces: *remove_traces, busy, error };
			let (toggle_p, confirm_p) = (ask.clone(), ask.clone());
			let acts = DeleteSessionActions {
				toggle_traces: Rc::new(move |_, cx| toggle_p.update(cx, AskPage::toggle_delete_traces)),
				cancel: on_close,
				confirm: Rc::new(move |window, cx| confirm_p.update(cx, |p, cx| p.confirm_dialog(window, cx))),
			};
			Some(delete_session_dialog(view, acts, window, cx))
		}
	}
}
