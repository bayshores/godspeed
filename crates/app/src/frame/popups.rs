//! Pop-ups owned by the frame: Search lessons, the "Ask first" dialog for Close space and Delete
//! space, and the notice stack at the window's foot.

use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, SharedString, Subscription, Task, Window, px};

use super::Frame;
use crate::later::update_later;
use crate::bridge;
use crate::kit::dialog::{self, AskFirst, Open};
use crate::kit::notice::{NOTICE_FOR, NoticeSpec};
use crate::kit::popup::OnAction;
use crate::kit::search::{self, OnMove, OnPick, OnRetry, SearchView};
use crate::kit::space_dialogs;
use crate::pages::space_dialog::{SpaceDialogMode, SpaceDialogState};
use crate::pages::{Place, SpacePage};

/// The Search lessons palette while open or leaving.
pub(super) struct SearchModal {
	open: Open,
	field: Entity<InputState>,
	picked: usize,
	_field: Subscription,
}

/// Which destructive or hiding action an "Ask first" dialog is asking about.
pub(super) enum AskKind {
	CloseSpace { id: SharedString, name: SharedString, color_index: usize },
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
	/// Opens Search lessons from its key, the sidebar magnifier, or the app menu.
	pub(crate) fn show_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.search.as_ref().is_some_and(|modal| !modal.open.closing()) {
			return;
		}
		let back_to = window.focused(cx).unwrap_or_else(|| self.focus.clone());
		let open = Open::new(back_to, window, cx);
		let field = cx.new(|cx| InputState::new(window, cx).placeholder(search::PLACEHOLDER));
		field.update(cx, |field, cx| field.focus(window, cx));
		let _field = cx.subscribe_in(&field, window, |frame, _, event: &InputEvent, window, cx| match event {
			InputEvent::Change => {
				if let Some(modal) = &mut frame.search {
					modal.picked = 0;
					cx.notify();
				}
			}
			InputEvent::PressEnter { .. } => {
				let picked = frame.search.as_ref().map(|modal| (modal.field.read(cx).value().to_string(), modal.picked));
				if let Some((query, picked)) = picked
					&& let Some((session_id, is_talk)) = search::picked_id(&frame.feed, &query, picked, frame.now, cx)
				{
					frame.open_search_session(session_id, is_talk, window, cx);
				}
			}
			_ => {}
		});
		self.search = Some(SearchModal { open, field, picked: 0, _field });
		cx.notify();
	}

	fn open_search_session(&mut self, session_id: SharedString, is_talk: bool, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.search {
			modal.open.close(window, cx);
		}
		let target = if is_talk { Place::Study(Some(session_id)) } else { Place::SavedLesson(session_id) };
		self.go(target, cx);
	}

	/// Draws the Search sessions palette while open or leaving.
	pub(super) fn search_drawn(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		if self.search.as_ref().is_some_and(|modal| modal.open.gone(window, cx)) {
			self.search = None;
		}
		let modal = self.search.as_ref()?;
		let frame = cx.entity();
		let on_pick: OnPick = Rc::new({
			let frame = frame.clone();
			move |session_id, is_talk, window, cx| {
				frame.update(cx, |frame, cx| frame.open_search_session(session_id, is_talk, window, cx));
			}
		});
		let on_move: OnMove = Rc::new({
			let frame = frame.clone();
			move |at, cx| {
				frame.update(cx, |frame, cx| {
					if let Some(modal) = &mut frame.search {
						modal.picked = at;
						cx.notify();
					}
				});
			}
		});
		let on_retry: OnRetry = Rc::new({
			let feed = self.feed.clone();
			move |cx| feed.update(cx, |feed, cx| feed.read_lessons(cx))
		});
		let on_close: OnAction = Rc::new({
			let frame = frame.clone();
			move |window, cx| {
				frame.update(cx, |frame, cx| {
					if let Some(modal) = &mut frame.search {
						modal.open.close(window, cx);
					}
					cx.notify();
				});
			}
		});
		let feed = self.feed.clone();
		let view = SearchView { open: &modal.open, field: &modal.field, picked: modal.picked, feed: &feed, now_ms: self.now };
		let callbacks = search::Callbacks { on_pick, on_move, on_retry, on_close };
		Some(search::draw(view, callbacks, window, cx))
	}

	/// Opens the "Ask first" dialog to close `id`.
	pub(crate) fn ask_close_space(&mut self, id: SharedString, name: SharedString, color_index: usize, window: &mut Window, cx: &mut Context<Self>) {
		self.open_ask(AskKind::CloseSpace { id, name, color_index }, window, cx);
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
			AskKind::CloseSpace { id, name, color_index } => {
				let (space_id, space_name, color) = (id.clone(), name.clone(), *color_index);
				let id_str = space_id.to_string();
				let task = bridge::read(
					cx,
					"close space",
					move || gs_services::spaces::update_space(&app, &id_str, &gs_json::json!({ "closed": true })).map(|_| ()).map_err(|failure| failure.error),
					move |frame, result, cx| frame.finish_close_space(space_id, space_name, color, result, cx),
				);
				if let Some(modal) = &mut self.ask {
					modal._save = task;
				}
			}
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

	/// Shared post-close cleanup across the sidebar menu, gap card, and Edit space dialog.
	pub(crate) fn finish_closed_space(&mut self, space_id: SharedString, name: SharedString, color: usize, cx: &mut Context<Self>) {
		if self.place.shown().space() == Some(&space_id) {
			self.go(Place::Home, cx);
		}
		let frame = cx.entity();
		let reopen_id = space_id;
		let undo: OnAction = Rc::new(move |_, cx| {
			frame.update(cx, |frame, cx| frame.reopen_space(reopen_id.clone(), cx));
		});
		self.notify_notice(NoticeSpec { space_color: Some(color), words: format!("Closed {name}.").into(), error: false, undo: Some(undo) }, cx);
	}

	/// Shared post-delete cleanup: drops what `view-state.json` kept for the space and its lessons, and
	/// leaves the space.
	pub(crate) fn finish_deleted_space(&mut self, space_id: SharedString, lesson_ids: &[String], cx: &mut Context<Self>) {
		self.drop_lesson_drafts(lesson_ids, cx);
		self.drop_space_views(&space_id);
		if self.place.shown().space() == Some(&space_id) {
			self.go(Place::Home, cx);
		}
	}

	fn finish_close_space(&mut self, space_id: SharedString, name: SharedString, color: usize, result: Result<Result<(), String>, String>, cx: &mut Context<Self>) {
		match result.and_then(|saved| saved) {
			Ok(()) => {
				self.close_ask(cx);
				self.finish_closed_space(space_id, name, color, cx);
			}
			Err(err) => {
				eprintln!("[space] couldn't close {space_id}: {err}");
				if let Some(modal) = &mut self.ask {
					modal.busy = false;
					modal.error = Some(err.into());
				}
				cx.notify();
			}
		}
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

	/// Reopens a closed space from the sidebar "+ Add a space" menu and navigates straight to it.
	pub(crate) fn reopen_and_open_space(&mut self, space_id: SharedString, cx: &mut Context<Self>) {
		self.run_reopen_space(space_id, true, cx);
	}

	fn run_reopen_space(&mut self, space_id: SharedString, navigate: bool, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else {
			if navigate {
				self.go(Place::Space { id: space_id, page: SpacePage::Progress }, cx);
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
					frame.notify_notice(NoticeSpec { space_color: None, words: "Couldn't reopen that space. Try again.".into(), error: true, undo: None }, cx);
				}
			},
		);
	}

	/// Opens the "Add a space" dialog from the sidebar "+ Add a space" control.
	pub(crate) fn open_add_space(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.open_space_dialog(SpaceDialogMode::Create, window, cx);
	}

	/// Opens the "Edit space" dialog from a space header's pencil button.
	pub(crate) fn open_edit_space(&mut self, space_id: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		self.open_space_dialog(SpaceDialogMode::Edit { space_id }, window, cx);
	}

	fn open_space_dialog(&mut self, mode: SpaceDialogMode, window: &mut Window, cx: &mut Context<Self>) {
		let back_to = window.focused(cx).unwrap_or_else(|| self.focus.clone());
		let open = Open::new(back_to, window, cx);
		let this = cx.weak_entity();
		let app = self.app.clone();
		let fallback = match &mode {
			SpaceDialogMode::Edit { space_id } => self.feed.read(cx).data().spaces.ready().and_then(|spaces| spaces.iter().find(|s| &s.id == space_id).cloned()),
			SpaceDialogMode::Create => None,
		};
		let entity = cx.new(|cx| SpaceDialogState::new(this, app, mode, fallback, open, window, cx));
		let sub = cx.observe(&entity, |_, _, cx| cx.notify());
		self.space_dialog = Some(entity);
		self._space_dialog_sub = Some(sub);
		cx.notify();
	}

	/// Renders the open Add space / Edit space dialog, dropping it once its leave finishes.
	pub(super) fn space_dialog_drawn(&mut self, teacher: &SharedString, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		if self.space_dialog.as_ref().is_some_and(|d| d.read(cx).open.gone(window, cx)) {
			self.space_dialog = None;
			self._space_dialog_sub = None;
		}
		let dialog = self.space_dialog.as_ref()?;
		Some(space_dialogs::draw(dialog, teacher, window, cx))
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn space_dialog(&self) -> Option<&Entity<SpaceDialogState>> {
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
			AskKind::CloseSpace { name, .. } => AskFirst {
				name: "ask-space",
				title: format!("Close {name}?").into(),
				body: dialog::CLOSE_SPACE_BODY.into(),
				action: dialog::CLOSE_SPACE_ACTION.into(),
				danger: false,
				busy: modal.busy,
				error: modal.error.clone(),
			},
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

	/// Raises a notice at the window's foot and schedules its automatic leave.
	pub(crate) fn notify_notice(&mut self, spec: NoticeSpec, cx: &mut Context<Self>) -> u64 {
		let id = self.notices.push(
			spec,
			|id| {
				cx.spawn(async move |frame, cx| {
					cx.background_executor().timer(NOTICE_FOR).await;
					frame
						.update(cx, |frame, cx| {
							frame.dismiss_notice(id, cx);
						})
						.unwrap_or_default();
				})
			},
			cx,
		);
		cx.notify();
		id
	}

	/// Dismisses notice `id`, starting its leave animation.
	pub(crate) fn dismiss_notice(&mut self, id: u64, cx: &mut Context<Self>) {
		self.notices.leave(id, cx);
		cx.notify();
	}

	pub(super) fn notices_drawn(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		let max_w = (window.viewport_size().width - px(32.)).max(px(200.)).min(px(560.));
		let mut above = self.first_run_corner_cards(max_w, cx);
		above.extend(self.corner_cards_drawn(window, cx));
		let frame = cx.entity();
		self.notices.draw_with_above(above, move |id, cx| frame.update(cx, |frame, cx| frame.dismiss_notice(id, cx)), window, cx)
	}

	/// Whether Search lessons is currently open (not closing), for the self-test.
	pub(crate) fn search_open(&self) -> bool {
		self.search.as_ref().is_some_and(|modal| !modal.open.closing())
	}

	/// Whether an "Ask first" save is currently in flight, for tests.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn ask_busy(&self) -> bool {
		self.ask.as_ref().is_some_and(|modal| modal.busy)
	}

	/// The open "Ask first" dialog's action label, for tests.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn ask_action(&self) -> Option<&'static str> {
		self.ask.as_ref().filter(|modal| !modal.open.closing()).map(|modal| match modal.kind {
			AskKind::CloseSpace { .. } => dialog::CLOSE_SPACE_ACTION,
			AskKind::DeleteSpace { .. } => dialog::DELETE_SPACE_ACTION,
		})
	}
}
