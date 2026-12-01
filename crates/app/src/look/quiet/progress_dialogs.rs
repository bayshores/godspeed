//! Quiet's modal dialogs on the Progress page: "Move lesson to another space", "Delete lesson?"
//! (with optional graph-trace removal checkbox), and the Vault note Markdown preview dialog.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::progress::PAGE;
use crate::kit::dialog::{self, Card};
use crate::kit::files_tab::model::file_browser_name;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::progress::{ProgressModel, ProgressPage};
use crate::pages::progress_actions::ProgressDialogKind;

/// Draws the open Progress modal dialog (Move lesson, Delete lesson, or Vault note preview).
pub(super) fn progress_dialog(model: &ProgressModel, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	model.page.update(cx, |page, cx| page.prune_dialog(window, cx));
	let state = model.page.read(cx);
	let modal = state.actions.dialog.as_ref()?;
	let open = modal.open.clone();
	let busy = modal.busy;
	let error = modal.error.clone();
	let page = model.page.clone();
	let on_close = move |window: &mut Window, cx: &mut App| page.update(cx, |p, cx| p.close_dialog(window, cx));

	match &modal.kind {
		ProgressDialogKind::MoveLesson { title, from, target, .. } => {
			let view = MoveView { open: &open, title: title.clone(), from: from.clone(), target: target.clone(), busy, error };
			Some(draw_move_dialog(model, view, on_close, window, cx))
		}
		ProgressDialogKind::DeleteLesson { title, remove_traces, .. } => {
			let view = DeleteView { open: &open, title: title.clone(), remove_traces: *remove_traces, busy, error };
			Some(draw_delete_dialog(&model.page, view, on_close, window, cx))
		}
		ProgressDialogKind::NotePreview { name, body, loading, error: note_err, scroll, .. } => {
			let view = NoteView { open: &open, name: name.clone(), body: body.clone(), loading: *loading, error: note_err.clone(), scroll: scroll.clone() };
			Some(draw_note_dialog(&model.page, view, on_close, window, cx))
		}
	}
}

struct MoveView<'a> {
	open: &'a dialog::Open,
	title: SharedString,
	from: Option<SharedString>,
	target: Option<SharedString>,
	busy: bool,
	error: Option<SharedString>,
}

fn draw_move_dialog(model: &ProgressModel, view: MoveView<'_>, on_close: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
	let MoveView { open, title, from, target, busy, error } = view;
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let mut options: Vec<(Option<SharedString>, SharedString, Option<usize>)> = model
		.open_spaces
		.iter()
		.map(|s| (Some(s.id.clone()), s.name.clone(), Some(s.color_index)))
		.collect();
	options.push((None, SharedString::from("No space"), None));

	let rows = options.into_iter().enumerate().map(|(at, (id, name, color))| {
		let picked = target == id;
		let is_current = from == id;
		let p = model.page.clone();
		let chosen = id.clone();
		let radio = div()
			.size(px(16.))
			.flex_none()
			.rounded_full()
			.bg(if picked { bar.ink } else { bar.border })
			.flex()
			.items_center()
			.justify_center()
			.when(picked, |el| el.child(div().size(px(6.)).rounded_full().bg(bar.fill)));
		let note = is_current.then(|| Words::new("current", Role::Ui, bar.muted).named(PAGE, &format!("move-cur-{at}")));
		let mut row = Key::new(ctl(PAGE, &format!("move-opt-{at}")), KeyKind::Bar)
			.w_full()
			.h(px(36.))
			.px(px(8.))
			.gap(px(10.))
			.disabled(busy)
			.child(radio)
			.children(color.map(|c| square(c, cx)))
			.child(div().flex_1().min_w_0().flex().child(Words::new(name, Role::Body, bar.ink).named(PAGE, &format!("move-opt-{at}")).cut()))
			.children(note);
		if !busy {
			row = row.on_click(move |_, _, cx| p.update(cx, |page, cx| page.set_move_target(chosen.clone(), cx)));
		}
		row
	});

	let cancel_p = model.page.clone();
	let confirm_p = model.page.clone();
	let same = target == from;
	let mut cancel = dialog::plain_key(PAGE, "move-cancel", dialog::CANCEL, cx).disabled(busy);
	let mut confirm = dialog::main_key(PAGE, "move-confirm", "Move", cx).disabled(busy || same);
	if !busy {
		cancel = cancel.on_click(move |_, window, cx| cancel_p.update(cx, |p, cx| p.close_dialog(window, cx)));
	}
	if !(busy || same) {
		confirm = confirm.on_click(move |_, window, cx| confirm_p.update(cx, |p, cx| p.confirm_dialog(window, cx)));
	}
	let err = error.map(|msg| Words::new(msg, Role::Ui, bar.wrong).named(PAGE, "move-error").wraps());
	let body = v_flex()
		.w_full()
		.gap(px(12.))
		.child(Words::new(title, Role::Body, bar.ink).named(PAGE, "move-title").cut())
		.child(v_flex().w_full().gap(px(2.)).children(rows))
		.child(
			Words::new(
				"Its facts leave the current space's graph (facts another lesson or file also taught stay) and are rebuilt in the new space's graph. Rebuilding is done by your agent.",
				Role::Ui,
				bar.muted,
			)
			.named(PAGE, "move-note")
			.wraps(),
		)
		.children(err)
		.child(h_flex().w_full().justify_end().gap(px(8.)).child(cancel).child(confirm))
		.into_any_element();
	let card = Card { name: "move-lesson", title: SharedString::from("Move lesson to another space"), width: dialog::width(tokens.dialog.width, window, cx), body };
	dialog::draw(open, card, on_close, window, cx)
}

struct DeleteView<'a> {
	open: &'a dialog::Open,
	title: SharedString,
	remove_traces: bool,
	busy: bool,
	error: Option<SharedString>,
}

fn draw_delete_dialog(page: &Entity<ProgressPage>, view: DeleteView<'_>, on_close: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
	let DeleteView { open, title, remove_traces, busy, error } = view;
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let toggle_p = page.clone();
	let box_mark = div()
		.size(px(18.))
		.flex_none()
		.rounded(px(2.))
		.bg(if remove_traces { bar.ink } else { bar.border })
		.flex()
		.items_center()
		.justify_center()
		.when(remove_traces, |el| el.child(Icon::new(IconName::Check).size(px(12.)).text_color(bar.fill)));
	let mut traces_row = Key::new(ctl(PAGE, "delete-traces"), KeyKind::Bar)
		.w_full()
		.py(px(6.))
		.px(px(6.))
		.gap(px(10.))
		.disabled(busy)
		.child(box_mark)
		.child(div().flex_1().min_w_0().child(Words::new("Also remove what it added to the graph", Role::Body, bar.ink).named(PAGE, "delete-traces").wraps()));
	if !busy {
		traces_row = traces_row.on_click(move |_, _, cx| toggle_p.update(cx, ProgressPage::toggle_delete_traces));
	}

	let cancel_p = page.clone();
	let confirm_p = page.clone();
	let mut cancel = dialog::plain_key(PAGE, "delete-cancel", dialog::CANCEL, cx).disabled(busy);
	let mut confirm = dialog::danger_key(PAGE, "delete-confirm", "Delete lesson", cx).pending(busy);
	if !busy {
		cancel = cancel.on_click(move |_, window, cx| cancel_p.update(cx, |p, cx| p.close_dialog(window, cx)));
		confirm = confirm.on_click(move |_, window, cx| confirm_p.update(cx, |p, cx| p.confirm_dialog(window, cx)));
	}
	let err = error.map(|msg| Words::new(msg, Role::Ui, bar.wrong).named(PAGE, "delete-error").wraps());
	let body = v_flex()
		.w_full()
		.gap(px(12.))
		.child(Words::new(title, Role::Body, bar.ink).named(PAGE, "delete-name").cut())
		.child(traces_row)
		.child(Words::new("This cannot be undone.", Role::Body, bar.muted).named(PAGE, "delete-permanent"))
		.children(err)
		.child(h_flex().w_full().justify_end().gap(px(8.)).child(cancel).child(confirm))
		.into_any_element();
	let card = Card { name: "delete-lesson", title: SharedString::from("Delete lesson?"), width: dialog::width(tokens.dialog.width, window, cx), body };
	dialog::draw(open, card, on_close, window, cx)
}

struct NoteView<'a> {
	open: &'a dialog::Open,
	name: SharedString,
	body: Option<Entity<crate::reading::TeacherText>>,
	loading: bool,
	error: Option<SharedString>,
	scroll: gpui_kit::ScrollHandle,
}

fn draw_note_dialog(page: &Entity<ProgressPage>, view: NoteView<'_>, on_close: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
	let NoteView { open, name, body, loading, error, scroll } = view;
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let inner: AnyElement = if loading {
		Words::new("Reading note...", Role::Body, bar.muted).named(PAGE, "note-loading").into_any_element()
	} else if let Some(msg) = error {
		Words::new(msg, Role::Ui, bar.wrong).named(PAGE, "note-error").wraps().into_any_element()
	} else if let Some(text) = body {
		// On Paper light, TeacherText draws in dark body ink; set it on a paper sheet inside the dark dialog.
		div()
			.w_full()
			.when(tokens.is_light, |el| el.p(px(12.)).bg(tokens.surface.sheet))
			.child(text)
			.into_any_element()
	} else {
		Words::new("Empty note.", Role::Body, bar.muted).named(PAGE, "note-empty").into_any_element()
	};
	let max_h = (window.viewport_size().height - px(260.)).max(px(200.));
	let scrollable = div()
		.id(reg("scroll:progress:note-preview"))
		.w_full()
		.max_h(max_h)
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.child(inner)
		.test_support();
	let reveal_p = page.clone();
	let open_p = page.clone();
	let done_p = page.clone();
	let foot = h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(
			h_flex()
				.gap(px(6.))
				.child(dialog::quiet_key(PAGE, "note-reveal", format!("Show in {}", file_browser_name()), cx).on_click(move |_, _, cx| reveal_p.update(cx, |p, cx| p.launch_note_path(true, cx))))
				.child(dialog::quiet_key(PAGE, "note-open-ext", "Open", cx).on_click(move |_, _, cx| open_p.update(cx, |p, cx| p.launch_note_path(false, cx)))),
		)
		.child(dialog::plain_key(PAGE, "note-done", "Done", cx).on_click(move |_, window, cx| done_p.update(cx, |p, cx| p.close_dialog(window, cx))));
	let content = v_flex().w_full().gap(px(16.)).child(scrollable).child(foot).into_any_element();
	let card = Card { name: "note-preview", title: name, width: dialog::width(px(620.), window, cx), body: content };
	dialog::draw(open, card, on_close, window, cx)
}
