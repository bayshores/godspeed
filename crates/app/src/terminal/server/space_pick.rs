//! Which space a chat goes in: a new chat in a folder that no space links, and a folder's chat from
//! before every chat had a space. The learner picks by number: an open space, or with none open a
//! closed one, which is reopened, or the last number for a new space. With no space at all there is
//! nothing to pick, and the chat goes in a new one. Nobody types a name: the teacher names a new
//! space in its next reply. Every chat is in a space before it takes a turn.

use gs_json::{Json, json};
use gs_services::spaces::{move_chat_to_new_space, move_chat_to_space, update_space};
use gs_services::turns::folder_chats::{CHAT_GONE, chats_to_go_on_with};

use super::{PROMPT, Terminal, blocking, due_in};
use crate::derive::space_dialog::ALL_CLOSED;
use crate::records::spaces::Space;
use crate::terminal::text::{due_text, list_number};

const WHICH_SPACE: &str = "Which space is it for?";
/// The question's last answer.
const NEW_SPACE: &str = "A new space";

/// The open spaces and the closed ones, each in the order the window lists them. A new space
/// left as it was made is not among them: the window removes it when it moves on.
pub(super) fn open_and_closed(app: &gs_services::App) -> (Vec<Space>, Vec<Space>) {
	let untouched = gs_services::spaces::untouched_space_ids(app);
	let spaces = app.stores.spaces.list_spaces();
	spaces.iter().map(Space::from_summary).filter(|space| !untouched.iter().any(|id| *id == *space.id)).partition(|space| !space.closed)
}

impl Terminal {
	/// Asks which space the chat is for, by number: the `open` ones, or with none open the `closed`
	/// ones to reopen, and after them a new space.
	pub(super) fn space_question(&mut self, (open, closed): (Vec<Space>, Vec<Space>)) -> String {
		let (first, listed) = if open.is_empty() && !closed.is_empty() { (ALL_CLOSED, closed) } else { (WHICH_SPACE, open) };
		let mut lines = vec![first.to_owned()];
		lines.extend(listed.iter().enumerate().map(|(at, space)| format!("  {}. {}", at + 1, space.name)));
		lines.push(format!("  {}. {NEW_SPACE}", listed.len() + 1));
		(self.picking, self.asking) = (listed, true);
		lines.join("\n")
	}

	/// The learner's answer: a listed number takes that space, and a closed one is reopened first
	/// as the window's Reopen does. The number after them takes a new space. Anything else asks
	/// again, so a slip never adds a space.
	pub(super) async fn answer_space(&mut self, words: &str) -> Result<(), String> {
		let number = list_number(words);
		if number == Some(self.picking.len() + 1) {
			return self.go_in_new().await;
		}
		let Some(space) = number.and_then(|number| self.picking.get(number.checked_sub(1)?)).cloned() else {
			return self.say(&format!("Type a number from 1 to {}.\n{PROMPT}", self.picking.len() + 1)).await;
		};
		if space.closed {
			let (app, space_id) = (self.app.clone(), space.id.to_string());
			if let Err(failure) = blocking("terminal command reopen space", move || update_space(&app, &space_id, &json!({ "closed": false }))).await? {
				eprintln!("[terminal command] the space {} was not reopened: {}", space.id, failure.error);
				return self.ask_again(&failure.error).await;
			}
			self.say(&format!("Reopened the space {}.\n", space.name)).await?;
		}
		self.go_in(space).await
	}

	/// The chat goes in a new space, which ends the question. A new chat's space is made with the
	/// chat, at its first words, so a chat never begun leaves no space. The folder's chat from
	/// before every chat had a space moves to one made with the move. When the window deleted that
	/// chat meanwhile, a new one begins, in a new space of its own.
	pub(super) async fn go_in_new(&mut self) -> Result<(), String> {
		(self.picking, self.asking) = (Vec::new(), false);
		if let Some(chat) = self.homing.clone() {
			let chat_id = chat["id"].str_or_empty().to_owned();
			match move_chat_to_new_space(&self.app, &chat_id).await {
				Ok(space) => return self.at_home(&chat, Space::from_summary(&space)).await,
				Err(failure) => {
					eprintln!("[terminal command] {chat_id} did not move to a new space: {}", failure.error);
					if !self.is_gone(chat_id).await? {
						return self.ask_again(&failure.error).await;
					}
				}
			}
			self.homing = None;
			self.say(&format!("{CHAT_GONE}\n")).await?;
		}
		self.space_id = None;
		let lines = self.topic_lines(&[]);
		self.say(&format!("{}\n{PROMPT}", lines.join("\n"))).await
	}

	/// The chat goes in `space`, which ends the question: the folder's chat from before every chat
	/// had a space moves there and goes on, and a new one asks its topic there. When the window
	/// deleted the folder's chat meanwhile, a new one begins there instead.
	async fn go_in(&mut self, space: Space) -> Result<(), String> {
		(self.picking, self.asking) = (Vec::new(), false);
		if let Some(chat) = self.homing.clone() {
			let chat_id = chat["id"].str_or_empty().to_owned();
			match move_chat_to_space(&self.app, &chat_id, &space.id).await {
				Ok(()) => return self.at_home(&chat, space).await,
				Err(failure) => {
					eprintln!("[terminal command] {chat_id} did not move to {}: {}", space.id, failure.error);
					if !self.is_gone(chat_id).await? {
						return self.ask_again(&failure.error).await;
					}
				}
			}
			self.homing = None;
			self.say(&format!("{CHAT_GONE}\n")).await?;
		}
		self.space_id = Some(space.id.to_string());
		let (app, space_id) = (self.app.clone(), space.id.clone());
		let (due, go_on) = blocking("terminal command space", move || (due_in(&app, &space_id), chats_to_go_on_with(&app, &space_id))).await?;
		let mut lines: Vec<String> = due_text(due, &space.name).into_iter().collect();
		lines.extend(self.topic_lines(&go_on));
		self.say(&format!("{}\n{PROMPT}", lines.join("\n"))).await
	}

	/// Whether the window deleted chat `chat_id`. Its record is not read: a damaged one is still there.
	pub(super) async fn is_gone(&self, chat_id: String) -> Result<bool, String> {
		let app = self.app.clone();
		blocking("terminal command chat", move || app.stores.chats.chat_version(&chat_id).is_none()).await
	}

	/// Goes on with `chat`, moved into `space` as the window's Move to a space moves one.
	async fn at_home(&mut self, chat: &Json, space: Space) -> Result<(), String> {
		self.homing = None;
		let (app, space_id) = (self.app.clone(), space.id.clone());
		let due = blocking("terminal command due", move || due_in(&app, &space_id)).await?;
		self.come_back(chat, Some((due, space))).await
	}

	/// Says `why` the answer did not go through and asks again, from the spaces as they are now: the
	/// window may have changed them meanwhile.
	pub(super) async fn ask_again(&mut self, why: &str) -> Result<(), String> {
		let app = self.app.clone();
		let question = self.space_question(blocking("terminal command spaces", move || open_and_closed(&app)).await?);
		self.say(&format!("{why}\n{question}\n{PROMPT}")).await
	}
}
