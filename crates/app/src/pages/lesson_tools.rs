//! Live inline tool-group helpers for `LessonPage`: stream start/end updates, toggle moments
//! for scroll anchoring, and running-tool queries for wait-shimmer and background-job deduplication.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::{Context, SharedString};
use gs_services::turns::StreamToolCall;

use super::lesson::{Block, LessonPage};
use crate::motion::moment::Moment;
use crate::records::lesson_items::{ToolCallItem, ToolGroupRecord};

impl LessonPage {
	/// Records a tool row fold/unfold moment and lets go of scroll-follow so expanding near the
	/// bottom of a chat does not trigger a false `scrolled_up` trip.
	pub(crate) fn note_tool_toggle(&mut self, first_call_id: SharedString, cx: &mut Context<Self>) {
		self.tool_toggle_moments.insert(first_call_id, Moment::now(cx));
		self.let_go_of_view();
		cx.notify();
	}

	/// True when any inline tool group in the reading column has an actively running tool call.
	pub(crate) fn has_running_tool_group(&self) -> bool {
		self.blocks.iter().any(|block| matches!(block, Block::ToolGroup(group) if group.items.iter().any(|item| item.running)))
	}

	/// Names of inline tools currently running in the active turn (used to deduplicate matching
	/// `pdf`/`research` `background_job_rows` until they outlive the turn).
	pub(crate) fn running_inline_tool_names(&self) -> HashSet<SharedString> {
		let mut names = HashSet::new();
		for block in self.blocks.iter() {
			if let Block::ToolGroup(group) = block {
				for item in &group.items {
					if item.running {
						names.insert(item.tool_name.clone());
					}
				}
			}
		}
		names
	}

	pub(super) fn handle_tool_start(&mut self, call: StreamToolCall, cx: &mut Context<Self>) {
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
		let append_to_group = |list: &mut Vec<Block>, item: ToolCallItem| {
			if let Some(Block::ToolGroup(group)) = list.last_mut() {
				group.items.push(item);
			} else {
				list.push(Block::ToolGroup(ToolGroupRecord { first_call_id: item.call_id.clone(), items: vec![item] }));
			}
		};
		append_to_group(&mut self.live_turn_blocks, item.clone());
		append_to_group(Rc::make_mut(&mut self.blocks), item);
		let _ = self.hurry_covered_passages(false, cx);
		cx.notify();
	}

	pub(super) fn handle_tool_end(&mut self, call_id: &str, is_error: bool, output_preview: Option<String>, output_trimmed: bool, cx: &mut Context<Self>) {
		let preview = output_preview.map(SharedString::from);
		let update_list = |list: &mut [Block]| {
			for block in list.iter_mut().rev() {
				if let Block::ToolGroup(group) = block
					&& let Some(item) = group.items.iter_mut().find(|item| item.call_id.as_ref() == call_id)
				{
					item.running = false;
					item.is_error = is_error;
					item.output_preview = preview.clone();
					item.output_trimmed = output_trimmed;
					return true;
				}
			}
			false
		};
		let changed_live = update_list(&mut self.live_turn_blocks);
		let changed_blocks = update_list(Rc::make_mut(&mut self.blocks).as_mut_slice());
		if changed_live || changed_blocks {
			cx.notify();
		}
	}

	/// Stops a background helper job running for this lesson from the inline status row.
	pub(crate) fn stop_background_job(&mut self, job_id: SharedString, cx: &mut Context<Self>) {
		if self.stopping_jobs.contains(&job_id) {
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
		self.stopping_jobs.insert(job_id.clone());
		cx.notify();
		let id = job_id.to_string();
		crate::bridge::read(
			cx,
			"stop background job",
			move || gs_services::jobs::abort_job(&app, &id),
			move |page, result, cx| {
				page.stopping_jobs.remove(&job_id);
				if let Err(why) = result {
					eprintln!("[lesson] couldn't stop background job {job_id}: {why}");
				}
				page.reload_work(chat_id, cx);
				cx.notify();
			},
		)
		.detach();
	}
}
