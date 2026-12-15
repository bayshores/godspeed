//! Which space a chat goes in: a new chat in a folder that no space links, and a folder's chat from
//! before every chat had a space. The learner picks an open space by its number. With none open,
//! the closed ones are listed as the "+" page lists them: a number reopens that one, and other words
//! name a new space. Every chat is in a space before it takes a turn.

use gs_json::{Json, json};
use gs_services::spaces::{move_chat_to_space, update_space};
use gs_services::turns::folder_chats::{CHAT_GONE, chats_to_go_on_with};

use super::{PROMPT, Terminal, blocking, due_in};
use crate::derive::space_dialog::{ALL_CLOSED, validate_space_name};
use crate::records::spaces::Space;
use crate::terminal::text::due_text;

const WHICH_SPACE: &str = "Which space is it for?";
const NO_SPACE_YET: &str = "There is no space yet. Type a name for one.";
const REOPEN_OR_NAME: &str = "Type a number to reopen one, or a name for a new space.";

/// The open spaces and the closed ones, each in the order the window lists them. A new space
/// left as it was made is not among them: the window removes it when it moves on.
pub(super) fn open_and_closed(app: &gs_services::App) -> (Vec<Space>, Vec<Space>) {
	let untouched = gs_services::spaces::untouched_space_ids(app);
	let spaces = app.stores.spaces.list_spaces();
	spaces.iter().map(Space::from_summary).filter(|space| !untouched.iter().any(|id| *id == *space.id)).partition(|space| !space.closed)
}

impl Terminal {
	/// Asks which of the `open` spaces the chat is for, by number. With none open it lists the
	/// `closed` ones to reopen by number, and takes a name for a new one too.
	pub(super) fn space_question(&mut self, (open, closed): (Vec<Space>, Vec<Space>)) -> String {
		self.naming = open.is_empty();
		let (first, listed, last) = if !open.is_empty() {
			(WHICH_SPACE, open, None)
		} else if !closed.is_empty() {
			(ALL_CLOSED, closed, Some(REOPEN_OR_NAME))
		} else {
			(NO_SPACE_YET, Vec::new(), None)
		};
		let mut lines = vec![first.to_owned()];
		lines.extend(listed.iter().enumerate().map(|(at, space)| format!("  {}. {}", at + 1, space.name)));
		lines.extend(last.map(str::to_owned));
		self.picking = listed;
		lines.join("\n")
	}

	/// The learner's answer: a listed number takes that space, and a closed one is reopened first
	/// as the window's Reopen does. While no space is open, other words name a new one. A number
	/// that is not listed asks again, so a slip never adds a space.
	pub(super) async fn answer_space(&mut self, words: &str) -> Result<(), String> {
		let number = words.parse::<usize>().ok().filter(|_| !self.picking.is_empty());
		if number.is_none() && self.naming {
			return self.name_space(words).await;
		}
		let Some(space) = number.and_then(|number| self.picking.get(number.checked_sub(1)?)).cloned() else {
			let or_name = if self.naming { ", or a name for a new space" } else { "" };
			return self.say(&format!("Type a number from 1 to {}{or_name}.\n{PROMPT}", self.picking.len())).await;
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

	/// Adds the space the learner named, and it takes the chat.
	async fn name_space(&mut self, words: &str) -> Result<(), String> {
		if let Err(why) = validate_space_name(words) {
			return self.say(&format!("{why}\n{PROMPT}")).await;
		}
		let (app, name) = (self.app.clone(), words.to_owned());
		let space = match blocking("terminal command add space", move || app.stores.spaces.create_space(&json!({ "name": name }))).await? {
			Ok(space) => Space::from_summary(&space),
			Err(why) => {
				eprintln!("[terminal command] the space {words:?} was not added: {why}");
				return self.say(&format!("{why}\n{PROMPT}")).await;
			}
		};
		self.say(&format!("Added the space {}.\n", space.name)).await?;
		self.go_in(space).await
	}

	/// The chat goes in `space`, which ends the question: the folder's chat from before every chat
	/// had a space moves there and goes on, and a new one asks its topic there. When the window
	/// deleted the folder's chat meanwhile, a new one begins there instead.
	async fn go_in(&mut self, space: Space) -> Result<(), String> {
		(self.picking, self.naming) = (Vec::new(), false);
		if let Some(chat) = self.homing.clone() {
			if self.move_home(&chat, space.clone()).await? {
				return Ok(());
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

	/// Moves `chat` into `space`, as the window's Move to a space does, and goes on with it there.
	/// When it cannot move, says why and asks again. False, with nothing said, when the window
	/// deleted the chat meanwhile.
	async fn move_home(&mut self, chat: &Json, space: Space) -> Result<bool, String> {
		let chat_id = chat["id"].str_or_empty().to_owned();
		if let Err(failure) = move_chat_to_space(&self.app, &chat_id, &space.id).await {
			eprintln!("[terminal command] {chat_id} did not move to {}: {}", space.id, failure.error);
			let (app, id) = (self.app.clone(), chat_id.clone());
			if blocking("terminal command chat", move || app.stores.chats.get_chat(&id).is_none()).await? {
				return Ok(false);
			}
			return self.ask_again(&failure.error).await.map(|()| true);
		}
		self.homing = None;
		let (app, space_id) = (self.app.clone(), space.id.clone());
		let due = blocking("terminal command due", move || due_in(&app, &space_id)).await?;
		self.come_back(chat, Some((due, space))).await.map(|()| true)
	}

	/// Says `why` the answer did not go through and asks again, from the spaces as they are now: the
	/// window may have changed them meanwhile.
	pub(super) async fn ask_again(&mut self, why: &str) -> Result<(), String> {
		let app = self.app.clone();
		let question = self.space_question(blocking("terminal command spaces", move || open_and_closed(&app)).await?);
		self.say(&format!("{why}\n{question}\n{PROMPT}")).await
	}
}
