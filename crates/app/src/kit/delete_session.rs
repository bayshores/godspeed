//! Shared "Delete lesson?" / "Delete chat?" confirmation dialog used by both Study's Sessions
//! sidebar and a space's Progress page.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, Window, div, px};

use super::ctl;
use super::dialog::{self, Card, Open};
use super::keys::{Key, KeyKind};
use super::popup::OnAction;
use super::words::{Role, Words};
use crate::look::ActiveLook as _;

/// What the delete-session confirmation dialog shows.
pub(crate) struct DeleteSession<'a> {
	pub(crate) page: &'static str,
	pub(crate) open: &'a Open,
	pub(crate) title: SharedString,
	pub(crate) is_lesson: bool,
	pub(crate) remove_traces: bool,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
}

/// Actions invoked by the delete-session dialog's checkbox and footer keys.
pub(crate) struct DeleteSessionActions {
	pub(crate) toggle_traces: OnAction,
	pub(crate) cancel: OnAction,
	pub(crate) confirm: OnAction,
}

/// Draws the "Delete lesson?" / "Delete chat?" modal dialog.
pub(crate) fn delete_session_dialog(view: DeleteSession<'_>, acts: DeleteSessionActions, window: &mut Window, cx: &mut App) -> AnyElement {
	let DeleteSession { page, open, title, is_lesson, remove_traces, busy, error } = view;
	let DeleteSessionActions { toggle_traces, cancel, confirm } = acts;
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;

	let traces_row = is_lesson.then(|| {
		let box_mark = div()
			.size(px(18.))
			.flex_none()
			.rounded(px(2.))
			.bg(if remove_traces { bar.ink } else { bar.border })
			.flex()
			.items_center()
			.justify_center()
			.when(remove_traces, |el| el.child(Icon::new(IconName::Check).size(px(12.)).text_color(bar.fill)));
		let mut row = Key::new(ctl(page, "delete-traces"), KeyKind::Bar)
			.w_full()
			.py(px(6.))
			.px(px(6.))
			.gap(px(10.))
			.disabled(busy)
			.child(box_mark)
			.child(div().flex_1().min_w_0().child(Words::new("Also remove what it added to the graph", Role::Body, bar.ink).named(page, "delete-traces").wraps()));
		if !busy {
			row = row.on_click(move |_, window, cx| toggle_traces(window, cx));
		}
		row
	});

	let confirm_label = if is_lesson { "Delete lesson" } else { "Delete chat" };
	let heading = if is_lesson { "Delete lesson?" } else { "Delete chat?" };
	let on_cancel = cancel.clone();
	let mut cancel_key = dialog::plain_key(page, "delete-cancel", dialog::CANCEL, cx).disabled(busy);
	let mut confirm_key = dialog::danger_key(page, "delete-confirm", confirm_label, cx).pending(busy);
	if !busy {
		cancel_key = cancel_key.on_click(move |_, window, cx| on_cancel(window, cx));
		confirm_key = confirm_key.on_click(move |_, window, cx| confirm(window, cx));
	}
	let err = error.map(|msg| Words::new(msg, Role::Ui, bar.wrong).named(page, "delete-error").wraps());
	let body = v_flex()
		.w_full()
		.gap(px(12.))
		.child(Words::new(title, Role::Body, bar.ink).named(page, "delete-name").cut())
		.children(traces_row)
		.child(Words::new("This cannot be undone.", Role::Body, bar.muted).named(page, "delete-permanent"))
		.children(err)
		.child(h_flex().w_full().justify_end().gap(px(8.)).child(cancel_key).child(confirm_key))
		.into_any_element();
	let name = if is_lesson { "delete-lesson" } else { "delete-session" };
	let card = Card { name, title: SharedString::from(heading), width: dialog::width(tokens.dialog.width, window, cx), body };
	dialog::draw(open, card, move |window, cx| cancel(window, cx), window, cx)
}
