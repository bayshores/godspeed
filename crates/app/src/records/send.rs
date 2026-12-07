//! Sends the learner's input to a chat, and what they read when the server turns it away.

use std::sync::Arc;

use gs_core::messages::input_events::{ChatInput, TurnInput};
use gs_services::turns::chat_handler::handle_chat_input;

/// Shown when a message could not be sent and the server gave no learner-facing sentence.
pub(crate) const NOT_SENT: &str = "Your message didn't go through.";

/// Sends `input` to `chat_id`. A refusal comes back as its sentence when the server worded it for
/// the learner ("b.pdf is not a PDF."), otherwise as `NOT_SENT`, with the reply logged.
pub(crate) async fn send_input(app: &Arc<gs_services::App>, chat_id: &str, input: ChatInput) -> Result<(), String> {
	let reply = handle_chat_input(app, chat_id, TurnInput::Chat(input)).await;
	if reply.ok() {
		return Ok(());
	}
	eprintln!("[send] {chat_id} refused the input: {}", reply.text());
	Err(reply.learner_sentence().unwrap_or_else(|| NOT_SENT.to_owned()))
}
