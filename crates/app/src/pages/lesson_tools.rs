//! Live inline tool-group helpers for `LessonPage`: stream start/end updates, toggle moments
//! for scroll anchoring, and running-tool queries for wait-shimmer and background-job deduplication.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::{Context, SharedString};
use gs_core::session::tool_activity::failed_label;
use gs_services::turns::StreamToolCall;

use super::lesson::{Block, JobStop, LessonPage};
use super::lesson_homework::OpenPart;
use crate::derive::activity::ActivityProcess;
use crate::motion::moment::Moment;
use crate::records::activity::abort_background;
use crate::records::lesson_items::{ToolCallItem, ToolGroupRecord};

impl LessonPage {
	/// Opens or folds a tool row, noting the moment, and lets go of scroll-follow so expanding near
	/// the bottom of a chat does not trigger a false `scrolled_up` trip.
	pub(crate) fn toggle_tool_row(&mut self, first_call_id: SharedString, cx: &mut Context<Self>) {
		self.tool_toggle_moments.insert(first_call_id.clone(), Moment::now(cx));
		self.let_go_of_view();
		self.toggle_part(OpenPart::Tools(first_call_id), cx);
	}

	/// Single-pass running inline tool check (only called while `turn_live` is true).
	/// Returns `(any_running, running_tool_names)` for wait-shimmer suppression and `pdf`/`research`
	/// background-job deduplication.
	pub(crate) fn running_inline_tools(&self) -> (bool, HashSet<SharedString>) {
		let mut any = false;
		let mut names = HashSet::new();
		for block in self.blocks.iter() {
			if let Block::ToolGroup(group) = block {
				for item in &group.items {
					if item.running {
						any = true;
						names.insert(item.tool_name.clone());
					}
				}
			}
		}
		(any, names)
	}

	pub(crate) fn handle_tool_start(&mut self, call: StreamToolCall, cx: &mut Context<Self>) {
		// Detach any open streaming passage so text written after this tool starts below it.
		self.finish_stream_passage(cx);
		let item = ToolCallItem {
			call_id: SharedString::from(call.call_id),
			tool_name: SharedString::from(call.tool_name),
			category: call.category,
			running_label: SharedString::from(call.running_label),
			settled_label: SharedString::from(call.settled_label),
			running: true,
			is_error: false,
			input_preview: call.input_preview.map(SharedString::from),
			input_is_code: call.input_is_code,
			copy_text: call.copy_text.map(SharedString::from),
			output_preview: None,
			output_trimmed: false,
		};
		let blocks = Rc::make_mut(&mut self.blocks);
		let mut pushed_group_at = None;
		if self.live_blocks_start.is_some_and(|start| start < blocks.len())
			&& let Some(Block::ToolGroup(group)) = blocks.last_mut()
		{
			group.items.push(item);
		} else {
			let idx = blocks.len();
			if self.live_blocks_start.is_none() {
				self.live_blocks_start = Some(idx);
			}
			blocks.push(Block::ToolGroup(ToolGroupRecord { first_call_id: item.call_id.clone(), items: vec![item] }));
			pushed_group_at = Some(idx);
		}
		let hurry = self.hurry_covered_passages(false, cx).unwrap_or_default();
		if let Some(idx) = pushed_group_at {
			self.moves.arrivals.came(idx..idx + 1, Moment::now(cx).after(hurry));
		}
		cx.notify();
	}

	pub(crate) fn handle_tool_end(&mut self, call_id: &str, is_error: bool, output_preview: Option<String>, output_trimmed: bool, cx: &mut Context<Self>) {
		let Some(start) = self.live_blocks_start else { return };
		let preview = output_preview.map(SharedString::from);
		let blocks = Rc::make_mut(&mut self.blocks);
		let slice = blocks.get_mut(start..).unwrap_or(&mut []);
		let mut changed = false;
		for block in slice.iter_mut().rev() {
			if let Block::ToolGroup(group) = block
				&& let Some(item) = group.items.iter_mut().find(|item| item.call_id.as_ref() == call_id)
			{
				item.running = false;
				item.is_error = is_error;
				if is_error {
					item.settled_label = SharedString::from(failed_label(&item.running_label, item.category, preview.as_deref()));
				}
				item.output_preview = preview;
				item.output_trimmed = output_trimmed;
				changed = true;
				break;
			}
		}
		if changed {
			cx.notify();
		}
	}

	/// Stops a background helper job running for this lesson from the inline status row, which says so
	/// when the stop did not go through.
	pub(crate) fn stop_background_job(&mut self, job_id: SharedString, cx: &mut Context<Self>) {
		if self.job_stops.get(&job_id) == Some(&JobStop::Asked) {
			return;
		}
		let Some(app) = self.app.clone() else {
			if let Some(work) = &mut self.work {
				work.jobs.retain(|job| job.id != job_id);
				if !work.turn_live && work.approvals.is_empty() && work.jobs.is_empty() {
					self.work = None;
				}
			}
			self.tell_frame_work(cx);
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		self.job_stops.insert(job_id.clone(), JobStop::Asked);
		cx.notify();
		let id = job_id.to_string();
		crate::bridge::read(
			cx,
			"stop background job",
			move || abort_background(&app, ActivityProcess::Job, &id, ""),
			move |page, result, cx| {
				match result.and_then(|stopped| stopped) {
					Ok(()) => {
						page.job_stops.remove(&job_id);
					}
					Err(why) => {
						eprintln!("[lesson] couldn't stop background job {job_id}: {why}");
						// Gone when the job ended meanwhile or the page left its chat.
						if let Some(stop) = page.job_stops.get_mut(&job_id) {
							*stop = JobStop::Failed;
						}
					}
				}
				page.reload_work(chat_id, cx);
				cx.notify();
			},
		)
		.detach();
	}
}
