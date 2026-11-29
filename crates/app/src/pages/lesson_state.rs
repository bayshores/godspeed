//! Your turn's writing box in each state of the lesson: its placeholder, its keys and which one is
//! bright, what Enter presses, and whether the stuck keys can be pressed. A port of today's
//! `lessonBox` (lesson-box-model.ts) for the states the scripted teacher reaches: a choice question, a
//! question answered in the box, and nothing waiting. Pure.

/// What waits in Your turn, as the box sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BoxTurn {
	/// Choices above the box; `picked` says one is.
	Choice { picked: bool },
	/// The box's words are the answer.
	Written,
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

/// The box for `turn`, with the teacher `busy` writing a reply and words typed or not.
pub(crate) fn lesson_box(teacher: &str, busy: bool, typed: bool, turn: BoxTurn) -> BoxView {
	let ask = |can: bool, bright: bool| BoxKey { action: BoxAction::Send, label: format!("Ask {teacher}"), bright, off: !can };
	match turn {
		// A line sent while the teacher works steers what it writes.
		BoxTurn::Ask { next_key } if busy => BoxView {
			placeholder: format!("Tell {teacher} what to focus on"),
			keys: vec![BoxKey { action: BoxAction::Send, label: SEND.to_owned(), bright: typed && !next_key, off: !typed }],
			enter: typed.then_some(BoxAction::Send),
			stuck: None,
		},
		BoxTurn::Ask { next_key } => BoxView { placeholder: QUESTION.to_owned(), keys: vec![ask(typed, typed && !next_key)], enter: typed.then_some(BoxAction::Send), stuck: None },
		BoxTurn::Choice { .. } | BoxTurn::Written => {
			let ready = match turn {
				BoxTurn::Choice { picked } => picked,
				_ => typed,
			};
			let can_submit = ready && !busy;
			// A question beside the open one waits for the teacher.
			let can_ask = typed && !busy;
			// Words under choices with none picked can only be a question.
			let asks_on_enter = turn == (BoxTurn::Choice { picked: false }) && can_ask;
			let enter = if can_submit {
				Some(BoxAction::Submit)
			} else {
				asks_on_enter.then_some(BoxAction::Send)
			};
			BoxView {
				placeholder: if turn == BoxTurn::Written { WRITTEN } else { REASONING }.to_owned(),
				keys: vec![ask(can_ask, asks_on_enter), BoxKey { action: BoxAction::Submit, label: SUBMIT.to_owned(), bright: !asks_on_enter, off: !can_submit }],
				enter,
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
		let none = lesson_box("Quigley", false, false, BoxTurn::Choice { picked: false });
		assert_eq!(none.placeholder, "Your reasoning or a question");
		assert_eq!(bright(&none), ["Submit answer"]);
		assert!(none.keys.iter().all(|key| key.off), "nothing can be sent yet");
		assert_eq!(none.enter, None);
		let words = lesson_box("Quigley", false, true, BoxTurn::Choice { picked: false });
		assert_eq!((bright(&words), words.enter), (vec!["Ask Quigley"], Some(BoxAction::Send)));
		let picked = lesson_box("Quigley", false, true, BoxTurn::Choice { picked: true });
		assert_eq!((bright(&picked), picked.enter), (vec!["Submit answer"], Some(BoxAction::Submit)));
		assert!(!picked.keys[0].off, "the ask key sends the words beside a pick");
	}

	#[test]
	fn a_written_answer_is_the_boxs_words() {
		let empty = lesson_box("Quigley", false, false, BoxTurn::Written);
		assert_eq!((empty.placeholder.as_str(), empty.enter), ("An answer or a question", None));
		let typed = lesson_box("Quigley", false, true, BoxTurn::Written);
		assert_eq!((bright(&typed), typed.enter), (vec!["Submit answer"], Some(BoxAction::Submit)));
		assert_eq!(typed.stuck, Some(StuckKeys { dont_know_off: false, lines_off: false }));
	}

	#[test]
	fn while_the_teacher_works_the_box_steers_and_nothing_can_be_answered() {
		let working = lesson_box("Quigley", true, false, BoxTurn::Ask { next_key: false });
		assert_eq!(working.placeholder, "Tell Quigley what to focus on");
		assert_eq!((working.keys[0].label.as_str(), working.keys[0].off), ("Send", true));
		let steer = lesson_box("Quigley", true, true, BoxTurn::Ask { next_key: false });
		assert_eq!((bright(&steer), steer.enter), (vec!["Send"], Some(BoxAction::Send)));
		let waiting = lesson_box("Quigley", true, true, BoxTurn::Choice { picked: true });
		assert_eq!(waiting.enter, None);
		assert_eq!(waiting.stuck, Some(StuckKeys { dont_know_off: true, lines_off: true }));
	}

	#[test]
	fn with_nothing_waiting_the_box_asks_and_the_next_key_stays_bright() {
		let idle = lesson_box("Quigley", false, true, BoxTurn::Ask { next_key: true });
		assert_eq!((idle.placeholder.as_str(), idle.keys[0].label.as_str()), ("Your question", "Ask Quigley"));
		assert!(bright(&idle).is_empty(), "the next step's key keeps the bright fill");
		assert_eq!(idle.stuck, None);
	}
}
