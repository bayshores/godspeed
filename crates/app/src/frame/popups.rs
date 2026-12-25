//! Pop-ups owned by the frame: how Search opens, the "Ask first" dialog for Close space and Delete
//! space, and the notice stack at the window's foot.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, SharedString, Task, Window};

use super::Frame;
use crate::later::update_later;
use crate::bridge;
use crate::kit::bar_sheet;
use crate::kit::dialog::{self, AskFirst, Open};
use crate::kit::notice::{NOTICE_FOR, NoticeKey, NoticeSpec};
use crate::kit::popup::{self, OnAction};
use crate::kit::search;
use crate::kit::space_dialogs;
use crate::pages::Place;
use crate::pages::space_dialog::SpaceDialogState;
use crate::records::spaces::Space;
use crate::view_state::space_edit_key;

/// Which destructive action an "Ask first" dialog is asking about.
pub(super) enum AskKind {
	DeleteSpace { id: SharedString, name: SharedString },
}

/// An "Ask first" confirmation dialog while open or leaving, with its single-send save guard.
pub(super) struct AskModal {
	open: Open,
	kind: AskKind,
	busy: bool,
	error: Option<SharedString>,
	_save: Task<()>,
}

impl Frame {
	/// Opens Search's sheet from its shortcut, the Mac's File menu or a page's narrow find. Its key
	/// is in the top bar, so the sheet opens only where the bar is drawn; first-run setup, which
	/// has no bar, does not bind the shortcut.
	pub(crate) fn show_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if !popup::open(search::SHEET, window, cx) {
			eprintln!("[search] Search did not open on {:?}: its key in the top bar is not drawn", self.place.shown());
		}
	}

	/// Closes the menus and pop-up cards of the page the window leaves for `next`, since the keys go
	/// to the new page. A sheet under the top bar is no part of a page, so it stays. It runs once the
	/// move has returned, as the move can come from one of the pop-ups.
	pub(super) fn close_menus_for(&self, next: &Place, cx: &mut Context<Self>) {
		if self.place.shown() != next {
			update_later(self.window, cx.entity(), cx, |_, window, cx| bar_sheet::close_others(window, cx));
		}
	}

	/// Opens the "Ask first" dialog to delete `id`.
	pub(crate) fn ask_delete_space(&mut self, id: SharedString, name: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		self.open_ask(AskKind::DeleteSpace { id, name }, window, cx);
	}

	fn open_ask(&mut self, kind: AskKind, window: &mut Window, cx: &mut Context<Self>) {
		let back_to = window.focused(cx).unwrap_or_else(|| self.focus.clone());
		self.ask = Some(AskModal { open: Open::new(back_to, window, cx), kind, busy: false, error: None, _save: Task::ready(()) });
		cx.notify();
	}

	/// Confirms the open "Ask first" dialog once; a second press while its save is out sends nothing.
	pub(crate) fn confirm_ask(&mut self, cx: &mut Context<Self>) {
		let Some(modal) = &mut self.ask else { return };
		if modal.busy || modal.open.closing() {
			return;
		}
		modal.busy = true;
		modal.error = None;
		let Some(app) = self.app.clone() else {
			cx.notify();
			return;
		};
		match &modal.kind {
			AskKind::DeleteSpace { id, .. } => {
				let space_id = id.clone();
				let id_str = space_id.to_string();
				let task = bridge::run(
					cx,
					"delete space",
					async move { gs_services::spaces::delete_space(&app, &id_str).await.map_err(|failure| failure.error) },
					move |frame, result, cx| frame.finish_delete_space(space_id, result, cx),
				);
				if let Some(modal) = &mut self.ask {
					modal._save = task;
				}
			}
		}
		cx.notify();
	}

	/// The space `place` leaves with when it is closed or deleted: a space's own page's, or a
	/// deadline's once its page has read it. A chat stays open when its space closes, so it has none
	/// here.
	pub(super) fn page_space<'a>(&self, place: &'a Place, cx: &'a App) -> Option<&'a SharedString> {
		match place {
			Place::Deadline(id) => self.deadline_detail.read(cx).space_of(id),
			place => place.space(),
		}
	}

	/// The shown page's space while the list has it closed.
	pub(super) fn shown_closed_space<'a>(&self, cx: &'a App) -> Option<&'a Space> {
		let id = self.page_space(self.place.shown(), cx)?;
		self.feed.read(cx).data().spaces.ready()?.iter().find(|space| space.id == *id && space.closed)
	}

	/// Shared post-close cleanup across the sidebar menu, gap card, and Edit space dialog.
	pub(crate) fn finish_closed_space(&mut self, space_id: SharedString, name: SharedString, color: usize, cx: &mut Context<Self>) {
		self.feed.update(cx, |feed, cx| feed.close_space(&space_id, cx));
		if self.page_space(self.place.shown(), cx) == Some(&space_id) {
			self.go_start(cx);
		}
		self.say_closed(space_id, &name, color, cx);
	}

	/// "Closed <name>." with Undo, which reopens the space, unless that notice is still up.
	fn say_closed(&mut self, space_id: SharedString, name: &str, color: usize, cx: &mut Context<Self>) {
		if self.closed_said.as_ref().is_some_and(|(said, notice)| *said == space_id && self.notices.up(*notice)) {
			return;
		}
		let frame = cx.entity();
		let reopen = space_id.clone();
		let undo: OnAction = Rc::new(move |_, cx| {
			frame.update(cx, |frame, cx| frame.reopen_space(reopen.clone(), cx));
		});
		let notice = self.notify_notice(NoticeSpec { space_color: Some(color), words: format!("Closed {name}.").into(), error: false, key: Some(NoticeKey { label: "Undo".into(), act: undo }) }, cx);
		self.closed_said = Some((space_id, notice));
	}

	/// The shown page's space was closed without this window, as by a change on disk: the window
	/// says so as its own close does, before it leaves.
	pub(super) fn say_shown_space_closed(&mut self, cx: &mut Context<Self>) {
		let closed = self.shown_closed_space(cx).map(|space| (space.id.clone(), space.name.clone(), space.color_index));
		if let Some((id, name, color)) = closed {
			self.say_closed(id, &name, color, cx);
		}
	}

	/// Shared post-delete cleanup: leaves the space and its chats, then drops what `view-state.json`
	/// kept for them, as a page keeps its views once more when the window leaves it.
	pub(crate) fn finish_deleted_space(&mut self, space_id: SharedString, lesson_ids: &[String], cx: &mut Context<Self>) {
		let deleted = |id: &str| lesson_ids.iter().any(|lesson| lesson == id);
		let leaves = self.page_space(self.place.shown(), cx) == Some(&space_id) || matches!(self.place.shown(), Place::SavedLesson(id) if deleted(id));
		self.feed.update(cx, |feed, cx| feed.drop_space(&space_id, cx));
		if leaves {
			self.go_start(cx);
		}
		self.forget_removed(deleted, cx);
		self.forget_return(|frame, place, cx| frame.page_space(place, cx) == Some(&space_id), cx);
		self.drop_lesson_drafts(lesson_ids, cx);
		self.drop_space_views(&space_id);
		// After the window left the page: leaving a mock sends its open answer once more.
		self.mock.update(cx, |mock, _| {
			if mock.space_id == space_id {
				mock.forget_answers();
			}
		});
	}

	fn finish_delete_space(&mut self, space_id: SharedString, result: Result<Result<Vec<String>, String>, String>, cx: &mut Context<Self>) {
		match result.and_then(|saved| saved) {
			Ok(lesson_ids) => {
				self.close_ask(cx);
				self.finish_deleted_space(space_id, &lesson_ids, cx);
			}
			Err(err) => {
				eprintln!("[space] couldn't delete {space_id}: {err}");
				if let Some(modal) = &mut self.ask {
					modal.busy = false;
					modal.error = Some(err.into());
				}
				cx.notify();
			}
		}
	}

	pub(crate) fn reopen_space(&mut self, space_id: SharedString, cx: &mut Context<Self>) {
		self.run_reopen_space(space_id, false, cx);
	}

	/// Reopens a closed space from the Menu or from under an empty space's Ask box, and navigates
	/// straight to it.
	pub(crate) fn reopen_and_open_space(&mut self, space_id: SharedString, cx: &mut Context<Self>) {
		self.run_reopen_space(space_id, true, cx);
	}

	fn run_reopen_space(&mut self, space_id: SharedString, navigate: bool, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else {
			if navigate {
				self.open_space(&space_id, cx);
			}
			return;
		};
		let id_str = space_id.to_string();
		self._reopen = bridge::read(
			cx,
			"reopen space",
			move || gs_services::spaces::update_space(&app, &id_str, &gs_json::json!({ "closed": false })).map(|_| ()).map_err(|failure| failure.error),
			move |frame, result, cx| match result.and_then(|saved| saved) {
				Ok(()) => {
					if navigate {
						frame.open_when_space_ready(space_id, cx);
					}
				}
				Err(err) => {
					eprintln!("[space] couldn't reopen {space_id}: {err}");
					frame.notify_notice(NoticeSpec { space_color: None, words: "Couldn't reopen that space. Try again.".into(), error: true, key: None }, cx);
				}
			},
		);
	}

	/// Opens the "Edit space" dialog from a space tab's menu.
	pub(crate) fn open_edit_space(&mut self, space_id: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		let back_to = window.focused(cx).unwrap_or_else(|| self.focus.clone());
		let open = Open::new(back_to, window, cx);
		let this = cx.weak_entity();
		let app = self.app.clone();
		let fallback = self.feed.read(cx).data().spaces.ready().and_then(|spaces| spaces.iter().find(|s| s.id == space_id).cloned());
		let kept = self.view_state.state().kept(&space_edit_key(&space_id)).cloned();
		let entity = cx.new(|cx| {
			let mut dialog = SpaceDialogState::new(this, app, space_id, fallback, open, window, cx);
			dialog.kept = kept;
			dialog.reload_edit(window, cx);
			dialog
		});
		let sub = cx.observe(&entity, |frame, dialog, cx| {
			if let Some((key, None)) = dialog.read(cx).unsaved_edit(cx) {
				frame.keep(key, None);
			}
			cx.notify();
		});
		self.space_dialog = Some(entity);
		self._space_dialog_sub = Some(sub);
		cx.notify();
	}

	/// Renders the open Edit space dialog, dropping it once its leave finishes.
	pub(super) fn space_dialog_drawn(&mut self, teacher: &SharedString, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		if self.space_dialog.as_ref().is_some_and(|d| d.read(cx).open.gone(window, cx)) {
			self.space_dialog = None;
			self._space_dialog_sub = None;
		}
		let dialog = self.space_dialog.as_ref()?;
		Some(space_dialogs::draw(dialog, teacher, window, cx))
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn space_dialog(&self) -> Option<&gpui_kit::Entity<SpaceDialogState>> {
		self.space_dialog.as_ref()
	}

	fn close_ask(&mut self, cx: &mut Context<Self>) {
		update_later(self.window, cx.entity(), cx, |frame, window, cx| {
			if let Some(modal) = &mut frame.ask {
				modal.open.close(window, cx);
			}
			cx.notify();
		});
	}

	/// Draws the open "Ask first" dialog, dropping it once its leave has ended.
	pub(super) fn ask_drawn(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		if self.ask.as_ref().is_some_and(|modal| modal.open.gone(window, cx)) {
			self.ask = None;
		}
		let modal = self.ask.as_ref()?;
		let ask = match &modal.kind {
			AskKind::DeleteSpace { name, .. } => AskFirst {
				name: "ask-space",
				title: format!("Delete {name}?").into(),
				body: dialog::DELETE_SPACE_BODY.into(),
				action: dialog::DELETE_SPACE_ACTION.into(),
				danger: true,
				busy: modal.busy,
				error: modal.error.clone(),
			},
		};
		let frame = cx.entity();
		let cancel = {
			let frame = frame.clone();
			move |window: &mut Window, cx: &mut App| {
				frame.update(cx, |frame, cx| {
					if let Some(modal) = &mut frame.ask
						&& !modal.busy
					{
						modal.open.close(window, cx);
					}
					cx.notify();
				});
			}
		};
		let confirm = move |_: &mut Window, cx: &mut App| frame.update(cx, Frame::confirm_ask);
		Some(dialog::ask_first(&modal.open, ask, cancel, confirm, window, cx))
	}

	/// The words of the notices on screen or leaving.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn notice_words(&self) -> Vec<SharedString> {
		self.notices.words()
	}

	/// Raises a notice at the window's foot and schedules its automatic leave.
	pub(crate) fn notify_notice(&mut self, spec: NoticeSpec, cx: &mut Context<Self>) -> u64 {
		let id = self.notices.push(spec, |id| Self::notice_timer(id, cx), cx);
		cx.notify();
		id
	}

	/// Takes notice `id` away after its time, unless the window is not in front then or setup covers
	/// it: the learner may not have seen it, so its time starts again as they come back
	/// (`window_switched`) or setup ends.
	fn notice_timer(id: u64, cx: &Context<Self>) -> Task<()> {
		cx.spawn(async move |frame, cx| {
			cx.background_executor().timer(NOTICE_FOR).await;
			frame
				.update(cx, |frame, cx| {
					if frame.in_front(cx) && frame.first_run.onboarding.is_none() {
						frame.dismiss_notice(id, cx);
					}
				})
				.unwrap_or_default();
		})
	}

	/// Starts the time of every notice again, as the learner gets to see them.
	pub(super) fn restart_notices(&mut self, cx: &Context<Self>) {
		self.notices.restart(|id| Self::notice_timer(id, cx));
	}

	/// Dismisses notice `id`, starting its leave animation.
	pub(crate) fn dismiss_notice(&mut self, id: u64, cx: &mut Context<Self>) {
		self.notices.leave(id, cx);
		cx.notify();
	}

	pub(super) fn notices_drawn(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		let corner = self.corner_drawn(window, cx);
		let frame = cx.entity();
		self.notices.draw_with_card(corner, move |id, cx| frame.update(cx, |frame, cx| frame.dismiss_notice(id, cx)), window, cx)
	}

	/// Whether an "Ask first" save is currently in flight, for tests.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn ask_busy(&self) -> bool {
		self.ask.as_ref().is_some_and(|modal| modal.busy)
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gpui_kit::{px, size};

	use super::*;
	use crate::frame::day_clock::tests::until;
	use crate::headless;
	use crate::records::feed::tests::scratch_app;

	#[test]
	fn a_model_or_effort_that_is_not_saved_raises_a_notice() {
		let (_scratch, app) = scratch_app();
		// A full folder where the file goes: nothing can be saved over it.
		std::fs::create_dir_all(app.paths.data.join("agent-folder.json").join("kept")).unwrap();
		let mut cx = headless::context();
		cx.allow_parking();
		let (_window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| cx.new(|cx| Frame::new(app, window, cx)));
		let feed = cx.update(|cx| frame.read(cx).feed().clone());
		cx.update(|cx| {
			feed.update(cx, |feed, cx| feed.pick_default_model(Some("opus".into()), cx));
		});
		until(&mut cx, "the notice about the model", |cx| {
			frame.read(cx).notice_words().iter().any(|words| words == "Couldn't change the model. Try again.") && feed.read(cx).data().models.default_model.is_none()
		});
		cx.update(|cx| {
			feed.update(cx, |feed, cx| feed.pick_default_effort(Some("high".into()), cx));
		});
		until(&mut cx, "the notice about the effort", |cx| {
			frame.read(cx).notice_words().iter().any(|words| words == "Couldn't change the effort. Try again.") && feed.read(cx).data().models.default_effort.is_none()
		});
	}
}
