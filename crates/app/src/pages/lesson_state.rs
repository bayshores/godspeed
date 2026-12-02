//! Your turn's writing row in each state of the lesson: its placeholder, its keys and which one is
//! bright, what Enter presses, whether files can be attached, and whether the stuck keys can be
//! pressed. Pure.

/// What waits in Your turn, as the box sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BoxTurn {
	/// Answer control above the box (choices, code editor, or From earlier review).
	/// `picked`: a choice or code is ready. `own_answer`: `ask_user_question` whose box text
	/// submits as `other` when nothing is picked. `review`: app-posed From earlier question that
	/// grades locally without waking the teacher.
	Choice { picked: bool, own_answer: bool, review: bool },
	/// The box's words (and optional files) are the answer.
	Written { takes_files: bool },
	/// Nothing waits: the box asks the teacher something. `next_key`: the words of the key that
	/// moves the lesson on. `problem`: a homework problem is open, so the box sends an answer.
	Ask { next_key: Option<String>, problem: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BoxAction {
	/// Sends the box's words: a question, or a note that steers the reply.
	Send,
	/// Sends the answer.
	Submit,
	/// Moves the lesson on: Continue, Next problem, Start, Start again or Done for today.
	Next,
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
	/// The row's keys left to right. At most one is bright.
	pub(crate) keys: Vec<BoxKey>,
	/// What Enter in the box presses; none makes a new line. Never the next key.
	pub(crate) enter: Option<BoxAction>,
	/// Whether the Attach button shows for this turn state.
	pub(crate) attach: bool,
	/// None with nothing waiting.
	pub(crate) stuck: Option<StuckKeys>,
}

impl BoxView {
	/// Whether a failed turn's "Try again" is the bright key: only while no key of the row is, and
	/// no Allow card holds the bright key.
	pub(crate) fn retry_bright(&self, allow: bool) -> bool {
		!allow && !self.keys.iter().any(|key| key.bright)
	}
}

/// The lines of the lesson's Ideas card while nothing waits, each sent as if typed in the box.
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
		// The next key hides while the teacher works.
		BoxTurn::Ask { .. } if busy => {
			let can_send = typed && steers;
			BoxView {
				placeholder: format!("Tell {teacher} what to focus on"),
				keys: vec![BoxKey { action: BoxAction::Send, label: SEND.to_owned(), bright: can_send, off: !can_send }],
				enter: can_send.then_some(BoxAction::Send),
				attach: false,
				stuck: None,
			}
		}
		BoxTurn::Ask { next_key, problem } => {
			let can_ask = typed || has_files;
			// An open problem waits for the learner's answer, so the box sends rather than asks.
			let (placeholder, label) = if problem { (WRITTEN.to_owned(), SEND.to_owned()) } else { (QUESTION.to_owned(), format!("Ask {teacher}")) };
			let mut keys = vec![BoxKey { action: BoxAction::Send, label, bright: can_ask, off: !can_ask }];
			keys.extend(next_key.map(|words| BoxKey { action: BoxAction::Next, label: words, bright: !can_ask, off: false }));
			BoxView { placeholder, keys, enter: can_ask.then_some(BoxAction::Send), attach: true, stuck: None }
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
		let ask = |next: Option<&str>| BoxTurn::Ask { next_key: next.map(str::to_owned), problem: false };
		let working = lesson_box("Quigley", true, false, false, ask(Some("Continue")));
		assert_eq!(working.placeholder, "Tell Quigley what to focus on");
		assert_eq!(working.keys.len(), 1, "the next key hides while the teacher works");
		assert_eq!((working.keys[0].label.as_str(), working.keys[0].off, working.attach), ("Send", true, false));
		let steer = lesson_box("Quigley", true, true, false, ask(None));
		assert_eq!((bright(&steer), steer.enter), (vec!["Send"], Some(BoxAction::Send)));
		let steer_with_file = lesson_box("Quigley", true, true, true, ask(None));
		assert_eq!(steer_with_file.enter, None, "steers carry no files");
		let waiting = lesson_box("Quigley", true, true, false, BoxTurn::Choice { picked: true, own_answer: false, review: false });
		assert_eq!(waiting.enter, None);
		assert_eq!(waiting.stuck, Some(StuckKeys { dont_know_off: true, lines_off: true }));
	}

	#[test]
	fn with_nothing_waiting_the_next_key_is_bright_until_words_or_files_are_in_the_box() {
		let ask = BoxTurn::Ask { next_key: Some("Continue".to_owned()), problem: false };
		let empty = lesson_box("Quigley", false, false, false, ask.clone());
		assert_eq!((empty.placeholder.as_str(), empty.attach, empty.stuck), ("Your question", true, None));
		let labels: Vec<_> = empty.keys.iter().map(|key| (key.label.as_str(), key.action)).collect();
		assert_eq!(labels, [("Ask Quigley", BoxAction::Send), ("Continue", BoxAction::Next)], "the ask key, then the next key");
		assert_eq!((bright(&empty), empty.enter), (vec!["Continue"], None), "Enter never presses the next key");
		assert!(empty.keys[0].off && !empty.keys[1].off);
		let typed = lesson_box("Quigley", false, true, false, ask.clone());
		assert_eq!((bright(&typed), typed.enter), (vec!["Ask Quigley"], Some(BoxAction::Send)));
		assert!(!typed.keys[1].off, "the plain next key still moves the lesson on");
		let file_only = lesson_box("Quigley", false, false, true, ask);
		assert_eq!((bright(&file_only), file_only.enter), (vec!["Ask Quigley"], Some(BoxAction::Send)));
		let no_next = lesson_box("Quigley", false, false, false, BoxTurn::Ask { next_key: None, problem: false });
		assert_eq!((no_next.keys.len(), bright(&no_next).len()), (1, 0));
	}

	#[test]
	fn with_a_problem_open_the_box_sends_an_answer() {
		let problem = |next: Option<&str>| BoxTurn::Ask { next_key: next.map(str::to_owned), problem: true };
		let empty = lesson_box("Quigley", false, false, false, problem(Some("Next problem")));
		assert_eq!((empty.placeholder.as_str(), empty.keys[0].label.as_str()), ("An answer or a question", "Send"));
		assert_eq!(bright(&empty), ["Next problem"]);
		let picked = lesson_box("Quigley", false, true, false, problem(Some("Next problem")));
		assert_eq!(bright(&picked), ["Send"]);
	}

	#[test]
	fn exactly_one_key_is_bright_and_try_again_takes_the_bright_fill_only_when_none_is() {
		let turns = [
			BoxTurn::Ask { next_key: Some("Continue".to_owned()), problem: false },
			BoxTurn::Ask { next_key: None, problem: true },
			BoxTurn::Choice { picked: false, own_answer: true, review: false },
			BoxTurn::Written { takes_files: true },
		];
		for turn in turns {
			for (busy, typed, files) in [(false, false, false), (false, true, false), (false, false, true), (true, true, false)] {
				let view = lesson_box("Quigley", busy, typed, files, turn.clone());
				let lit = bright(&view).len();
				assert!(lit <= 1, "two bright keys in {turn:?} {busy} {typed} {files}");
				assert_eq!(view.retry_bright(false), lit == 0, "Try again and a bright key in {turn:?}");
				assert!(!view.retry_bright(true), "an Allow card holds the bright key");
			}
		}
		let empty = lesson_box("Quigley", false, false, false, BoxTurn::Ask { next_key: None, problem: false });
		assert!(empty.retry_bright(false), "with nothing typed Try again is bright");
		let typed = lesson_box("Quigley", false, true, false, BoxTurn::Ask { next_key: None, problem: false });
		assert!(!typed.retry_bright(false), "once words are typed the ask key is bright");
	}
}
