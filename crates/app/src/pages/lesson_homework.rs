//! Homework problem state, PDF page piece loading, filed-card transitions, scroll-rest tracking,
//! and end-of-lesson vault notes for `LessonPage`.

use std::collections::HashMap;

use gpui_kit::{Context, ScrollHandle, SharedString, Task, Window};
use gs_core::messages::input_events::ChatInput;
use gs_core::session::turn_cause::TurnCause;

use super::lesson::{LessonPage, Waits};
use crate::bridge;
use crate::derive::lesson_layout::problem_folded;
use crate::motion::moment::Moment;
use crate::records::lesson_sheets::{EndNotesData, LessonExtras, OpenProblem, ProblemListItem, fetch_problem_piece_png};

/// Homework, problem-list, vault-notes, filed-card, and scroll-rest state held by `LessonPage`.
pub(crate) struct LessonHomework {
	pub(crate) open_problem: Option<OpenProblem>,
	pub(crate) problem_list: Vec<ProblemListItem>,
	/// Learner's explicit Whole problem (`Some(true)`) / Less (`Some(false)`) toggle for the
	/// current problem; resets to `None` when the next problem opens.
	pub(crate) problem_whole: Option<bool>,
	/// Choice indices picked on an open problem that carries choices.
	pub(crate) problem_picked: Vec<usize>,
	/// The open problem's choice row walked to by the keys.
	pub(crate) problem_walked: Option<usize>,
	/// Internal scroll handle for the open problem plate in `Left` or `Pinned`.
	pub(crate) problem_scroll: ScrollHandle,
	/// End-of-lesson vault note cards and status line when at the last topic.
	pub(crate) end_notes: Option<EndNotesData>,
	/// When each task id was released from Your turn into the reading column, for 220 ms glide.
	pub(crate) filed_moments: HashMap<SharedString, Moment>,
	/// True while the learner is scrolled above rest, showing the Quiet jump-to-end key.
	pub(crate) scrolled_up: bool,
	/// Global `⌘T` override for all "Your thinking" rows in this lesson (`None` = per-row default).
	pub(crate) thinking_all: Option<bool>,
	/// Per-row expand/collapse overrides keyed by tool call or marker id.
	pub(crate) thinking_rows: HashMap<SharedString, bool>,
	/// In-flight rendered PDF piece fetch for the active printed problem.
	pub(super) _piece_load: Task<()>,
}

impl LessonHomework {
	pub(crate) fn new() -> Self {
		Self {
			open_problem: None,
			problem_list: Vec::new(),
			problem_whole: None,
			problem_picked: Vec::new(),
			problem_walked: None,
			problem_scroll: ScrollHandle::new(),
			end_notes: None,
			filed_moments: HashMap::new(),
			scrolled_up: false,
			thinking_all: None,
			thinking_rows: HashMap::new(),
			_piece_load: Task::ready(()),
		}
	}

	pub(crate) fn reset(&mut self) {
		self.open_problem = None;
		self.problem_list.clear();
		self.problem_whole = None;
		self.problem_picked.clear();
		self.problem_walked = None;
		self.end_notes = None;
		self.filed_moments.clear();
		self.scrolled_up = false;
		self.thinking_all = None;
		self.thinking_rows.clear();
		self._piece_load = Task::ready(());
	}

	/// Whether an open problem is pinned (no waiting question overrides it).
	pub(crate) fn has_pinned_problem(&self, waits: &Waits) -> bool {
		self.open_problem.is_some() && !matches!(waits, Waits::Asking(_))
	}

	/// Whether the open problem is shown as a printed PDF piece with loaded bytes.
	pub(crate) fn has_printed_problem(&self) -> bool {
		self.open_problem.as_ref().and_then(|p| p.piece.as_ref()).and_then(|p| p.bytes.as_ref()).is_some()
	}

	/// Whether the pinned problem is currently folded on single-column rooms.
	pub(crate) fn is_problem_folded(&self) -> bool {
		let Some(problem) = &self.open_problem else { return false };
		if problem.choices.is_some() {
			return false;
		}
		problem_folded(problem.sent_after_open, self.problem_whole)
	}
}

impl LessonPage {
	/// Applies supplemental homework problem, problem list, and end-of-lesson vault notes.
	pub(super) fn apply_extras(&mut self, mut extras: LessonExtras, cx: &mut Context<Self>) {
		let prev_id = self.homework.open_problem.as_ref().map(|p| p.tool_call_id.clone());
		let next_id = extras.open_problem.as_ref().map(|p| p.tool_call_id.clone());
		if prev_id != next_id {
			self.homework.problem_whole = None;
			self.homework.problem_picked.clear();
			self.homework.problem_walked = None;
		} else if let (Some(prev), Some(next)) = (&self.homework.open_problem, &mut extras.open_problem)
			&& let (Some(prev_piece), Some(next_piece)) = (&prev.piece, &mut next.piece)
			&& next_piece.bytes.is_none()
			&& prev_piece.file_id == next_piece.file_id
			&& prev_piece.page == next_piece.page
		{
			next_piece.bytes = prev_piece.bytes.clone();
		}
		self.homework.open_problem = extras.open_problem;
		self.homework.problem_list = extras.problem_list;
		self.refresh_go();
		self.homework.end_notes = extras.end_notes;
		// The box's words depend on the open problem, which only now is current.
		self.sync_writing_box(cx);
		self.maybe_load_problem_piece(cx);
	}

	/// Fetches rendered PNG bytes for a printed open problem when not yet loaded.
	fn maybe_load_problem_piece(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let Some(problem) = &self.homework.open_problem else { return };
		let Some(piece) = &problem.piece else { return };
		if piece.bytes.is_some() {
			return;
		}
		let call_id = problem.tool_call_id.clone();
		let piece_req = piece.clone();
		self.homework._piece_load = bridge::run(
			cx,
			"lesson-problem-piece",
			async move { fetch_problem_piece_png(&app, &piece_req).await },
			move |page, result, cx| match result {
				Ok(Ok(bytes)) => {
					if let Some(open) = &mut page.homework.open_problem
						&& open.tool_call_id == call_id
						&& let Some(piece) = &mut open.piece
					{
						piece.bytes = Some(bytes);
						cx.notify();
					}
				}
				Ok(Err(why)) | Err(why) => {
					eprintln!("[lesson] could not render printed problem piece: {why}");
				}
			},
		);
	}

	/// Why no problem can open from the problem list yet, in the lesson's words, or None.
	pub(crate) fn problem_blocked(&self) -> Option<&'static str> {
		if self.busy() || self.sending {
			Some("The teacher is writing.")
		} else if self.waiting_question() {
			Some("Answer the question first.")
		} else {
			None
		}
	}

	/// A pick from the problem list: the open one takes the learner to the writing box, any other
	/// opens, unless the teacher is writing or a question waits.
	pub(crate) fn pick_problem(&mut self, number: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		if self.homework.open_problem.as_ref().and_then(|p| p.number.as_ref()) == Some(&number) {
			self.writing.update(cx, |writing, cx| writing.focus(window, cx));
			return;
		}
		if self.problem_blocked().is_some() {
			return;
		}
		self.dispatch_turn_input(ChatInput::Open { number: number.to_string() }, Vec::new(), TurnCause::OpenProblem, cx);
	}

	/// Toggles "Whole problem" / "Less" for a pinned problem on narrow windows.
	pub(crate) fn toggle_problem_whole(&mut self, cx: &mut Context<Self>) {
		let folded = self.homework.is_problem_folded();
		self.homework.problem_whole = Some(folded);
		cx.notify();
	}

	/// Picks or toggles a choice on the open problem plate.
	pub(crate) fn pick_problem_choice(&mut self, at: usize, cx: &mut Context<Self>) {
		let Some(choices) = self.homework.open_problem.as_ref().and_then(|p| p.choices.as_ref()) else { return };
		if at >= choices.labels.len() {
			return;
		}
		if choices.multi_select {
			if let Some(pos) = self.homework.problem_picked.iter().position(|&i| i == at) {
				self.homework.problem_picked.remove(pos);
			} else {
				self.homework.problem_picked.push(at);
			}
		} else if self.homework.problem_picked == [at] {
			self.homework.problem_picked.clear();
		} else {
			self.homework.problem_picked = vec![at];
		}
		self.sync_writing_box(cx);
		cx.notify();
	}

	/// Scrolls the lesson reading column back to its end and hides the jump key.
	pub(crate) fn jump_to_end(&mut self, cx: &mut Context<Self>) {
		self.following = true;
		self.homework.scrolled_up = false;
		self.column.scroll_to_bottom();
		cx.notify();
	}

	/// Updates whether the learner is scrolled above the resting end.
	pub(crate) fn set_scrolled_up(&mut self, up: bool, cx: &mut Context<Self>) {
		if self.homework.scrolled_up != up || (up && self.following) {
			if up {
				self.following = false;
			}
			self.homework.scrolled_up = up;
			cx.notify();
		}
	}

	/// Records a task id that just left Your turn so its card glides open in the reading column.
	pub(super) fn note_released_task(&mut self, prev: Option<SharedString>, next: Option<&SharedString>, cx: &mut Context<Self>) {
		if let Some(released) = prev
			&& Some(&released) != next
		{
			self.homework.filed_moments.insert(released, Moment::now(cx));
		}
	}

	/// Whether a "Your thinking" row identified by `key` is currently expanded.
	pub(crate) fn is_thinking_open(&self, key: &str, default_open: bool) -> bool {
		if let Some(&open) = self.homework.thinking_rows.get(key) {
			return open;
		}
		self.homework.thinking_all.unwrap_or(default_open)
	}

	/// Toggles a single "Your thinking" row without overriding other rows in the lesson.
	pub(crate) fn toggle_thinking_row(&mut self, key: SharedString, default_open: bool, cx: &mut Context<Self>) {
		let open = self.is_thinking_open(key.as_ref(), default_open);
		self.homework.thinking_rows.insert(key, !open);
		cx.notify();
	}

	/// Tool call id currently held in Your turn (excluded from the reading column until released).
	pub(crate) fn in_turn_id(&self) -> Option<&SharedString> {
		match &self.waits {
			Waits::Asking(asking) => Some(&asking.question.tool_call_id),
			Waits::Nothing(_) => None,
		}
	}

	/// Test-only helper: sets an open homework problem directly for headless layout checks.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture_open_problem(&mut self, problem: Option<OpenProblem>, cx: &mut Context<Self>) {
		self.homework.open_problem = problem;
		self.homework.problem_whole = None;
		self.homework.problem_picked.clear();
		if self.homework.open_problem.is_some() {
			self.waits = Waits::Nothing(None);
		}
		self.sync_writing_box(cx);
		cx.notify();
	}

	/// Test-only helper: sets end-of-lesson vault notes directly for headless layout checks.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture_end_notes(&mut self, notes: Option<EndNotesData>, cx: &mut Context<Self>) {
		self.homework.end_notes = notes;
		cx.notify();
	}

	/// Test-only helper: toggles the jump-to-end key visibility for headless layout checks.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture_scrolled_up(&mut self, up: bool, cx: &mut Context<Self>) {
		self.following = !up;
		self.homework.scrolled_up = up;
		cx.notify();
	}
}
