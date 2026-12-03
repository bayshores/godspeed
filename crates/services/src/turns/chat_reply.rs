//! What a chat turn request answers (chat-handler.ts's `Response`): a status and a body, and
//! the refusals worded for the learner.

use gs_json::{Json, json, stringify};

/// What a turn request answers, like the TS `Response`.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatReply {
	pub status: u16,
	pub body: ReplyBody,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ReplyBody {
	Json(Json),
	Text(String),
	/// A throw: the route's empty 500.
	Empty,
}

impl ChatReply {
	pub(super) fn json(status: u16, body: Json) -> ChatReply {
		ChatReply { status, body: ReplyBody::Json(body) }
	}

	pub(super) fn error(status: u16, message: &str) -> ChatReply {
		ChatReply::json(status, json!({ "error": message }))
	}

	/// A refusal worded for the learner, such as a file that is not a PDF, which the app shows as
	/// it is.
	pub(super) fn refusal(status: u16, message: &str) -> ChatReply {
		ChatReply::json(status, json!({ "error": message, "forLearner": true }))
	}

	pub(super) fn ok_json() -> ChatReply {
		ChatReply::json(200, json!({ "ok": true }))
	}

	pub(super) fn thrown(err: impl std::fmt::Display) -> ChatReply {
		eprintln!("chat turn error: {err}");
		ChatReply { status: 500, body: ReplyBody::Empty }
	}

	/// `Response.ok`.
	pub fn ok(&self) -> bool {
		(200..300).contains(&self.status)
	}

	/// The refusal's sentence when it was worded for the learner, or None.
	pub fn learner_sentence(&self) -> Option<String> {
		match &self.body {
			ReplyBody::Json(body) if body["forLearner"].as_bool() == Some(true) => body["error"].as_str().map(str::to_owned),
			_ => None,
		}
	}

	/// `await response.text()`.
	pub fn text(&self) -> String {
		match &self.body {
			ReplyBody::Json(body) => stringify(body),
			ReplyBody::Text(text) => text.clone(),
			ReplyBody::Empty => String::new(),
		}
	}
}
