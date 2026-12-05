//! Modal dialogs owned by the unified Study hub: `"Start from facts"` graph picker, `"Move to
//! another space"` (`kit::move_lesson`), and `"Delete session?"` (with optional graph-trace
//! checkbox for Lessons).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, Window, div, px};

use crate::kit::ask::PAGE;
use crate::kit::ask::facts_picker::facts_picker_dialog;
use crate::kit::ctl;
use crate::kit::dialog::{self, Card};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::move_lesson::{MoveActions, MoveLesson, move_lesson_dialog};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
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
	let on_close = move |window: &mut Window, cx: &mut App| {
		close_page.update(cx, |p, cx| {
			if dialog::Modal::close_slot(&mut p.actions.dialog, window, cx) {
				cx.notify();
			}
		});
	};

	match &modal.kind {
		AskDialogKind::MoveSession { title, is_lesson, from, target, .. } => {
			let view = MoveLesson { open: &open, title: title.clone(), is_lesson: *is_lesson, spaces, from: from.clone(), target: target.clone(), busy, error };
			let (pick_p, confirm_p) = (ask.clone(), ask.clone());
			let acts = MoveActions {
				pick: Rc::new(move |target, _, cx| pick_p.update(cx, |p, cx| p.set_move_target(target, cx))),
				cancel: Rc::new(on_close),
				confirm: Rc::new(move |window, cx| confirm_p.update(cx, |p, cx| p.confirm_dialog(window, cx))),
			};
			Some(move_lesson_dialog(view, acts, window, cx))
		}
		AskDialogKind::DeleteSession { title, is_lesson, remove_traces, .. } => {
			Some(draw_delete_dialog(ask, (&open, title.clone(), *is_lesson, *remove_traces, busy, error), on_close, window, cx))
		}
	}
}

fn draw_delete_dialog(
	ask: &Entity<AskPage>,
	(open, title, is_lesson, remove_traces, busy, error): (&dialog::Open, SharedString, bool, bool, bool, Option<SharedString>),
	on_close: impl Fn(&mut Window, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let traces_row = is_lesson.then(|| {
		let toggle_p = ask.clone();
		let box_mark = div()
			.size(px(18.))
			.flex_none()
			.rounded(px(2.))
			.bg(if remove_traces { bar.ink } else { bar.border })
			.flex()
			.items_center()
			.justify_center()
			.when(remove_traces, |el| el.child(Icon::new(IconName::Check).size(px(12.)).text_color(bar.fill)));
		let mut row = Key::new(ctl(PAGE, "delete-traces"), KeyKind::Bar)
			.w_full()
			.py(px(6.))
			.px(px(6.))
			.gap(px(10.))
			.disabled(busy)
			.child(box_mark)
			.child(div().flex_1().min_w_0().child(Words::new("Also remove what it added to the graph", Role::Body, bar.ink).named(PAGE, "delete-traces").wraps()));
		if !busy {
			row = row.on_click(move |_, _, cx| toggle_p.update(cx, AskPage::toggle_delete_traces));
		}
		row
	});

	let (cancel_p, confirm_p) = (ask.clone(), ask.clone());
	let confirm_label = if is_lesson { "Delete lesson" } else { "Delete chat" };
	let heading = if is_lesson { "Delete lesson?" } else { "Delete chat?" };
	let mut cancel = dialog::plain_key(PAGE, "delete-cancel", dialog::CANCEL, cx).disabled(busy);
	let mut confirm = dialog::danger_key(PAGE, "delete-confirm", confirm_label, cx).pending(busy);
	if !busy {
		cancel = cancel.on_click(move |_, window, cx| {
			cancel_p.update(cx, |p, cx| {
				if dialog::Modal::close_slot(&mut p.actions.dialog, window, cx) {
					cx.notify();
				}
			});
		});
		confirm = confirm.on_click(move |_, window, cx| confirm_p.update(cx, |p, cx| p.confirm_dialog(window, cx)));
	}
	let err = error.map(|msg| Words::new(msg, Role::Ui, bar.wrong).named(PAGE, "delete-error").wraps());
	let body = v_flex()
		.w_full()
		.gap(px(12.))
		.child(Words::new(title, Role::Body, bar.ink).named(PAGE, "delete-name").cut())
		.children(traces_row)
		.child(Words::new("This cannot be undone.", Role::Body, bar.muted).named(PAGE, "delete-permanent"))
		.children(err)
		.child(h_flex().w_full().justify_end().gap(px(8.)).child(cancel).child(confirm))
		.into_any_element();
	let card = Card { name: "delete-session", title: SharedString::from(heading), width: dialog::width(tokens.dialog.width, window, cx), body };
	dialog::draw(open, card, on_close, window, cx)
}
