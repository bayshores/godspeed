//! Chat-first lesson composer state, single-bright-key derivation (`BrightKey`), and right-column
//! plan snapshot types. Pure.

use gpui_kit::SharedString;

use crate::derive::lesson::Verdict;
use crate::records::lesson::StepJump;
use crate::records::lesson_items::AnsweredRecord;
use crate::records::lesson_sheets::ProblemListItem;
use crate::view_state::OpenRightFile;
use crate::writing::TypedMath;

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

/// The lines of the lesson's Ideas card while idle, each sent as if typed in the box.
pub(crate) const TRY_ASKING: [&str; 5] = ["Teach me this", "Draw it", "Show a demo", "Look it up", "Quiz me"];

/// Placeholder for the lesson foot composer in every state.
pub(crate) const COMPOSER_PLACEHOLDER: &str = "Ask anything";

/// Which single control in a chat view carries the bright primary fill at any instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BrightKey {
	None,
	Allow,
	Send,
	Answer,
	Continue,
	Retry,
}

/// Strict single-bright-key priority across the entire chat workspace:
/// 1. `approval_waiting` -> `Allow`
/// 2. `composer_can_send` -> `Send` (including mid-turn steering while `busy`)
/// 3. `answer_ready && !busy` -> `Answer`
/// 4. `checkpoint_waiting && !busy` -> `Continue`
/// 5. `failed && !busy` -> `Retry`
/// 6. otherwise -> `None`
pub(crate) fn derive_bright_key(
	approval_waiting: bool,
	composer_can_send: bool,
	answer_ready: bool,
	checkpoint_waiting: bool,
	failed: bool,
	busy: bool,
) -> BrightKey {
	if approval_waiting {
		BrightKey::Allow
	} else if composer_can_send {
		BrightKey::Send
	} else if answer_ready && !busy {
		BrightKey::Answer
	} else if checkpoint_waiting && !busy {
		BrightKey::Continue
	} else if failed && !busy {
		BrightKey::Retry
	} else {
		BrightKey::None
	}
}

/// Actions triggered from the foot writing row (never grades or submits a check card).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BoxAction {
	/// Sends the box's words or attachments as a chat message, or steers a running reply.
	Send,
	/// Moves a non-checkpoint lesson on (`Next problem`, `Start problem N`, `Done for today`, `Start again`).
	Next,
}

/// Derived state of the lesson foot composer and check-card primary key for one frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BoxView {
	pub(crate) placeholder: String,
	/// Whether the foot Send key is pressable (`ChatInput::Text` or mid-turn steer).
	pub(crate) can_send: bool,
	/// The one bright primary key across the chat view.
	pub(crate) bright: BrightKey,
	/// What Enter in the foot box presses (`Some(BoxAction::Send)` when `can_send`, else `None`).
	pub(crate) enter: Option<BoxAction>,
	/// Whether the Attach button shows for this turn state.
	pub(crate) attach: bool,
	/// The teacher works or a send is on its way: the row steers, and Stop shows.
	pub(crate) busy: bool,
	/// Whether the active in-stream check card has a ready answer.
	pub(crate) answer_ready: bool,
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

/// Computes the foot composer view and single `BrightKey` from the current turn state.
pub(crate) fn lesson_box(
	busy: bool,
	approval_waiting: bool,
	typed: bool,
	has_files: bool,
	answer_ready: bool,
	checkpoint_waiting: bool,
	failed: bool,
) -> BoxView {
	// A line sent while the teacher writes steers the reply, and a steer carries no files.
	let can_send = if busy { typed && !has_files } else { typed || has_files };
	let bright = derive_bright_key(approval_waiting, can_send, answer_ready, checkpoint_waiting, failed, busy);
	BoxView {
		placeholder: COMPOSER_PLACEHOLDER.to_owned(),
		can_send,
		bright,
		enter: can_send.then_some(BoxAction::Send),
		attach: !busy,
		busy,
		answer_ready,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn derive_bright_key_obeys_strict_priority_over_all_64_combinations() {
		let mut count = 0usize;
		for bits in 0u8..64 {
			let approval = (bits & 1) != 0;
			let composer = (bits & 2) != 0;
			let answer = (bits & 4) != 0;
			let checkpoint = (bits & 8) != 0;
			let failed = (bits & 16) != 0;
			let busy = (bits & 32) != 0;
			let got = derive_bright_key(approval, composer, answer, checkpoint, failed, busy);

			let expected = if approval {
				BrightKey::Allow
			} else if composer {
				BrightKey::Send
			} else if answer && !busy {
				BrightKey::Answer
			} else if checkpoint && !busy {
				BrightKey::Continue
			} else if failed && !busy {
				BrightKey::Retry
			} else {
				BrightKey::None
			};
			assert_eq!(got, expected, "mismatch for bits={bits:06b}");

			let active_keys = [
				got == BrightKey::Allow,
				got == BrightKey::Send,
				got == BrightKey::Answer,
				got == BrightKey::Continue,
				got == BrightKey::Retry,
			]
			.into_iter()
			.filter(|&on| on)
			.count();
			assert!(active_keys <= 1, "more than one bright key active for bits={bits:06b}: {got:?}");
			count += 1;
		}
		assert_eq!(count, 64);
	}

	#[test]
	fn foot_composer_always_prompts_ask_anything_and_only_sends_or_steers() {
		let idle = lesson_box(false, false, false, false, false, false, false);
		assert_eq!(idle.placeholder, "Ask anything");
		assert!(!idle.can_send);
		assert_eq!(idle.enter, None);
		assert_eq!(idle.bright, BrightKey::None);
		assert!(idle.attach);

		let answer_ready = lesson_box(false, false, false, false, true, false, false);
		assert_eq!(answer_ready.placeholder, "Ask anything");
		assert_eq!(answer_ready.bright, BrightKey::Answer);
		assert_eq!(answer_ready.enter, None);

		let typing_over_check = lesson_box(false, false, true, false, true, false, false);
		assert_eq!(typing_over_check.bright, BrightKey::Send);
		assert_eq!(typing_over_check.enter, Some(BoxAction::Send));

		let steering = lesson_box(true, false, true, false, true, true, true);
		assert_eq!(steering.placeholder, "Ask anything");
		assert!(steering.can_send);
		assert_eq!(steering.bright, BrightKey::Send);
		assert_eq!(steering.enter, Some(BoxAction::Send));
		assert!(!steering.attach);

		let steer_with_files = lesson_box(true, false, true, true, false, false, false);
		assert!(!steer_with_files.can_send, "steers carry no files");
		assert_eq!(steer_with_files.enter, None);

		let checkpoint = lesson_box(false, false, false, false, false, true, false);
		assert_eq!(checkpoint.bright, BrightKey::Continue);
		assert_eq!(checkpoint.enter, None);

		let failed = lesson_box(false, false, false, false, false, false, true);
		assert_eq!(failed.bright, BrightKey::Retry);

		let approval = lesson_box(true, true, true, false, true, true, true);
		assert_eq!(approval.bright, BrightKey::Allow);
	}
}
