//! The lesson page's plain state types: what Your turn waits on (`Waits`, `Asking`), sent answers,
//! citations, its dialogs and the right column's plan snapshot. Pure.

use gpui_kit::SharedString;

use super::lesson_next::NextKey;
use crate::derive::lesson::Verdict;
use crate::kit::lesson::review::FromEarlierRow;
use crate::motion::moment::Moment;
use crate::records::lesson::{PendingQuestion, StepJump};
use crate::records::lesson_items::AnsweredRecord;
use crate::records::lesson_sheets::ProblemListItem;
use crate::view_state::OpenRightFile;
use crate::writing::TypedMath;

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
	pub(crate) judged: Option<Moment>,
	pub(crate) typed_right: Option<TypedMath>,
	pub(crate) review_row: Option<Box<FromEarlierRow>>,
	pub(crate) why_open: bool,
}

impl Asking {
	pub(crate) fn new(question: PendingQuestion) -> Self {
		let typed_right = question.typed_right().cloned().map(TypedMath::new);
		Self {
			question,
			picked: None,
			picked_all: Vec::new(),
			sure: None,
			walked: None,
			opened: None,
			sent: None,
			judged: None,
			typed_right,
			review_row: None,
			why_open: false,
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

/// An answered question drawn in the reading column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AnsweredBlock {
	pub(crate) tool_call_id: SharedString,
	pub(crate) question: SharedString,
	pub(crate) options: Vec<SharedString>,
	pub(crate) answer_text: Option<SharedString>,
	pub(crate) typed_answer: Option<TypedMath>,
	pub(crate) dont_know: bool,
	pub(crate) verdict: Option<Verdict>,
	pub(crate) right_text: Option<SharedString>,
	pub(crate) typed_right: Option<TypedMath>,
	pub(crate) thinking: Option<SharedString>,
}

impl AnsweredBlock {
	pub(crate) fn from_record(record: AnsweredRecord) -> Self {
		let (answer_text, typed_answer) = if record.is_choice || record.dont_know {
			(record.given_text, None)
		} else {
			(None, record.given_text.map(TypedMath::new))
		};
		let (right_text, typed_right) = if record.is_choice {
			(record.right_text, None)
		} else {
			(None, record.right_text.map(TypedMath::new))
		};
		Self {
			tool_call_id: record.tool_call_id,
			question: record.question,
			options: record.options,
			answer_text,
			typed_answer,
			dont_know: record.dont_know,
			verdict: record.verdict,
			right_text,
			typed_right,
			thinking: record.thinking,
		}
	}
}

/// Citation chip currently under the pointer in a teacher passage, for the right-column
/// warm-paper File viewer hover tether (`110 ms`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HoveredCitation {
	pub(crate) file_id: Option<SharedString>,
	pub(crate) label: SharedString,
	pub(crate) page: Option<usize>,
}

/// Emitted when a file/slide citation chip is clicked on a wide (`>= 960 pt`) chat so `Frame`
/// opens the file in the right-column `File` tab (`set_open_right_file`, `RightTab::File`,
/// `set_right_open(true)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CitationOpened {
	pub(crate) workspace_key: SharedString,
	pub(crate) file: OpenRightFile,
}

/// Modal dialogs opened from the Lesson More menu.
pub(crate) enum LessonDialogKind {
	SkipQuestion,
	DiscardProblem,
	MoveSpace { picked: Option<SharedString> },
	DeleteLesson,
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
	pub(crate) checkpoint: bool,
	pub(crate) next_title: Option<SharedString>,
	pub(crate) is_homework: bool,
	pub(crate) problems: Vec<ProblemListItem>,
	pub(crate) open_problem_number: Option<SharedString>,
	pub(crate) busy: bool,
}
