//! Renaming a chat in the lesson's head: the title's field, and every way its words are saved.

use std::time::Instant;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, SharedString, Subscription, Task, Window};
use gs_base::locks::LockKey;
use gs_services::turns::active_turns::QUIT_WAIT;

use super::lesson::LessonPage;
use crate::bridge;
use crate::kit::field::on_left;
use crate::later::update_later;

/// Active inline title rename state in the lesson head.
pub(crate) struct RenameState {
	pub(crate) field: Entity<InputState>,
	/// The title the field opened with, which left as it is never replaces one the chat got since.
	opened_with: SharedString,
	back_to: FocusHandle,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	_sub: Subscription,
	_save: Task<()>,
}

/// Logs why a title was not saved, and gives the words that say so.
fn rename_failed(why: &str) -> &'static str {
	eprintln!("[lesson] rename failed: {why}");
	"Couldn't rename this lesson."
}

impl LessonPage {
	/// True while the inline title rename field is active in the lesson head.
	pub(crate) fn is_renaming(&self) -> bool {
		self.panels.rename.is_some()
	}

	/// Enters inline title rename (from clicking the title, pressing `F2`, or picking Rename in More).
	pub(crate) fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.is_renaming() {
			return;
		}
		if self.find.is_some() {
			self.close_find(cx);
		}
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		let current = self.title.clone();
		let field = cx.new(|cx| InputState::new(window, cx).default_value(current.clone()));
		field.update(cx, |input, cx| {
			input.focus(window, cx);
			input.select_all(window, cx);
		});
		let typed = cx.subscribe_in(&field, window, |page, _, event: &InputEvent, window, cx| match event {
			InputEvent::PressEnter { .. } => page.commit_rename(window, cx),
			InputEvent::Change => {
				if let Some(st) = &mut page.panels.rename
					&& st.error.take().is_some()
				{
					cx.notify();
				}
			}
			_ => {}
		});
		let _sub = Subscription::join(typed, on_left(&field, window, cx, Self::leave_rename));
		self.panels.rename = Some(RenameState { field, opened_with: current, back_to, busy: false, error: None, _sub, _save: Task::ready(()) });
		cx.notify();
	}

	/// Keeps the typed title, or drops one that already failed to save.
	fn leave_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.panels.rename.as_ref().is_some_and(|st| st.error.is_some()) {
			self.cancel_rename(window, cx);
		} else {
			self.commit_rename(window, cx);
		}
	}

	/// Closes the title's field without saving, and gives the keyboard back unless the learner has
	/// already moved it.
	pub(crate) fn cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(state) = self.panels.rename.take() else { return };
		if state.field.read(cx).focus_handle(cx).is_focused(window) {
			window.focus(&state.back_to, cx);
		}
		cx.notify();
	}

	/// Saves a title still being typed as the page goes to another chat, since its field goes before
	/// it can say that the keyboard left it.
	pub(super) fn leave_title(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let Some(state) = self.panels.rename.take_if(|st| !st.busy && st.error.is_none()) else { return };
		let Some((id, title)) = self.new_title(&state, cx) else { return };
		bridge::read(cx, "lesson-rename", move || app.stores.chats.rename_chat(&id, &title), |page, saved, cx| {
			if let Err(why) = saved.and_then(|r| r) {
				page.push_notice(rename_failed(&why).to_owned(), true, cx);
			}
		})
		.detach();
	}

	/// Saves a title still being typed, before the app quits or its window closes. It waits for the
	/// write, because the app may be gone before another thread finishes it.
	pub(crate) fn save_before_closing(&mut self, cx: &mut Context<Self>) {
		let Some((app, state)) = self.app.clone().zip(self.panels.rename.take()) else { return };
		let Some((id, title)) = self.new_title(&state, cx) else { return };
		let saved = match app.locks.try_lock_until(LockKey::Chat(&id), Instant::now() + QUIT_WAIT) {
			Some(_guard) => app.stores.chats.rename_chat(&id, &title).map(drop),
			None => Err("the chat stayed busy".to_owned()),
		};
		if let Err(why) = saved {
			rename_failed(&why);
		}
	}

	/// The chat and the title typed for it, or none when that is empty, untouched or the one the chat has.
	fn new_title(&self, state: &RenameState, cx: &App) -> Option<(SharedString, String)> {
		let typed = state.field.read(cx).value().trim().to_owned();
		self.chat_id.clone().filter(|_| !typed.is_empty() && typed != self.title.as_ref() && typed != state.opened_with.as_ref()).map(|id| (id, typed))
	}

	/// Commits the inline rename draft; empty or unchanged text closes without calling the server.
	pub(crate) fn commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(state) = self.panels.rename.as_ref().filter(|state| !state.busy) else { return };
		let Some((id, next)) = self.new_title(state, cx) else { return self.cancel_rename(window, cx) };
		let Some(app) = self.app.clone() else {
			self.show_title(next.into(), cx);
			return self.cancel_rename(window, cx);
		};
		let window_handle = window.window_handle();
		let save = bridge::read(
			cx,
			"lesson-rename",
			move || app.stores.chats.rename_chat(&id, &next).map(|rec| rec["title"].str_or_empty().to_owned()),
			move |page, result, cx| {
				match result.and_then(|r| r) {
					Ok(saved) => {
						page.show_title(saved.into(), cx);
						update_later(window_handle, cx.entity(), cx, Self::cancel_rename);
						page.feed.update(cx, |feed, cx| feed.read_lessons(cx));
					}
					Err(why) => {
						let words = rename_failed(&why);
						if let Some(state) = &mut page.panels.rename {
							(state.busy, state.error) = (false, Some(words.into()));
						}
					}
				}
				cx.notify();
			},
		);
		if let Some(state) = &mut self.panels.rename {
			(state.busy, state.error, state._save) = (true, None, save);
		}
		cx.notify();
	}

	/// Shows the chat's new title on the page and on its tab.
	fn show_title(&mut self, title: SharedString, cx: &mut Context<Self>) {
		self.title = title.clone();
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.set_lesson_topic(&title, cx)));
		}
	}

	/// Test-only setter for inspecting the floating `rename-field` error pill state.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture_rename_error(&mut self, error: &'static str, cx: &mut Context<Self>) {
		if let Some(state) = &mut self.panels.rename {
			state.error = Some(SharedString::from(error));
			cx.notify();
		}
	}
}
