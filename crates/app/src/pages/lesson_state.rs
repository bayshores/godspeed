//! Your turn's writing box in each state of the lesson: its placeholder, its keys and which one is
//! bright, what Enter presses, whether files can be attached, and whether the stuck keys can be
//! pressed. A port of today's `lessonBox` (`lesson-box-model.ts`). Pure.

/// What waits in Your turn, as the box sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BoxTurn {
	/// Answer control above the box (choices, code editor, or From earlier review).
	/// `picked`: a choice or code is ready. `own_answer`: `ask_user_question` whose box text
	/// submits as `other` when nothing is picked. `review`: app-posed From earlier question that
	/// grades locally without waking the teacher.
	Choice { picked: bool, own_answer: bool, review: bool },
	/// The box's words (and optional files) are the answer.
	Written { takes_files: bool },
	/// Nothing waits: the box asks the teacher something. `next_key`: the next step's key shows
	/// above the box and stays the bright one.
	Ask { next_key: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BoxAction {
	/// Sends the box's words: a question, or a note that steers the reply.
	Send,
	/// Sends the answer.
	Submit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BoxKey {
	pub(crate) action: BoxAction,
	pub(crate) label: String,
	/// The view's one bright key.
	pub(crate) bright: bool,
	/// Shown, and not pressable.
	pub(crate) off: bool,
}

/// Whether the stuck keys can be pressed: "I don't know", and the two that send a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StuckKeys {
	pub(crate) dont_know_off: bool,
	pub(crate) lines_off: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BoxView {
	pub(crate) placeholder: String,
	/// The ask key, then the answer key; nothing waiting has one. At most one is bright.
	pub(crate) keys: Vec<BoxKey>,
	/// What Enter in the box presses; none makes a new line.
	pub(crate) enter: Option<BoxAction>,
	/// Whether the Attach button shows for this turn state.
	pub(crate) attach: bool,
	/// None with nothing waiting.
	pub(crate) stuck: Option<StuckKeys>,
}

/// The "Try asking" lines under Your turn while nothing waits, each sent as if typed in the box
/// (today's `LESSON_IDEAS`).
pub(crate) const TRY_ASKING: [&str; 4] = ["Draw it", "Show a demo", "Look it up", "Quiz me"];

const SUBMIT: &str = "Submit answer";
const SEND: &str = "Send";
const WRITTEN: &str = "An answer or a question";
const REASONING: &str = "Your reasoning or a question";
const QUESTION: &str = "Your question";

/// The box for `turn`, with the teacher `busy`, words `typed`, and waiting attachments `has_files`.
pub(crate) fn lesson_box(teacher: &str, busy: bool, typed: bool, has_files: bool, turn: BoxTurn) -> BoxView {
	let ask = |can: bool, bright: bool| BoxKey { action: BoxAction::Send, label: format!("Ask {teacher}"), bright, off: !can };
	// A line sent while the teacher writes steers the reply, and a steer carries no files.
	let steers = !(busy && has_files);
	match turn {
		BoxTurn::Ask { next_key } if busy => {
			let can_send = typed && steers;
			BoxView {
				placeholder: format!("Tell {teacher} what to focus on"),
				keys: vec![BoxKey { action: BoxAction::Send, label: SEND.to_owned(), bright: can_send && !next_key, off: !can_send }],
				enter: can_send.then_some(BoxAction::Send),
				attach: false,
				stuck: None,
			}
		}
		BoxTurn::Ask { next_key } => {
			let can_ask = (typed || has_files) && steers;
			BoxView {
				placeholder: QUESTION.to_owned(),
				keys: vec![ask(can_ask, can_ask && !next_key)],
				enter: can_ask.then_some(BoxAction::Send),
				attach: true,
				stuck: None,
			}
		}
		BoxTurn::Choice { picked, own_answer, review } => {
			let ready = picked || (own_answer && typed);
			// An answer to a question from earlier wakes nobody, so it goes in while the teacher writes.
			let can_answer = !busy || review;
			let can_submit = ready && can_answer;
			let can_ask = typed && !busy;
			let asks_on_enter = !own_answer && !picked && can_ask;
			let enter = if can_submit {
				Some(BoxAction::Submit)
			} else {
				asks_on_enter.then_some(BoxAction::Send)
			};
			BoxView {
				placeholder: if own_answer && !picked { WRITTEN } else { REASONING }.to_owned(),
				keys: vec![ask(can_ask, asks_on_enter), BoxKey { action: BoxAction::Submit, label: SUBMIT.to_owned(), bright: !asks_on_enter, off: !can_submit }],
				enter,
				attach: own_answer && !review,
				stuck: Some(StuckKeys { dont_know_off: !can_answer, lines_off: busy }),
			}
		}
		BoxTurn::Written { takes_files } => {
			let ready = typed || (takes_files && has_files);
			let can_submit = ready && !busy;
			let can_ask = typed && !busy;
			BoxView {
				placeholder: WRITTEN.to_owned(),
				keys: vec![ask(can_ask, false), BoxKey { action: BoxAction::Submit, label: SUBMIT.to_owned(), bright: true, off: !can_submit }],
				enter: can_submit.then_some(BoxAction::Submit),
				attach: takes_files,
				stuck: Some(StuckKeys { dont_know_off: busy, lines_off: busy }),
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn bright(view: &BoxView) -> Vec<&str> {
		view.keys.iter().filter(|key| key.bright).map(|key| key.label.as_str()).collect()
	}

	#[test]
	fn a_choice_question_submits_once_picked_and_asks_when_words_are_typed_under_no_pick() {
		let choice = |picked| BoxTurn::Choice { picked, own_answer: false, review: false };
		let none = lesson_box("Quigley", false, false, false, choice(false));
		assert_eq!(none.placeholder, "Your reasoning or a question");
		assert_eq!(bright(&none), ["Submit answer"]);
		assert!(none.keys.iter().all(|key| key.off), "nothing can be sent yet");
		assert_eq!(none.enter, None);
		assert!(!none.attach);
		let words = lesson_box("Quigley", false, true, false, choice(false));
		assert_eq!((bright(&words), words.enter), (vec!["Ask Quigley"], Some(BoxAction::Send)));
		let picked = lesson_box("Quigley", false, true, false, choice(true));
		assert_eq!((bright(&picked), picked.enter), (vec!["Submit answer"], Some(BoxAction::Submit)));
		assert!(!picked.keys[0].off, "the ask key sends the words beside a pick");
	}

	#[test]
	fn ask_with_own_answer_and_review_while_busy_follow_today_rules() {
		let own = lesson_box("Quigley", false, true, false, BoxTurn::Choice { picked: false, own_answer: true, review: false });
		assert_eq!(own.placeholder, "An answer or a question");
		assert_eq!(own.enter, Some(BoxAction::Submit));
		assert!(own.attach);

		let review_busy = lesson_box("Quigley", true, false, false, BoxTurn::Choice { picked: true, own_answer: false, review: true });
		assert_eq!(review_busy.enter, Some(BoxAction::Submit), "review answers go in while the teacher writes");
		assert_eq!(review_busy.stuck, Some(StuckKeys { dont_know_off: false, lines_off: true }));
	}

	#[test]
	fn a_written_answer_is_the_boxs_words_or_attached_files() {
		let empty = lesson_box("Quigley", false, false, false, BoxTurn::Written { takes_files: true });
		assert_eq!((empty.placeholder.as_str(), empty.enter, empty.attach), ("An answer or a question", None, true));
		let typed = lesson_box("Quigley", false, true, false, BoxTurn::Written { takes_files: true });
		assert_eq!((bright(&typed), typed.enter), (vec!["Submit answer"], Some(BoxAction::Submit)));
		let file_only = lesson_box("Quigley", false, false, true, BoxTurn::Written { takes_files: true });
		assert_eq!(file_only.enter, Some(BoxAction::Submit));
	}

	#[test]
	fn while_the_teacher_works_the_box_steers_without_files() {
		let working = lesson_box("Quigley", true, false, false, BoxTurn::Ask { next_key: false });
		assert_eq!(working.placeholder, "Tell Quigley what to focus on");
		assert_eq!((working.keys[0].label.as_str(), working.keys[0].off, working.attach), ("Send", true, false));
		let steer = lesson_box("Quigley", true, true, false, BoxTurn::Ask { next_key: false });
		assert_eq!((bright(&steer), steer.enter), (vec!["Send"], Some(BoxAction::Send)));
		let steer_with_file = lesson_box("Quigley", true, true, true, BoxTurn::Ask { next_key: false });
		assert_eq!(steer_with_file.enter, None, "steers carry no files");
		let waiting = lesson_box("Quigley", true, true, false, BoxTurn::Choice { picked: true, own_answer: false, review: false });
		assert_eq!(waiting.enter, None);
		assert_eq!(waiting.stuck, Some(StuckKeys { dont_know_off: true, lines_off: true }));
	}

	#[test]
	fn with_nothing_waiting_the_box_asks_with_files_and_the_next_key_stays_bright() {
		let idle = lesson_box("Quigley", false, true, false, BoxTurn::Ask { next_key: true });
		assert_eq!((idle.placeholder.as_str(), idle.keys[0].label.as_str(), idle.attach), ("Your question", "Ask Quigley", true));
		assert!(bright(&idle).is_empty(), "the next step's key keeps the bright fill");
		assert_eq!(idle.stuck, None);
		let file_ask = lesson_box("Quigley", false, false, true, BoxTurn::Ask { next_key: false });
		assert_eq!(file_ask.enter, Some(BoxAction::Send));
	}
}
