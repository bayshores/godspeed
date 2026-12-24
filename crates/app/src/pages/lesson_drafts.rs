//! Per-lesson draft persistence (`view_state::LessonDraft`), card-owned written input helpers,
//! and `LessonModel` workspace accessors for `LessonPage`.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::{App, AppContext as _, Context, Entity, SharedString, Subscription, Window};

use super::lesson::{Asking, LessonModel, LessonPage, LessonPlanSnapshot, Waits};
use super::lesson_sent::{Held, SentPicks};
use crate::derive::ideas::IdeaFacts;
use crate::derive::lesson_box::COMPOSER_PLACEHOLDER;
use crate::derive::spaces::move_offer;
use crate::frame::Frame;
use crate::kit::lesson::code_question::{CodeEditorBox, CodeEvent};
use crate::records::feed::Snapshot;
use crate::records::lesson::KeptItem;
use crate::records::spaces::SpaceRef;
use crate::view_state::{LessonDraft, QuestionDraft};
use crate::writing::attachments::{DraftAttachment, WaitingFiles};
use crate::writing::{BoxEvent, MathBand, WritingBox, put_words};

/// The composer, card-owned written input, math preview band, and code editor wired to `LessonPage`.
pub(super) struct LessonEditors {
	pub(super) writing: Entity<WritingBox>,
	pub(super) written_input: Entity<TextareaState>,
	pub(super) written_math: Entity<MathBand>,
	pub(super) code_editor: Entity<CodeEditorBox>,
	pub(super) subs: [Subscription; 4],
}

impl LessonEditors {
	pub(super) fn new(window: &mut Window, cx: &mut Context<LessonPage>) -> Self {
		let writing = cx.new(|cx| {
			let mut writing = WritingBox::new(window, cx);
			writing.set_state(COMPOSER_PLACEHOLDER.into(), false, cx);
			writing
		});
		let sub_writing = cx.subscribe(&writing, |page, _, event: &BoxEvent, cx| match event {
			BoxEvent::Changed => {
				page.sync_writing_box(cx);
				page.persist_typed_draft(cx);
				cx.notify();
			}
			BoxEvent::Enter => page.enter(cx),
			BoxEvent::PickedFor { chat, paths } => page.waiting_files.entry(chat.clone()).or_default().unread.extend_from_slice(paths),
			BoxEvent::PickerFailed(why) => page.push_notice(why.to_string(), true, cx),
		});
		let written_input = cx.new(|cx| TextareaState::new(window, cx).placeholder("Your answer").auto_grow(3, 8).submit_on_enter(false));
		let sub_written = cx.subscribe(&written_input, |page, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				page.persist_typed_draft(cx);
				cx.notify();
			}
		});
		let written_math = cx.new(|cx| MathBand::new(&written_input, cx));
		let sub_math = cx.observe(&written_math, |_, _, cx| cx.notify());
		let code_editor = cx.new(|cx| CodeEditorBox::new(window, cx));
		let sub_code = cx.subscribe(&code_editor, |page, _, _: &CodeEvent, cx| {
			page.sync_writing_box(cx);
			page.persist_typed_draft(cx);
			cx.notify();
		});
		Self { writing, written_input, written_math, code_editor, subs: [sub_writing, sub_written, sub_math, sub_code] }
	}
}

/// Whether `asking` uses the check card's own written input (`explain`, `recall`, free-text
/// `ask_user_question`, or choice `ask_user_question` with `allow_other`).
pub(crate) fn uses_written_input(asking: &Asking) -> bool {
	!asking.question.is_code() && (!asking.question.is_choice() || asking.question.allow_other())
}

/// Builds a `LessonDraft` from the current composer text, active question picks/confidence,
/// non-starter code buffer, and card-owned written draft, merging over any previously saved drafts
/// for other questions in this lesson.
pub(crate) fn merge_draft(
	existing: Option<&LessonDraft>,
	composer: String,
	asking: Option<&Asking>,
	code_draft: Option<String>,
	written_draft: Option<String>,
) -> LessonDraft {
	let mut questions = existing.map(|d| d.questions.clone()).unwrap_or_default();
	if let Some(asking) = asking
		&& asking.sent.is_none()
		&& !asking.question.is_review()
	{
		let call_id = asking.question.tool_call_id.to_string();
		let q_draft = QuestionDraft {
			selected: asking.picked_all.clone(),
			confidence_index: asking.sure.map(|level| level.saturating_sub(1)),
			code: if asking.question.is_code() { code_draft } else { None },
			written: if uses_written_input(asking) {
				written_draft.filter(|text| !text.trim().is_empty())
			} else {
				None
			},
		};
		keep_question(&mut questions, call_id, q_draft);
	}
	LessonDraft { composer, questions }
}

/// Keeps `draft` for the question or the problem `id`. An empty one leaves no entry.
fn keep_question(questions: &mut BTreeMap<String, QuestionDraft>, id: String, draft: QuestionDraft) {
	if draft.is_empty() {
		questions.remove(&id);
	} else {
		questions.insert(id, draft);
	}
}

/// The `saved` picks that name one of the `count` choices, and only the first where one is allowed.
pub(super) fn valid_picks(saved: &[usize], count: usize, multi: bool) -> Vec<usize> {
	let mut valid: Vec<usize> = saved.iter().copied().filter(|&at| at < count).collect();
	valid.sort_unstable();
	valid.dedup();
	if !multi {
		valid.truncate(1);
	}
	valid
}

/// Applies a saved `QuestionDraft` onto an active `Asking` (clamping indices to valid options).
pub(crate) fn apply_question_draft(asking: &mut Asking, draft: &QuestionDraft) {
	asking.picked_all = valid_picks(&draft.selected, asking.question.choices().len(), asking.question.is_multi());
	asking.picked = asking.picked_all.first().copied();
	if asking.question.show_confidence() {
		asking.sure = draft.confidence_index.map(|idx| (idx + 1).clamp(1, 5));
	}
}

impl LessonPage {
	/// Current text inside the active check card's written input, including any pending hydration.
	pub(crate) fn written_text(&self, cx: &App) -> String {
		match &self.written_pending {
			Some(pending) => pending.clone(),
			None => self.written_input.read(cx).value().to_string(),
		}
	}

	/// Schedules words for the card-owned written input, put in on the next render.
	pub(crate) fn set_written_text(&mut self, text: String) {
		self.written_pending = Some(text);
	}

	/// True when a programmatic written-input hydration is queued for the next render.
	pub(crate) fn has_pending_written(&self) -> bool {
		self.written_pending.is_some()
	}

	/// Puts any scheduled words into `self.written_input` inside render, where a `Window` is
	/// available. `put_words` reports no change, so the math band is told here.
	pub(crate) fn flush_pending_written(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(text) = self.written_pending.take() {
			put_words(&self.written_input, text, window, cx);
			self.written_math.update(cx, MathBand::redraw_now);
		}
	}

	/// Applies any saved draft handed down by `Frame` when opening a lesson and restores composer
	/// text immediately.
	pub(super) fn apply_saved_draft(&mut self, saved: Option<LessonDraft>, cx: &mut Context<Self>) {
		self.saved_draft = saved.clone();
		if let Some(draft) = saved
			&& !draft.composer.is_empty()
		{
			self.writing.update(cx, |box_, cx| box_.set_text(draft.composer, cx));
		}
	}

	/// Keeps the box's files in memory for the chat the page is about to leave.
	pub(super) fn set_files_aside(&mut self, cx: &mut Context<Self>) {
		let Some(chat_id) = self.chat_id.clone() else { return };
		let files = self.writing.update(cx, WritingBox::take_files);
		if !files.is_empty() {
			self.waiting_files.insert(chat_id, files);
		}
	}

	/// Hands the box to `chat_id` and puts back the files that wait for it.
	pub(super) fn restore_files(&mut self, chat_id: &SharedString, cx: &mut Context<Self>) {
		let files = self.waiting_files.remove(chat_id).unwrap_or_default();
		self.writing.update(cx, |box_, cx| {
			box_.set_chat(chat_id.clone());
			box_.put_files_back(files, cx);
		});
	}

	/// Takes the files waiting in every chat's box, the last open one's included, as the window closes.
	pub(crate) fn take_all_files(&mut self, cx: &mut Context<Self>) -> HashMap<SharedString, WaitingFiles> {
		self.set_files_aside(cx);
		std::mem::take(&mut self.waiting_files)
	}

	/// Gives each chat the files kept for it since its window closed: the box of the open chat takes
	/// its own at once, and the others wait until their chat opens.
	pub(crate) fn hold_files(&mut self, kept: HashMap<SharedString, WaitingFiles>, cx: &mut Context<Self>) {
		for (chat_id, files) in kept {
			if self.chat_id.as_ref() == Some(&chat_id) {
				self.writing.update(cx, |box_, cx| box_.put_files_back(files, cx));
			} else {
				let waiting = self.waiting_files.entry(chat_id).or_default();
				waiting.ready.extend(files.ready);
				waiting.unread.extend(files.unread);
			}
		}
	}

	/// Drops the files that waited in the boxes of the deleted chats `chat_ids`.
	pub(crate) fn drop_files(&mut self, chat_ids: &[String]) {
		self.waiting_files.retain(|id, _| !chat_ids.iter().any(|gone| **gone == **id));
	}

	/// Restores saved question picks, confidence, written answer, or code for `asking` when a draft exists.
	pub(super) fn restore_asking_draft(&mut self, asking: &mut Asking, cx: &mut Context<Self>) {
		let call_id = asking.question.tool_call_id.as_ref();
		let draft = self.saved_draft.as_ref().and_then(|d| d.questions.get(call_id));
		if let Some(draft) = draft {
			apply_question_draft(asking, draft);
		}
		if let Some(spec) = asking.question.code_spec() {
			let initial = draft.and_then(|d| d.code.clone()).unwrap_or_else(|| spec.starter.to_string());
			let call = asking.question.tool_call_id.clone();
			let lang = spec.language.clone();
			let starter = spec.starter.clone();
			self.code_editor.update(cx, |ed, cx| ed.load(call, lang, starter, initial, cx));
			self.set_written_text(String::new());
		} else if uses_written_input(asking) {
			let initial = draft.and_then(|d| d.written.clone()).unwrap_or_default();
			self.set_written_text(initial);
		} else {
			self.set_written_text(String::new());
		}
	}

	/// Computes the current chat's `(chat_id, LessonDraft)` synchronously and updates
	/// `self.saved_draft`, without scheduling a deferred `Frame` save.
	pub(crate) fn take_current_draft(&mut self, cx: &App) -> Option<(String, LessonDraft)> {
		let chat_id = self.chat_id.as_ref()?;
		let composer = self.writing.read(cx).text(cx).to_string();
		let code_draft = self.code_editor.read(cx).draft_code(cx);
		let written_raw = self.written_text(cx);
		let written_draft = (!written_raw.trim().is_empty()).then_some(written_raw);
		let asking = match &self.waits {
			Waits::Asking(asking) => Some(asking.as_ref()),
			Waits::Nothing(_) => None,
		};
		let mut draft = merge_draft(self.saved_draft.as_ref(), composer, asking, code_draft, written_draft);
		if let Some(problem) = &self.homework.open_problem {
			let picks = QuestionDraft { selected: self.homework.problem_picked.clone(), ..QuestionDraft::default() };
			keep_question(&mut draft.questions, problem.tool_call_id.to_string(), picks);
		}
		self.saved_draft = (!draft.is_empty()).then(|| draft.clone());
		Some((chat_id.to_string(), draft))
	}

	/// What the learner has begun and not sent in the open chat, by question.
	pub(super) fn begun_answers(&mut self, cx: &App) -> Vec<(SharedString, QuestionDraft)> {
		let draft = self.take_current_draft(cx).map(|(_, draft)| draft).unwrap_or_default();
		draft.questions.into_iter().map(|(id, held)| (id.into(), held)).collect()
	}

	/// Persists the current composer text, question selection/confidence, problem picks, written answer, and
	/// modified code to `view-state.json` via `Frame`.
	pub(crate) fn persist_draft(&mut self, cx: &mut Context<Self>) {
		let Some((id, draft)) = self.take_current_draft(cx) else { return };
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |frame, _| frame.save_lesson_draft(id, draft));
			});
		}
	}

	/// As `persist_draft` for words being typed, which are saved a moment later.
	fn persist_typed_draft(&mut self, cx: &mut Context<Self>) {
		let Some((id, draft)) = self.take_current_draft(cx) else { return };
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.save_typed_draft(id, draft, cx)));
		}
	}

	/// Puts sent words back in the box, ahead of any typed since.
	pub(super) fn put_words_back(&mut self, words: String, cx: &mut Context<Self>) {
		self.writing.update(cx, |box_, cx| box_.put_words_back(words, cx));
	}

	/// Puts the `words` of a refused send back in the box of the chat on screen. Its `picks` light again
	/// while their problem is open with none, and then only what was typed beside them goes back.
	pub(super) fn put_send_back(&mut self, words: String, picks: Option<SentPicks>, cx: &mut Context<Self>) {
		let homework = &mut self.homework;
		let still_open = |sent: &SentPicks| homework.problem_takes_picks(&self.waits) && homework.problem_picked.is_empty() && homework.open_problem.as_ref().is_some_and(|open| open.tool_call_id == sent.problem);
		let words = match picks.filter(still_open) {
			Some(sent) => {
				homework.problem_picked = sent.picked;
				sent.typed
			}
			None => words,
		};
		if !words.is_empty() {
			self.put_words_back(words, cx);
		}
	}

	/// Gives what a refused send `held` back to its chat, whether or not that one is open.
	pub(super) fn keep_unsent(&mut self, chat_id: &SharedString, held: Held, why: String, cx: &mut Context<Self>) {
		if let Some(answer) = held.answer {
			self.put_answer_back(chat_id, answer, cx);
		}
		self.keep_refused(chat_id, held.words, held.files, why, cx);
	}

	/// A send of `chat_id` was refused after the learner left it. A notice says why, and the files
	/// and the words wait in that chat's box, ahead of any newer ones.
	fn keep_refused(&mut self, chat_id: &SharedString, words: Option<String>, files: Vec<DraftAttachment>, why: String, cx: &mut Context<Self>) {
		if self.chat_id.as_ref() == Some(chat_id) {
			self.writing.update(cx, |box_, cx| box_.restore_drafts(files, cx));
		} else if !files.is_empty() {
			let waiting = &mut self.waiting_files.entry(chat_id.clone()).or_default().ready;
			let newer = std::mem::replace(waiting, files);
			waiting.extend(newer);
		}
		if let Some(words) = words {
			if self.chat_id.as_ref() == Some(chat_id) {
				self.put_words_back(words, cx);
				self.persist_draft(cx);
			} else if let Some(frame) = self.frame.upgrade() {
				let id = chat_id.to_string();
				cx.defer(move |cx| frame.update(cx, |frame, _| frame.put_back_draft(&id, Some(words), None)));
			}
		}
		self.push_notice(why, true, cx);
	}

	/// Puts an answer back under its question in `chat_id`, picks and code included, unless a newer one
	/// is begun: a refused send's, or one End plan closed. It shows at once when that chat is open.
	pub(super) fn put_answer_back(&mut self, chat_id: &SharedString, (call_id, held): (SharedString, QuestionDraft), cx: &mut Context<Self>) {
		if self.chat_id.as_ref() != Some(chat_id) {
			if let Some(frame) = self.frame.upgrade() {
				let id = chat_id.to_string();
				cx.defer(move |cx| frame.update(cx, |frame, _| frame.put_back_draft(&id, None, Some((call_id, held)))));
			}
			return;
		}
		// Reads what is on the page first, so an answer begun since is seen.
		let Some((_, mut draft)) = self.take_current_draft(cx) else { return };
		if draft.questions.contains_key(call_id.as_ref()) {
			return;
		}
		draft.questions.insert(call_id.to_string(), held);
		self.saved_draft = Some(draft);
		let mut waits = std::mem::replace(&mut self.waits, Waits::Nothing(None));
		if let Waits::Asking(asking) = &mut waits
			&& asking.question.tool_call_id == call_id
			&& asking.sent.is_none()
		{
			// The editor keeps the code it holds for a question it already shows.
			self.code_editor.update(cx, CodeEditorBox::clear);
			self.restore_asking_draft(asking, cx);
		}
		self.waits = waits;
		self.sync_writing_box(cx);
		self.persist_draft(cx);
		cx.notify();
	}

	/// Drops what the draft holds for a question or a problem that is open no longer, also one that
	/// closed while the learner was elsewhere. `questions` are those still to be answered.
	pub(super) fn drop_closed_drafts(&mut self, questions: &[SharedString], cx: &mut Context<Self>) {
		let problem = self.homework.open_problem.as_ref().map(|open| open.tool_call_id.clone());
		let Some(draft) = &mut self.saved_draft else { return };
		let held = draft.questions.len();
		draft.questions.retain(|id, _| questions.iter().chain(&problem).any(|open| **open == **id));
		if draft.questions.len() < held {
			self.persist_draft(cx);
		}
	}

	/// Drops the saved question draft for `call_id` once answered, saves the updated draft, and gives
	/// back the one dropped, which a refused send needs.
	pub(super) fn clear_question_draft(&mut self, call_id: &SharedString, cx: &mut Context<Self>) -> Option<(SharedString, QuestionDraft)> {
		let dropped = self.saved_draft.as_mut().and_then(|draft| draft.questions.remove(call_id.as_ref()));
		self.persist_draft(cx);
		dropped.map(|draft| (call_id.clone(), draft))
	}
}

impl LessonModel {
	pub(crate) fn new(data: &Snapshot, space: Option<&SharedString>, frame: Entity<Frame>, page: Entity<LessonPage>, dock_width: Option<f32>, ideas: IdeaFacts) -> LessonModel {
		let spaces = data.spaces.ready().map_or(&[][..], Vec::as_slice);
		let move_offer = space.and_then(|id| move_offer(spaces, id)).map(SpaceRef::of);
		let space = space.and_then(|id| spaces.iter().find(|each| &each.id == id)).map(SpaceRef::of);
		LessonModel { frame, page, teacher: data.teacher_name(), space, move_offer, dock_width, agent_models: data.models.clone(), ideas: Rc::new(ideas) }
	}

	/// Active study plan or homework problem-list snapshot for the right workspace column.
	pub(crate) fn plan_for_right(&self, cx: &App) -> Option<LessonPlanSnapshot> {
		let page = self.page.read(cx);
		let is_homework = page.has_problem_list();
		if !is_homework && (!page.plan_running || page.plan_steps.is_empty()) {
			return None;
		}
		Some(LessonPlanSnapshot {
			steps: page.plan_steps.clone(),
			jumps: page.plan_jumps.clone(),
			links: page.plan_links.clone(),
			visited: page.plan_visited.clone(),
			done: page.done,
			current: page.current,
			is_homework,
			problems: if is_homework { page.homework.problem_list.clone() } else { Vec::new() },
			open_problem_number: page.homework.open_problem.as_ref().and_then(|p| p.number.clone()),
		})
	}

	/// Per-lesson kept takeaway sentences (persist even after a plan ends).
	pub(crate) fn kept_items(&self, cx: &App) -> Vec<KeptItem> {
		self.page.read(cx).kept.clone()
	}

	/// Page number of the citation chip currently hovered in chat when it cites `open_file_id`, for
	/// the right-column File viewer hover tether.
	pub(crate) fn hovered_citation_page(&self, open_file_id: Option<&SharedString>, cx: &App) -> Option<usize> {
		let cite = self.page.read(cx).hovered_citation.as_ref()?;
		(Some(&cite.file_id) == open_file_id).then_some(cite.page)
	}
}

#[cfg(test)]
mod tests {
	use std::collections::BTreeMap;

	use gs_json::json;

	use super::*;
	use crate::records::lesson_questions::build_pending_question;

	#[test]
	fn merge_draft_persists_picks_confidence_written_and_code_and_prunes_empty() {
		let q = build_pending_question(
			"call_m1",
			None,
			"quiz",
			&json!({
				"question": "Pick two",
				"multiSelect": true,
				"options": [{ "label": "A", "value": "a" }, { "label": "B", "value": "b" }, { "label": "C", "value": "c" }],
				"correctAnswer": ["a", "b"]
			}),
		);
		let mut asking = Asking::new(q);
		asking.picked_all = vec![0, 2];
		asking.picked = Some(0);
		asking.sure = Some(4);

		let saved = merge_draft(None, "my side question".to_owned(), Some(&asking), None, None);
		assert_eq!(saved.composer, "my side question");
		assert_eq!(saved.questions.get("call_m1"), Some(&QuestionDraft { selected: vec![0, 2], confidence_index: Some(3), code: None, written: None }));

		let mut restored = Asking::new(asking.question.clone());
		apply_question_draft(&mut restored, saved.questions.get("call_m1").unwrap());
		assert_eq!(restored.picked_all, vec![0, 2]);
		assert_eq!(restored.picked, Some(0));
		assert_eq!(restored.sure, Some(4));

		let written_q = build_pending_question("call_w1", None, "explain", &json!({ "question": "Explain Bayes' rule." }));
		let written_asking = Asking::new(written_q);
		let with_written = merge_draft(Some(&saved), String::new(), Some(&written_asking), None, Some("Prior times likelihood".to_owned()));
		assert_eq!(
			with_written.questions.get("call_w1"),
			Some(&QuestionDraft { selected: Vec::new(), confidence_index: None, code: None, written: Some("Prior times likelihood".to_owned()) })
		);
		assert!(with_written.questions.contains_key("call_m1"), "other question drafts survive merge");

		let blank_written = merge_draft(Some(&with_written), String::new(), Some(&written_asking), None, Some("   \n ".to_owned()));
		assert!(!blank_written.questions.contains_key("call_w1"), "blank written draft is pruned");

		let cleared = merge_draft(Some(&saved), String::new(), Some(&Asking::new(asking.question)), None, None);
		assert!(cleared.is_empty());
		assert_eq!(cleared.questions, BTreeMap::new());
	}
}
