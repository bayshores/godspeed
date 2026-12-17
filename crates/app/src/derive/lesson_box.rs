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

/// Computes the foot composer view and single `BrightKey` from the current turn state.
pub(crate) fn lesson_box(
	busy: bool,
	approval_waiting: bool,
	typed: bool,
	has_files: bool,
	answer_ready: bool,
	next_waiting: bool,
	failed: bool,
) -> BoxView {
	// A line sent while the teacher writes steers the reply, and a steer carries no files.
	let can_send = if busy { typed && !has_files } else { typed || has_files };
	let bright = derive_bright_key(approval_waiting, can_send, answer_ready, next_waiting, failed, busy);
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

		let next = lesson_box(false, false, false, false, false, true, false);
		assert_eq!(next.bright, BrightKey::Continue);
		assert_eq!(next.enter, None);

		let failed = lesson_box(false, false, false, false, false, false, true);
		assert_eq!(failed.bright, BrightKey::Retry);

		let approval = lesson_box(true, true, true, false, true, true, true);
		assert_eq!(approval.bright, BrightKey::Allow);
	}

	#[test]
	fn an_empty_spaces_ask_box_hints_at_answers_and_an_open_file_wins() {
		assert_eq!(ask_hint(false, false), "Ask anything");
		assert_eq!(ask_hint(false, true), "A test on Friday, a new language, a project…");
		assert_eq!(ask_hint(true, true), "A question about this file");
		assert_eq!(ask_hint(true, false), "A question about this file");
	}
}
