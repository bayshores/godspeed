//! Session management actions for the unified Study hub: space filtering, collapsible Sessions
//! sidebar state on active lessons, inline rename (sidebar row or top bar), Move to space, Delete
//! session, and launching interactive Lessons directly from the Study composer.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext as _, Context, Entity, SharedString, Subscription, Task, Window};
use gs_core::graph::graph_deletion::ChatDeleteMode;
use gs_json::Json;
use gs_services::spaces::move_chat_to_space;
use gs_services::turns::chats::delete_chat_session;

use super::Place;
use super::ask::AskPage;
use super::ask_facts::FactPick;
use crate::bridge;
use crate::kit::dialog::{Modal, Open};
use crate::kit::notice::NoticeSpec;
use crate::motion::moment::Moment;
use crate::records::Read;
use crate::writing::attachments::DraftAttachment;

/// Which space slice the Study Sessions sidebar displays.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum SessionFilter {
	#[default]
	All,
	Space(SharedString),
	NoSpace,
}

impl SessionFilter {
	pub(crate) fn matches(&self, space_id: Option<&SharedString>) -> bool {
		match self {
			SessionFilter::All => true,
			SessionFilter::Space(wanted) => space_id == Some(wanted),
			SessionFilter::NoSpace => space_id.is_none(),
		}
	}
}

/// Active inline rename on either a sidebar row or the active quick chat's top-bar crumb.
pub(crate) struct AskRename {
	pub(crate) id: SharedString,
	pub(crate) in_bar: bool,
	pub(crate) field: Entity<InputState>,
	pub(crate) _sub: Subscription,
}

/// Modal dialog owned by the Study hub (Move session or Delete session).
pub(crate) enum AskDialogKind {
	MoveSession {
		id: SharedString,
		title: SharedString,
		is_lesson: bool,
		from: Option<SharedString>,
		target: Option<SharedString>,
	},
	DeleteSession {
		id: SharedString,
		title: SharedString,
		is_lesson: bool,
		remove_traces: bool,
	},
}

/// Toggle state + transition timestamp for the collapsible Sessions sidebar on active Lessons.
#[derive(Clone, Copy, Default)]
pub(crate) struct LessonSidebarState {
	pub(crate) open: bool,
	pub(crate) changed: Option<Moment>,
}

/// Action state owned by `AskPage`.
#[derive(Default)]
pub(crate) struct AskActions {
	pub(crate) filter: SessionFilter,
	pub(crate) lesson_sidebar: LessonSidebarState,
	pub(crate) renaming: Option<AskRename>,
	pub(crate) rename_failed: Option<SharedString>,
	pub(crate) dialog: Option<Modal<AskDialogKind>>,
	pub(crate) pending_lesson_drafts: Vec<DraftAttachment>,
}

impl AskPage {
	/// Sets the sidebar space filter (`All`, a space, or `No space`).
	pub(crate) fn set_filter(&mut self, filter: SessionFilter, cx: &mut Context<Self>) {
		if self.actions.filter != filter {
			self.actions.filter = filter;
			cx.notify();
		}
	}

	/// Pre-selects a space in the composer and scopes the sidebar filter (`All` unless
	/// `filter_sidebar` is set, as from Progress's `"See all in Study"`).
	pub(crate) fn scope_to_space(&mut self, space: Option<SharedString>, filter_sidebar: bool, cx: &mut Context<Self>) {
		self.space = Some(space.clone());
		self.actions.filter = if filter_sidebar {
			match &space {
				Some(id) => SessionFilter::Space(id.clone()),
				None => SessionFilter::NoSpace,
			}
		} else {
			SessionFilter::All
		};
		self.reload_facts(space, cx);
		cx.notify();
	}

	/// Toggles the collapsible Sessions sidebar while viewing an active Lesson.
	pub(crate) fn toggle_lesson_sidebar(&mut self, cx: &mut Context<Self>) {
		self.actions.lesson_sidebar.open = !self.actions.lesson_sidebar.open;
		self.actions.lesson_sidebar.changed = Some(Moment::now(cx));
		self.sync_event_watch(cx);
		if self.actions.lesson_sidebar.open {
			self.reload_chats(cx);
		}
		cx.notify();
	}

	/// Auto-collapses the Sessions sidebar on arrival at an active Lesson (no animation).
	pub(crate) fn reset_lesson_sidebar(&mut self, cx: &mut Context<Self>) {
		self.actions.lesson_sidebar = LessonSidebarState::default();
		self.sync_event_watch(cx);
	}

	/// Closes the Sessions sidebar with its leave motion.
	pub(crate) fn close_lesson_sidebar(&mut self, cx: &mut Context<Self>) {
		if self.actions.lesson_sidebar.open {
			self.actions.lesson_sidebar.open = false;
			self.actions.lesson_sidebar.changed = Some(Moment::now(cx));
			self.sync_event_watch(cx);
			cx.notify();
		}
	}

	/// Clears the leave moment once the collapsed sidebar finishes sliding out.
	pub(crate) fn clear_closed_sidebar(&mut self) {
		if !self.actions.lesson_sidebar.open {
			self.actions.lesson_sidebar.changed = None;
		}
	}

	pub(crate) fn lesson_sidebar_open(&self) -> bool {
		self.actions.lesson_sidebar.open
	}

	pub(crate) fn lesson_sidebar_state(&self) -> LessonSidebarState {
		self.actions.lesson_sidebar
	}

	/// Starts an interactive `Study` Lesson immediately from the blank Study composer (with typed
	/// text, picked graph facts, attachments, and selected space).
	pub(crate) fn start_lesson_from_box(&mut self, cx: &mut Context<Self>) {
		if !self.health.askable || self.sending || self.writing.read(cx).is_loading_files() {
			return;
		}
		if self.frame.upgrade().is_some_and(|frame| frame.read(cx).lesson_start_busy()) {
			return;
		}
		let typed = self.writing.read(cx).text(cx).trim().to_owned();
		let picks: Vec<Json> = self.facts.picks.iter().map(FactPick::to_json).collect();
		let drafts = self.writing.update(cx, |box_, cx| box_.take_drafts(cx));
		let space = self.new_chat_space_id(cx).map(SharedString::from);
		if typed.is_empty() && picks.is_empty() && drafts.is_empty() {
			if let Some((file_id, _)) = self.inline_file.clone()
				&& let Some(frame) = self.frame.upgrade()
			{
				cx.defer(move |cx| {
					frame.update(cx, |frame, cx| frame.start_files_lesson(space, vec![file_id.to_string()], None, cx));
				});
				cx.notify();
			}
			return;
		}
		let title = if typed.is_empty() && picks.is_empty() {
			drafts.first().map(|d| d.attachment.name.clone()).unwrap_or_else(|| "Study session".to_owned())
		} else if let Some((_, ref file_name)) = self.inline_file {
			format!("{typed} (about {file_name})")
		} else {
			typed
		};
		let attachments = drafts.iter().map(|d| d.attachment.clone()).collect();
		self.actions.pending_lesson_drafts = drafts;
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| frame.study_topic_with(space, title, picks, attachments, cx));
			});
		}
		cx.notify();
	}

	/// Clears the Study composer once a started Lesson opens.
	pub(crate) fn clear_after_lesson_start(&mut self, cx: &mut Context<Self>) {
		self.facts.picks.clear();
		self.actions.pending_lesson_drafts.clear();
		self.writing.update(cx, |box_, cx| box_.clear(cx));
		self.persist_draft(cx);
		cx.notify();
	}

	/// Restores waiting attachments if starting a Lesson from the Study composer fails or is busy.
	pub(crate) fn restore_pending_lesson_drafts(&mut self, cx: &mut Context<Self>) {
		if !self.actions.pending_lesson_drafts.is_empty() {
			let drafts = std::mem::take(&mut self.actions.pending_lesson_drafts);
			self.writing.update(cx, |box_, cx| box_.restore_drafts(drafts, cx));
			cx.notify();
		}
	}

	/// Whether a modal owned by Study (Facts picker, Move, Delete) is currently open.
	pub(crate) fn has_open_modal(&self) -> bool {
		self.is_picker_open() || self.actions.dialog.as_ref().is_some_and(|d| !d.open.closing())
	}

	pub(crate) fn is_renaming(&self) -> bool {
		self.actions.renaming.is_some()
	}

	pub(crate) fn top_bar_rename(&self) -> Option<Entity<InputState>> {
		self.actions.renaming.as_ref().filter(|r| r.in_bar).map(|r| r.field.clone())
	}

	/// Starts inline rename for any session row in the sidebar.
	pub(crate) fn start_row_rename(&mut self, id: SharedString, current: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		self.begin_rename(id, current, false, window, cx);
	}

	/// Starts inline rename for the active Talk chat in the top-bar crumb.
	pub(crate) fn start_active_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(id) = self.chat_id.clone() else { return };
		let title = self.active_chat_title();
		self.begin_rename(id, title, true, window, cx);
	}

	fn begin_rename(&mut self, id: SharedString, current: SharedString, in_bar: bool, window: &mut Window, cx: &mut Context<Self>) {
		let field = cx.new(|cx| {
			let mut state = InputState::new(window, cx);
			state.set_value(current.as_ref(), window, cx);
			state.focus(window, cx);
			state
		});
		let _sub = cx.subscribe_in(&field, window, |page, _, event: &InputEvent, _, cx| match event {
			InputEvent::PressEnter { .. } | InputEvent::Blur => page.commit_rename(cx),
			_ => {}
		});
		self.actions.rename_failed = None;
		self.actions.renaming = Some(AskRename { id, in_bar, field, _sub });
		cx.notify();
	}

	pub(crate) fn cancel_rename(&mut self, cx: &mut Context<Self>) {
		if self.actions.renaming.take().is_some() {
			cx.notify();
		}
	}

	fn commit_rename(&mut self, cx: &mut Context<Self>) {
		let Some(rename) = self.actions.renaming.take() else { return };
		let next = rename.field.read(cx).value().trim().to_owned();
		if next.is_empty() {
			cx.notify();
			return;
		}
		let id = rename.id;
		let Some(app) = self.app.clone() else {
			self.apply_local_rename(&id, SharedString::from(next));
			cx.notify();
			return;
		};
		let chat_id = id.to_string();
		let title = next.clone();
		bridge::read(
			cx,
			"study-rename-session",
			move || app.stores.chats.rename_chat(&chat_id, &title),
			move |page, result, cx| match result.and_then(|r| r) {
				Ok(record) => {
					let saved = SharedString::from(record["title"].str_or_empty().to_owned());
					page.apply_local_rename(&id, saved);
					page.reload_chats(cx);
					cx.notify();
				}
				Err(why) => {
					eprintln!("[study] rename session failed: {why}");
					page.actions.rename_failed = Some(id);
					if let Some(frame) = page.frame.upgrade() {
						cx.defer(move |cx| {
							frame.update(cx, |frame, cx| {
								frame.notify_notice(NoticeSpec { space_color: None, words: "Couldn't rename. Try again.".into(), error: true, undo: None }, cx);
							});
						});
					}
					cx.notify();
				}
			},
		)
		.detach();
	}

	fn apply_local_rename(&mut self, id: &SharedString, title: SharedString) {
		if self.chat_id.as_ref() == Some(id) {
			self.active_title = Some(title.clone());
		}
		if let Read::Ready(list) = &mut self.chats
			&& let Some(row) = list.iter_mut().find(|s| &s.id == id)
		{
			row.title = title;
		}
	}

	pub(crate) fn open_move_session(&mut self, id: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
		let Some((title, is_lesson, from)) = self.chats.ready().and_then(|list| list.iter().find(|s| &s.id == id)).map(|s| (s.title.clone(), s.is_lesson(), s.space_id.clone())) else {
			return;
		};
		self.open_dialog(
			AskDialogKind::MoveSession {
				id: id.clone(),
				title,
				is_lesson,
				from: from.clone(),
				target: from,
			},
			window,
			cx,
		);
	}

	pub(crate) fn open_active_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(id) = self.chat_id.clone() else { return };
		let title = self.active_chat_title();
		let from = self.active_chat_space_id();
		self.open_dialog(AskDialogKind::MoveSession { id, title, is_lesson: false, from: from.clone(), target: from }, window, cx);
	}

	pub(crate) fn open_delete_session(&mut self, id: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
		let Some((title, is_lesson)) = self.chats.ready().and_then(|list| list.iter().find(|s| &s.id == id)).map(|s| (s.title.clone(), s.is_lesson())) else {
			return;
		};
		self.open_dialog(AskDialogKind::DeleteSession { id: id.clone(), title, is_lesson, remove_traces: false }, window, cx);
	}

	pub(crate) fn open_active_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(id) = self.chat_id.clone() else { return };
		let title = self.active_chat_title();
		self.open_dialog(AskDialogKind::DeleteSession { id, title, is_lesson: false, remove_traces: false }, window, cx);
	}

	fn open_dialog(&mut self, kind: AskDialogKind, window: &mut Window, cx: &mut Context<Self>) {
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		self.actions.dialog = Some(Modal::new(Open::new(back_to, window, cx), kind, Task::ready(())));
		cx.notify();
	}

	pub(crate) fn set_move_target(&mut self, space_id: Option<SharedString>, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.actions.dialog
			&& let AskDialogKind::MoveSession { target, .. } = &mut modal.kind
		{
			*target = space_id;
			cx.notify();
		}
	}

	pub(crate) fn toggle_delete_traces(&mut self, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.actions.dialog
			&& let AskDialogKind::DeleteSession { remove_traces, .. } = &mut modal.kind
		{
			*remove_traces = !*remove_traces;
			cx.notify();
		}
	}

	pub(crate) fn confirm_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(modal) = &mut self.actions.dialog else { return };
		if modal.busy || modal.open.closing() {
			return;
		}
		match &modal.kind {
			AskDialogKind::MoveSession { id, from, target, .. } => {
				let (id, from, target) = (id.clone(), from.clone(), target.clone());
				if from == target {
					modal.open.close(window, cx);
					cx.notify();
					return;
				}
				self.run_move_session(id, target, window, cx);
			}
			AskDialogKind::DeleteSession { id, is_lesson, remove_traces, .. } => {
				let (id, is_lesson, remove_traces) = (id.clone(), *is_lesson, *remove_traces);
				self.run_delete_session(id, is_lesson, remove_traces, window, cx);
			}
		}
	}

	fn run_move_session(&mut self, id: SharedString, target: Option<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else {
			self.apply_local_move(&id, target);
			if let Some(modal) = &mut self.actions.dialog {
				modal.open.close(window, cx);
			}
			cx.notify();
			return;
		};
		let Some(modal) = &mut self.actions.dialog else { return };
		modal.busy = true;
		modal.error = None;
		let (chat_id, dst, window_handle) = (id.to_string(), target.as_ref().map(ToString::to_string), window.window_handle());
		modal._task = bridge::run(
			cx,
			"study-move-session",
			async move { move_chat_to_space(&app, &chat_id, dst.as_deref()).await.map_err(|f| f.error) },
			move |page, result, cx| match result.and_then(|r| r) {
				Ok(moved) => {
					page.apply_local_move(&id, moved.map(SharedString::from));
					if let Some(modal) = &mut page.actions.dialog {
						modal.busy = false;
						let _ = window_handle.update(cx, |_, window, cx| modal.open.close(window, cx));
					}
					page.reload_chats(cx);
					cx.notify();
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
		cx.notify();
	}

	fn apply_local_move(&mut self, id: &SharedString, target: Option<SharedString>) {
		if self.chat_id.as_ref() == Some(id) {
			self.active_space_id = target.clone();
		}
		if let Read::Ready(list) = &mut self.chats
			&& let Some(row) = list.iter_mut().find(|s| &s.id == id)
		{
			row.space_id = target;
		}
	}

	fn run_delete_session(&mut self, id: SharedString, is_lesson: bool, remove_traces: bool, window: &mut Window, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else {
			self.apply_local_delete(&id, cx);
			if let Some(modal) = &mut self.actions.dialog {
				modal.open.close(window, cx);
			}
			cx.notify();
			return;
		};
		let Some(modal) = &mut self.actions.dialog else { return };
		modal.busy = true;
		modal.error = None;
		let mode = if is_lesson && remove_traces { ChatDeleteMode::DeleteNodes } else { ChatDeleteMode::PreserveGraph };
		let (chat_id, window_handle) = (id.to_string(), window.window_handle());
		modal._task = bridge::run(
			cx,
			"study-delete-session",
			async move {
				match delete_chat_session(&app, &chat_id, mode).await {
					Ok(Ok(_)) => Ok(()),
					Ok(Err(refusal)) => Err(refusal.error.to_owned()),
					Err(why) => Err(why),
				}
			},
			move |page, result, cx| match result.and_then(|r| r) {
				Ok(()) => {
					if let Some(modal) = &mut page.actions.dialog {
						modal.busy = false;
						let _ = window_handle.update(cx, |_, window, cx| modal.open.close(window, cx));
					}
					page.apply_local_delete(&id, cx);
					page.reload_chats(cx);
					cx.notify();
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
		cx.notify();
	}

	fn apply_local_delete(&mut self, id: &SharedString, cx: &mut Context<Self>) {
		if let Read::Ready(list) = &mut self.chats {
			list.retain(|s| &s.id != id);
		}
		if self.chat_id.as_ref() == Some(id) {
			self.close_stream(cx);
			self.stream_chat = None;
			self._stream = Task::ready(());
			self.chat_id = None;
			self.active_title = None;
			self.active_space_id = None;
			self.chat_model = None;
			self.chat_effort = None;
			self.thread.clear();
			self.passages.clear();
			self.desk = None;
			self.failure = None;
			self.running = false;
			self.sending = false;
		}
		if let Some(frame) = self.frame.upgrade() {
			let viewing_deleted = match frame.read(cx).place() {
				Place::Study(Some(open)) | Place::SavedLesson(open) => &open == id,
				_ => false,
			};
			if viewing_deleted {
				cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(Place::Study(None), cx)));
			}
		}
	}
}
