//! The lesson page's plain state types: what Your turn waits on (`Waits`, `Asking`), sent answers,
//! citations, its dialogs, the right column's plan snapshot and how the reading column moves. Pure.

use std::cell::Cell;
use std::time::Duration;

use gpui_kit::{EntityId, Pixels, SharedString};
use gs_core::contracts::ideas::{IdeaOn, IdeaPick};
use gs_core::session::turn_cause::TurnCause;

use super::lesson_next::NextKey;
use crate::derive::learner_files::LearnerFile;
use crate::derive::lesson::Verdict;
use crate::derive::lesson_dock::PageBox;
use crate::kit::lesson::review::FromEarlierRow;
use crate::kit::tool_words::is_plain;
use crate::motion::moment::Moment;
use crate::motion::scroll::{Follow, Glide, ReadingPlace};
use crate::records::lesson::{ApprovalItem, BackgroundJob, PendingQuestion, StepJump};
use crate::records::lesson_items::{AnsweredMore, AnsweredRecord, FigureData};
use crate::records::lesson_sheets::ProblemListItem;
use crate::view_state::OpenRightFile;
use crate::writing::TypedMath;

/// What the wait shows while the teacher or a background helper works.
#[derive(Clone)]
pub(crate) struct Work {
	/// True while a main teacher turn is running; false when only background jobs or their approvals wait.
	pub(crate) turn_live: bool,
	pub(crate) cause: TurnCause,
	pub(crate) number: Option<usize>,
	pub(crate) opened: Moment,
	pub(crate) writing: Option<Moment>,
	pub(crate) approvals: Vec<ApprovalItem>,
	pub(crate) reading: Option<FigureData>,
	pub(crate) jobs: Vec<BackgroundJob>,
}

impl Work {
	/// Whether the page waits on it: a turn runs, or a request waits for its answer.
	pub(crate) fn is_waited_for(&self) -> bool {
		self.turn_live || !self.approvals.is_empty()
	}

	/// Whether the page says the teacher works. Not over a tool row that says so itself, nor while a
	/// request waits, since then it is the learner's turn.
	pub(crate) fn says_teacher_works(&self, tool_running: bool) -> bool {
		self.turn_live && !tool_running && self.approvals.is_empty()
	}

	/// Whether the reply itself waits for an answer. A background job's request leaves it going on.
	pub(crate) fn turn_asks(&self) -> bool {
		self.approvals.iter().any(|card| !card.from_job)
	}
}

/// How the Stop pressed on a background job goes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum JobStop {
	Asked,
	/// It did not go through, so the job still runs and can be stopped again.
	Failed,
}

/// What the enlarged view over the lesson shows: a diagram by its Mermaid source, a figure the
/// teacher drew by its SVG and the space color it is inked in, a printed problem page, the plan, the
/// open problem, or a picture the learner sent.
#[derive(Clone)]
pub(crate) enum Enlarged {
	Diagram(SharedString),
	Figure(SharedString, gpui_kit::Hsla),
	/// The open problem's printed page, drawn as the page shows it (as printed or in the look's ink),
	/// with where the problem starts on it and the color it is outlined in there.
	Page(std::sync::Arc<[u8]>, Option<(PageBox, gpui_kit::Hsla)>),
	/// The lesson's plan as a map, drawn from the page's plan so it changes as the learner answers.
	Plan,
	/// The open problem, from the plan bar of a chat with no right column.
	Problem,
	/// A picture the learner sent, full size.
	Picture(std::sync::Arc<gpui_kit::RenderImage>),
}

/// A waiting question in Your turn: its question and options, the learner's pick(s), how sure they
/// are, keyboard walking state, and once sent the answer and when the verdict arrived.
#[derive(Clone)]
pub(crate) struct Asking {
	pub(crate) question: PendingQuestion,
	pub(crate) picked: Option<usize>,
	pub(crate) picked_all: Vec<usize>,
	pub(crate) sure: Option<usize>,
	pub(crate) walked: Option<usize>,
	pub(crate) opened: Option<Moment>,
	pub(crate) sent: Option<(Answer, Verdict)>,
	/// The words typed under a choice question's options, as last sent.
	pub(crate) own_words: Option<TypedMath>,
	pub(crate) judged: Option<Moment>,
	pub(crate) typed_right: Option<TypedMath>,
	pub(crate) review_row: Option<Box<FromEarlierRow>>,
}

impl Asking {
	pub(crate) fn new(question: PendingQuestion) -> Self {
		let typed_right = question.typed_right().cloned().map(TypedMath::right);
		Self {
			question,
			picked: None,
			picked_all: Vec::new(),
			sure: None,
			walked: None,
			opened: None,
			sent: None,
			own_words: None,
			judged: None,
			typed_right,
			review_row: None,
		}
	}

	pub(crate) fn is_picked(&self, at: usize) -> bool {
		self.picked_all.contains(&at)
	}
}

/// What Your turn holds above the writing box.
#[derive(Clone)]
pub(crate) enum Waits {
	Asking(Box<Asking>),
	Nothing(Option<NextKey>),
}

/// The answer the learner sent to a waiting question, kept until the next record reload lands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
	Picked(usize),
	PickedMany(Vec<usize>),
	Typed(TypedMath),
	Code(SharedString),
	DontKnow,
}

/// The page's error line, with what Try again beside it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failed {
	pub(crate) line: SharedString,
	pub(crate) again: TryAgain,
}

impl Failed {
	/// A reply that failed: Try again asks for it again.
	pub(crate) fn line(line: impl Into<SharedString>) -> Failed {
		Failed { line: line.into(), again: TryAgain::Reply }
	}

	/// Whether a reply failed. Any other line is about something the record never held, so no read
	/// of the record takes its place.
	pub(crate) fn is_reply(&self) -> bool {
		self.again == TryAgain::Reply
	}

	pub(crate) fn has_key(&self) -> bool {
		self.again != TryAgain::Nothing
	}
}

/// What Try again does. It lives inside its line, so whatever clears the line clears it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum TryAgain {
	/// Asks for the reply again: the record holds what the learner sent.
	Reply,
	/// Sends the writing box, where what was refused waits again.
	SendBox,
	/// Sends a pick from Ideas that never reached the record.
	Pick(IdeaPick, IdeaOn),
	/// No key shows: what was refused is pressed again where it stands, such as an answer on its card.
	#[default]
	Nothing,
}

/// An answered question drawn in the reading column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AnsweredBlock {
	pub(crate) tool_call_id: SharedString,
	pub(crate) question: SharedString,
	/// The code, data or limits the question came with, shown on the opened card.
	pub(crate) details: Option<SharedString>,
	pub(crate) options: Vec<SharedString>,
	/// The options the learner picked.
	pub(crate) answer_text: Option<SharedString>,
	/// What the learner typed, which can come with a pick.
	pub(crate) typed_answer: Option<TypedMath>,
	pub(crate) dont_know: bool,
	pub(crate) verdict: Option<Verdict>,
	pub(crate) right_text: Option<SharedString>,
	pub(crate) typed_right: Option<Box<TypedMath>>,
	pub(crate) thinking: Option<SharedString>,
	pub(crate) files: Vec<LearnerFile>,
	pub(crate) more: Option<Box<AnsweredMore>>,
}

impl AnsweredBlock {
	/// Whether its card shows the learner's answer: one not known and judged shows only its verdict.
	pub(crate) fn shows_given(&self) -> bool {
		!(self.dont_know && self.verdict.is_some())
	}

	/// The learner's answer as its card writes it in words, if it does: a typed answer that is math,
	/// or has math in it, is drawn instead, and so is a pick with math beside typed words.
	pub(crate) fn answer_words(&self) -> Option<SharedString> {
		if !self.shows_given() {
			return None;
		}
		if self.dont_know {
			return Some(gs_core::session::turn_cause::DONT_KNOW.into());
		}
		match (&self.answer_text, &self.typed_answer) {
			(Some(picked), Some(typed)) => typed.words().filter(|_| is_plain(picked)).map(|own| format!("{picked}, {own}").into()),
			(_, Some(typed)) => typed.words(),
			(picked, None) => picked.clone(),
		}
	}

	/// Whether the learner picked right, as a plugin is told: only a question with choices is right or
	/// wrong. A written answer has the teacher's grade, which can lie between the two.
	pub(crate) fn picked_right(&self) -> Option<bool> {
		match self.verdict {
			Some(Verdict::Right) if !self.options.is_empty() => Some(true),
			Some(Verdict::Wrong) if !self.options.is_empty() => Some(false),
			_ => None,
		}
	}

	pub(crate) fn from_record(record: AnsweredRecord) -> Self {
		let (answer_text, typed_answer) = if record.is_choice || record.dont_know {
			(record.given_text, record.own_words.map(TypedMath::new))
		} else {
			(None, record.given_text.map(if record.is_code { TypedMath::code } else { TypedMath::new }))
		};
		let (right_text, typed_right) = if record.is_choice {
			(record.right_text, None)
		} else {
			(None, record.right_text.map(TypedMath::right))
		};
		Self {
			tool_call_id: record.tool_call_id,
			question: record.question,
			details: record.details,
			options: record.options,
			answer_text,
			typed_answer,
			dont_know: record.dont_know,
			verdict: record.verdict,
			right_text,
			typed_right: typed_right.map(Box::new),
			thinking: record.thinking,
			files: record.files,
			more: record.more.map(Box::new),
		}
	}
}

/// Citation chip currently under the pointer in a teacher passage, for the right-column
/// warm-paper File viewer hover tether (`110 ms`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HoveredCitation {
	/// The passage the chip stands in.
	pub(crate) passage: EntityId,
	pub(crate) file_id: SharedString,
	pub(crate) page: usize,
}

/// Emitted when a file/slide citation chip is clicked on a wide (`>= 960 pt`) chat so `Frame`
/// opens the file in the right-column `File` tab (`set_open_right_file`, `RightTab::File`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CitationOpened {
	pub(crate) workspace_key: SharedString,
	pub(crate) file: OpenRightFile,
}

/// Modal dialogs opened from the Lesson More menu.
pub(crate) enum LessonDialogKind {
	SkipQuestion,
	/// `problem` is the tool call that posed it: a reply can end with another one open.
	DiscardProblem { problem: SharedString },
	EndPlan,
	MoveSpace { picked: Option<SharedString> },
	DeleteLesson,
}

/// Wait state stashed when ending a plan in fixture mode (`app == None`), so immediate Undo
/// restores any check that `End plan` dismissed just like `undo_end_chat_plan` on disk.
pub(crate) struct FixturePausedPlan {
	pub(crate) prev_waits: Option<Waits>,
	pub(crate) pushed_skipped: bool,
}

/// Active study plan or homework problem-list snapshot handed to the right workspace column.
#[derive(Clone, Debug)]
pub(crate) struct LessonPlanSnapshot {
	pub(crate) steps: Vec<SharedString>,
	pub(crate) jumps: Vec<Option<StepJump>>,
	pub(crate) links: Vec<(usize, usize)>,
	pub(crate) visited: Vec<bool>,
	pub(crate) done: usize,
	pub(crate) current: Option<usize>,
	pub(crate) is_homework: bool,
	pub(crate) problems: Vec<ProblemListItem>,
	pub(crate) open_problem_number: Option<SharedString>,
}

/// How the reading column moves during this visit: the view's glide to its end while it follows,
/// its glide to a block asked for, Find's glide to a place, and when the blocks that came arrived.
/// Another chat starts them over.
#[derive(Default)]
pub(crate) struct ColumnMoves {
	/// A cell, since each draw places the view while it holds the page only to read it.
	pub(crate) follow: Cell<Follow>,
	/// The view's glide to a block: an answer gone back to, a check pinned to the top.
	pub(crate) glide: Glide,
	/// Find's glide to a place it found, which every passage and Find's own reveal share.
	pub(crate) find: Glide,
	/// The block the view glides to once a layout has placed it, by its place among the column's
	/// children, and how far under that child's top.
	pub(crate) to_block: Cell<Option<(usize, Pixels)>>,
	/// What holds the block the learner reads in its place while the page does not follow.
	pub(crate) reading: ReadingPlace,
	pub(crate) arrivals: Arrivals,
}

/// Longer than any block's rise takes, with its wait for the letters above it.
const RISE_KEPT: Duration = Duration::from_secs(1);

/// When the blocks that came during this visit arrived, by their place in the column, so each
/// rises in from then. A block read with the page has none, and one is forgotten once its rise is
/// long over.
#[derive(Clone, Debug, Default)]
pub(crate) struct Arrivals(Vec<(usize, Moment)>);

impl Arrivals {
	/// The blocks at `places` came, and rise from `when`.
	pub(crate) fn came(&mut self, places: impl IntoIterator<Item = usize>, when: Moment) {
		self.0.retain(|(_, at)| at.after(RISE_KEPT) > when);
		self.0.extend(places.into_iter().map(|place| (place, when)));
	}

	/// The column holds `len` blocks now: an arrival past them went with its block.
	pub(crate) fn trim(&mut self, len: usize) {
		self.0.retain(|(place, _)| *place < len);
	}

	/// When the block at `place` arrived, if it came during this visit.
	pub(crate) fn of(&self, place: usize) -> Option<Moment> {
		self.0.iter().rev().find(|(at, _)| *at == place).map(|(_, when)| *when)
	}
}

impl crate::pages::lesson::LessonPage {
	/// Live learning context held by this open lesson for highlighting active and completed topics
	/// when Graph is opened from this lesson.
	pub(crate) fn sky_focus(&self) -> crate::derive::space_sky::LessonFocus {
		let plan_active = self.has_active_plan();
		let active_step = plan_active.then(|| self.current.and_then(|idx| self.plan_steps.get(idx).cloned())).flatten();
		let done_steps = if plan_active || self.at_end {
			self.plan_steps
				.iter()
				.enumerate()
				.filter(|&(idx, _)| {
					// The step the plan stood at is done too once the plan is over.
					let is_current = self.current == Some(idx);
					if is_current { !plan_active } else { self.plan_visited.get(idx).copied().unwrap_or(false) }
				})
				.map(|(_, title)| title.clone())
				.collect()
		} else {
			Vec::new()
		};
		let lesson_title = (!self.title.trim().is_empty() && self.title.as_ref() != "Lesson").then(|| self.title.clone());
		crate::derive::space_sky::LessonFocus { active_step, done_steps, lesson_title }
	}
}

#[cfg(test)]
mod tests {
	use gpui_kit::TestAppContext;
	use gs_json::json;

	use super::*;
	use crate::records::lesson::project_chat;
	use crate::records::lesson_items::RecordItem;

	#[test]
	fn code_read_back_from_the_record_shows_as_it_was_typed() {
		let chat = json!({ "id": "chat_code", "kind": "study", "messages": [
			{ "role": "assistant", "content": [{ "type": "toolCall", "id": "w1", "name": "write_code", "arguments": { "question": "Swap a and b.", "language": "python" } }], "timestamp": 1 },
			{ "role": "toolResult", "toolCallId": "w1", "toolName": "write_code", "isError": false, "details": { "kind": "code", "code": "a, b = b, a", "language": "python" }, "timestamp": 2 }
		] });
		let items = project_chat(&chat).items;
		let [RecordItem::Answered(answered)] = items.as_slice() else { panic!("expected one answered card: {items:?}") };
		assert_eq!(AnsweredBlock::from_record(answered.clone()).answer_words().as_deref(), Some("a, b = b, a"));
	}

	/// The learner's own words to a question with options show as typed, never as Markdown.
	#[test]
	fn own_words_to_a_choice_question_show_as_they_were_typed() {
		for (picked, own, label, shown) in [
			("a", "__init__ runs *first*", "Mornings", Some("Mornings, __init__ runs *first*")),
			("", "1. is wrong", "Mornings", Some("1. is wrong")),
			("a", "only x", "$x^2$", None),
		] {
			let answers = if picked.is_empty() { json!([]) } else { json!([{ "index": 1, "label": label, "value": picked }]) };
			let chat = json!({ "id": "chat_own", "kind": "study", "messages": [
				{ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "ask_user_question", "arguments": { "question": "When?", "options": [{ "label": label, "value": "a" }, { "label": "Never", "value": "b" }] } }], "timestamp": 1 },
				{ "role": "toolResult", "toolCallId": "q1", "toolName": "ask_user_question", "isError": false, "details": { "answers": answers, "other": own }, "timestamp": 2 }
			] });
			let items = project_chat(&chat).items;
			let [RecordItem::Answered(answered)] = items.as_slice() else { panic!("expected one answered card: {items:?}") };
			let block = AnsweredBlock::from_record(answered.clone());
			assert_eq!(block.answer_words().as_deref(), shown, "{own}");
			assert_eq!(block.typed_answer.map(|typed| typed.source.to_string()).as_deref(), Some(own));
		}
	}

	/// A plugin is told right or wrong only of a graded quiz, as `docs/plugins/host-tools.md` promises.
	#[test]
	fn only_a_pick_the_quiz_judged_is_right_or_wrong_to_a_plugin() {
		let choices = json!({ "question": "Which?", "options": [{ "label": "Yes" }, { "label": "No" }], "correctAnswer": "Yes" });
		let asked = |tool: &str, args: &gs_json::Json, details: gs_json::Json, grade: Option<&str>| {
			let chat = json!({ "id": "chat_told", "kind": "study", "messages": [
				{ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": tool, "arguments": args }], "timestamp": 1 },
				{ "role": "toolResult", "toolCallId": "q1", "toolName": tool, "isError": false, "details": details, "timestamp": 2 },
				{ "role": "toolResult", "toolCallId": "g1", "toolName": "grade_answer", "isError": false, "details": { "targetCallId": grade.map(|_| "q1"), "outcome": grade }, "timestamp": 3 }
			] });
			let items = project_chat(&chat).items;
			let [RecordItem::Answered(answered)] = items.as_slice() else { panic!("expected one answered card: {items:?}") };
			let block = AnsweredBlock::from_record(answered.clone());
			(block.verdict, block.picked_right())
		};
		let written = json!({ "question": "Why?", "correctAnswer": "Because." });
		for (grade, verdict) in [("right", Verdict::Right), ("partial", Verdict::Partial), ("wrong", Verdict::Wrong)] {
			assert_eq!(asked("explain", &written, json!({ "text": "Since." }), Some(grade)), (Some(verdict), None), "{grade}");
		}
		let picked = |label: &str, correct: bool| json!({ "answers": [{ "label": label }], "correct": correct });
		assert_eq!(asked("quiz", &choices, picked("Yes", true), None), (Some(Verdict::Right), Some(true)));
		assert_eq!(asked("quiz", &choices, picked("No", false), None), (Some(Verdict::Wrong), Some(false)));
		assert_eq!(asked("quiz", &choices, json!({ "dontKnow": true }), None), (Some(Verdict::DidntKnow), None));
		assert_eq!(asked("quiz", &choices, json!({ "dismissed": true }), None), (Some(Verdict::Skipped), None));
	}

	#[gpui_kit::test]
	fn arrivals_keep_what_came_until_its_block_goes_or_its_rise_is_long_over(cx: &mut TestAppContext) {
		let first = cx.update(|cx| Moment::now(cx));
		let mut arrivals = Arrivals::default();
		arrivals.came(3..5, first);
		assert_eq!((arrivals.of(2), arrivals.of(3), arrivals.of(4)), (None, Some(first), Some(first)));
		// The learner's message failed to send and left the column.
		arrivals.trim(4);
		assert_eq!(arrivals.of(4), None);
		// A block that came later, its rise waiting for the letters above it.
		let later = first.after(RISE_KEPT * 2);
		arrivals.came(4..5, later.after(Duration::from_millis(200)));
		assert_eq!((arrivals.of(3), arrivals.of(4)), (None, Some(later.after(Duration::from_millis(200)))));
	}
}
