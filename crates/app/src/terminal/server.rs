//! A terminal's chat, served inside the app. It is one more view of the chat: it sends the
//! learner's lines through the same calls the lesson page uses and prints the record, the running
//! turn's words, its steps and its permission cards as text. Closing the terminal ends the view,
//! never the chat or its turn.
//!
//! "turn-started" and "turn-settled" pace it, as they pace the page: it attaches to a turn's stream
//! on the first and prints what the turn left in the record on the second, so a turn begun in the
//! window shows here too.

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt as _;
use std::sync::Arc;

use gs_base::events::{Event, EventKind};
use gs_base::tasks;
use gs_core::messages::role::Role;
use gs_core::session::problem_testing::{TestRun, TestRunEvent};
use gs_json::Json;
use gs_services::app::teacher_name;
use gs_services::spaces::fitting_space;
use gs_services::turns::folder_chats::{chats_to_go_on_with, folder_chat, space_holding};
use gs_services::turns::learner_sent::SentFrom;
use gs_services::turns::review::due_reviews_for;
use gs_services::turns::terminal_views::{TerminalView, open_terminal_view};
use gs_services::turns::test_watch::{TestWatch, needs_retest};
use gs_services::turns::turn_work::live_turn_work;
use gs_services::turns::{TurnStreamEvent, abort_turn, attach_turn, is_turn_running};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::mpsc::UnboundedReceiver;

use super::text::{answered_text, approval_text, is_streamed, item_text, move_offer_text, opening_text, problem_text, question_text, sent_text, stream_step, test_run_text, unwatched_text};
use self::space_pick::open_and_closed;
use super::wire::{FromTerminal, PROMPT, print_line};
use crate::derive::learner_files::learner_said;
use crate::derive::lesson::Verdict;
use crate::os::single_instance::ChatStream;
use crate::records::lesson::{LessonLoad, read_lesson};
use crate::records::lesson_approvals::parse_approval;
use crate::records::lesson_items::RecordItem;
use crate::records::spaces::Space;

const ASK_TOPIC: &str = "What do you want to work on?";
/// Names no program: the learner may have typed the command with its folder.
const HOW_TO_BEGIN_ANOTHER: &str = "For a new chat here, add \"new\" to the command.";

/// The space chat `chat` is in, with how many Quick check questions are due there.
fn chat_space(app: &gs_services::App, chat: &Json) -> Option<(usize, Space)> {
	Some(with_due(app, &app.stores.spaces.get_space(chat["spaceId"].as_str()?)?))
}

/// Space `space` with how many Quick check questions are due in it.
fn with_due(app: &gs_services::App, space: &Json) -> (usize, Space) {
	let space = Space::from_summary(space);
	(due_in(app, &space.id), space)
}

/// How many Quick check questions are due in space `space_id` (`due_reviews_for`, as the space's
/// page reads it); none when they cannot be read, which is logged.
fn due_in(app: &gs_services::App, space_id: &str) -> usize {
	due_reviews_for(app, Some(space_id)).map_or_else(
		|why| {
			eprintln!("[terminal command] {space_id}: the due Quick check questions could not be read: {why}");
			0
		},
		|due| due.len(),
	)
}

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
	let mut turn = terminal.join_turn().await?;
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
					Some(FromTerminal::Line { text, shown }) => {
						terminal.typed(&text, shown).await?;
						if terminal.joins_turn {
							turn = terminal.join_turn().await?;
						}
					}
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
					EventKind::TurnStarted => terminal.turn_began(&mut turn).await,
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
					EventKind::LearnerSent => terminal.heard_sent(&event.payload).await?,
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
	/// The folder's chat, once it has one, held while this terminal shows it: its leave ends the
	/// sitting.
	view: Option<TerminalView>,
	/// The spaces the space question lists by number, until the learner answered: the open ones, or
	/// the closed ones while none is open.
	picking: Vec<Space>,
	/// The space question waits for its answer.
	asking: bool,
	/// The space this terminal said the chat fits, so it says the offer once.
	offered: Option<String>,
	/// The folder's chat from before every chat had a space, until it is in the space picked for it.
	homing: Option<Json>,
	/// The space a chat not begun yet goes in. None once nothing is asked: a new one, made with it.
	space_id: Option<String>,
	/// The chats of the new chat's space it may go on with here instead, by number.
	going_on: Vec<String>,
	/// How many of the record's items the terminal has shown.
	shown: usize,
	/// The open problem, waiting question and steps already shown.
	seen: HashSet<String>,
	/// The permission cards printed here, each with how many prints had gone out once it had.
	cards: HashMap<String, u64>,
	/// How many prints went out to the terminal, which counts them as it shows them.
	prints: u64,
	/// The streaming message's words shown so far.
	streaming: String,
	/// The turn's stream was read to its end, so its words are on the terminal.
	streamed: bool,
	/// A turn of this chat began (or was running at open) and has not settled yet.
	awaiting_settle: bool,
	/// The terminal came to a chat whose turn already ran, which `join_turn` joins next.
	joins_turn: bool,
	/// The last thing printed ended its line.
	line_ended: bool,
	/// The last thing printed was the prompt.
	prompted: bool,
	/// A write found the terminal closed: nothing printed since reached the learner.
	gone: bool,
	/// A line the teacher could not take, which an empty Enter sends again as what it was.
	held: Option<typed::HeldLine>,
	/// The open problem's test, once the learner ran it here. It ends with the terminal.
	tests: Option<TestWatch>,
	/// A run that ended while the teacher was in the middle of a message: it prints after it.
	held_run: Option<TestRun>,
	/// The problem whose test stopped running on saves, until the terminal has said so.
	unwatched: Option<String>,
	/// What the learner sent elsewhere while the teacher worked, printed as the turn ends.
	sent_meanwhile: Vec<String>,
}

impl Terminal {
	fn new(app: Arc<gs_services::App>, out: OwnedWriteHalf, folder: String) -> Terminal {
		Terminal { app, out, folder, view: None, picking: Vec::new(), asking: false, offered: None, homing: None, space_id: None, going_on: Vec::new(), shown: 0, seen: HashSet::new(), cards: HashMap::new(), prints: 0, streaming: String::new(), streamed: false, awaiting_settle: false, joins_turn: false, line_ended: true, prompted: false, gone: false, held: None, tests: None, held_run: None, unwatched: None, sent_meanwhile: Vec::new() }
	}

	async fn say(&mut self, text: &str) -> Result<(), String> {
		if text.is_empty() {
			return Ok(());
		}
		self.line_ended = text.ends_with('\n');
		self.prompted = text.ends_with(PROMPT);
		match self.out.write_all(print_line(text).as_bytes()).await {
			Ok(()) => {
				self.prints += 1;
				Ok(())
			}
			// The read of the terminal's lines ends the view, as for any leave.
			Err(err) if left(&err) => {
				self.gone = true;
				Ok(())
			}
			Err(err) => Err(broken(err)),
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
	/// that has none, and when the learner asked for a `new` one. A new chat takes without asking
	/// the space whose linked folder holds this one. A folder's chat in no space asks for one first.
	async fn open(&mut self, new: bool) -> Result<(), String> {
		let (app, folder) = (self.app.clone(), self.folder.clone());
		let (found, spaces, space, go_on) = blocking("terminal command open", move || {
			let spaces = open_and_closed(&app);
			let found = if new { None } else { folder_chat(&app, &folder) };
			let space = match &found {
				Some(chat) => chat_space(&app, chat),
				None => space_holding(&app, &folder).map(|space| with_due(&app, &space)),
			};
			let go_on = match (&found, &space) {
				(None, Some((_, space))) => chats_to_go_on_with(&app, &space.id),
				_ => Vec::new(),
			};
			(found, spaces, space, go_on)
		})
		.await?;
		let teacher = teacher_name(&self.app);
		let no_space = spaces.0.is_empty() && spaces.1.is_empty();
		if let Some(chat) = found {
			self.say("godspeed\n").await?;
			if space.is_some() {
				return self.come_back(&chat, space).await;
			}
			// It goes on only once it is in a space; nothing in it changes until the learner picks.
			// With no space at all there is nothing to pick: it goes in a new one.
			let opening = opening_text(&teacher, Some(chat["title"].str_or_empty()), None);
			self.homing = Some(chat);
			if no_space {
				return self.go_in_new().await;
			}
			let question = self.space_question(spaces);
			return self.say(&format!("{opening}\n{question}\n{PROMPT}")).await;
		}
		let named = space.as_ref().map(|(due, space)| (space.name.as_ref(), *due));
		let mut lines = vec![format!("godspeed\n{}", opening_text(&teacher, None, named))];
		if let Some((_, space)) = &space {
			self.space_id = Some(space.id.to_string());
			lines.extend(self.topic_lines(&go_on));
		} else if no_space {
			lines.extend(self.topic_lines(&[]));
		} else {
			lines.push(self.space_question(spaces));
		}
		self.say(&format!("{}\n{PROMPT}", lines.join("\n"))).await
	}

	/// What a chat not begun yet asks: its topic, and the chats of its space it may go on with here
	/// instead, which their numbers pick.
	fn topic_lines(&mut self, go_on: &[Json]) -> Vec<String> {
		let mut lines = vec![ASK_TOPIC.to_owned()];
		if !go_on.is_empty() {
			lines.push("Or go on with one:".to_owned());
			lines.extend(go_on.iter().enumerate().map(|(at, chat)| format!("  {}. {}", at + 1, chat["title"].str_or_empty())));
		}
		self.going_on = go_on.iter().map(|chat| chat["id"].str_or_empty().to_owned()).collect();
		lines
	}

	/// Chat `chat` as the learner comes back to it: the line that names it and its `space`, the
	/// teacher's last words and what waits.
	async fn come_back(&mut self, chat: &Json, space: Option<(usize, Space)>) -> Result<(), String> {
		let named = space.as_ref().map(|(due, space)| (space.name.as_ref(), *due));
		let opening = opening_text(&teacher_name(&self.app), Some(chat["title"].str_or_empty()), named);
		self.say(&format!("{opening}\n{HOW_TO_BEGIN_ANOTHER}\n\n")).await?;
		let chat_id = chat["id"].str_or_empty().to_owned();
		self.show_chat(&chat_id);
		let load = self.load(&chat_id).await?;
		let items = load.record.as_ref().map_or(&[][..], |record| &record.items[..]);
		// The teacher's last words, so the learner sees where the chat stands.
		if let Some(last) = items.iter().rev().find(|item| is_streamed(item)).and_then(item_text) {
			self.say(&format!("{last}\n\n")).await?;
		}
		self.shown = items.len();
		(self.awaiting_settle, self.joins_turn) = (load.running, load.running);
		// A running turn's steps and card come after what it has said so far: `join_turn`.
		if !load.running {
			self.show_waiting(&load).await?;
			self.say_offer().await?;
			// A card of work in the background comes last: a typed line answers it first.
			self.show_work().await?;
			if !self.prompted {
				self.say(PROMPT).await?;
			}
		}
		Ok(())
	}

	/// This terminal shows chat `chat_id` from now on, and what it sends there is sent from it.
	fn show_chat(&mut self, chat_id: &str) -> SentFrom {
		let view = open_terminal_view(&self.app, chat_id);
		let from = view.sent_from();
		self.view = Some(view);
		from
	}

	/// The chat this terminal shows.
	fn chat_id(&self) -> Option<&str> {
		self.view.as_ref().map(TerminalView::chat_id)
	}

	async fn load(&self, chat_id: &str) -> Result<LessonLoad, String> {
		let (app, chat_id) = (self.app.clone(), chat_id.to_owned());
		blocking("terminal command read", move || read_lesson(&app, &chat_id)).await
	}

	fn is_about(&self, event: &Event) -> bool {
		self.chat_id().is_some_and(|chat_id| event.payload["chatId"].as_str() == Some(chat_id))
	}

	/// The running turn's stream, from the turn's first word. None when no turn runs.
	/// Joins the chat's turn that began before this terminal could hear of it: what it said so far
	/// comes first, so the card that waits in it is the last thing shown.
	async fn join_turn(&mut self) -> Result<Option<UnboundedReceiver<TurnStreamEvent>>, String> {
		self.joins_turn = false;
		let mut turn = self.attach().await;
		while let Some(event) = turn.as_mut().and_then(|events| events.try_recv().ok()) {
			if self.on_stream_event(Some(event)).await? {
				turn = None;
			}
		}
		if turn.is_some() {
			self.show_work().await?;
		}
		Ok(turn)
	}

	async fn attach(&mut self) -> Option<UnboundedReceiver<TurnStreamEvent>> {
		let chat_id = self.chat_id()?;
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
		for sent in std::mem::take(&mut self.sent_meanwhile) {
			self.say_apart(&format!("{sent}\n\n")).await?;
		}
		let Some(chat_id) = self.chat_id().map(str::to_owned) else { return Ok(()) };
		let load = self.load(&chat_id).await?;
		self.show(&load, streamed, load.failure.as_deref()).await
	}

	/// The record changed with no turn of its own: prints what is new and what waits now. A running
	/// turn shows the change when it ends.
	async fn changed(&mut self) -> Result<(), String> {
		let Some(chat_id) = self.chat_id().map(str::to_owned) else { return Ok(()) };
		if is_turn_running(&self.app, &chat_id) {
			return Ok(());
		}
		let load = self.load(&chat_id).await?;
		// A turn whose stream just ended, and which has yet to settle, already printed its words.
		self.show(&load, self.streamed, None).await
	}

	/// A turn began: follows its stream from the turn's first word, unless one is followed
	/// already. The record's items print when it settles, without the words the stream printed, so
	/// a reply saved before this terminal heard of the turn prints once.
	async fn turn_began(&mut self, turn: &mut Option<UnboundedReceiver<TurnStreamEvent>>) {
		self.awaiting_settle = true;
		if turn.is_none() {
			*turn = self.attach().await;
		}
	}

	/// Prints the record's items not yet shown, leaving out the teacher's words when the turn's
	/// stream already printed them, then the ended turn's failure, what waits and the prompt.
	async fn show(&mut self, load: &LessonLoad, streamed: bool, failure: Option<&str>) -> Result<(), String> {
		self.show_items(load, streamed).await?;
		if load.running {
			return Ok(());
		}
		if let Some(failure) = failure {
			self.say_apart(&format!("{failure}\n\n")).await?;
		}
		self.show_waiting(load).await?;
		self.maybe_say_unwatched().await?;
		self.say_offer().await?;
		if !self.prompted {
			self.say_apart(PROMPT).await?;
		}
		Ok(())
	}

	/// The offer to move the chat into the space the teacher said it fits, said once in this
	/// terminal: after the reply that made it, or on coming back to the chat while it stands.
	async fn say_offer(&mut self) -> Result<(), String> {
		let Some(chat_id) = self.chat_id().map(str::to_owned) else { return Ok(()) };
		let app = self.app.clone();
		let Some(to) = blocking("terminal command offer", move || fitting_space(&app, &chat_id)).await? else { return Ok(()) };
		let id = to["id"].str_or_empty();
		if self.offered.as_deref() == Some(id) {
			return Ok(());
		}
		self.offered = Some(id.to_owned());
		self.say_apart(&format!("{}\n", move_offer_text(to["name"].str_or_empty()))).await
	}

	/// The record's items not yet shown, leaving out the teacher's words when `streamed`.
	async fn show_items(&mut self, load: &LessonLoad, streamed: bool) -> Result<(), String> {
		let items = load.record.as_ref().map_or(&[][..], |record| &record.items[..]);
		for text in items.iter().skip(self.shown).filter(|item| !(streamed && is_streamed(item))).filter_map(item_text) {
			self.say_apart(&format!("{text}\n\n")).await?;
		}
		self.shown = items.len();
		Ok(())
	}

	/// An input of the learner's to this chat, told as the services took it: one sent in the window
	/// or in another terminal prints, as the window shows it, and this terminal's own never does.
	/// A note sent while the teacher works prints as the turn ends.
	async fn heard_sent(&mut self, payload: &Json) -> Result<(), String> {
		let Some(from) = SentFrom::of(payload) else {
			eprintln!("[terminal command] an input whose sender cannot be read: {payload:?}");
			return Ok(());
		};
		let Some(chat_id) = self.chat_id().map(str::to_owned) else { return Ok(()) };
		if self.view.as_ref().is_some_and(|view| view.sent_from() == from) {
			return Ok(());
		}
		let messages = payload["messages"].items();
		let mut lines: Vec<String> = messages
			.iter()
			.filter(|message| Role::User.is(message))
			.map(|message| {
				let (words, files) = learner_said(&message["content"]);
				sent_text(from, &words.join("\n"), &files)
			})
			.collect();
		let answers: Vec<(&str, &Json)> = messages.iter().filter_map(sent_answer).collect();
		if !answers.is_empty() {
			let load = self.load(&chat_id).await?;
			let items = load.record.as_ref().map_or(&[][..], |record| &record.items[..]);
			lines.extend(answers.iter().filter_map(|(call_id, answer)| {
				items.iter().find_map(|item| match item {
					RecordItem::Answered(answered) if answered.tool_call_id.as_ref() == *call_id && answered.verdict != Some(Verdict::Skipped) => Some(answered_text(from, answer, answered)),
					_ => None,
				})
			}));
		}
		if self.awaiting_settle {
			self.sent_meanwhile.extend(lines);
			return Ok(());
		}
		for line in lines {
			self.say_apart(&format!("{line}\n\n")).await?;
		}
		Ok(())
	}

	/// Prints the unwatched notice once when the problem is still open and has not been re-watched.
	async fn maybe_say_unwatched(&mut self) -> Result<bool, String> {
		let Some(problem_call_id) = self.unwatched.take() else { return Ok(false) };
		let Some(chat_id) = self.chat_id().map(str::to_owned) else { return Ok(false) };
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
			self.say_apart(&format!("{}\n\n", problem_text(problem))).await?;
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
		let Some(chat_id) = self.chat_id() else { return Ok(()) };
		let work = live_turn_work(&self.app, chat_id);
		for (id, text) in &work.steps {
			if self.seen.insert(format!("step {id}")) {
				self.say_apart(&format!("  {text}\n")).await?;
			}
		}
		if let Some(approval) = work.approvals.iter().find_map(parse_approval)
			&& !self.cards.contains_key(approval.id.as_ref())
		{
			self.say_apart(&format!("{}\n{PROMPT}", approval_text(&approval))).await?;
			// Only a card the learner was shown takes a y or n: one typed once this print was on screen.
			if !self.gone {
				self.cards.insert(approval.id.to_string(), self.prints);
			}
		}
		Ok(())
	}

	/// Stops the running turn. False when none runs.
	fn stop(&self) -> bool {
		self.chat_id().is_some_and(|chat_id| abort_turn(&self.app, chat_id))
	}

	/// News of the open problem's test: a run began or ended, saves stopped running it, or the run
	/// in flight stopped. `in_turn`: the teacher is working.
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
				if in_turn || self.streamed || self.chat_id().is_some_and(|chat_id| is_turn_running(&self.app, chat_id)) {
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
			// The window stops showing it running; a terminal says nothing.
			TestRunEvent::Stopped => Ok(()),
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
}

/// The call an input's `message` may answer, and what it sent: a tool's result, or a new topic's
/// first answer. The record's items say which of them answered a question.
fn sent_answer(message: &Json) -> Option<(&str, &Json)> {
	let details = &message["details"];
	match message["toolCallId"].as_str() {
		Some(call_id) => Some((call_id, details)),
		None => Some((details["topicDoneCallId"].as_str()?, &details["answer"])),
	}
}

async fn blocking<T: Send + 'static>(label: &'static str, work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
	tasks::spawn_blocking(label, work).await.map_err(|err| format!("{label} stopped: {err}"))
}

mod space_pick;
mod typed;

#[cfg(test)]
mod tests;
