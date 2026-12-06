//! Quiet's modal dialogs on the Progress page: "Move lesson to another space" (the lesson page's
//! own, from `kit::move_lesson`), "Delete lesson?" (with optional graph-trace removal checkbox), and
//! the Vault note Markdown preview dialog.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::progress::PAGE;
use crate::kit::choice::{ChoiceOption, segmented};
use crate::kit::deadlines::model::{MINUTES_RANGE, QUESTIONS_RANGE};
use crate::kit::delete_session::{DeleteSession, DeleteSessionActions, delete_session_dialog};
use crate::kit::dialog::{self, Card};
use crate::kit::files_tab::model::file_browser_name;
use crate::kit::move_lesson::{MoveActions, MoveLesson, move_lesson_dialog};
use crate::kit::reg;
use crate::kit::words::{Role, Words, in_role};
use crate::look::ActiveLook as _;
use crate::pages::progress::{ProgressModel, ProgressPage};
use crate::pages::progress_actions::ProgressDialogKind;
use crate::records::spaces::Space;

/// Draws the open Progress modal dialog (Move lesson, Delete lesson, or Vault note preview).
pub(super) fn progress_dialog(model: &ProgressModel, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	model.page.update(cx, |page, cx| page.prune_dialog(window, cx));
	let state = model.page.read(cx);
	let modal = state.actions.dialog.as_ref()?;
	let open = modal.open.clone();
	let busy = modal.busy;
	let error = modal.error.clone();
	let page = model.page.clone();
	let on_close = Rc::new(move |window: &mut Window, cx: &mut App| page.update(cx, |p, cx| p.close_dialog(window, cx)));

	match &modal.kind {
		ProgressDialogKind::MoveLesson { title, from, target, .. } => {
			let spaces: Vec<Space> = model.frame.read(cx).feed().read(cx).data().spaces.ready().into_iter().flatten().cloned().collect();
			let view = MoveLesson { open: &open, title: title.clone(), is_lesson: true, spaces: &spaces, from: from.clone(), target: target.clone(), busy, error };
			let (pick_page, confirm_page) = (model.page.clone(), model.page.clone());
			let acts = MoveActions {
				pick: Rc::new(move |target, _, cx| pick_page.update(cx, |p, cx| p.set_move_target(target, cx))),
				cancel: on_close,
				confirm: Rc::new(move |window, cx| confirm_page.update(cx, |p, cx| p.confirm_dialog(window, cx))),
			};
			Some(move_lesson_dialog(view, acts, window, cx))
		}
		ProgressDialogKind::DeleteLesson { title, remove_traces, .. } => {
			let view = DeleteSession { page: PAGE, open: &open, title: title.clone(), is_lesson: true, remove_traces: *remove_traces, busy, error };
			let (toggle_p, confirm_p) = (model.page.clone(), model.page.clone());
			let acts = DeleteSessionActions {
				toggle_traces: Rc::new(move |_, cx| toggle_p.update(cx, ProgressPage::toggle_delete_traces)),
				cancel: on_close,
				confirm: Rc::new(move |window, cx| confirm_p.update(cx, |p, cx| p.confirm_dialog(window, cx))),
			};
			Some(delete_session_dialog(view, acts, window, cx))
		}
		ProgressDialogKind::NotePreview { name, body, loading, error: note_err, scroll, .. } => {
			let view = NoteView { open: &open, name: name.clone(), body: body.clone(), loading: *loading, error: note_err.clone(), scroll: scroll.clone() };
			Some(draw_note_dialog(&model.page, view, move |window, cx| on_close(window, cx), window, cx))
		}
		ProgressDialogKind::NewMock { questions, limited, minutes } => {
			Some(draw_new_mock_dialog(&model.page, &open, (*questions, *limited, *minutes), (busy, error), move |window, cx| on_close(window, cx), window, cx))
		}
	}
}

fn draw_new_mock_dialog(
	page: &Entity<ProgressPage>,
	open: &dialog::Open,
	(questions, limited, minutes): (i64, bool, i64),
	(busy, error): (bool, Option<SharedString>),
	on_close: impl Fn(&mut Window, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (p_qm, p_qp, p_lim, p_mm, p_mp, p_cancel, p_start) = (page.clone(), page.clone(), page.clone(), page.clone(), page.clone(), page.clone(), page.clone());
	let time_pick = segmented(
		"mock-time",
		PAGE,
		vec![
			ChoiceOption { id: "mock-untimed".into(), label: "No limit".into() },
			ChoiceOption { id: "mock-timed".into(), label: "Timed".into() },
		],
		usize::from(limited),
		Rc::new(move |idx, _, cx| p_lim.update(cx, |p, cx| p.set_mock_limited(idx == 1, cx))),
		window,
		cx,
	);
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let q_row = h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(Words::new("Questions", Role::Body, bar.ink).named(PAGE, "mock-q-lbl"))
		.child(
			h_flex()
				.items_center()
				.gap(px(8.))
				.child(dialog::quiet_key(PAGE, "mock-q-dec", "−", cx).disabled(busy || questions <= QUESTIONS_RANGE.min).on_click(move |_, _, cx| p_qm.update(cx, |p, cx| p.step_mock_questions(-1, cx))))
				.child(Words::new(questions.to_string(), Role::Count, bar.ink).named(PAGE, "mock-q-val"))
				.child(dialog::quiet_key(PAGE, "mock-q-inc", "+", cx).disabled(busy || questions >= QUESTIONS_RANGE.max).on_click(move |_, _, cx| p_qp.update(cx, |p, cx| p.step_mock_questions(1, cx)))),
		);
	let time_row = h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(Words::new("Time limit", Role::Body, bar.ink).named(PAGE, "mock-time-lbl"))
		.child(time_pick);
	let min_row = limited.then(|| {
		h_flex()
			.w_full()
			.items_center()
			.justify_between()
			.gap(px(12.))
			.child(Words::new("Minutes", Role::Body, bar.ink).named(PAGE, "mock-m-lbl"))
			.child(
				h_flex()
					.items_center()
					.gap(px(8.))
					.child(dialog::quiet_key(PAGE, "mock-m-dec", "−", cx).disabled(busy || minutes <= MINUTES_RANGE.min).on_click(move |_, _, cx| p_mm.update(cx, |p, cx| p.step_mock_minutes(-1, cx))))
					.child(Words::new(format!("{minutes} min"), Role::Count, bar.ink).named(PAGE, "mock-m-val"))
					.child(dialog::quiet_key(PAGE, "mock-m-inc", "+", cx).disabled(busy || minutes >= MINUTES_RANGE.max).on_click(move |_, _, cx| p_mp.update(cx, |p, cx| p.step_mock_minutes(1, cx)))),
			)
	});
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, bar.wrong).named(PAGE, "mock-err").wraps());
	let foot = h_flex()
		.w_full()
		.items_center()
		.justify_end()
		.gap(px(8.))
		.child(dialog::quiet_key(PAGE, "mock-cancel", "Cancel", cx).disabled(busy).on_click(move |_, window, cx| p_cancel.update(cx, |p, cx| p.close_dialog(window, cx))))
		.child(dialog::main_key(PAGE, "mock-start", if busy { "Writing…" } else { "Write the mock" }, cx).disabled(busy).on_click(move |_, window, cx| p_start.update(cx, |p, cx| p.confirm_dialog(window, cx))));
	let content = v_flex()
		.w_full()
		.gap(px(14.))
		.child(Words::new("Write a practice mock from your weakest topics in this space.", Role::Ui, bar.muted).named(PAGE, "mock-desc").wraps())
		.child(q_row)
		.child(time_row)
		.children(min_row)
		.children(err_el)
		.child(foot)
		.into_any_element();
	let card = Card { name: "new-mock", title: "Take a mock".into(), width: dialog::width(px(440.), window, cx), body: content };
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
		let ink = if tokens.is_light { tokens.text.body } else { bar.ink };
		in_role(Role::Reading, ink, cx)
			.w_full()
			.when(tokens.is_light, |el| el.p(px(12.)).rounded(tokens.radius.block).bg(tokens.surface.sheet))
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
