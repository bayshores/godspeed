//! The names the teacher's step words use (a space's, a file's, a lesson's), read from the
//! stores, for Follow's slip and a lesson's desk alike.

use std::sync::Arc;

use gs_core::session::teacher_steps::StepNames;
use gs_core::session::tool_activity::{NoStepNames, format_tool_call, show_tool_inline};
use gs_engine::turn::ui_stream::{StreamToolCall, ToolFormatFn};

use crate::App;

pub struct AppStepNames<'a>(pub &'a App);

/// Builds the live inline-tool formatter closure for `TurnSpec`, resolving space, file, and lesson
/// names through `AppStepNames` so live labels match persisted projection identically.
pub(crate) fn stream_tool_formatter(app: &Arc<App>, space_id: Option<String>) -> ToolFormatFn {
	let app = Arc::downgrade(app);
	Box::new(move |call_id, tool_name, args, is_own, is_error| {
		if !show_tool_inline(tool_name, is_own, is_error) {
			return None;
		}
		let copy = match app.upgrade() {
			Some(app) => format_tool_call(tool_name, args, is_own, space_id.as_deref(), &AppStepNames(&app)),
			None => format_tool_call(tool_name, args, is_own, space_id.as_deref(), &NoStepNames),
		};
		Some(StreamToolCall {
			call_id: call_id.to_owned(),
			tool_name: tool_name.to_owned(),
			is_own,
			category: copy.category,
			running_label: copy.running,
			settled_label: copy.settled,
			input_preview: copy.input_preview,
			input_is_code: copy.input_is_code,
			copy_text: copy.copy_text,
		})
	})
}

impl StepNames for AppStepNames<'_> {
	fn space(&self, id: &str) -> Option<String> {
		self.0.stores.spaces.get_space(id)?["name"].as_str().map(str::to_owned)
	}

	fn file(&self, space_id: &str, file_id: &str) -> Option<String> {
		let space = self.0.stores.spaces.get_space(space_id)?;
		space["files"].items().iter().find(|f| f["id"].as_str() == Some(file_id))?["name"].as_str().map(str::to_owned)
	}

	fn lesson(&self, id: &str) -> Option<String> {
		self.0.stores.chats.get_chat(id)?["title"].as_str().map(str::to_owned)
	}

	fn obsidian(&self) -> bool {
		crate::vault::notes_in_obsidian(self.0)
	}
}
