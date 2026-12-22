//! Helper state and methods split out of `pages/progress.rs`: the space's mock dialog and the
//! enlarged right-file view.

use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, FocusHandle, Pixels, SharedString, Task, Window, div};

use super::Place;
use super::progress::ProgressPage;
use crate::bridge;
use crate::frame::Frame;
use crate::kit::deadlines::model::{MINUTES_RANGE, QUESTIONS_RANGE, clamp_step};
use crate::kit::dialog::{Modal, Open};
use crate::kit::lesson::figure::enlarged_page;
use crate::kit::lesson::focus::{Shows, focus_over};
use crate::kit::pan_zoom::FitView;
use crate::later::update_later;
use crate::records::deadlines_page::{create_space_mock_now, open_mock_id};

pub(super) struct NewMockModal {
	pub(super) questions: i64,
	pub(super) limited: bool,
	pub(super) minutes: i64,
}

pub(crate) struct NewMockDialogView {
	pub(crate) open: Open,
	pub(crate) questions: i64,
	pub(crate) limited: bool,
	pub(crate) minutes: i64,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
}

/// Active pan/zoom enlarged preview for a PDF page or image opened from the right `File` tab.
pub(super) struct EnlargedRightFile {
	pub(super) open: Open,
	pub(super) view: Entity<FitView>,
	pub(super) bytes: Arc<[u8]>,
}

impl ProgressPage {
	/// Opens the enlarged pan/zoom overlay for a rendered PDF page or image from the right `File` tab.
	pub(crate) fn enlarge_file(&mut self, bytes: Arc<[u8]>, window: &mut Window, cx: &mut Context<Self>) {
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		let view = cx.new(|_| FitView::new());
		self.enlarged_file = Some(EnlargedRightFile { open: Open::new(back_to, window, cx), view, bytes });
		cx.notify();
	}

	pub(crate) fn close_enlarged_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(enlarged) = &mut self.enlarged_file {
			enlarged.open.close(window, cx);
			cx.notify();
		}
	}

	/// Renders the enlarged right-file pan/zoom overlay while open or closing, pruning once gone.
	pub(crate) fn enlarged_over(&mut self, room_h: Pixels, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		if self.enlarged_file.as_ref().is_some_and(|e| e.open.gone(window, cx)) {
			self.enlarged_file = None;
		}
		let enlarged = self.enlarged_file.as_ref()?;
		let (open, view, bytes) = (enlarged.open.clone(), enlarged.view.clone(), enlarged.bytes.clone());
		let page = cx.entity();
		let close = move |window: &mut Window, cx: &mut App| page.update(cx, |p, cx| p.close_enlarged_file(window, cx));
		let shows = Shows { name: "file-focus", title: "Document".into() };
		let body = move |height, window: &mut Window, cx: &mut App| {
			enlarged_page((&bytes, true, None, &view), height, window, cx).unwrap_or_else(|| div().into_any_element())
		};
		Some(focus_over(&open, shows, room_h, body, close, window, cx))
	}

	/// Opens a space-level mock: checks off the UI thread for an unfinished space mock to resume,
	/// otherwise opens the format picker dialog.
	pub(crate) fn open_take_mock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(space_id) = self.space.clone() else { return };
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		let Some(app) = self.app.clone() else {
			self.open_new_mock_dialog(back_to, window, cx);
			return;
		};
		let (sp, win) = (space_id.to_string(), window.window_handle());
		self._mock_check = bridge::read(
			cx,
			"progress-check-space-mock",
			move || open_mock_id(&app, &sp, None),
			move |page, result, cx| {
				if page.space.as_ref() != Some(&space_id) {
					return;
				}
				match result.and_then(|read| read) {
					Ok(Some(mock_id)) => {
						if let Some(frame) = page.frame.upgrade() {
							let place = Place::Mock { space: space_id.clone(), mock: SharedString::from(mock_id) };
							cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(place, cx)));
						}
					}
					Ok(None) => {
						let entity = cx.entity();
						let focus = back_to.clone();
						update_later(win, entity, cx, move |p, window, cx| p.open_new_mock_dialog(focus, window, cx));
					}
					Err(why) => {
						// No new mock is offered over one that may wait.
						eprintln!("[progress] couldn't check space mocks for {space_id}: {why}");
						if let Some(frame) = page.frame.upgrade() {
							cx.defer(move |cx| frame.update(cx, Frame::mocks_unread));
						}
					}
				}
			},
		);
	}

	fn open_new_mock_dialog(&mut self, back_to: FocusHandle, window: &mut Window, cx: &mut Context<Self>) {
		let kind = NewMockModal { questions: 5, limited: false, minutes: 30 };
		self.mock_modal = Some(Modal::new(Open::new(back_to, window, cx), kind, Task::ready(())));
		cx.notify();
	}

	pub(crate) fn step_mock_questions(&mut self, delta: i64, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.mock_modal
			&& !modal.busy
		{
			modal.kind.questions = clamp_step(QUESTIONS_RANGE, modal.kind.questions + delta * QUESTIONS_RANGE.step);
			modal.error = None;
			cx.notify();
		}
	}

	pub(crate) fn set_mock_limited(&mut self, limited: bool, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.mock_modal
			&& !modal.busy
		{
			modal.kind.limited = limited;
			modal.error = None;
			cx.notify();
		}
	}

	pub(crate) fn step_mock_minutes(&mut self, delta: i64, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.mock_modal
			&& !modal.busy
		{
			modal.kind.minutes = clamp_step(MINUTES_RANGE, modal.kind.minutes + delta * MINUTES_RANGE.step);
			modal.error = None;
			cx.notify();
		}
	}

	pub(crate) fn close_mock_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if Modal::close_slot(&mut self.mock_modal, window, cx) {
			cx.notify();
		}
	}

	pub(crate) fn confirm_mock_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(space_id) = self.space.clone() else { return };
		let Some(modal) = &mut self.mock_modal else { return };
		if modal.busy || modal.open.closing() {
			return;
		}
		let questions = modal.kind.questions;
		let minutes = modal.kind.limited.then_some(modal.kind.minutes);
		let Some(app) = self.app.clone() else {
			modal.open.close(window, cx);
			if let Some(frame) = self.frame.upgrade() {
				let place = Place::Mock { space: space_id, mock: SharedString::from("mock_space") };
				cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(place, cx)));
			}
			cx.notify();
			return;
		};
		modal.busy = true;
		modal.error = None;
		let (sp, win) = (space_id.to_string(), window.window_handle());
		let task = bridge::read(
			cx,
			"progress-create-space-mock",
			move || create_space_mock_now(&app, &sp, questions, minutes),
			move |page, result, cx| match result.and_then(|r| r) {
				Ok(mock_id) => {
					let entity = cx.entity();
					update_later(win, entity, cx, move |p, window, cx| {
						if let Some(modal) = &mut p.mock_modal {
							modal.busy = false;
							modal.open.close(window, cx);
						}
						if let Some(frame) = p.frame.upgrade() {
							let place = Place::Mock { space: space_id.clone(), mock: SharedString::from(mock_id.clone()) };
							cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(place, cx)));
						}
						cx.notify();
					});
				}
				Err(why) => {
					if let Some(modal) = &mut page.mock_modal {
						modal.busy = false;
						modal.error = Some(SharedString::from(why));
					}
					cx.notify();
				}
			},
		);
		if let Some(modal) = &mut self.mock_modal {
			modal._task = task;
		}
		cx.notify();
	}
}
