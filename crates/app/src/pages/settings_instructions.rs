//! The full instructions editor's actions for `SettingsTeachingPage`: the texts the teacher reads
//! before every lesson, one open at a time.

use gpui_kit::{App, Context, Window};

use super::settings_teaching::SettingsTeachingPage;
use crate::bridge;
use crate::derive::settings_agent::instruction_parts;
use crate::records::Read;
use crate::records::settings_agent::{read_prompt_segments, reset_prompt_override, save_prompt_override};

/// Inline confirmation shown in the full-instructions footer before resetting or discarding edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InstructionsAsk {
	Reset,
	Discard,
}

impl SettingsTeachingPage {
	/// Opens the editor on the first text.
	pub(crate) fn open_instructions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let first = self.first_part();
		self.active_part.clear();
		self.part_drafts.clear();
		self.instructions_open = true;
		self.instructions_ask = None;
		self.instructions_error = None;
		self.switch_part(first, window, cx);
		cx.notify();
	}

	fn first_part(&self) -> String {
		self.segments.ready().and_then(|segs| instruction_parts(segs).first().map(|part| part.path.clone())).unwrap_or_default()
	}

	/// What the editor shows for `path`: its unsaved draft, which is taken, else its saved text.
	fn take_text(&mut self, path: &str) -> String {
		self.part_drafts.remove(path).unwrap_or_else(|| {
			self.segments
				.ready()
				.and_then(|segs| segs.iter().find(|s| s.path == path))
				.map(|s| s.override_text.as_deref().unwrap_or(&s.source_text).to_owned())
				.unwrap_or_default()
		})
	}

	fn sync_active_draft(&mut self, cx: &App) {
		if self.active_part.is_empty() {
			return;
		}
		let text = self.instructions_input.read(cx).value().to_string();
		self.part_drafts.insert(self.active_part.clone(), text);
	}

	pub(crate) fn switch_part(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
		if self.active_part == path {
			return;
		}
		self.sync_active_draft(cx);
		let next_text = self.take_text(&path);
		self.active_part = path;
		self.instructions_ask = None;
		self.instructions_error = None;
		self.instructions_input.update(cx, |input, cx| input.set_value(next_text, window, cx));
		cx.notify();
	}

	/// True when the active prompt part differs from its saved text (override or source).
	pub(crate) fn active_part_dirty(&self, cx: &App) -> bool {
		let Some(seg) = self.segments.ready().and_then(|segs| segs.iter().find(|s| s.path == self.active_part)) else {
			return false;
		};
		let saved = seg.override_text.as_deref().unwrap_or(&seg.source_text);
		self.instructions_input.read(cx).value().as_ref() != saved
	}

	pub(crate) fn has_any_unsaved_part(&self, cx: &App) -> bool {
		if self.active_part_dirty(cx) {
			return true;
		}
		let Some(segs) = self.segments.ready() else { return false };
		self.part_drafts.iter().any(|(path, draft)| {
			path != &self.active_part
				&& segs
					.iter()
					.find(|s| s.path == *path)
					.is_some_and(|s| draft.as_str() != s.override_text.as_deref().unwrap_or(&s.source_text))
		})
	}

	pub(crate) fn request_close_instructions(&mut self, cx: &mut Context<Self>) {
		if self.has_any_unsaved_part(cx) {
			self.instructions_ask = Some(InstructionsAsk::Discard);
			cx.notify();
		} else {
			self.close_instructions_now(cx);
		}
	}

	pub(crate) fn close_instructions_now(&mut self, cx: &mut Context<Self>) {
		self.instructions_open = false;
		self.part_drafts.clear();
		self.instructions_ask = None;
		self.instructions_error = None;
		cx.notify();
	}

	pub(crate) fn save_active_part(&mut self, cx: &mut Context<Self>) {
		if self.busy || self.active_part.is_empty() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let saved_path = self.active_part.clone();
		let path = saved_path.clone();
		let text = self.instructions_input.read(cx).value().to_string();
		self.busy = true;
		self.instructions_error = None;
		cx.notify();
		self._action = Some(bridge::read(
			cx,
			"save prompt segment",
			move || {
				save_prompt_override(&app, &path, &text)?;
				Ok::<_, String>(read_prompt_segments(&app))
			},
			move |this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(segs)) => {
						this.part_drafts.remove(&saved_path);
						this.segments = Read::Ready(segs);
					}
					Ok(Err(err)) | Err(err) => this.instructions_error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn reset_active_part(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy || self.active_part.is_empty() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let reset_path = self.active_part.clone();
		let path = reset_path.clone();
		self.busy = true;
		self.instructions_ask = None;
		self.instructions_error = None;
		cx.notify();
		let window_handle = window.window_handle();
		self._action = Some(bridge::read(
			cx,
			"reset prompt segment",
			move || {
				reset_prompt_override(&app, &path)?;
				Ok::<_, String>(read_prompt_segments(&app))
			},
			move |this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(segs)) => {
						this.part_drafts.remove(&reset_path);
						let still_listed = segs.iter().any(|s| s.path == reset_path);
						this.segments = Read::Ready(segs);
						if this.active_part == reset_path {
							// A part only older lessons read leaves the list once it is reset.
							if !still_listed {
								this.active_part = this.first_part();
							}
							let text = this.take_text(&this.active_part.clone());
							let _ = window_handle.update(cx, |_, window, cx| {
								this.instructions_input.update(cx, |input, cx| input.set_value(text, window, cx));
							});
						}
					}
					Ok(Err(err)) | Err(err) => this.instructions_error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}
}
