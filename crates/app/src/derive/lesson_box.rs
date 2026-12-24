//! The lesson foot's writing row for one frame: what it shows, what Enter does, and the one key
//! across the chat view that is lit (`BrightKey`). Pure.

/// Placeholder for the lesson foot composer in every state.
pub(crate) const COMPOSER_PLACEHOLDER: &str = "Ask anything";

/// The grey hint in a space page's Ask box: with a file open there, a question about it; in a
/// space that holds nothing, answers to the page's one question.
pub(crate) fn ask_hint(file_open: bool, empty_space: bool) -> &'static str {
	match (file_open, empty_space) {
		(true, _) => "A question about this file",
		(false, true) => "A test on Friday, a new language, a project…",
		(false, false) => COMPOSER_PLACEHOLDER,
	}
}

/// The answers an empty space's Ask box types one at a time while it is empty, as its hint does
/// on one line under reduced motion.
const TYPED_ANSWERS: [&str; 3] = ["A test on Friday", "A new language", "A project"];
/// A letter typed, a letter erased, a whole answer held, and the empty box before the next.
const TYPE_MS: u64 = 70;
const ERASE_MS: u64 = 30;
const HOLD_MS: u64 = 1800;
const BLANK_MS: u64 = 450;

/// What an empty space's Ask box shows `elapsed_ms` after it began typing its answers, over and
/// over, and how long until that changes.
pub(crate) fn typed_hint(elapsed_ms: u64) -> (&'static str, u64) {
	let first = |answer: &'static str, letters: u64| answer.char_indices().nth(letters as usize).map_or(answer, |(at, _)| &answer[..at]);
	let mut at = elapsed_ms % round_ms();
	for answer in TYPED_ANSWERS {
		let letters = length(answer);
		if at < letters * TYPE_MS {
			return (first(answer, at / TYPE_MS + 1), TYPE_MS - at % TYPE_MS);
		}
		at -= letters * TYPE_MS;
		if at < HOLD_MS {
			return (answer, HOLD_MS - at);
		}
		at -= HOLD_MS;
		if at < letters * ERASE_MS {
			return (first(answer, letters - 1 - at / ERASE_MS), ERASE_MS - at % ERASE_MS);
		}
		at -= letters * ERASE_MS;
		if at < BLANK_MS {
			return ("", BLANK_MS - at);
		}
		at -= BLANK_MS;
	}
	("", BLANK_MS)
}

fn length(answer: &str) -> u64 {
	answer.chars().count() as u64
}

/// How long the box takes to type and erase every answer once.
fn round_ms() -> u64 {
	TYPED_ANSWERS.iter().map(|answer| length(answer) * (TYPE_MS + ERASE_MS) + HOLD_MS + BLANK_MS).sum()
}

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
/// 4. `next_waiting && !busy` -> `Continue` (the go-ahead after a shown solution)
/// 5. `failed && !busy` -> `Retry`
/// 6. otherwise -> `None`
pub(crate) fn derive_bright_key(
	approval_waiting: bool,
	composer_can_send: bool,
	answer_ready: bool,
	next_waiting: bool,
	failed: bool,
	busy: bool,
) -> BrightKey {
	if approval_waiting {
		BrightKey::Allow
	} else if composer_can_send {
		BrightKey::Send
	} else if answer_ready && !busy {
		BrightKey::Answer
	} else if next_waiting && !busy {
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
	/// Moves the lesson on (`Next problem`, `Continue`, `Start again`).
	Next,
}

/// Derived state of the lesson foot composer and check-card primary key for one frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BoxView {
	pub(crate) placeholder: String,
	/// Whether the foot Send key is pressable (`ChatInput::Text` or mid-turn steer).
	pub(crate) can_send: bool,
	/// The box holds no words or files, so Send waits out of sight.
	pub(crate) nothing_to_send: bool,
	/// The one bright primary key across the chat view.
	pub(crate) bright: BrightKey,
	/// What Enter in the foot box presses (`Some(BoxAction::Send)` when `can_send`, else `None`).
	pub(crate) enter: Option<BoxAction>,
	/// The teacher works or a send is on its way: the row steers, and Stop shows.
	pub(crate) busy: bool,
	/// Whether the active in-stream check card has a ready answer.
	pub(crate) answer_ready: bool,
}

/// What the foot writing box holds.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Held {
	/// Words, or picks of the open problem that go with them.
	pub(crate) typed: bool,
	pub(crate) files: bool,
	/// A file on its way into the box is still being read, so nothing goes before it is in.
	pub(crate) loading: bool,
}

/// Computes the foot composer view and single `BrightKey` from the current turn state.
pub(crate) fn lesson_box(
	busy: bool,
	approval_waiting: bool,
	held: Held,
	answer_ready: bool,
	next_waiting: bool,
	failed: bool,
) -> BoxView {
	// A line sent while the teacher writes steers the reply, and a steer carries no files.
	let can_send = !held.loading && if busy { held.typed && !held.files } else { held.typed || held.files };
	let bright = derive_bright_key(approval_waiting, can_send, answer_ready, next_waiting, failed, busy);
	BoxView {
		placeholder: COMPOSER_PLACEHOLDER.to_owned(),
		can_send,
		nothing_to_send: !held.typed && !held.files,
		bright,
		enter: can_send.then_some(BoxAction::Send),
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
			let next = (bits & 8) != 0;
			let failed = (bits & 16) != 0;
			let busy = (bits & 32) != 0;
			let got = derive_bright_key(approval, composer, answer, next, failed, busy);

			let expected = if approval {
				BrightKey::Allow
			} else if composer {
				BrightKey::Send
			} else if answer && !busy {
				BrightKey::Answer
			} else if next && !busy {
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
		let idle = lesson_box(false, false, Held::default(), false, false, false);
		assert_eq!(idle.placeholder, "Ask anything");
		assert!(!idle.can_send);
		assert_eq!(idle.enter, None);
		assert_eq!(idle.bright, BrightKey::None);
		assert!(idle.nothing_to_send, "an empty box hides Send");

		let answer_ready = lesson_box(false, false, Held::default(), true, false, false);
		assert_eq!(answer_ready.placeholder, "Ask anything");
		assert_eq!(answer_ready.bright, BrightKey::Answer);
		assert_eq!(answer_ready.enter, None);

		let typing_over_check = lesson_box(false, false, Held { typed: true, ..Held::default() }, true, false, false);
		assert_eq!(typing_over_check.bright, BrightKey::Send);
		assert_eq!(typing_over_check.enter, Some(BoxAction::Send));

		let steering = lesson_box(true, false, Held { typed: true, ..Held::default() }, true, true, true);
		assert_eq!(steering.placeholder, "Ask anything");
		assert!(steering.can_send);
		assert_eq!(steering.bright, BrightKey::Send);
		assert_eq!(steering.enter, Some(BoxAction::Send));

		let steer_with_files = lesson_box(true, false, Held { typed: true, files: true, ..Held::default() }, false, false, false);
		assert!(!steer_with_files.can_send, "steers carry no files");
		assert_eq!(steer_with_files.enter, None);
		assert!(!steer_with_files.nothing_to_send, "words that can't go yet keep Send in sight, switched off");
		assert!(!lesson_box(false, false, Held { files: true, ..Held::default() }, false, false, false).nothing_to_send, "files alone show Send");

		let reading = |busy, files| lesson_box(busy, false, Held { typed: true, files, loading: true }, true, true, true);
		for view in [reading(false, false), reading(false, true), reading(true, false)] {
			assert!(!view.can_send && view.enter.is_none(), "words went before the file being read");
			assert!(!view.nothing_to_send, "words that wait for a file keep Send in sight, switched off");
		}
		let idle_reading = reading(false, false);
		assert!(!idle_reading.busy, "reading a file is no reply to stop");
		assert_eq!(idle_reading.bright, BrightKey::Answer, "a file being read holds back no answer");

		let next = lesson_box(false, false, Held::default(), false, true, false);
		assert_eq!(next.bright, BrightKey::Continue);
		assert_eq!(next.enter, None);

		let failed = lesson_box(false, false, Held::default(), false, false, true);
		assert_eq!(failed.bright, BrightKey::Retry);

		let approval = lesson_box(true, true, Held { typed: true, ..Held::default() }, true, true, true);
		assert_eq!(approval.bright, BrightKey::Allow);
	}

	#[test]
	fn the_whole_hint_is_the_typed_answers_on_one_line() {
		let lower = |answer: &str| {
			let mut letters = answer.chars();
			letters.next().map(|first| first.to_lowercase().chain(letters).collect()).unwrap_or_default()
		};
		let rest: Vec<String> = TYPED_ANSWERS[1..].iter().map(|answer| lower(answer)).collect();
		assert_eq!(ask_hint(false, true), format!("{}, {}…", TYPED_ANSWERS[0], rest.join(", ")));
	}

	#[test]
	fn an_empty_spaces_ask_box_hints_at_answers_and_an_open_file_wins() {
		assert_eq!(ask_hint(false, false), "Ask anything");
		assert_eq!(ask_hint(false, true), "A test on Friday, a new language, a project…");
		assert_eq!(ask_hint(true, true), "A question about this file");
		assert_eq!(ask_hint(true, false), "A question about this file");
	}

	#[test]
	fn an_empty_spaces_box_types_each_answer_holds_it_erases_it_and_starts_over() {
		assert_eq!(typed_hint(0), ("A", TYPE_MS));
		assert_eq!(typed_hint(TYPE_MS * 3 + 10), ("A te", TYPE_MS - 10));
		let typed = 16 * TYPE_MS;
		assert_eq!(typed_hint(typed + 5), ("A test on Friday", HOLD_MS - 5));
		assert_eq!(typed_hint(typed + HOLD_MS), ("A test on Frida", ERASE_MS));
		let erased = typed + HOLD_MS + 16 * ERASE_MS;
		assert_eq!(typed_hint(erased - 1).0, "");
		assert_eq!(typed_hint(erased), ("", BLANK_MS));
		assert_eq!(typed_hint(erased + BLANK_MS), ("A", TYPE_MS));
		assert_eq!(typed_hint(erased + BLANK_MS + 14 * TYPE_MS).0, "A new language");
		// Every moment shows the start of one answer, and the whole round comes again.
		let cycle = round_ms();
		for at in (0..cycle).step_by(7) {
			let (shown, wait) = typed_hint(at);
			assert!(wait > 0 && TYPED_ANSWERS.iter().any(|answer| answer.starts_with(shown)), "{at}: {shown:?}");
			assert_eq!(typed_hint(at + cycle), (shown, wait));
		}
	}
}
