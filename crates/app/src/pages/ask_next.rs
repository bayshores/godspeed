//! The model and effort the learner picked on the Ask page for the next new chat. They are kept
//! across runs in `NEXT_CHAT_KEY`, for the agent they were picked on, until a new chat takes them.

use gpui_kit::{Context, SharedString};
use gs_json::{Json, Obj};
use gs_services::app::agent_folder::{own_effort, saved_effort};

use super::ask::AskPage;
use crate::frame::keep_later;
use crate::view_state::NEXT_CHAT_KEY;

/// A new chat's picks, made on `agent`. `effort` is as the page's `chat_effort`: None runs at the
/// saved effort, Some(None) at the model's own default.
#[derive(Clone, Default, Debug, PartialEq)]
pub(crate) struct NextChat {
	agent: SharedString,
	pub(super) model: Option<SharedString>,
	pub(super) effort: Option<Option<SharedString>>,
}

impl NextChat {
	/// The picks a kept value holds; None when it names no agent.
	pub(crate) fn read(kept: &Json) -> Option<NextChat> {
		let text = |field: &str| kept[field].as_str().filter(|text| !text.is_empty()).map(|text| SharedString::from(text.to_owned()));
		Some(NextChat { agent: text("agent")?, model: text("model"), effort: own_effort(kept).map(|own| own.map(SharedString::from)) })
	}

	/// The kept value, with the effort saved as a chat saves its own.
	fn kept(&self) -> Json {
		let mut kept = Obj::from_iter([("agent", self.agent.as_ref())]);
		if let Some(model) = &self.model {
			kept.insert("model", model.as_ref());
		}
		if let Some(effort) = &self.effort {
			kept.insert("effort", saved_effort(effort.as_deref()));
		}
		Json::Obj(kept)
	}
}

impl AskPage {
	/// The picks for the next new chat, when they were made on the agent the learner uses now.
	pub(super) fn next_chat(&self) -> Option<&NextChat> {
		self.next_chat.as_ref().filter(|next| next.agent == self.health.agent)
	}

	pub(super) fn next_model(&self) -> Option<SharedString> {
		self.next_chat().and_then(|next| next.model.clone())
	}

	/// Changes the next new chat's picks with `pick` and keeps them. Picks made on another agent
	/// are dropped, since its models and levels differ.
	pub(super) fn pick_next(&mut self, pick: impl FnOnce(&mut NextChat), cx: &mut Context<Self>) {
		let mut next = self.next_chat().cloned().unwrap_or_else(|| NextChat { agent: self.health.agent.clone(), ..NextChat::default() });
		pick(&mut next);
		keep_later(&self.frame, NEXT_CHAT_KEY.to_owned(), Some(next.kept()), cx);
		self.next_chat = Some(next);
	}

	/// A new chat took the picks, so the next new chat starts on the saved ones again.
	pub(super) fn spend_next_chat(&mut self, cx: &mut Context<Self>) -> NextChat {
		let next = self.next_chat().cloned().unwrap_or_default();
		if self.next_chat.take().is_some() {
			keep_later(&self.frame, NEXT_CHAT_KEY.to_owned(), None, cx);
		}
		next
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::NextChat;

	#[test]
	fn the_next_chats_picks_read_back_as_they_were_kept() {
		let level = |level: &str| Some(Some(level.into()));
		for (model, effort) in [(Some("opus"), level("high")), (None, Some(None)), (Some("sonnet"), None)] {
			let next = NextChat { agent: "claude".into(), model: model.map(Into::into), effort };
			assert_eq!(NextChat::read(&next.kept()), Some(next));
		}
		assert_eq!(NextChat::read(&json!({ "agent": "codex", "model": "gpt-6.1-sol" })).map(|next| next.effort), Some(None), "a pick kept before efforts had none");
		assert_eq!(NextChat::read(&json!({ "model": "opus" })), None);
	}
}
