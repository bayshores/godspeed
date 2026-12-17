//! Homework problem state, PDF page piece loading, filed-card transitions, scroll-rest tracking,
//! and end-of-lesson vault notes for `LessonPage`.

use std::collections::HashMap;

use gpui_kit::{Context, ScrollHandle, SharedString, Task, Window};
use gs_core::messages::input_events::ChatInput;
use gs_core::session::turn_cause::TurnCause;

use super::lesson::{LessonPage, Waits};
use super::lesson_turns::TurnRollback;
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
	/// End-of-lesson vault note chips and status line when saved or saving.
	pub(crate) end_notes: Option<EndNotesData>,
	/// True once the learner dismisses the notes strip or sends a new message.
	pub(crate) notes_dismissed: bool,
	/// True when vault notes arrived or changed live during this visit.
	pub(crate) notes_live: bool,
	/// When the notes strip arrived live during this visit, for its fade-in; None when opened at rest.
	pub(crate) notes_arrived: Option<Moment>,
	/// True while a live `VaultNotesChanged` reload is in flight, so a concurrent full chat reload
	/// cannot overwrite `end_notes` and swallow the live diff before `reload_extras` lands.
	pub(crate) notes_reload_pending: bool,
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
			notes_dismissed: false,
			notes_live: false,
			notes_arrived: None,
			notes_reload_pending: false,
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
		self.notes_dismissed = false;
		self.notes_live = false;
		self.notes_arrived = None;
		self.notes_reload_pending = false;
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

	/// Whether the pinned problem is folded: once something was sent, while no pick waits for Send,
	/// unless the learner's own key says otherwise.
	pub(crate) fn is_problem_folded(&self) -> bool {
		let Some(problem) = &self.open_problem else { return false };
		problem_folded(problem.sent_after_open && self.problem_picked.is_empty(), self.problem_whole)
	}

	/// The learner sent something: the open problem folds now, since the record that says so is read
	/// again only once the whole reply is written. True when this was the first thing sent on it, for
	/// a send that fails to take back.
	pub(super) fn learner_sent(&mut self) -> bool {
		self.open_problem.as_mut().is_some_and(|problem| !std::mem::replace(&mut problem.sent_after_open, true))
	}

	/// The first thing sent on the open problem never went out.
	pub(super) fn first_send_failed(&mut self) {
		if let Some(problem) = &mut self.open_problem {
			problem.sent_after_open = false;
		}
	}

	/// The picks went out, so a problem opened to pick from folds again and the reply has the room.
	pub(super) fn picks_sent(&mut self) {
		self.problem_picked.clear();
		self.problem_whole = None;
	}

	/// The vault notes strip shown right now, or None while dismissed or mid-lesson with older
	/// already-saved notes from an earlier visit.
	pub(crate) fn visible_end_notes(&self, at_lesson_end: bool) -> Option<&EndNotesData> {
		if self.notes_dismissed {
			return None;
		}
		let notes = self.end_notes.as_ref().filter(|n| !n.pages.is_empty())?;
		let saving = notes.pages.iter().any(|p| p.saving);
		(at_lesson_end || saving || self.notes_live).then_some(notes)
	}

	/// Hides the vault notes strip when the learner sends a message or moves on.
	pub(crate) fn dismiss_notes_on_send(&mut self) {
		self.notes_dismissed = true;
		self.notes_live = false;
	}

	/// Un-dismisses notes when a live lesson transitions into its finished state.
	pub(crate) fn reveal_end_notes_at_finish(&mut self, cx: &gpui_kit::App) {
		self.notes_dismissed = false;
		if self.end_notes.as_ref().is_some_and(|n| !n.pages.is_empty()) {
			self.notes_arrived = Some(Moment::now(cx));
		}
	}
}

impl LessonPage {
	/// Applies supplemental homework problem, problem list, and end-of-lesson vault notes, before the
	/// record, whose go-ahead and box words read them.
	pub(super) fn apply_extras(&mut self, mut extras: LessonExtras, live_vault_update: bool, cx: &mut Context<Self>) {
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
		self.apply_end_notes(extras.end_notes, live_vault_update, cx);
		self.maybe_load_problem_piece(cx);
	}

	/// Applies updated vault notes, gliding the strip in when a live `VaultNotesChanged` read
	/// delivers new or changed notes. Skips overwriting during a non-live reload while a live
	/// vault reload is already in flight so the live diff is never swallowed.
	pub(super) fn apply_end_notes(&mut self, notes: Option<EndNotesData>, live_vault_update: bool, cx: &mut Context<Self>) {
		if !live_vault_update && self.homework.notes_reload_pending {
			return;
		}
		if live_vault_update && notes != self.homework.end_notes {
			let was_visible = self.homework.visible_end_notes(self.at_end).is_some();
			let has_notes = notes.as_ref().is_some_and(|n| !n.pages.is_empty());
			self.homework.end_notes = notes;
			if has_notes {
				self.homework.notes_dismissed = false;
				self.homework.notes_live = true;
				if !was_visible {
					self.homework.notes_arrived = Some(Moment::now(cx));
					self.rested_at_end.set(false);
				}
			}
		} else {
			self.homework.end_notes = notes;
		}
	}

	/// Dismisses the saved-notes strip at the foot of the reading column.
	pub(crate) fn dismiss_end_notes(&mut self, cx: &mut Context<Self>) {
		self.homework.dismiss_notes_on_send();
		cx.notify();
	}

	/// Opens a saved lesson note in Obsidian, or reveals it in the system file browser.
	pub(crate) fn open_end_note(&mut self, path: SharedString, obsidian: bool, cx: &mut Context<Self>) {
		if let Err(err) = crate::records::files_ops::open_vault_path(path.as_ref(), obsidian) {
			self.push_notice(err, true, cx);
		}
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

	/// Why no problem can open from the problem list yet, in the lesson's words, or None. A waiting
	/// question is no reason: opening another problem skips it.
	pub(crate) fn problem_blocked(&self) -> Option<&'static str> {
		(self.busy() || self.sending).then_some("The teacher is writing.")
	}

	/// A pick from the problem list: the open one takes the learner to the writing box, any other
	/// opens, skipping a waiting question, unless the teacher is writing.
	pub(crate) fn pick_problem(&mut self, number: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		if self.homework.open_problem.as_ref().and_then(|p| p.number.as_ref()) == Some(&number) {
			self.writing.update(cx, |writing, cx| writing.focus(window, cx));
			return;
		}
		if self.problem_blocked().is_some() {
			return;
		}
		let input = ChatInput::Open { number: number.to_string() };
		let (dismissed_waits, pushed_skipped) = self.pass_check(&input, cx);
		let rollback = TurnRollback { dismissed_waits, pushed_skipped, ..TurnRollback::default() };
		self.dispatch_turn_input(input, rollback, TurnCause::OpenProblem, cx);
	}

	/// Toggles "Whole problem" / "Less" for the pinned problem.
	pub(crate) fn toggle_problem_whole(&mut self, cx: &mut Context<Self>) {
		let folded = self.homework.is_problem_folded();
		self.homework.problem_whole = Some(folded);
		cx.notify();
	}

	/// Picks or toggles a choice on the open problem plate.
	pub(crate) fn pick_problem_choice(&mut self, at: usize, cx: &mut Context<Self>) {
		// The problem's card stays while a question waits, but the box answers the question then.
		if !self.homework.has_pinned_problem(&self.waits) {
			return;
		}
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

	/// Updates whether the learner is scrolled above the resting end. Scrolling up stops following
	/// the conversation's end; coming back to it follows again.
	pub(crate) fn set_scrolled_up(&mut self, up: bool, cx: &mut Context<Self>) {
		if self.homework.scrolled_up != up || self.following == up {
			self.following = !up;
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

	/// Test-only helper: sets end-of-lesson vault notes directly for headless layout checks (at rest).
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture_end_notes(&mut self, notes: Option<EndNotesData>, cx: &mut Context<Self>) {
		self.homework.end_notes = notes;
		self.homework.notes_dismissed = false;
		self.homework.notes_live = false;
		self.homework.notes_arrived = None;
		self.rested_at_end.set(false);
		cx.notify();
	}

	/// Test-only helper: delivers vault notes through the same live-update transition as `VaultNotesChanged`.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture_end_notes_live(&mut self, notes: Option<EndNotesData>, cx: &mut Context<Self>) {
		self.apply_end_notes(notes, true, cx);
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

#[cfg(test)]
mod tests {
	use super::*;
	use crate::records::lesson_sheets::{NoteKind, VaultNoteCard};

	fn sample_notes(saving: bool) -> EndNotesData {
		EndNotesData {
			pages: vec![VaultNoteCard {
				topic_id: SharedString::from("t1"),
				name: SharedString::from("Fourier series"),
				color: SharedString::from("#4f86c6"),
				kind: NoteKind::Godspeed,
				path: (!saving).then(|| SharedString::from("/vault/Math/Fourier series.md")),
				saving,
			}],
			saved_line: Some(SharedString::from(if saving { "Saving to Obsidian" } else { "Saved to Obsidian" })),
			obsidian: true,
		}
	}

	#[test]
	fn a_problem_folds_as_something_is_sent_and_opens_again_when_that_fails() {
		let mut hw = LessonHomework::new();
		hw.open_problem = Some(OpenProblem { tool_call_id: "p".into(), number: None, statement: "Solve.".into(), part: None, piece: None, choices: None, figure: None, sent_after_open: false, test: None });
		assert!(hw.learner_sent() && hw.is_problem_folded());
		hw.first_send_failed();
		assert!(!hw.is_problem_folded(), "nothing was sent");
		assert!(hw.learner_sent() && !hw.learner_sent(), "only the first one folds it");
		hw.problem_picked = vec![1];
		assert!(!hw.is_problem_folded(), "a pick waits for Send");
		hw.problem_whole = Some(true);
		hw.picks_sent();
		assert!(hw.is_problem_folded(), "opened to pick from, it folds once the pick went out");
	}

	#[test]
	fn old_saved_notes_stay_hidden_mid_lesson_and_show_at_end_or_while_saving() {
		let mut hw = LessonHomework::new();
		hw.end_notes = Some(sample_notes(false));
		assert!(hw.visible_end_notes(false).is_none(), "reopening mid-lesson must not show earlier saved notes");
		assert!(hw.visible_end_notes(true).is_some(), "lesson end shows saved notes");

		hw.end_notes = Some(sample_notes(true));
		assert!(hw.visible_end_notes(false).is_some(), "actively saving notes show mid-lesson");
	}

	#[test]
	fn live_notes_hide_after_sending_a_message() {
		let mut hw = LessonHomework::new();
		hw.end_notes = Some(sample_notes(false));
		hw.notes_live = true;
		assert!(hw.visible_end_notes(false).is_some(), "live saved notes show until next message");

		hw.dismiss_notes_on_send();
		assert!(hw.visible_end_notes(false).is_none(), "sending a message hides the strip");
		assert!(hw.visible_end_notes(true).is_none(), "follow-up message at lesson end also keeps the strip dismissed");
	}
}
