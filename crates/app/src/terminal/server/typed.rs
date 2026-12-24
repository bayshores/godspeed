//! What a line typed in the terminal does: it picks the chat's space, begins the chat or
//! goes on with a chat of that space, answers a permission card or the waiting question, runs the
//! test, brings the window forward on the chat, steers the running turn, or is a message, and what
//! it does when the teacher cannot take it.

use std::path::Path;

use gs_base::encoding::{decode_text, looks_binary};
use gs_base::fsx::real_path;
use gs_base::text::trim_message;
use gs_core::messages::input_events::{About, ChatInput};
use gs_core::session::question_core::question_answer_input;
use gs_json::Json;
use gs_services::app::open_page::bring_chat_forward;
use gs_services::spaces::move_chat_to_fitting_space;
use gs_services::turns::active_turns::turns_begun;
use gs_services::turns::chats::awaits_reply;
use gs_services::turns::folder_chats::{create_folder_chat, create_folder_chat_in_new_space, go_on_in_folder};
use gs_services::turns::learner_sent::SentFrom;
use gs_services::turns::test_watch::{NO_TEST, start_test};
use gs_services::turns::turn_work::live_turn_work;
use gs_services::turns::{TurnStartOutcome, answer_approval, is_turn_running};

use super::{PROMPT, Terminal, blocking, chat_space};
use crate::derive::settings_agent::agent_health_summary;
use crate::records::lesson::{LessonLoad, PendingQuestion};
use crate::records::lesson_approvals::parse_approval;
use crate::records::send::{NotSent, send_input, steer};
use crate::records::settings_agent::read_agent_health;
use crate::terminal::text::{SEND_AGAIN, TRY_AGAIN, Typed, asks_for_test, asks_to_move, asks_to_open, list_number, moved_text, not_ready_text, typed_under, unseen_saves_text, yes_or_no};

/// The largest file of code a typed file name sends as an answer.
const CODE_FILE_BYTES: u64 = 200_000;

/// A line the teacher could not take, kept for an empty Enter as what it was.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum HeldLine {
	/// A message, or a new chat's first words.
	Message(String),
	Answer(GivenAnswer),
	/// A message or an answer the chat saved whose reply did not start: Enter asks for the reply,
	/// as the window's Try again does, so the chat never holds the words twice. `begun`: how many
	/// turns of the chat had begun once it was kept; one begun since answered the saved words.
	TryAgain { kind: LineKind, begun: u64 },
}

/// What a line the learner sent was, as the terminal names it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum LineKind {
	Message,
	Answer,
}

impl HeldLine {
	fn kind(&self) -> LineKind {
		match self {
			HeldLine::Message(_) => LineKind::Message,
			HeldLine::Answer(_) => LineKind::Answer,
			HeldLine::TryAgain { kind, .. } => *kind,
		}
	}
}

/// An answer typed to the waiting question.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct GivenAnswer {
	pub(super) question: PendingQuestion,
	pub(super) answer: Json,
	/// A graded choice's verdict, printed once the answer is in.
	pub(super) verdict: Option<String>,
	/// The line it was typed as.
	pub(super) words: String,
}

/// What a y or n says once the permission card it was typed under has its answer.
const REQUEST_OVER: &str = "That request is no longer waiting.";

/// What a line that needs a chat says before the chat has begun.
const NOT_BEGUN: &str = "The chat begins with your first message.";

impl Terminal {
	/// What a typed line does, by what waits: it picks the chat's space, begins the chat,
	/// answers a permission card, steers the running turn, or is a message. Under a waiting
	/// question, a line that says it is the answer goes to `submit_answer` instead.
	/// `shown`: how many prints the terminal had shown when Enter was pressed.
	pub(super) async fn typed(&mut self, line: &str, shown: u64) -> Result<(), String> {
		// Enter moved the terminal to a new line. A print that went out after Enter shows under it, so
		// then the last print's own ending is where the terminal is.
		if shown >= self.prints {
			(self.line_ended, self.prompted) = (true, false);
		}
		// An empty line sends again, as what it was, the line the teacher could not take. That line
		// stays kept until another message or answer takes its place: a command, a pick of a space or
		// a chat, a line under a permission card and one that is refused as an answer leave it.
		let words = line.trim();
		let message = trim_message(line);
		if words.is_empty()
			&& let Some(held) = self.held.take()
		{
			return self.resend(held).await;
		}
		if self.asking {
			return self.answer_space(words).await;
		}
		if asks_to_open(words) {
			return self.open_window().await;
		}
		if asks_to_move(words) {
			return self.move_to_fit().await;
		}
		let Some((chat_id, from)) = self.view.as_ref().map(|view| (view.chat_id().to_owned(), view.sent_from())) else {
			if !self.going_on.is_empty()
				&& let Some(number) = list_number(words)
			{
				return self.go_on_with(number).await;
			}
			if asks_for_test(words) {
				return self.say(&format!("{NO_TEST}\n{PROMPT}")).await;
			}
			if words.is_empty() {
				return self.say(PROMPT).await;
			}
			return self.first_words(message).await;
		};
		let work = live_turn_work(&self.app, &chat_id);
		let running = is_turn_running(&self.app, &chat_id);
		if let Some(approval) = work.approvals.iter().find_map(parse_approval) {
			// Only a line typed once the card was on screen answers it.
			match self.cards.get(approval.id.as_ref()) {
				// Not printed here yet: it prints now. A card answered elsewhere meanwhile prints nothing.
				None => {
					self.show_work().await?;
					return if self.prompted { Ok(()) } else { self.say(PROMPT).await };
				}
				// Typed before the card printed, so the card and its prompt are under the line.
				Some(&printed_at) if shown < printed_at => return Ok(()),
				Some(_) => {}
			}
			return match yes_or_no(words) {
				Some(allow) => {
					if !answer_approval(&self.app, &chat_id, &approval.id, allow, None, None) {
						eprintln!("[terminal command] {chat_id}: the request {} no longer waited for its answer", approval.id);
						return self.say(&format!("{REQUEST_OVER}\n{PROMPT}")).await;
					}
					// A running turn goes on and prints. Work in the background prints nothing here.
					if running { Ok(()) } else { self.say(PROMPT).await }
				}
				None => self.say(&format!("Type y or n.\n{PROMPT}")).await,
			};
		}
		// The last thing on screen was a card that has its answer, or whose work ended.
		if yes_or_no(words).is_some() && self.cards.values().any(|&printed_at| printed_at == shown) {
			return self.say(&format!("{REQUEST_OVER}\n{}", if running { "" } else { PROMPT })).await;
		}
		if words.is_empty() {
			return if running { Ok(()) } else { self.say(PROMPT).await };
		}
		if asks_for_test(words) {
			// What the run gives arrives as its events.
			return match start_test(&self.app, &chat_id) {
				Ok(watch) => {
					let sees_saves = watch.sees_saves;
					self.tests = Some(watch);
					if sees_saves { Ok(()) } else { self.say(&format!("{}\n", unseen_saves_text())).await }
				}
				Err(why) if running => self.say(&format!("{why}\n")).await,
				Err(why) => self.say(&format!("{why}\n{PROMPT}")).await,
			};
		}
		if running {
			self.held = None;
			return self.running_message(&chat_id, from, message).await;
		}
		let load = self.load(&chat_id).await?;
		let pending = load.record.as_ref().and_then(|record| record.pending.as_ref());
		// Only a line that says it answers the waiting question does: every other line is a message.
		match (pending.map_or(Typed::Message, |question| typed_under(question, message, |name| code_file(&self.folder, name))), pending) {
			(Typed::Answer(answer, verdict), Some(question)) => self.answer(&chat_id, from, GivenAnswer { question: question.clone(), answer, verdict, words: message.to_owned() }).await,
			(Typed::Refused(how), _) => self.say(&format!("{how}\n{PROMPT}")).await,
			(Typed::Answer(..) | Typed::Message, _) => self.message(&chat_id, from, &load, message).await,
		}
	}

	/// Sends the held line again as only what it was: a message, which steers a running turn, or
	/// the answer to its question while that question still waits. A permission card waiting
	/// meanwhile takes only a y or n typed to it.
	async fn resend(&mut self, held: HeldLine) -> Result<(), String> {
		let view = self.view.as_ref().map(|view| (view.chat_id().to_owned(), view.sent_from()));
		match (held, view) {
			(HeldLine::Message(words), None) => self.first_words(&words).await,
			(HeldLine::Message(words), Some((chat_id, from))) if is_turn_running(&self.app, &chat_id) => self.running_message(&chat_id, from, &words).await,
			(HeldLine::Message(words), Some((chat_id, from))) => {
				let load = self.load(&chat_id).await?;
				self.message(&chat_id, from, &load, &words).await
			}
			(HeldLine::Answer(given), Some((chat_id, from))) => {
				let load = self.load(&chat_id).await?;
				let waits = load.record.as_ref().and_then(|record| record.pending.as_ref()).is_some_and(|question| question.tool_call_id == given.question.tool_call_id);
				if waits { self.answer(&chat_id, from, given).await } else { self.say(&format!("That question is no longer waiting.\n{PROMPT}")).await }
			}
			// A turn that runs by then answers the saved words, and so did one begun since, from the
			// window, another terminal or a passed test.
			(HeldLine::TryAgain { .. }, Some((chat_id, _))) if is_turn_running(&self.app, &chat_id) => Ok(()),
			(HeldLine::TryAgain { begun, .. }, Some((chat_id, _))) if turns_begun(&self.app, &chat_id) != begun => self.say(PROMPT).await,
			(held @ HeldLine::TryAgain { .. }, Some((chat_id, from))) => {
				// A change that began no turn, such as a discarded problem, may still have answered them.
				let (app, chat) = (self.app.clone(), chat_id.clone());
				if !blocking("terminal command try again", move || awaits_reply(&app, &chat)).await? {
					return self.say(PROMPT).await;
				}
				self.send(&chat_id, from, ChatInput::Continue, held).await.map(drop)
			}
			// Before the folder has a chat, only its first words are kept.
			(HeldLine::Answer(_) | HeldLine::TryAgain { .. }, None) => self.say(PROMPT).await,
		}
	}

	/// The folder's chat begins with `words` once the teacher can take them.
	async fn first_words(&mut self, words: &str) -> Result<(), String> {
		if self.teacher_takes(&HeldLine::Message(words.to_owned())).await? { self.begin(words).await } else { Ok(()) }
	}

	/// Sends `words` as a message once the teacher can take it.
	async fn message(&mut self, chat_id: &str, from: SentFrom, load: &LessonLoad, words: &str) -> Result<(), String> {
		if !self.teacher_takes(&HeldLine::Message(words.to_owned())).await? {
			return Ok(());
		}
		self.send_message(chat_id, from, ChatInput::Text { text: words.to_owned(), attachments: None, about: pending_about(load) }, words).await
	}

	/// A message typed while a turn runs steers it; a turn that ended meanwhile takes it as a
	/// message instead.
	async fn running_message(&mut self, chat_id: &str, from: SentFrom, words: &str) -> Result<(), String> {
		if self.steered(chat_id, from, words).await? {
			return Ok(());
		}
		let load = self.load(chat_id).await?;
		self.send_message(chat_id, from, ChatInput::Text { text: words.to_owned(), attachments: None, about: pending_about(&load) }, words).await
	}

	/// Sends `given` once the teacher can take it.
	async fn answer(&mut self, chat_id: &str, from: SentFrom, given: GivenAnswer) -> Result<(), String> {
		if !self.teacher_takes(&HeldLine::Answer(given.clone())).await? {
			return Ok(());
		}
		self.submit_answer(chat_id, from, given).await
	}

	/// Answers the waiting question with `given`, then prints a graded choice's verdict once the
	/// answer is in. An answer that did not go waits for an empty Enter, also when a turn began
	/// meanwhile: it cannot steer one, and the question may change.
	pub(super) async fn submit_answer(&mut self, chat_id: &str, from: SentFrom, given: GivenAnswer) -> Result<(), String> {
		let input = question_answer_input(&given.question.tool_call_id, given.question.opener_call_id.as_deref(), given.answer.clone());
		let verdict = given.verdict.clone();
		if self.send(chat_id, from, input, HeldLine::Answer(given)).await?
			&& let Some(verdict) = verdict
		{
			self.say(&format!("{verdict}\n\n")).await?;
		}
		Ok(())
	}

	/// Goes on with the listed chat of that number. A number not on the list asks again, so a slip
	/// never begins a chat.
	async fn go_on_with(&mut self, number: usize) -> Result<(), String> {
		match number.checked_sub(1).and_then(|at| self.going_on.get(at)).cloned() {
			Some(picked) => self.go_on(picked).await,
			None => self.say(&format!("Type a number of the list, or what you want to work on.\n{PROMPT}")).await,
		}
	}

	/// The picked chat of the space takes this folder and goes on here, as the folder's own chat.
	async fn go_on(&mut self, chat_id: String) -> Result<(), String> {
		let (app, folder) = (self.app.clone(), self.folder.clone());
		let taken = blocking("terminal command go on", move || go_on_in_folder(&app, &chat_id, &folder).map(|chat| (chat_space(&app, &chat), chat))).await?;
		match taken {
			Ok((space, chat)) => {
				self.going_on.clear();
				self.come_back(&chat, space).await
			}
			Err(why) => self.say(&format!("{why}\n{PROMPT}")).await,
		}
	}

	/// Brings the window forward on the chat this terminal shows, where its figures show.
	async fn open_window(&mut self) -> Result<(), String> {
		let Some(chat_id) = self.chat_id().map(str::to_owned) else { return self.say(&format!("{NOT_BEGUN}\n{PROMPT}")).await };
		let (app, chat) = (self.app.clone(), chat_id.clone());
		if let Err(why) = blocking("terminal command open", move || bring_chat_forward(&app, &chat)).await? {
			eprintln!("[terminal command] {chat_id}: the window did not come forward: {why}");
			return self.say(&format!("Open godspeed to see it.\n{PROMPT}")).await;
		}
		// A running turn goes on and prints.
		if is_turn_running(&self.app, &chat_id) { Ok(()) } else { self.say(PROMPT).await }
	}

	/// Moves the chat into the space it was offered, as the window card's "Move it there" does.
	async fn move_to_fit(&mut self) -> Result<(), String> {
		let Some(chat_id) = self.chat_id().map(str::to_owned) else { return self.say(&format!("{NOT_BEGUN}\n{PROMPT}")).await };
		let said = match move_chat_to_fitting_space(&self.app, &chat_id).await {
			Ok(moved) => {
				let (app, to) = (self.app.clone(), moved.to);
				let name = blocking("terminal command space name", move || app.stores.spaces.get_space(&to).map(|space| space["name"].str_or_empty().to_owned())).await?;
				moved_text(&name.unwrap_or_default())
			}
			Err(failure) => failure.error,
		};
		// A running turn refused the move, goes on and prints.
		self.say(&format!("{said}\n{}", if is_turn_running(&self.app, &chat_id) { "" } else { PROMPT })).await
	}

	/// True when the teacher can take the learner's line now, as the Ask box reads it. Otherwise
	/// says why in the Ask box's words and keeps `line` for an empty Enter. Either way a line kept
	/// before is kept no more.
	async fn teacher_takes(&mut self, line: &HeldLine) -> Result<bool, String> {
		let app = self.app.clone();
		let health = blocking("terminal command health", move || read_agent_health(&app)).await?;
		let Some(why) = not_ready_text(&agent_health_summary(&health, None)) else {
			self.held = None;
			return Ok(true);
		};
		self.held = Some(line.clone());
		self.say(&format!("{why}\n{PROMPT}")).await.map(|()| false)
	}

	/// The folder's chat begins with the learner's first words, which name it, in the space picked
	/// for it or in a new one made with it. When the window closed or deleted the picked space
	/// meanwhile, the learner picks one again.
	async fn begin(&mut self, words: &str) -> Result<(), String> {
		let (app, text, space_id, folder) = (self.app.clone(), words.to_owned(), self.space_id.clone(), self.folder.clone());
		let made = blocking("terminal command create", move || match space_id {
			Some(space_id) => create_folder_chat(&app, &text, Some(&space_id), &folder),
			None => create_folder_chat_in_new_space(&app, &text, &folder),
		});
		let chat = match made.await? {
			Ok(Ok(chat)) => chat,
			Ok(Err(refused)) => {
				self.space_id = None;
				return self.ask_again(refused.error).await;
			}
			Err(why) => return self.say(&format!("{why}\n{PROMPT}")).await,
		};
		let chat_id = chat["id"].str_or_empty().to_owned();
		let from = self.show_chat(&chat_id);
		self.send_message(&chat_id, from, ChatInput::Text { text: words.to_owned(), attachments: None, about: None }, words).await
	}

	/// Sends the learner's `words` as `message`, `from` this terminal's view so no view takes them
	/// for another's. A turn that began since the line was read (a message sent in the window, a
	/// passed test that woke the teacher) takes them as a line typed while the teacher works; if
	/// it ended meanwhile, they go as a message once more.
	pub(super) async fn send_message(&mut self, chat_id: &str, from: SentFrom, message: ChatInput, words: &str) -> Result<(), String> {
		let mut went = send_input(&self.app, chat_id, message.clone(), from).await;
		if went.as_ref().is_err_and(|not_sent| not_sent.outcome == TurnStartOutcome::Busy) {
			if self.steered(chat_id, from, words).await? {
				return Ok(());
			}
			went = send_input(&self.app, chat_id, message, from).await;
		}
		match went {
			Ok(()) => Ok(()),
			Err(not_sent) => self.not_sent(chat_id, &not_sent, HeldLine::Message(words.to_owned())).await,
		}
	}

	/// Steers the running turn with the learner's `words`, `from` this terminal's view. False when
	/// no turn runs to take them.
	async fn steered(&self, chat_id: &str, from: SentFrom, words: &str) -> Result<bool, String> {
		let (app, chat, steered) = (self.app.clone(), chat_id.to_owned(), words.to_owned());
		blocking("terminal command steer", move || steer(&app, &chat, &steered, from)).await
	}

	/// Sends `input` as the lesson page does, and keeps `line` for an empty Enter when it is turned
	/// away. The turn it begins is heard of as "turn-started". False when it was turned away.
	async fn send(&mut self, chat_id: &str, from: SentFrom, input: ChatInput, line: HeldLine) -> Result<bool, String> {
		match send_input(&self.app, chat_id, input, from).await {
			Ok(()) => Ok(true),
			Err(not_sent) => self.not_sent(chat_id, &not_sent, line).await.map(|()| false),
		}
	}

	/// A send that was turned away: says why, and keeps the learner's `line` for an empty Enter,
	/// as the window puts the words back in its writing box. When the chat saved the words before
	/// its reply failed to start, Enter asks for the reply instead.
	async fn not_sent(&mut self, chat_id: &str, not_sent: &NotSent, line: HeldLine) -> Result<(), String> {
		let why = if not_sent.saved() {
			let what = match line.kind() {
				LineKind::Message => "message",
				LineKind::Answer => "answer",
			};
			self.held = Some(HeldLine::TryAgain { kind: line.kind(), begun: turns_begun(&self.app, chat_id) });
			format!("Your {what} is saved, but the reply did not start.\n{TRY_AGAIN}")
		} else {
			self.held = Some(line);
			format!("{}\n{SEND_AGAIN}", not_sent.sentence)
		};
		// The send may have begun a turn and settled it at once. The prompt waits until this terminal
		// heard all the send told, so nothing of that turn prints under it.
		self.owes_prompt = true;
		self.say(&format!("{why}\n")).await
	}
}

/// A message under a new topic's first question is about that topic, as on the lesson page.
fn pending_about(load: &LessonLoad) -> Option<About> {
	load.record.as_ref()?.pending.as_ref()?.opener_call_id.as_ref().map(|id| About::Opener(id.to_string()))
}

/// The code in the file `name` of `folder`, for an answer given as a file. None when there is no
/// such file inside the folder, or it is too large to be an answer or is no text.
pub(super) fn code_file(folder: &str, name: &str) -> Option<String> {
	let folder = real_path(Path::new(folder))?;
	let file = real_path(&folder.join(name)).filter(|file| file.starts_with(&folder))?;
	let size = std::fs::metadata(&file).ok().filter(std::fs::Metadata::is_file)?.len();
	let bytes = (size <= CODE_FILE_BYTES).then(|| std::fs::read(&file).ok()).flatten()?;
	(!looks_binary(&bytes)).then(|| decode_text(&bytes))
}
