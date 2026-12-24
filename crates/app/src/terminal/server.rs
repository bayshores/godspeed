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

use gpui_kit::SharedString;
use gs_base::events::Event;
use gs_base::tasks;
use gs_core::messages::citations::cites_in_words;
use gs_core::session::problem_testing::TestRun;
use gs_json::Json;
use gs_services::app::teacher_name;
use gs_services::spaces::fitting_space;
use gs_services::turns::folder_chats::{CHAT_GONE, chats_to_go_on_with, folder_chat, space_holding};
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

use super::text::{approval_text, is_streamed, item_text, move_offer_text, opening_text, problem_text, question_text, settled_words, stream_step, unwatched_text};
use self::space_pick::open_and_closed;
use super::wire::{FromTerminal, PROMPT, print_line};
use crate::os::single_instance::ChatStream;
use crate::reading::cite::whole_marks;
use crate::records::lesson::{LessonLoad, PendingQuestion, read_lesson};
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
	terminal.say("godspeed\n").await?;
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
						if terminal.lost_its_chat().await? {
							// The line was for the deleted chat, and so was a stream not read to its end.
							(terminal, turn) = (terminal.without_its_chat(), None);
							terminal.say(&format!("{CHAT_GONE}\n")).await?;
							terminal.open(true).await?;
							continue;
						}
						terminal.typed(&text, shown).await?;
						if terminal.joins_turn {
							turn = terminal.join_turn().await?;
						}
						// The services told all a turned-away send did before it returned.
						if terminal.owes_prompt {
							for _ in 0..events.len() {
								let Ok(event) = events.try_recv() else { break };
								terminal.heard(event, &mut turn).await?;
							}
							terminal.give_owed_prompt().await?;
						}
					}
					// Ctrl-C stops the teacher, and leaves when the teacher is not working.
					Some(FromTerminal::Interrupt) if !terminal.stop() => return Ok(()),
					Some(FromTerminal::Interrupt | FromTerminal::Hello { .. }) | None => {}
				}
			}
			Some(event) = events.recv() => terminal.heard(event, &mut turn).await?,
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
	/// The end of a study plan printed last.
	plan_ended: Option<SharedString>,
	/// The permission cards printed here, each with how many prints had gone out once it had.
	cards: HashMap<String, u64>,
	/// How many prints went out to the terminal, which counts them as it shows them.
	prints: u64,
	/// The streaming message's words shown so far.
	streaming: String,
	/// The streaming message's words so far, with an end that may still change (`settled_words`).
	/// Empty once they are all shown.
	coming: String,
	/// The turn whose stream this terminal follows.
	following: Option<u64>,
	/// The turn whose stream was read to its end, so its words are on the terminal, until it settles.
	streamed: Option<u64>,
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
	/// A line was turned away and its prompt waits until this terminal heard what its send told.
	owes_prompt: bool,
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
		Terminal { app, out, folder, view: None, picking: Vec::new(), asking: false, offered: None, homing: None, space_id: None, going_on: Vec::new(), shown: 0, seen: HashSet::new(), plan_ended: None, cards: HashMap::new(), prints: 0, streaming: String::new(), coming: String::new(), following: None, streamed: None, awaiting_settle: false, joins_turn: false, line_ended: true, prompted: false, gone: false, held: None, owes_prompt: false, tests: None, held_run: None, unwatched: None, sent_meanwhile: Vec::new() }
	}

	/// This terminal as one that shows no chat yet: nothing kept for its deleted chat, such as a
	/// line to send again, goes into the next one. Its count of prints goes on.
	fn without_its_chat(self) -> Terminal {
		Terminal { prints: self.prints, ..Terminal::new(self.app, self.out, self.folder) }
	}

	/// Whether the window deleted the chat this terminal shows.
	async fn lost_its_chat(&self) -> Result<bool, String> {
		match self.chat_id() {
			Some(chat_id) => self.is_gone(chat_id.to_owned()).await,
			None => Ok(false),
		}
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
		let mut lines = vec![opening_text(&teacher, None, named)];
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
			if let Some(failure) = &load.failure {
				self.say_apart(&format!("{failure}\n\n")).await?;
			}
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
		let mut turn = self.attach(None).await;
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

	/// The stream of turn `turn`, or with None of the turn running now, from the turn's first word.
	/// None once that turn ended.
	async fn attach(&mut self, turn: Option<u64>) -> Option<UnboundedReceiver<TurnStreamEvent>> {
		let chat_id = self.chat_id()?;
		let (number, handle) = attach_turn(&self.app, chat_id, turn).await?;
		// A turn found running that ended since is read from the record: it may have been told as
		// settled before this terminal listened, and a stream's end waits for that word. A turn
		// named by its start settles here after it, so its stream is read to its end then.
		if turn.is_none() && !is_turn_running(&self.app, chat_id) {
			return None;
		}
		self.following = Some(number);
		self.streaming.clear();
		self.coming.clear();
		Some(handle.subscribe())
	}

	/// One event from the turn's stream. True at the stream's end.
	async fn on_stream_event(&mut self, event: Option<TurnStreamEvent>) -> Result<bool, String> {
		match event {
			Some(TurnStreamEvent::MessageUpdate(full)) => self.stream(&full, false).await?,
			Some(TurnStreamEvent::TextEnd) => {}
			Some(TurnStreamEvent::MessageEnd(full)) => self.stream(&full, true).await?,
			Some(TurnStreamEvent::ToolStart(_)) => self.stream("", true).await?,
			Some(TurnStreamEvent::ToolEnd { .. }) => {}
			// The failure is read with the record once the turn has settled.
			Some(TurnStreamEvent::Error(_)) => {}
			Some(TurnStreamEvent::Done) | None => {
				// A turn stopped in the middle of a message still ends that message's paragraph.
				self.stream("", true).await?;
				self.streamed = self.following.take();
				return Ok(true);
			}
		}
		Ok(false)
	}

	/// Prints what the streaming message gained, and ends its paragraph with the message. An end
	/// that may still change waits for the words after it: what is printed cannot be taken back.
	async fn stream(&mut self, full: &str, ended: bool) -> Result<(), String> {
		if !full.is_empty() {
			// The message's last line breaks wait too, so its words never end a line.
			let whole = if ended { full } else { whole_marks(full) };
			self.coming = cites_in_words(whole).trim_end().to_owned();
		}
		if ended {
			self.say_coming().await?;
		} else {
			let settled = settled_words(&self.coming).to_owned();
			if !self.streaming.starts_with(&settled) {
				self.say_streamed(&settled).await?;
			}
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

	/// Prints the words of the streaming message that still waited.
	async fn say_coming(&mut self) -> Result<(), String> {
		let words = std::mem::take(&mut self.coming);
		if words.is_empty() { Ok(()) } else { self.say_streamed(&words).await }
	}

	/// Prints `text` on its own line, below the words the teacher wrote before it ("Let me look:").
	async fn say_below_coming(&mut self, text: &str) -> Result<(), String> {
		self.say_coming().await?;
		self.say_apart(text).await
	}

	/// Prints what the streaming message, now `words`, gained.
	async fn say_streamed(&mut self, words: &str) -> Result<(), String> {
		let step = stream_step(&self.streaming, words);
		match self.streaming.is_empty() {
			true => self.say_apart(&step).await?,
			false => self.say(&step).await?,
		}
		words.clone_into(&mut self.streaming);
		Ok(())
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
		for item in items.iter().skip(self.shown).filter(|item| !(streamed && is_streamed(item))) {
			let Some(text) = item_text(item) else { continue };
			self.say_apart(&format!("{text}\n\n")).await?;
			if let RecordItem::PlanEnded { id, .. } = item {
				self.plan_ended = Some(id.clone());
			}
		}
		self.shown = items.len();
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
			&& self.seen.insert(question_key(question))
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
				self.say_below_coming(&format!("  {text}\n")).await?;
			}
		}
		if let Some(approval) = work.approvals.iter().find_map(parse_approval)
			&& !self.cards.contains_key(approval.id.as_ref())
		{
			self.say_below_coming(&format!("{}\n{PROMPT}", approval_text(&approval))).await?;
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
}

/// What a printed question is remembered as.
fn question_key(question: &PendingQuestion) -> String {
	format!("question {}", question.tool_call_id)
}

async fn blocking<T: Send + 'static>(label: &'static str, work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
	tasks::spawn_blocking(label, work).await.map_err(|err| format!("{label} stopped: {err}"))
}

mod heard;
mod space_pick;
mod typed;

#[cfg(test)]
mod tests;
