//! Progress page lesson More menu actions (inline Rename, Export as Markdown, Move to another
//! space, Delete lesson with optional graph-trace removal) and Vault note click-to-open preview.

use std::collections::{HashMap, HashSet};

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, ScrollHandle, SharedString, Subscription, Task, Window};
use gs_core::graph::graph_deletion::ChatDeleteMode;
use gs_core::session::download_slug::slugify;
use gs_core::session::session_markdown::session_markdown;
use gs_services::spaces::move_chat_to_space;
use gs_services::turns::chats::delete_chat_session;

use super::progress::ProgressPage;
use crate::later::update_later;
use crate::bridge;
use crate::kit::deadlines::model::{MINUTES_RANGE, QUESTIONS_RANGE, clamp_step};
use crate::kit::dialog::{Modal, Open};
use crate::kit::files_out::save_as;
use crate::kit::notice::NoticeSpec;
use crate::pages::Place;
use crate::reading::TeacherText;
use crate::records::deadlines_page::{create_space_mock_now, open_space_mock_id};
use crate::records::files_ops::reveal_or_open_path;

/// Which modal dialog Progress currently holds open.
pub(crate) enum ProgressDialogKind {
	MoveLesson { chat_id: SharedString, title: SharedString, from: Option<SharedString>, target: Option<SharedString> },
	DeleteLesson { chat_id: SharedString, title: SharedString, remove_traces: bool },
	NotePreview { name: SharedString, path: SharedString, body: Option<Entity<TeacherText>>, loading: bool, error: Option<SharedString>, scroll: ScrollHandle },
	NewMock { questions: i64, limited: bool, minutes: i64 },
}

/// Inline rename, optimistic lesson edits/deletes, and dialog state held by `ProgressPage`.
pub(crate) struct ProgressActions {
	pub(crate) renaming: Option<(SharedString, Entity<InputState>, Subscription)>,
	pub(crate) rename_failed: Option<SharedString>,
	pub(crate) optimistic_titles: HashMap<SharedString, SharedString>,
	pub(crate) rename_from: HashMap<SharedString, SharedString>,
	pub(crate) hidden_lessons: HashSet<SharedString>,
	pub(crate) continue_whole: bool,
	pub(crate) dialog: Option<Modal<ProgressDialogKind>>,
	_rename_task: Task<()>,
	_mock_check: Task<()>,
}

impl Default for ProgressActions {
	fn default() -> Self {
		Self {
			renaming: None,
			rename_failed: None,
			optimistic_titles: HashMap::new(),
			rename_from: HashMap::new(),
			hidden_lessons: HashSet::new(),
			continue_whole: false,
			dialog: None,
			_rename_task: Task::ready(()),
			_mock_check: Task::ready(()),
		}
	}
}

impl ProgressPage {
	pub(crate) fn has_open_dialog(&self) -> bool {
		Modal::is_open(&self.actions.dialog)
	}

	pub(crate) fn is_renaming(&self) -> bool {
		self.actions.renaming.is_some()
	}

	pub(crate) fn show_all_continue(&mut self, cx: &mut Context<Self>) {
		self.actions.continue_whole = true;
		cx.notify();
	}

	/// Drops a leaving dialog once its leave animation finishes.
	pub(crate) fn prune_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		Modal::prune_slot(&mut self.actions.dialog, window, cx);
	}

	/// Begins inline renaming `chat_id` on Progress (from row More menu, Continue More, or Detail).
	pub(crate) fn start_rename(&mut self, chat_id: SharedString, current_title: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		self.actions.rename_failed = None;
		let input = cx.new(|cx| InputState::new(window, cx).default_value(current_title.clone()));
		input.update(cx, |state, cx| state.focus(window, cx));
		let sub = cx.subscribe_in(&input, window, |page, _, event: &InputEvent, window, cx| match event {
			InputEvent::PressEnter { .. } | InputEvent::Blur => page.commit_rename(window, cx),
			_ => {}
		});
		self.actions.renaming = Some((chat_id, input, sub));
		cx.notify();
	}

	pub(crate) fn cancel_rename(&mut self, cx: &mut Context<Self>) {
		self.actions.renaming = None;
		cx.notify();
	}

	pub(crate) fn commit_rename(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
		let Some((chat_id, input, _sub)) = self.actions.renaming.take() else { return };
		let next = input.read(cx).value().trim().to_owned();
		if next.is_empty() {
			cx.notify();
			return;
		}
		if let Some(frame) = self.frame.upgrade() {
			let data = frame.read(cx).feed().read(cx).data();
			let progress = self.space.as_ref().and_then(|id| data.progress.get(id)).and_then(crate::records::Read::ready);
			if let Some(prev) = progress.and_then(|p| p.lessons.iter().find(|l| l.chat_id == chat_id)).map(|l| l.title.clone()) {
				self.actions.rename_from.insert(chat_id.clone(), prev);
			}
		}
		self.actions.optimistic_titles.insert(chat_id.clone(), SharedString::from(next.clone()));
		self.actions.rename_failed = None;
		let Some(app) = self.app.clone() else {
			cx.notify();
			return;
		};
		let id_str = chat_id.to_string();
		self.actions._rename_task = bridge::read(
			cx,
			"progress-rename-lesson",
			move || app.stores.chats.rename_chat(&id_str, &next).map(|rec| rec["title"].str_or_empty().to_owned()),
			move |page, result, cx| {
				match result.and_then(|r| r) {
					Ok(saved_title) => {
						// Only update if reconcile_feed hasn't already observed the server refresh.
						if let Some(slot) = page.actions.optimistic_titles.get_mut(&chat_id) {
							if page.actions.rename_from.get(&chat_id).is_some_and(|old| old.as_ref() == saved_title.as_str()) {
								page.actions.optimistic_titles.remove(&chat_id);
								page.actions.rename_from.remove(&chat_id);
							} else {
								*slot = SharedString::from(saved_title);
							}
						}
					}
					Err(why) => {
						eprintln!("[progress] couldn't rename lesson {chat_id}: {why}");
						page.actions.optimistic_titles.remove(&chat_id);
						page.actions.rename_from.remove(&chat_id);
						page.actions.rename_failed = Some(chat_id);
					}
				}
				cx.notify();
			},
		);
		cx.notify();
	}

	/// Exports `chat_id` as Markdown: reads it off the UI thread, then asks where to save `<slug>.md`.
	pub(crate) fn export_lesson(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else {
			return;
		};
		let id_str = chat_id.to_string();
		bridge::read(
			cx,
			"progress-export-markdown",
			move || {
				let chat = app.stores.chats.get_chat(&id_str).ok_or_else(|| "Lesson not found.".to_owned())?;
				let title = chat["title"].as_str();
				Ok((session_markdown(chat["messages"].items(), title), format!("{}.md", slugify(title.unwrap_or("lesson")))))
			},
			move |page, result, cx| match result.and_then(|r| r) {
				Ok((markdown, file)) => save_as(&file, markdown.into_bytes(), page.frame.clone(), cx),
				Err(why) => {
					eprintln!("[progress] couldn't export lesson {chat_id}: {why}");
					page.push_notice("Couldn't export that lesson. Try again.", true, cx);
				}
			},
		)
		.detach();
	}

	/// Opens "Move lesson to another space" dialog for `chat_id`.
	pub(crate) fn open_move_lesson(&mut self, chat_id: SharedString, title: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		let from = self.space.clone();
		let kind = ProgressDialogKind::MoveLesson { chat_id, title, from: from.clone(), target: from };
		self.actions.dialog = Some(Modal::new(Open::new(back_to, window, cx), kind, Task::ready(())));
		cx.notify();
	}

	pub(crate) fn set_move_target(&mut self, target: Option<SharedString>, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.actions.dialog
			&& !modal.busy
			&& let ProgressDialogKind::MoveLesson { target: picked, .. } = &mut modal.kind
		{
			*picked = target;
			modal.error = None;
			cx.notify();
		}
	}

	/// Opens "Delete lesson?" dialog for `chat_id` (unticked graph-traces checkbox by default).
	pub(crate) fn open_delete_lesson(&mut self, chat_id: SharedString, title: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		let kind = ProgressDialogKind::DeleteLesson { chat_id, title, remove_traces: false };
		self.actions.dialog = Some(Modal::new(Open::new(back_to, window, cx), kind, Task::ready(())));
		cx.notify();
	}

	pub(crate) fn toggle_delete_traces(&mut self, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.actions.dialog
			&& !modal.busy
			&& let ProgressDialogKind::DeleteLesson { remove_traces, .. } = &mut modal.kind
		{
			*remove_traces = !*remove_traces;
			cx.notify();
		}
	}

	/// Opens a Vault note preview dialog, reading the Markdown file off the UI thread.
	pub(crate) fn open_note(&mut self, name: SharedString, path: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		let path_str = path.to_string();
		let kind = ProgressDialogKind::NotePreview { name, path, body: None, loading: true, error: None, scroll: ScrollHandle::new() };
		let task = bridge::read(
			cx,
			"progress-read-vault-note",
			move || std::fs::read_to_string(&path_str).map_err(|err| format!("Couldn't open that note: {err}")),
			|page, result, cx| {
				let Some(modal) = &mut page.actions.dialog else { return };
				let ProgressDialogKind::NotePreview { body, loading, error, .. } = &mut modal.kind else { return };
				*loading = false;
				match result.and_then(|r| r) {
					Ok(markdown) => {
						let text = cx.new(|cx| TeacherText::new(&markdown, None, cx));
						*body = Some(text);
						*error = None;
					}
					Err(why) => {
						eprintln!("[progress] couldn't read vault note: {why}");
						*error = Some(SharedString::from(why));
					}
				}
				cx.notify();
			},
		);
		self.actions.dialog = Some(Modal::new(Open::new(back_to, window, cx), kind, task));
		cx.notify();
	}

	/// Opens or reveals the active Vault note on disk via the OS handler.
	pub(crate) fn launch_note_path(&mut self, reveal: bool, cx: &mut Context<Self>) {
		let Some(modal) = &mut self.actions.dialog else { return };
		let ProgressDialogKind::NotePreview { path, error, .. } = &mut modal.kind else { return };
		if let Err(err) = reveal_or_open_path(path.as_ref(), reveal) {
			eprintln!("[progress] couldn't open note path {path}: {err}");
			*error = Some(SharedString::from(err));
			cx.notify();
		}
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
		self.actions._mock_check = bridge::read(
			cx,
			"progress-check-space-mock",
			move || open_space_mock_id(&app, &sp),
			move |page, result, cx| {
				if page.space.as_ref() != Some(&space_id) {
					return;
				}
				match result {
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
						eprintln!("[progress] couldn't check space mocks for {space_id}: {why}");
						let entity = cx.entity();
						let focus = back_to.clone();
						update_later(win, entity, cx, move |p, window, cx| p.open_new_mock_dialog(focus, window, cx));
					}
				}
			},
		);
	}

	fn open_new_mock_dialog(&mut self, back_to: gpui_kit::FocusHandle, window: &mut Window, cx: &mut Context<Self>) {
		let kind = ProgressDialogKind::NewMock { questions: 5, limited: false, minutes: 30 };
		self.actions.dialog = Some(Modal::new(Open::new(back_to, window, cx), kind, Task::ready(())));
		cx.notify();
	}

	pub(crate) fn step_mock_questions(&mut self, delta: i64, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.actions.dialog
			&& !modal.busy
			&& let ProgressDialogKind::NewMock { questions, .. } = &mut modal.kind
		{
			*questions = clamp_step(QUESTIONS_RANGE, *questions + delta * QUESTIONS_RANGE.step);
			modal.error = None;
			cx.notify();
		}
	}

	pub(crate) fn set_mock_limited(&mut self, limited: bool, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.actions.dialog
			&& !modal.busy
			&& let ProgressDialogKind::NewMock { limited: flag, .. } = &mut modal.kind
		{
			*flag = limited;
			modal.error = None;
			cx.notify();
		}
	}

	pub(crate) fn step_mock_minutes(&mut self, delta: i64, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.actions.dialog
			&& !modal.busy
			&& let ProgressDialogKind::NewMock { minutes, .. } = &mut modal.kind
		{
			*minutes = clamp_step(MINUTES_RANGE, *minutes + delta * MINUTES_RANGE.step);
			modal.error = None;
			cx.notify();
		}
	}

	pub(crate) fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if Modal::close_slot(&mut self.actions.dialog, window, cx) {
			cx.notify();
		}
	}

	/// Confirms the active Move or Delete lesson dialog with a single-send busy guard.
	pub(crate) fn confirm_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(modal) = &mut self.actions.dialog else { return };
		if modal.busy || modal.open.closing() {
			return;
		}
		match &modal.kind {
			ProgressDialogKind::MoveLesson { chat_id, from, target, .. } => {
				if target == from {
					modal.open.close(window, cx);
					cx.notify();
					return;
				}
				let (chat_id, target) = (chat_id.clone(), target.clone());
				self.run_move_lesson(chat_id, target, window, cx);
			}
			ProgressDialogKind::DeleteLesson { chat_id, remove_traces, .. } => {
				let (chat_id, remove_traces) = (chat_id.clone(), *remove_traces);
				self.run_delete_lesson(chat_id, remove_traces, window, cx);
			}
			ProgressDialogKind::NewMock { questions, limited, minutes } => {
				let (questions, minutes) = (*questions, limited.then_some(*minutes));
				self.run_create_space_mock(questions, minutes, window, cx);
			}
			ProgressDialogKind::NotePreview { .. } => {}
		}
	}

	fn run_create_space_mock(&mut self, questions: i64, minutes: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
		let Some(space_id) = self.space.clone() else { return };
		let Some(app) = self.app.clone() else {
			if let Some(modal) = &mut self.actions.dialog {
				modal.open.close(window, cx);
			}
			if let Some(frame) = self.frame.upgrade() {
				let place = Place::Mock { space: space_id, mock: SharedString::from("mock_space") };
				cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(place, cx)));
			}
			cx.notify();
			return;
		};
		let Some(modal) = &mut self.actions.dialog else { return };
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
						if let Some(modal) = &mut p.actions.dialog {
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
					if let Some(modal) = &mut page.actions.dialog {
						modal.busy = false;
						modal.error = Some(SharedString::from(why));
					}
					cx.notify();
				}
			},
		);
		if let Some(modal) = &mut self.actions.dialog {
			modal._task = task;
		}
		cx.notify();
	}

	fn run_move_lesson(&mut self, chat_id: SharedString, target: Option<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else {
			self.finish_lesson_gone(&chat_id, false, window, cx);
			return;
		};
		let Some(modal) = &mut self.actions.dialog else { return };
		modal.busy = true;
		modal.error = None;
		let (id_str, dst, win) = (chat_id.to_string(), target.as_ref().map(ToString::to_string), window.window_handle());
		let task = bridge::run(
			cx,
			"progress-move-lesson",
			async move { move_chat_to_space(&app, &id_str, dst.as_deref()).await.map_err(|f| f.error) },
			move |page, result, cx| match result.and_then(|r| r) {
				Ok(_) => {
					let entity = cx.entity();
					update_later(win, entity, cx, move |p, window, cx| p.finish_lesson_gone(&chat_id, false, window, cx));
				}
				Err(why) => {
					eprintln!("[progress] couldn't move lesson {chat_id}: {why}");
					if let Some(modal) = &mut page.actions.dialog {
						modal.busy = false;
						modal.error = Some(SharedString::from(why));
					}
					cx.notify();
				}
			},
		);
		if let Some(modal) = &mut self.actions.dialog {
			modal._task = task;
		}
		cx.notify();
	}

	fn run_delete_lesson(&mut self, chat_id: SharedString, remove_traces: bool, window: &mut Window, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else {
			self.finish_lesson_gone(&chat_id, true, window, cx);
			return;
		};
		let Some(modal) = &mut self.actions.dialog else { return };
		modal.busy = true;
		modal.error = None;
		let mode = if remove_traces { ChatDeleteMode::DeleteNodes } else { ChatDeleteMode::PreserveGraph };
		let (id_str, win) = (chat_id.to_string(), window.window_handle());
		let task = bridge::run(
			cx,
			"progress-delete-lesson",
			async move {
				match delete_chat_session(&app, &id_str, mode).await {
					Ok(Ok(_)) => Ok(()),
					Ok(Err(refusal)) => Err(refusal.error.to_owned()),
					Err(err) => Err(err),
				}
			},
			move |page, result, cx| match result.and_then(|r| r) {
				Ok(()) => {
					let entity = cx.entity();
					update_later(win, entity, cx, move |p, window, cx| p.finish_lesson_gone(&chat_id, true, window, cx));
				}
				Err(why) => {
					eprintln!("[progress] couldn't delete lesson {chat_id}: {why}");
					if let Some(modal) = &mut page.actions.dialog {
						modal.busy = false;
						modal.error = Some(SharedString::from(why));
					}
					cx.notify();
				}
			},
		);
		if let Some(modal) = &mut self.actions.dialog {
			modal._task = task;
		}
		cx.notify();
	}

	fn finish_lesson_gone(&mut self, chat_id: &SharedString, deleted: bool, window: &mut Window, cx: &mut Context<Self>) {
		self.actions.hidden_lessons.insert(chat_id.clone());
		if let Some(modal) = &mut self.actions.dialog {
			modal.busy = false;
			modal.open.close(window, cx);
		}
		if deleted && let Some(frame) = self.frame.upgrade() {
			let ids = vec![chat_id.to_string()];
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.drop_lesson_drafts(&ids, cx)));
		}
		cx.notify();
	}

	fn push_notice(&self, words: &'static str, error: bool, cx: &mut Context<Self>) {
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| frame.notify_notice(NoticeSpec { space_color: None, words: words.into(), error, undo: None }, cx));
			});
		}
	}
}
