//! Homework problem state, PDF page piece loading, filed-card transitions, scroll-rest tracking,
//! and end-of-lesson vault notes for `LessonPage`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{Context, ScrollHandle, SharedString, Task, Window, px};
use gs_core::messages::input_events::ChatInput;
use gs_core::session::turn_cause::TurnCause;

use super::lesson::{Block, LessonPage, Waits};
use super::lesson_drafts::valid_picks;
use super::lesson_sent::SentPicks;
use crate::bridge;
use crate::derive::lesson_dock::{ProblemPlace, marked_span, problem_place};
use crate::motion::moment::Moment;
use crate::motion::scroll;
use crate::records::lesson_sheets::{EndNotesData, LessonExtras, OpenProblem, PosedProblem, ProblemListItem, fetch_problem_piece_png};

/// A part of the reading column that shows folded until the learner opens it, by its tool call's id.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum OpenPart {
	/// An answered card's details.
	Answer(SharedString),
	/// A closed problem's model solution.
	Solution(SharedString),
	/// A tool row's steps, by the first call in the row.
	Tools(SharedString),
}

/// Homework, problem-list, vault-notes, filed-card, and scroll-rest state held by `LessonPage`.
pub(crate) struct LessonHomework {
	pub(crate) open_problem: Option<OpenProblem>,
	pub(crate) problem_list: Vec<ProblemListItem>,
	/// The lesson works on a deadline of its space, so its menu offers no move.
	pub(crate) stays_with_deadline: bool,
	/// The chat gives its space's graph facts, so its Move dialog says they move too.
	pub(crate) gives_facts: bool,
	/// Choice indices picked on an open problem that carries choices.
	pub(crate) problem_picked: Vec<usize>,
	/// The open problem's choice row walked to by the keys.
	pub(crate) problem_walked: Option<usize>,
	/// The open problem's scroll over the chat, while the plan bar opened it.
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
	/// The answered questions from earlier whose "Why?" is open: the one on screen by its question's
	/// id, one in the reading column by its marker's.
	pub(super) open_whys: HashSet<SharedString>,
	/// The parts of the reading column the learner opened. The page holds them, since a long lesson
	/// does not draw what is far out of view, and what is not drawn loses the state it keeps.
	pub(crate) open_parts: HashSet<OpenPart>,
	/// The page picture of each closed problem by its call id. None is one asked for that is not
	/// here, so its words show and it is not asked for again in this visit.
	pub(crate) closed_pieces: HashMap<SharedString, Option<Arc<[u8]>>>,
	/// Draws those pictures one after another, each one a read of a whole PDF.
	_closed_load: Option<Task<()>>,
	/// In-flight rendered PDF piece fetch for the active printed problem.
	pub(super) _piece_load: Task<()>,
}

impl LessonHomework {
	pub(crate) fn new() -> Self {
		Self {
			open_problem: None,
			problem_list: Vec::new(),
			stays_with_deadline: false,
			gives_facts: false,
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
			open_whys: HashSet::new(),
			open_parts: HashSet::new(),
			closed_pieces: HashMap::new(),
			_closed_load: None,
			_piece_load: Task::ready(()),
		}
	}

	pub(crate) fn reset(&mut self) {
		self.open_problem = None;
		self.problem_list.clear();
		self.stays_with_deadline = false;
		self.gives_facts = false;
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
		self.open_whys.clear();
		self.open_parts.clear();
		self.closed_pieces.clear();
		self._closed_load = None;
		self._piece_load = Task::ready(());
	}

	/// The printed page a closed problem shows in place of its words, once its picture is here.
	pub(crate) fn closed_page(&self, posed: &PosedProblem) -> Option<Arc<[u8]>> {
		posed.piece.as_ref().and_then(|_| self.closed_pieces.get(&posed.tool_call_id)?.clone())
	}

	/// Whether the open problem takes the choice keys and picks: one is open and no question waits.
	pub(crate) fn problem_takes_picks(&self, waits: &Waits) -> bool {
		self.open_problem.is_some() && !matches!(waits, Waits::Asking(_))
	}

	/// Takes the picks off the open problem for a send, with the words the learner `typed` beside them.
	pub(super) fn take_picks(&mut self, typed: &str) -> Option<SentPicks> {
		let problem = self.open_problem.as_ref()?.tool_call_id.clone();
		Some(SentPicks { problem, picked: std::mem::take(&mut self.problem_picked), typed: typed.to_owned() })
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
			self.homework.problem_picked.clear();
			self.homework.problem_walked = None;
			// A new problem reads from its first line, also when it replaces one shown over the chat.
			scroll::place(&self.homework.problem_scroll, px(0.));
			// The closed problem's card shows the picture that is here already.
			if let Some(prev) = &self.homework.open_problem
				&& let Some(bytes) = prev.piece.as_ref().and_then(|piece| piece.bytes.clone())
			{
				self.homework.closed_pieces.insert(prev.tool_call_id.clone(), Some(bytes));
			}
		} else if let (Some(prev), Some(next)) = (&self.homework.open_problem, &mut extras.open_problem)
			&& let (Some(prev_piece), Some(next_piece)) = (&prev.piece, &mut next.piece)
			&& next_piece.bytes.is_none()
			&& prev_piece.file_id == next_piece.file_id
			&& prev_piece.content_fp == next_piece.content_fp
			&& prev_piece.parts == next_piece.parts
		{
			next_piece.bytes = prev_piece.bytes.clone();
		}
		self.homework.open_problem = extras.open_problem;
		if prev_id != next_id {
			self.restore_problem_picks();
		}
		self.homework.problem_list = extras.problem_list;
		self.homework.stays_with_deadline = extras.stays_with_deadline;
		self.homework.gives_facts = extras.gives_facts;
		self.apply_end_notes(extras.end_notes, live_vault_update, cx);
		self.maybe_load_problem_piece(cx);
		if prev_id != next_id && self.panels.document_open() {
			self.aim_at_open_problem(cx);
		}
	}

	/// Lights the picks the chat's draft holds for the problem that just opened.
	fn restore_problem_picks(&mut self) {
		if let Some(problem) = &self.homework.open_problem
			&& let Some(choices) = &problem.choices
			&& let Some(saved) = self.saved_draft.as_ref().and_then(|draft| draft.questions.get(problem.tool_call_id.as_ref()))
		{
			self.homework.problem_picked = valid_picks(&saved.selected, choices.labels.len(), choices.multi_select);
		}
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
					self.let_go_of_view();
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
				Ok(Ok(bytes)) => page.set_problem_picture(&call_id, bytes, cx),
				Ok(Err(why)) | Err(why) => {
					eprintln!("[lesson] could not render printed problem piece: {why}");
				}
			},
		);
	}

	/// Shows the open problem as its printed page, unless another problem opened since it was asked for.
	pub(crate) fn set_problem_picture(&mut self, call_id: &SharedString, bytes: Arc<[u8]>, cx: &mut Context<Self>) {
		if let Some(open) = &mut self.homework.open_problem
			&& open.tool_call_id == *call_id
			&& let Some(piece) = &mut open.piece
		{
			piece.bytes = Some(bytes);
			if self.panels.problem_to_aim {
				self.aim_at_open_problem(cx);
			}
			cx.notify();
		}
	}

	/// Where the open problem is printed inside the lesson's documents, if known.
	pub(crate) fn open_problem_place(&self) -> Option<ProblemPlace> {
		let open = self.homework.open_problem.as_ref()?;
		// Without its picture the piece is not known to be there still: its file may have changed.
		let piece = open.piece.as_ref().filter(|piece| piece.bytes.is_some()).map(|piece| (piece.file_id.clone(), piece.places()));
		let list_page = open.number.as_ref().and_then(|num| self.homework.problem_list.iter().find(|item| &item.number == num).and_then(|item| item.page));
		problem_place(piece, list_page, self.panels.list_file_id.as_deref())
	}

	/// Puts the Document panel, open or about to open, on the open problem's page. A problem whose
	/// picture is still on its way may not say its page yet (`open_problem_place`), so the panel goes
	/// there as the picture comes, and one in a file not listed yet as the documents are read,
	/// unless it is sent or scrolled elsewhere first.
	pub(super) fn aim_at_open_problem(&mut self, cx: &mut Context<Self>) {
		let place = self.open_problem_place();
		let aimed = place.as_ref().is_some_and(|place| {
			let marked = marked_span(place.boxes.iter().filter(|part| part.page == place.page).map(|part| [part.x, part.y, part.w, part.h]));
			self.aim_document(&place.file_id, place.page, marked)
		});
		if aimed && self.panels.document_open() {
			self.ensure_document_pages_loaded(cx);
		}
		self.panels.problem_to_aim = (place.is_some() && !aimed) || self.homework.open_problem.as_ref().and_then(|open| open.piece.as_ref()).is_some_and(|piece| piece.bytes.is_none());
	}

	/// Fetches the page picture of each closed problem not asked for yet, the newest first, since a
	/// chat opens at its end.
	pub(super) fn load_closed_pieces(&mut self, cx: &mut Context<Self>) {
		if self.homework._closed_load.is_some() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let asked = &self.homework.closed_pieces;
		let next = self.blocks.iter().rev().find_map(|block| match block {
			Block::Problem(posed) if posed.closed && !asked.contains_key(&posed.tool_call_id) => Some((posed.tool_call_id.clone(), posed.piece.clone()?)),
			_ => None,
		});
		let Some((call_id, piece)) = next else { return };
		self.homework.closed_pieces.insert(call_id.clone(), None);
		let load = bridge::run(
			cx,
			"lesson-closed-piece",
			async move { fetch_problem_piece_png(&app, &piece).await },
			move |page, result, cx| {
				page.homework._closed_load = None;
				match result {
					Ok(Ok(bytes)) => page.set_closed_picture(call_id, bytes, cx),
					Ok(Err(why)) | Err(why) => eprintln!("[lesson] could not render a closed problem's page: {why}"),
				}
				page.load_closed_pieces(cx);
			},
		);
		self.homework._closed_load = Some(load);
	}

	/// Shows a closed problem's page in place of its words, which Find then no longer counts.
	pub(crate) fn set_closed_picture(&mut self, call_id: SharedString, bytes: Arc<[u8]>, cx: &mut Context<Self>) {
		self.homework.closed_pieces.insert(call_id, Some(bytes));
		self.refresh_find(cx);
		cx.notify();
	}

	/// Draws the open problem's picture again when its PDF is one of those `written_over`. Until it is
	/// drawn, the Document panel marks no place, since the new pages may hold another problem there.
	pub(super) fn redraw_problem_piece(&mut self, written_over: &[SharedString], cx: &mut Context<Self>) {
		let piece = self.homework.open_problem.as_mut().and_then(|problem| problem.piece.as_mut());
		if let Some(piece) = piece.filter(|piece| written_over.contains(&piece.file_id)) {
			piece.bytes = None;
			self.maybe_load_problem_piece(cx);
		}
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
		let rollback = self.pass_check(&input, cx);
		self.dispatch_turn_input(input, rollback, TurnCause::OpenProblem, cx);
	}

	/// Picks or toggles a choice on the open problem plate.
	pub(crate) fn pick_problem_choice(&mut self, at: usize, cx: &mut Context<Self>) {
		// The problem's card stays while a question waits, but the box answers the question then.
		if !self.homework.problem_takes_picks(&self.waits) {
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
		self.persist_draft(cx);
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

	/// Opens a folded part of the reading column, or folds it again.
	pub(crate) fn toggle_part(&mut self, part: OpenPart, cx: &mut Context<Self>) {
		if !self.homework.open_parts.remove(&part) {
			self.homework.open_parts.insert(part);
		}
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
		self.let_go_of_view();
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
