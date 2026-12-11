//! A terminal's chat, served inside the app. It is one more view of the chat: it sends the
//! learner's lines through the same calls the lesson page uses and prints the record, the running
//! turn's words, its steps and its permission cards as text. Closing the terminal ends the view,
//! never the chat or its turn.
//!
//! "turn-started" and "turn-settled" pace it, as they pace the page: it attaches to a turn's stream
//! on the first and prints what the turn left in the record on the second, so a turn begun in the
//! window shows here too.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::sync::Arc;

use gs_base::events::{Event, EventKind};
use gs_base::tasks;
use gs_core::messages::input_events::{About, ChatInput};
use gs_core::session::problem_testing::{TestRun, TestRunEvent};
use gs_json::Json;
use gs_services::app::teacher_name;
use gs_services::turns::folder_chats::{create_folder_chat, folder_chat};
use gs_services::turns::test_watch::{NO_TEST, TestWatch, needs_retest, open_problem_test, start_test};
use gs_services::turns::turn_runs::{TurnStreamEvent, abort_turn, attach_turn};
use gs_services::turns::turn_work::live_turn_work;
use gs_services::turns::{answer_approval, is_turn_running};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::mpsc::UnboundedReceiver;

use super::text::{
	Typed, approval_text, asks_for_test, is_streamed, item_text, problem_text, question_text, stream_step, test_run_text, typed_under, unseen_saves_text, unwatched_text, yes_or_no,
};
use super::wire::{FromTerminal, print_line};
use crate::os::single_instance::ChatStream;
use crate::records::lesson::{LessonLoad, PendingQuestion, read_lesson};
use crate::records::lesson_approvals::parse_approval;
use crate::records::send::{send_input, steer};
use crate::records::spaces::Space;

/// Where the learner types.
const PROMPT: &str = "> ";
const ASK_TOPIC: &str = "What do you want to work on?";
/// Names no program: the learner may have typed the command with its folder.
const HOW_TO_BEGIN_ANOTHER: &str = "For a new chat here, add \"new\" to the command.";
/// The largest file of code a typed file name sends as an answer.
const CODE_FILE_BYTES: u64 = 200_000;

/// Serves one terminal's chat on the services' runtime until the terminal closes.
pub(crate) fn serve(app: Arc<gs_services::App>, stream: ChatStream) {
	tasks::detach("terminal command", async move {
		if let Err(err) = run(app, stream).await {
			eprintln!("[terminal command] ended: {err}");
		}
	});
}

async fn run(app: Arc<gs_services::App>, stream: ChatStream) -> Result<(), String> {
	stream.set_nonblocking(true).map_err(broken)?;
	let stream = UnixStream::from_std(stream).map_err(broken)?;
	// Only the learner's own account chats here, whatever the socket's file let through.
	let owner = std::fs::metadata(&app.paths.data).map_err(broken)?.uid();
	if stream.peer_cred().map_err(broken)?.uid() != owner {
		return Err("a terminal of another account was turned away".to_owned());
	}
	let (read, write) = stream.into_split();
	let mut typed = BufReader::new(read).lines();
	let hello = typed.next_line().await.map_err(broken)?;
	let Some(FromTerminal::Hello { folder, new }) = hello.as_deref().and_then(FromTerminal::parse) else {
		return Err("the terminal did not say which folder it is in".to_owned());
	};
	// Before the first read of the chat, so no turn begins or ends unseen.
	let mut events = app.events.subscribe();
	let mut terminal = Terminal::new(app, write, folder);
	terminal.open(new).await?;
	// A turn already running when the terminal opened began before it could hear of it.
	let mut turn = terminal.attach().await;
	// What it said so far comes first, so the card that waits in it is the last thing shown.
	while let Some(event) = turn.as_mut().and_then(|events| events.try_recv().ok()) {
		if terminal.on_stream_event(Some(event)).await? {
			turn = None;
		}
	}
	if turn.is_some() {
		terminal.show_work().await?;
	}
	loop {
		tokio::select! {
			line = typed.next_line() => {
				let line = match line {
					Ok(Some(line)) => line,
					Ok(None) => return Ok(()),
					Err(err) if left(&err) => return Ok(()),
					Err(err) => return Err(broken(err)),
				};
				match FromTerminal::parse(&line) {
					Some(FromTerminal::Line(text)) => terminal.typed(&text).await?,
					// Ctrl-C stops the teacher, and leaves when the teacher is not working.
					Some(FromTerminal::Interrupt) if !terminal.stop() => return Ok(()),
					Some(FromTerminal::Interrupt | FromTerminal::Hello { .. }) | None => {}
				}
			}
			Some(event) = events.recv() => {
				if !terminal.is_about(&event) {
					continue;
				}
				match event.kind {
					EventKind::TurnStarted => {
						terminal.awaiting_settle = true;
						if turn.is_none() {
							turn = terminal.attach().await;
						}
					}
					EventKind::TurnSettled => {
						terminal.awaiting_settle = false;
						// The turn's last words first: its stream ends with it.
						while turn.is_some() {
							let event = next_stream_event(&mut turn).await;
							if terminal.on_stream_event(event).await? {
								turn = None;
							}
						}
						terminal.settled().await?;
					}
					EventKind::LessonWork => terminal.show_work().await?,
					EventKind::TestRun => terminal.test_told(&event.payload, turn.is_some() || terminal.awaiting_settle).await?,
					// An answer that left a second question waiting, or a change made in the window.
					EventKind::RecordChanged if turn.is_none() => terminal.changed().await?,
					_ => {}
				}
			}
			event = next_stream_event(&mut turn), if turn.is_some() => {
				if terminal.on_stream_event(event).await? {
					turn = None;
				}
			}
		}
	}
}

async fn next_stream_event(turn: &mut Option<UnboundedReceiver<TurnStreamEvent>>) -> Option<TurnStreamEvent> {
	match turn {
		Some(events) => events.recv().await,
		None => std::future::pending().await,
	}
}

fn broken(err: std::io::Error) -> String {
	format!("the terminal's connection broke: {err}")
}

/// True for what a closed terminal leaves on its connection: the learner left, which is no
/// failure. Linux reports a reset when the terminal closed before it read all that was printed.
fn left(err: &std::io::Error) -> bool {
	matches!(err.kind(), ErrorKind::BrokenPipe | ErrorKind::ConnectionReset)
}

/// One terminal showing one folder's chat.
struct Terminal {
	app: Arc<gs_services::App>,
	out: OwnedWriteHalf,
	folder: String,
	/// The folder's chat, once it has one.
	chat_id: Option<String>,
	/// The spaces a new chat may go in, until the learner picked.
	picking: Vec<Space>,
	space_id: Option<String>,
	/// How many of the record's items the terminal has shown.
	shown: usize,
	/// The open problem, waiting question, steps and permission cards already shown.
	seen: HashSet<String>,
	/// The streaming message's words shown so far.
	streaming: String,
	/// The turn's stream was read to its end, so its words are on the terminal.
	streamed: bool,
	/// A turn of this chat began (or was running at open) and has not settled yet.
	awaiting_settle: bool,
	/// The last thing printed ended its line.
	line_ended: bool,
	/// The last thing printed was the prompt.
	prompted: bool,
	/// The open problem's test, once the learner ran it here. It ends with the terminal.
	tests: Option<TestWatch>,
	/// A run that ended while the teacher was in the middle of a message: it prints after it.
	held_run: Option<TestRun>,
	/// The problem whose test stopped running on saves, until the terminal has said so.
	unwatched: Option<String>,
}

impl Terminal {
	fn new(app: Arc<gs_services::App>, out: OwnedWriteHalf, folder: String) -> Terminal {
		Terminal { app, out, folder, chat_id: None, picking: Vec::new(), space_id: None, shown: 0, seen: HashSet::new(), streaming: String::new(), streamed: false, awaiting_settle: false, line_ended: true, prompted: false, tests: None, held_run: None, unwatched: None }
	}

	async fn say(&mut self, text: &str) -> Result<(), String> {
		if text.is_empty() {
			return Ok(());
		}
		self.line_ended = text.ends_with('\n');
		self.prompted = text.ends_with(PROMPT);
		match self.out.write_all(print_line(text).as_bytes()).await {
			// The read of the terminal's lines ends the view, as for any leave.
			Err(err) if left(&err) => Ok(()),
			written => written.map_err(broken),
		}
	}

	/// Starts on a line of its own: a step or a card never joins the teacher's sentence.
	async fn say_apart(&mut self, text: &str) -> Result<(), String> {
		if !self.line_ended {
			self.say("\n").await?;
		}
		self.say(text).await
	}

	/// The folder's chat with what waits in it, or the questions that begin a new one: in a folder
	/// that has none, and when the learner asked for a `new` one.
	async fn open(&mut self, new: bool) -> Result<(), String> {
		let (app, folder) = (self.app.clone(), self.folder.clone());
		let (found, spaces) = blocking("terminal command open", move || {
			let spaces: Vec<Space> = app.stores.spaces.list_spaces().iter().map(Space::from_summary).filter(|space| !space.closed).collect();
			(if new { None } else { folder_chat(&app, &folder) }, spaces)
		})
		.await?;
		let teacher = teacher_name(&self.app);
		let Some(chat) = found else {
			let mut lines = vec![format!("godspeed\nA new chat with {teacher} in this folder.")];
			if spaces.is_empty() {
				lines.push(ASK_TOPIC.to_owned());
			} else {
				lines.push("Which space is it for?".to_owned());
				lines.extend(spaces.iter().enumerate().map(|(at, space)| format!("  {}. {}", at + 1, space.name)));
				lines.push("  0. No space".to_owned());
				self.picking = spaces;
			}
			return self.say(&format!("{}\n{PROMPT}", lines.join("\n"))).await;
		};
		let chat_id = chat["id"].str_or_empty().to_owned();
		self.say(&format!("godspeed\nBack in \"{}\" with {teacher}.\n{HOW_TO_BEGIN_ANOTHER}\n\n", chat["title"].str_or_empty())).await?;
		self.chat_id = Some(chat_id.clone());
		let load = self.load(&chat_id).await?;
		let items = load.record.as_ref().map_or(&[][..], |record| &record.items[..]);
		// The teacher's last words, so the learner sees where the chat stands.
		if let Some(last) = items.iter().rev().find(|item| is_streamed(item)).and_then(item_text) {
			self.say(&format!("{last}\n\n")).await?;
		}
		self.shown = items.len();
		self.awaiting_settle = load.running;
		// A running turn's steps and card come after what it has said so far, which `run` prints.
		if !load.running {
			self.show_waiting(&load).await?;
			// A card of work in the background comes last: a typed line answers it first.
			self.show_work().await?;
			if !self.prompted {
				self.say(PROMPT).await?;
			}
		}
		Ok(())
	}

	async fn load(&self, chat_id: &str) -> Result<LessonLoad, String> {
		let (app, chat_id) = (self.app.clone(), chat_id.to_owned());
		blocking("terminal command read", move || read_lesson(&app, &chat_id)).await
	}

	fn is_about(&self, event: &Event) -> bool {
		self.chat_id.as_deref().is_some_and(|chat_id| event.payload["chatId"].as_str() == Some(chat_id))
	}

	/// The running turn's stream, from the turn's first word. None when no turn runs.
	async fn attach(&mut self) -> Option<UnboundedReceiver<TurnStreamEvent>> {
		let chat_id = self.chat_id.as_deref()?;
		let handle = attach_turn(&self.app, chat_id).await?;
		// A turn that has ended is read from the record. It may have been told as settled before this
		// terminal listened, and a stream's end waits for that word.
		if !is_turn_running(&self.app, chat_id) {
			return None;
		}
		self.streaming.clear();
		Some(handle.subscribe())
	}

	/// One event from the turn's stream. True at the stream's end.
	async fn on_stream_event(&mut self, event: Option<TurnStreamEvent>) -> Result<bool, String> {
		match event {
			Some(TurnStreamEvent::MessageUpdate(full)) => self.stream(&full, false).await?,
			Some(TurnStreamEvent::MessageEnd(full)) => self.stream(&full, true).await?,
			// The failure is read with the record once the turn has settled.
			Some(TurnStreamEvent::Error(_)) => {}
			Some(TurnStreamEvent::Done) | None => {
				// A turn stopped in the middle of a message still ends that message's paragraph.
				self.stream("", true).await?;
				self.streamed = true;
				return Ok(true);
			}
		}
		Ok(false)
	}

	/// Prints what the streaming message gained, and ends its paragraph with the message.
	async fn stream(&mut self, full: &str, ended: bool) -> Result<(), String> {
		// The message's last line breaks wait for the words after them, so its words never end a line.
		let full = full.trim_end();
		if !full.is_empty() {
			let step = stream_step(&self.streaming, full);
			match self.streaming.is_empty() {
				true => self.say_apart(&step).await?,
				false => self.say(&step).await?,
			}
			full.clone_into(&mut self.streaming);
		}
		if ended && !self.streaming.is_empty() {
			self.streaming.clear();
			// Only a step printed after the message's words has ended the line, and it stands apart already.
			if !self.line_ended {
				self.say("\n\n").await?;
			}
			if let Some(run) = self.held_run.take() {
				self.show_test(Some(&run), true).await?;
			}
		}
		Ok(())
	}

	/// A turn ended: prints what it added to the record, leaving out the words its stream already
	/// printed, then what waits for the learner.
	async fn settled(&mut self) -> Result<(), String> {
		let streamed = std::mem::take(&mut self.streamed);
		let Some(chat_id) = self.chat_id.clone() else { return Ok(()) };
		let load = self.load(&chat_id).await?;
		self.show(&load, streamed, load.failure.as_deref()).await
	}

	/// The record changed with no turn of its own: prints what is new and what waits now. A
	/// running turn shows the change when it ends.
	async fn changed(&mut self) -> Result<(), String> {
		let Some(chat_id) = self.chat_id.clone() else { return Ok(()) };
		if is_turn_running(&self.app, &chat_id) {
			return Ok(());
		}
		let load = self.load(&chat_id).await?;
		if load.running {
			return Ok(());
		}
		// A turn whose stream just ended, and which has yet to settle, already printed its words.
		self.show(&load, self.streamed, None).await
	}

	/// Prints the record's items not yet shown, leaving out the teacher's words when the turn's
	/// stream already printed them, then the ended turn's failure, what waits and the prompt.
	async fn show(&mut self, load: &LessonLoad, streamed: bool, failure: Option<&str>) -> Result<(), String> {
		let items = load.record.as_ref().map_or(&[][..], |record| &record.items[..]);
		for item in items.iter().skip(self.shown).filter(|item| !(streamed && is_streamed(item))) {
			if let Some(text) = item_text(item) {
				self.say_apart(&format!("{text}\n\n")).await?;
			}
		}
		self.shown = items.len();
		if load.running {
			return Ok(());
		}
		if let Some(failure) = failure {
			self.say_apart(&format!("{failure}\n\n")).await?;
		}
		self.show_waiting(load).await?;
		self.maybe_say_unwatched().await?;
		if !self.prompted {
			self.say_apart(PROMPT).await?;
		}
		Ok(())
	}

	/// Prints the unwatched notice once when the problem is still open and has not been re-watched.
	async fn maybe_say_unwatched(&mut self) -> Result<bool, String> {
		let Some(problem_call_id) = self.unwatched.take() else { return Ok(false) };
		let Some(chat_id) = self.chat_id.clone() else { return Ok(false) };
		let app = self.app.clone();
		if !blocking("terminal command watch check", move || needs_retest(&app, &chat_id, &problem_call_id)).await? {
			return Ok(false);
		}
		self.say_apart(&format!("{}\n", unwatched_text(&teacher_name(&self.app)))).await?;
		Ok(true)
	}

	/// The open problem and the waiting question, each printed once.
	async fn show_waiting(&mut self, load: &LessonLoad) -> Result<(), String> {
		if let Some(problem) = &load.extras.open_problem
			&& self.seen.insert(format!("problem {}", problem.tool_call_id))
		{
			let test = self.chat_id.as_deref().and_then(|chat_id| open_problem_test(&self.app, chat_id));
			self.say_apart(&format!("{}\n\n", problem_text(problem, test.as_ref()))).await?;
		}
		if let Some(question) = load.record.as_ref().and_then(|record| record.pending.as_ref())
			&& self.seen.insert(format!("question {}", question.tool_call_id))
		{
			self.say_apart(&format!("{}\n", question_text(question))).await?;
		}
		Ok(())
	}

	/// The chat's work changed: prints what is new in it from live memory without reading disk.
	async fn show_work(&mut self) -> Result<(), String> {
		let Some(chat_id) = self.chat_id.as_deref() else { return Ok(()) };
		let work = live_turn_work(&self.app, chat_id);
		for (id, text) in &work.steps {
			if self.seen.insert(format!("step {id}")) {
				self.say_apart(&format!("  {text}\n")).await?;
			}
		}
		if let Some(approval) = work.approvals.iter().find_map(parse_approval)
			&& self.seen.insert(format!("approval {}", approval.id))
		{
			self.say_apart(&format!("{}\n{PROMPT}", approval_text(&approval))).await?;
		}
		Ok(())
	}

	/// Stops the running turn. False when none runs.
	fn stop(&self) -> bool {
		self.chat_id.as_deref().is_some_and(|chat_id| abort_turn(&self.app, chat_id))
	}

	/// What a typed line does, by what waits: it picks the new chat's space, begins the chat,
	/// answers a permission card, steers the running turn, or is a message. Under a waiting
	/// question, a line that says it is the answer goes to `submit_answer` instead.
	async fn typed(&mut self, line: &str) -> Result<(), String> {
		// Enter moved the terminal to a new line.
		(self.line_ended, self.prompted) = (true, false);
		let words = line.trim();
		if !self.picking.is_empty() {
			return self.pick_space(words).await;
		}
		let Some(chat_id) = self.chat_id.clone() else {
			return if asks_for_test(words) { self.say(&format!("{NO_TEST}\n{PROMPT}")).await } else { self.begin(words).await };
		};
		let work = live_turn_work(&self.app, &chat_id);
		let running = is_turn_running(&self.app, &chat_id);
		if let Some(approval) = work.approvals.iter().find_map(parse_approval) {
			return match yes_or_no(words) {
				Some(allow) => {
					if !answer_approval(&self.app, &chat_id, &approval.id, allow, None, None) {
						eprintln!("[terminal command] {chat_id}: the request {} no longer waited for its answer", approval.id);
						return self.say(&format!("That request is no longer waiting.\n{PROMPT}")).await;
					}
					// A running turn goes on and prints. Work in the background prints nothing here.
					if running { Ok(()) } else { self.say(PROMPT).await }
				}
				None => self.say(&format!("Type y or n.\n{PROMPT}")).await,
			};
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
			let (app, chat, steered) = (self.app.clone(), chat_id.clone(), words.to_owned());
			// A turn that ended meanwhile takes the words as a message instead.
			if blocking("terminal command steer", move || steer(&app, &chat, &steered)).await? {
				return Ok(());
			}
			let load = self.load(&chat_id).await?;
			return self.send(&chat_id, ChatInput::Text { text: words.to_owned(), attachments: None, about: pending_about(&load) }).await.map(drop);
		}
		let load = self.load(&chat_id).await?;
		let pending = load.record.as_ref().and_then(|record| record.pending.as_ref());
		let message = ChatInput::Text { text: words.to_owned(), attachments: None, about: pending_about(&load) };
		// Only a line that says it answers the waiting question does: every other line is a message.
		let typed = pending.map_or(Typed::Message, |question| typed_under(question, words, |name| code_file(&self.folder, name)));
		match (typed, pending) {
			(Typed::Answer(answer, verdict), Some(question)) => self.submit_answer(&chat_id, question, answer, verdict).await,
			(Typed::Refused(how), _) => self.say(&format!("{how}\n{PROMPT}")).await,
			(Typed::Answer(..) | Typed::Message, _) => self.send(&chat_id, message).await.map(drop),
		}
	}

	/// News of the open problem's test: a run began or ended, or saves stopped running it.
	/// `in_turn`: the teacher is working.
	async fn test_told(&mut self, payload: &Json, in_turn: bool) -> Result<(), String> {
		let Some(event) = TestRunEvent::from_payload(payload) else {
			eprintln!("[terminal command] a test event that cannot be read: {payload:?}");
			return Ok(());
		};
		match event {
			TestRunEvent::Unwatched { problem_call_id } => {
				self.unwatched = Some(problem_call_id);
				// The chat's own turn says it as it settles, also once its stream has ended. The
				// teacher of another chat ended the watch: no turn of this chat settles, so it is
				// said now.
				if in_turn || self.streamed || self.chat_id.as_deref().is_some_and(|chat_id| is_turn_running(&self.app, chat_id)) {
					return Ok(());
				}
				if self.maybe_say_unwatched().await? && !self.prompted {
					self.say_apart(PROMPT).await?;
				}
				Ok(())
			}
			TestRunEvent::Started => {
				// A message the teacher is in the middle of is not cut in two.
				if !self.streaming.is_empty() {
					return Ok(());
				}
				self.show_test(None, in_turn).await
			}
			TestRunEvent::Finished { run, teacher_next } => {
				// A message the teacher is in the middle of is not cut in two: the latest run that
				// ended is kept for after it.
				if !self.streaming.is_empty() {
					self.held_run = Some(run);
					return Ok(());
				}
				// A pass that wakes the teacher now is followed by its words, not by the learner's line.
				self.show_test(Some(&run), in_turn || teacher_next).await
			}
		}
	}

	/// A run of the test as it begins (None) or as it ended. One that ended gives the line back to
	/// the learner, unless the teacher's words come next (`teacher_next`).
	async fn show_test(&mut self, run: Option<&TestRun>, teacher_next: bool) -> Result<(), String> {
		self.say_apart(&format!("{}\n", test_run_text(run))).await?;
		if run.is_some() && !teacher_next { self.say(PROMPT).await } else { Ok(()) }
	}

	/// Answers the waiting question, then prints a graded choice's verdict once the answer is in.
	async fn submit_answer(&mut self, chat_id: &str, question: &PendingQuestion, answer: Json, verdict: Option<String>) -> Result<(), String> {
		let input = match &question.opener_call_id {
			Some(id) => ChatInput::OpenerAnswer { topic_done_call_id: id.to_string(), answer: Some(answer) },
			None => ChatInput::Answer { tool_call_id: question.tool_call_id.to_string(), answer, attachments: None },
		};
		if self.send(chat_id, input).await?
			&& let Some(verdict) = verdict
		{
			self.say(&format!("{verdict}\n\n")).await?;
		}
		Ok(())
	}

	async fn pick_space(&mut self, words: &str) -> Result<(), String> {
		match words.parse::<usize>() {
			Ok(0) => {}
			Ok(number) if number <= self.picking.len() => self.space_id = Some(self.picking[number - 1].id.to_string()),
			_ => return self.say(&format!("Type a number from 0 to {}.\n{PROMPT}", self.picking.len())).await,
		}
		self.picking.clear();
		self.say(&format!("{ASK_TOPIC}\n{PROMPT}")).await
	}

	/// The folder's chat begins with the learner's first words, which name it.
	async fn begin(&mut self, words: &str) -> Result<(), String> {
		if words.is_empty() {
			return self.say(PROMPT).await;
		}
		let (app, text, space_id, folder) = (self.app.clone(), words.to_owned(), self.space_id.clone(), self.folder.clone());
		let chat = match blocking("terminal command create", move || create_folder_chat(&app, &text, space_id.as_deref(), &folder)).await? {
			Ok(chat) => chat,
			Err(why) => return self.say(&format!("{why}\n{PROMPT}")).await,
		};
		let chat_id = chat["id"].str_or_empty().to_owned();
		self.chat_id = Some(chat_id.clone());
		self.send(&chat_id, ChatInput::Text { text: words.to_owned(), attachments: None, about: None }).await.map(drop)
	}

	/// Sends `input` as the lesson page does. The turn it begins is heard of as "turn-started".
	/// False when it was turned away, with the reason printed.
	async fn send(&mut self, chat_id: &str, input: ChatInput) -> Result<bool, String> {
		match send_input(&self.app, chat_id, input).await {
			Ok(()) => Ok(true),
			Err(sentence) => self.say(&format!("{sentence}\n{PROMPT}")).await.map(|()| false),
		}
	}
}

/// A message under a new topic's first question is about that topic, as on the lesson page.
fn pending_about(load: &LessonLoad) -> Option<About> {
	load.record.as_ref()?.pending.as_ref()?.opener_call_id.as_ref().map(|id| About::Opener(id.to_string()))
}

/// The code in the file `name` of `folder`, for an answer given as a file. None when there is no
/// such file inside the folder, or it is too large to be an answer.
fn code_file(folder: &str, name: &str) -> Option<String> {
	let folder = gs_base::fsx::real_path(Path::new(folder))?;
	let file = gs_base::fsx::real_path(&folder.join(name)).filter(|file| file.starts_with(&folder))?;
	let size = std::fs::metadata(&file).ok().filter(std::fs::Metadata::is_file)?.len();
	(size <= CODE_FILE_BYTES).then(|| std::fs::read_to_string(&file).ok()).flatten()
}

async fn blocking<T: Send + 'static>(label: &'static str, work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
	tasks::spawn_blocking(label, work).await.map_err(|err| format!("{label} stopped: {err}"))
}

#[cfg(test)]
mod tests;
