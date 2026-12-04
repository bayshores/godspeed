//! Full-instructions prompt-segment editor panel actions for `SettingsTeachingPage`.

use gpui_kit::{App, Context, Window};

use super::settings_teaching::SettingsTeachingPage;
use crate::bridge;
use crate::derive::settings_agent::{area_parts, teaching_areas};
use crate::records::Read;
use crate::records::settings_agent::{read_prompt_segments, reset_prompt_override, save_prompt_override};

/// Inline confirmation shown in the full-instructions footer before resetting or discarding edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InstructionsAsk {
	Reset,
	Discard,
}

impl SettingsTeachingPage {
	pub(crate) fn open_instructions(&mut self, area_id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
		let areas = teaching_areas();
		let Some(area) = areas.iter().find(|a| a.id == area_id) else { return };
		let parts = self.segments.ready().map(|s| area_parts(area, s)).unwrap_or_default();
		let first_path = parts.first().map(|p| p.path.clone()).unwrap_or_default();
		let first_text = parts.first().map(|p| p.override_text.as_deref().unwrap_or(&p.source_text).to_owned()).unwrap_or_default();
		self.open_instructions_area = Some(area_id);
		self.active_part = first_path;
		self.part_drafts.clear();
		self.instructions_ask = None;
		self.instructions_error = None;
		self.instructions_input.update(cx, |input, cx| input.set_value(first_text, window, cx));
		cx.notify();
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
		let next_text = self.part_drafts.remove(&path).unwrap_or_else(|| {
			self.segments
				.ready()
				.and_then(|segs| segs.iter().find(|s| s.path == path))
				.map(|s| s.override_text.as_deref().unwrap_or(&s.source_text).to_owned())
				.unwrap_or_default()
		});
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
		self.open_instructions_area = None;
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
		self._action = Some(bridge::run(
			cx,
			"save prompt segment",
			async move {
				save_prompt_override(app.clone(), path, text).await?;
				read_prompt_segments(app).await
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
		self._action = Some(bridge::run(
			cx,
			"reset prompt segment",
			async move {
				reset_prompt_override(app.clone(), path).await?;
				read_prompt_segments(app).await
			},
			move |this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(segs)) => {
						this.part_drafts.remove(&reset_path);
						let source = segs.iter().find(|s| s.path == reset_path).map(|s| s.source_text.clone()).unwrap_or_default();
						this.segments = Read::Ready(segs);
						if this.active_part == reset_path {
							let _ = window_handle.update(cx, |_, window, cx| {
								this.instructions_input.update(cx, |input, cx| input.set_value(source, window, cx));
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
