//! Sends the learner's input to a chat or steers its running turn, and what they read when the
//! services turn it away.

use std::sync::Arc;

use gs_base::ids;
use gs_core::messages::input_events::{ChatInput, TurnInput};
use gs_core::messages::native_messages::new_user_steer;
use gs_services::jobs::steer_live_chat;
use gs_services::turns::learner_sent::{OnTheirWay, SentFrom};
use gs_services::turns::{TurnStartOutcome, handle_tracked_input};

/// Shown when a message could not be sent and the services gave no learner-facing sentence.
pub(crate) const NOT_SENT: &str = "Your message didn't go through.";

/// Steers `chat_id`'s running turn with the learner's `words`, sent `from` the window or a
/// terminal. False when no turn runs to take them.
pub(crate) fn steer(app: &Arc<gs_services::App>, chat_id: &str, words: &str, from: SentFrom) -> bool {
	steer_live_chat(app, chat_id, new_user_steer(words, &format!("steer_{}", ids::uuid())), from)
}

/// Why an input did not go through.
pub(crate) struct NotSent {
	/// What the learner reads.
	pub(crate) sentence: String,
	/// How the services turned it away. The terminal command takes the words into a turn that began
	/// meanwhile, and the lesson page closes a question from earlier that is open no longer.
	pub(crate) outcome: TurnStartOutcome,
}

impl NotSent {
	/// Whether the chat holds the input and only its reply did not start: it is never sent again,
	/// and Try again asks for the reply.
	pub(crate) fn saved(&self) -> bool {
		self.outcome == TurnStartOutcome::NotStarted
	}
}

/// Sends `input` to `chat_id`, sent `from` the window or a terminal. A refusal comes back with its
/// sentence when the services worded it for the learner ("b.pdf is not a PDF."), otherwise with
/// `NOT_SENT`, with the reason logged.
pub(crate) async fn send_input(app: &Arc<gs_services::App>, chat_id: &str, input: ChatInput, from: SentFrom) -> Result<(), NotSent> {
	send_tracked(app, chat_id, input, from, OnTheirWay::default()).await
}

/// `send_input` for a sender that may take the words back while they are on their `way`.
pub(crate) async fn send_tracked(app: &Arc<gs_services::App>, chat_id: &str, input: ChatInput, from: SentFrom, way: OnTheirWay) -> Result<(), NotSent> {
	let outcome = handle_tracked_input(app, chat_id, TurnInput::Chat(input), Some(from), way).await;
	let sentence = match &outcome {
		TurnStartOutcome::Accepted => return Ok(()),
		TurnStartOutcome::ForLearner(sentence) => sentence.clone(),
		outcome => {
			eprintln!("[send] {chat_id} refused the input: {outcome:?}");
			NOT_SENT.to_owned()
		}
	};
	Err(NotSent { sentence, outcome })
}
