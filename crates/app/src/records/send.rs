//! Sends the learner's input to a chat or steers its running turn, and what they read when the
//! services turn it away.

use std::sync::Arc;

use gs_base::ids;
use gs_core::messages::input_events::{ChatInput, TurnInput};
use gs_core::messages::native_messages::new_user_steer;
use gs_services::jobs::steer_live_chat;
use gs_services::turns::{TurnStartOutcome, handle_chat_input};

/// Shown when a message could not be sent and the services gave no learner-facing sentence.
pub(crate) const NOT_SENT: &str = "Your message didn't go through.";

/// Steers `chat_id`'s running turn with the learner's `words`. False when no turn runs to take
/// them.
pub(crate) fn steer(app: &Arc<gs_services::App>, chat_id: &str, words: &str) -> bool {
	steer_live_chat(app, chat_id, new_user_steer(words, &format!("steer_{}", ids::uuid())))
}

/// Sends `input` to `chat_id`. A refusal comes back as its sentence when the services worded it
/// for the learner ("b.pdf is not a PDF."), otherwise as `NOT_SENT`, with the reason logged.
pub(crate) async fn send_input(app: &Arc<gs_services::App>, chat_id: &str, input: ChatInput) -> Result<(), String> {
	match handle_chat_input(app, chat_id, TurnInput::Chat(input)).await {
		TurnStartOutcome::Accepted => Ok(()),
		TurnStartOutcome::ForLearner(sentence) => Err(sentence),
		outcome => {
			eprintln!("[send] {chat_id} refused the input: {outcome:?}");
			Err(NOT_SENT.to_owned())
		}
	}
}
