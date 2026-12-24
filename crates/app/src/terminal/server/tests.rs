//! A terminal's chat end to end: the wire's lines in, printed text out, against the services on a
//! scratch folder with a stand-in agent.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::UnixStream as StdStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gs_base::events::EventKind;
use gs_core::messages::attachments::ChatAttachment;
use gs_core::messages::input_events::ChatInput;
use gs_core::session::problem_testing::{TestEnd, TestRunEvent};
use gs_core::session::turn_cause::TurnCause;
use gs_json::json;
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_shell_rpc::ToShell;
use gs_services::app::agent_health::{check_health, health_view};
use gs_services::app::agents::use_runtime;
use gs_services::turns::folder_chats::create_folder_chat;
use gs_services::turns::learner_sent::SentFrom;
use gs_services::turns::active_turns::{SettledTurn, begin_turn, turns_begun};
use gs_services::turns::answer_approval;
use gs_services::turns::chats::{end_chat_plan, resume_chat_plan, undo_end_chat_plan};

use super::*;
use crate::derive::lesson::Verdict;
use crate::records::feed::tests::{RUNTIME, Scratch, scratch_app, scratch_app_with_window};
use crate::records::lesson_items::RecordItem;
use crate::records::lesson_panels::dismiss_problem_now;
use crate::records::lesson_questions::build_choice_answer;
use crate::records::send::send_input;
use crate::terminal::text::{TRY_AGAIN, Typed, typed_under};
use super::typed::{GivenAnswer, HeldLine, code_file};
use crate::terminal::wire::printed;

/// A scratch app whose chats run on a stand-in agent, with a folder of the learner's code.
struct Desk {
	app: Arc<gs_services::App>,
	agent: FakeAgent,
	code: PathBuf,
	// Last, so the folder goes after everything that writes to it.
	_scratch: Scratch,
}

impl Desk {
	/// A desk whose space "Code" links the code folder, so a new chat there takes it without asking.
	fn new(label: &str) -> Desk {
		let desk = Desk::bare(label);
		let space_id = desk.app.stores.spaces.create_space(&json!({ "name": "Code" })).unwrap()["id"].str_or_empty().to_owned();
		desk.app.stores.spaces.update_space(&space_id, &json!({ "linkedFolder": desk.code.to_string_lossy() })).unwrap();
		desk
	}

	/// A desk with no space.
	fn bare(label: &str) -> Desk {
		let (scratch, app) = scratch_app();
		Desk::on(label, scratch, app)
	}

	/// A desk whose app has a window: the receiver gets what the services send it.
	fn with_window(label: &str) -> (Desk, UnboundedReceiver<ToShell>) {
		let (scratch, app, shell) = scratch_app_with_window();
		(Desk::on(label, scratch, app), shell)
	}

	fn on(label: &str, scratch: Scratch, app: Arc<gs_services::App>) -> Desk {
		let agent = FakeAgent::default();
		use_runtime(&app, agent.runtime());
		let code = app.paths.home.join(label);
		std::fs::create_dir_all(&code).unwrap();
		Desk { app, agent, code: code.canonicalize().unwrap(), _scratch: scratch }
	}

	/// The space that links the code folder.
	fn space(&self) -> String {
		space_holding(&self.app, &self.code.to_string_lossy()).expect("a space links the code folder")["id"].str_or_empty().to_owned()
	}

	/// A terminal opened in the code folder.
	fn terminal(&self) -> Screen {
		self.opened(false)
	}

	/// A terminal opened in the code folder, for the folder's chat or a `new` one.
	fn opened(&self, new: bool) -> Screen {
		let (mine, apps) = StdStream::pair().unwrap();
		serve(self.app.clone(), apps);
		mine.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
		let mut screen = Screen { to_app: mine.try_clone().unwrap(), from_app: BufReader::new(mine), shown: 0 };
		screen.send(&FromTerminal::Hello { folder: self.code.to_string_lossy().into_owned(), new });
		screen
	}
}

/// The terminal's side of the wire.
struct Screen {
	to_app: StdStream,
	from_app: BufReader<StdStream>,
	/// How many of the app's prints it read, which each typed line says, as the command's do.
	shown: u64,
}

impl Screen {
	fn send(&mut self, message: &FromTerminal) {
		self.to_app.write_all(message.to_line().as_bytes()).unwrap();
	}

	fn type_line(&mut self, text: &str) {
		self.send(&FromTerminal::Line { text: text.to_owned(), shown: self.shown });
	}

	/// Everything printed from now until the printed text ends with `end`.
	fn read_to(&mut self, end: &str) -> String {
		let mut shown = String::new();
		while !shown.ends_with(end) {
			let mut line = String::new();
			match self.from_app.read_line(&mut line) {
				Ok(read) if read > 0 => {
					if let Some(text) = printed(line.trim_end()) {
						shown.push_str(&text);
						self.shown += 1;
					}
				}
				other => panic!("the terminal stopped hearing ({other:?}) after {shown:?}, waiting for {end:?}"),
			}
		}
		shown
	}

	/// True once the app closed the terminal's connection.
	fn closed(&mut self) -> bool {
		let mut line = String::new();
		matches!(self.from_app.read_line(&mut line), Ok(0))
	}
}

fn says(words: &str) -> FakeStep {
	FakeStep::Text(words.to_owned())
}

#[test]
fn a_new_folder_begins_a_chat_in_a_space_and_the_same_folder_goes_on_with_it() {
	let desk = Desk::bare("cse29");
	let space_id = desk.app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
	let teacher = teacher_name(&desk.app);

	let mut screen = desk.terminal();
	assert_eq!(screen.read_to(PROMPT), format!("godspeed\nA new chat with {teacher} in this folder.\nWhich space is it for?\n  1. CSE 29\n  2. A new space\n> "));
	screen.type_line("7");
	assert_eq!(screen.read_to(PROMPT), "Type a number from 1 to 2.\n> ", "a number not listed picked a space");
	screen.type_line("1");
	assert_eq!(screen.read_to(PROMPT), "What do you want to work on?\n> ");

	desk.agent.push(vec![says("A pointer holds an address.")]);
	screen.type_line("Pointers in C");
	assert_eq!(screen.read_to(PROMPT), "A pointer holds an address.\n\n> ", "the turn's words print once");
	let folder = desk.code.to_string_lossy().into_owned();
	let chat = folder_chat(&desk.app, &folder).expect("the folder has its chat");
	assert_eq!([&chat["title"], &chat["spaceId"], &chat["folder"]], [&json!("Pointers in C"), &json!(space_id), &json!(folder)]);

	// A second terminal in the folder shows where the chat stands, and hears a turn begun elsewhere.
	let mut second = desk.terminal();
	assert_eq!(second.read_to(PROMPT), format!("godspeed\nBack in \"Pointers in C\" with {teacher}, in CSE 29.\n{HOW_TO_BEGIN_ANOTHER}\n\nA pointer holds an address.\n\n> "));
	second.type_line("/open");
	assert_eq!(second.read_to(PROMPT), "Open godspeed to see it.\n> ", "a run with no window says where to look");
	desk.agent.push(vec![says("It can also be null.")]);
	screen.type_line("And?");
	assert_eq!(screen.read_to(PROMPT), "It can also be null.\n\n> ");
	assert_eq!(second.read_to(PROMPT), "\nYou, in another terminal: And?\n\nIt can also be null.\n\n> ", "apart from the prompt it stood at");
}

/// With no space at all there is nothing to pick: a new chat asks its topic at once, and its first
/// words make a new space with it, which nobody has named.
#[test]
fn a_new_chat_with_no_space_anywhere_begins_in_a_new_one_with_no_question() {
	let desk = Desk::bare("first");
	let teacher = teacher_name(&desk.app);
	let mut screen = desk.terminal();
	assert_eq!(screen.read_to(PROMPT), format!("godspeed\nA new chat with {teacher} in this folder.\n{ASK_TOPIC}\n> "), "a chat with no space to pick asked for one");
	assert!(desk.app.stores.spaces.list_spaces().is_empty(), "a chat not begun yet made a space");
	desk.agent.push(vec![says("A set holds each thing once.")]);
	screen.type_line("Sets");
	assert_eq!(screen.read_to(PROMPT), "A set holds each thing once.\n\n> ");
	let spaces = desk.app.stores.spaces.list_space_records();
	assert_eq!(spaces.iter().map(|space| (space["name"].str_or_empty().to_owned(), space["unnamed"].as_bool())).collect::<Vec<_>>(), [("New space".to_owned(), Some(true))]);
	let chat = folder_chat(&desk.app, &desk.code.to_string_lossy()).expect("the folder has its chat");
	assert_eq!(chat["spaceId"], spaces[0]["id"], "the chat did not begin in the space made with it");
	let saved = desk.app.stores.chats.get_chat(chat["id"].str_or_empty()).unwrap();
	assert!(gs_json::stringify(&saved["messages"]).contains("nobody has named it"), "the chat's space card does not ask the teacher for a name");
}

/// The question's last number is a new space: the chat asks its topic, and the space is made with
/// the chat at its first words.
#[test]
fn the_last_number_begins_the_chat_in_a_new_space() {
	let desk = Desk::bare("another");
	let old = desk.app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	screen.type_line("2");
	assert_eq!(screen.read_to(PROMPT), format!("{ASK_TOPIC}\n> "));
	assert_eq!(desk.app.stores.spaces.list_spaces().len(), 1, "the pick made a space before the chat began");
	desk.agent.push(vec![says("A set holds each thing once.")]);
	screen.type_line("Sets");
	assert_eq!(screen.read_to(PROMPT), "A set holds each thing once.\n\n> ");
	let chat = folder_chat(&desk.app, &desk.code.to_string_lossy()).expect("the folder has its chat");
	let made = desk.app.stores.spaces.get_space(chat["spaceId"].str_or_empty()).expect("the chat's space is there");
	assert!(made["id"].as_str() != Some(&old) && made["unnamed"].as_bool() == Some(true), "the chat did not begin in a new space: {made:?}");
}

/// A folder's chat from before every chat had a space asks which space it is for when it is
/// opened again, and moves there before any turn. Until the learner picks, nothing is rewritten.
#[test]
fn an_old_folder_chat_in_no_space_moves_to_the_picked_space_before_any_turn() {
	let desk = Desk::bare("old");
	let teacher = teacher_name(&desk.app);
	let folder = desk.code.to_string_lossy().into_owned();
	let chat_id = desk.app.stores.chats.create_folder_chat("Swap", "chat", None, &folder, Vec::new()).unwrap()["id"].str_or_empty().to_owned();
	let before = desk.app.stores.chats.get_chat(&chat_id).unwrap();
	let space_id = desk.app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();

	let mut screen = desk.terminal();
	assert_eq!(screen.read_to(PROMPT), format!("godspeed\nBack in \"Swap\" with {teacher}.\nWhich space is it for?\n  1. CSE 29\n  2. A new space\n> "), "the chat in no space did not ask for a space");
	assert_eq!(desk.app.stores.chats.get_chat(&chat_id).unwrap(), before, "the chat changed before a space was picked");
	screen.type_line("Help");
	assert_eq!(screen.read_to(PROMPT), "Type a number from 1 to 2.\n> ", "words went to a chat in no space");
	screen.type_line("1");
	assert_eq!(screen.read_to(PROMPT), format!("Back in \"Swap\" with {teacher}, in CSE 29.\n{HOW_TO_BEGIN_ANOTHER}\n\n> "));
	assert_eq!(desk.app.stores.chats.get_chat(&chat_id).unwrap()["spaceId"], json!(space_id), "the chat did not move to the picked space");
	desk.agent.push(vec![says("Swap through a pointer.")]);
	screen.type_line("How do I swap two ints?");
	assert_eq!(screen.read_to(PROMPT), "Swap through a pointer.\n\n> ");

	// With no space at all there is nothing to pick: it moves to a new space as it opens.
	let desk = Desk::bare("older");
	let folder = desk.code.to_string_lossy().into_owned();
	let chat_id = desk.app.stores.chats.create_folder_chat("Loops", "chat", None, &folder, Vec::new()).unwrap()["id"].str_or_empty().to_owned();
	let mut screen = desk.terminal();
	assert_eq!(screen.read_to(PROMPT), format!("godspeed\nBack in \"Loops\" with {teacher}, in New space.\n{HOW_TO_BEGIN_ANOTHER}\n\n> "));
	let made = desk.app.stores.spaces.list_spaces()[0]["id"].clone();
	assert_eq!(desk.app.stores.chats.get_chat(&chat_id).unwrap()["spaceId"], made);
}

/// A chat whose new space the teacher said fits another is offered the move once, as the window's
/// card offers it, and `/move` takes it: the chat goes there and the emptied new space goes.
#[test]
fn a_chat_that_fits_another_space_is_offered_the_move_once_and_move_takes_it() {
	let desk = Desk::bare("fits");
	let open = desk.app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	screen.type_line("2");
	screen.read_to(PROMPT);
	screen.type_line("/move");
	assert_eq!(screen.read_to(PROMPT), "The chat begins with your first message.\n> ");
	desk.agent.push(vec![says("A loop repeats.")]);
	screen.type_line("Loops");
	assert_eq!(screen.read_to(PROMPT), "A loop repeats.\n\n> ");
	let folder = desk.code.to_string_lossy().into_owned();
	let chat = folder_chat(&desk.app, &folder).expect("the folder has its chat");
	let (chat_id, new_space) = (chat["id"].str_or_empty().to_owned(), chat["spaceId"].str_or_empty().to_owned());
	screen.type_line("/move");
	assert_eq!(screen.read_to(PROMPT), "No space was offered for this chat.\n> ");

	// What the teacher's naming call saves.
	gs_services::spaces::update_space(&desk.app, &new_space, &json!({ "name": "Loops in C", "fits": open })).unwrap();
	desk.agent.push(vec![says("It ends when its test fails.")]);
	screen.type_line("When does it end?");
	assert_eq!(screen.read_to(PROMPT), "It ends when its test fails.\n\nThis fits your CSE 29 space. Type /move to move this chat there.\n> ");
	desk.agent.push(vec![says("Yes.")]);
	screen.type_line("Always?");
	assert_eq!(screen.read_to(PROMPT), "Yes.\n\n> ", "the offer was said twice");
	screen.type_line("/move");
	assert_eq!(screen.read_to(PROMPT), "This chat is in CSE 29 now.\n> ");
	assert_eq!(desk.app.stores.chats.get_chat(&chat_id).unwrap()["spaceId"], json!(open));
	assert!(desk.app.stores.spaces.get_space(&new_space).is_none(), "the emptied new space stayed");
}

/// An old chat with no space may take a new one while open spaces are listed, and when the window
/// deleted that chat before the pick, the new chat begins in a new space of its own, made with it.
#[test]
fn an_old_folder_chat_takes_a_new_space_and_one_deleted_meanwhile_leaves_none_behind() {
	let desk = Desk::bare("old-new");
	let teacher = teacher_name(&desk.app);
	let folder = desk.code.to_string_lossy().into_owned();
	let chat_id = desk.app.stores.chats.create_folder_chat("Swap", "study", None, &folder, Vec::new()).unwrap()["id"].str_or_empty().to_owned();
	let open = desk.app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	screen.type_line("2");
	assert_eq!(screen.read_to(PROMPT), format!("Back in \"Swap\" with {teacher}, in New space.\n{HOW_TO_BEGIN_ANOTHER}\n\n> "));
	let moved = desk.app.stores.chats.get_chat(&chat_id).unwrap();
	assert!(moved["spaceId"].as_str().is_some_and(|id| id != open), "the old chat did not move to a new space");

	let desk = Desk::bare("old-gone");
	let folder = desk.code.to_string_lossy().into_owned();
	let chat_id = desk.app.stores.chats.create_folder_chat("Swap", "study", None, &folder, Vec::new()).unwrap()["id"].str_or_empty().to_owned();
	desk.app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap();
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	assert_eq!(desk.app.stores.chats.delete_chat(&chat_id), Ok(true));
	screen.type_line("2");
	assert_eq!(screen.read_to(PROMPT), format!("That chat was deleted.\n{ASK_TOPIC}\n> "));
	assert_eq!(desk.app.stores.spaces.list_spaces().len(), 1, "a space was made for a chat that is gone");
	desk.agent.push(vec![says("A loop repeats.")]);
	screen.type_line("Loops");
	assert_eq!(screen.read_to(PROMPT), "A loop repeats.\n\n> ");
	let chat = folder_chat(&desk.app, &folder).expect("the folder has its new chat");
	assert_eq!(desk.app.stores.spaces.get_space(chat["spaceId"].str_or_empty()).expect("the new chat's space")["unnamed"].as_bool(), Some(true));
}

/// The window may close the space the learner picked, or delete the folder's old chat, while the
/// terminal waits: the learner reads why in a plain sentence, never a space id, and the question
/// goes on from what is there now.
#[test]
fn a_space_closed_or_a_chat_deleted_in_the_window_meanwhile_asks_again() {
	let desk = Desk::bare("gone-space");
	let teacher = teacher_name(&desk.app);
	let space_id = desk.app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
	let mut screen = desk.terminal();
	assert_eq!(screen.read_to(PROMPT), format!("godspeed\nA new chat with {teacher} in this folder.\nWhich space is it for?\n  1. CSE 29\n  2. A new space\n> "));
	screen.type_line("1");
	assert_eq!(screen.read_to(PROMPT), format!("{ASK_TOPIC}\n> "));
	desk.app.stores.spaces.update_space(&space_id, &json!({ "closed": true })).unwrap();
	screen.type_line("Loops");
	let asked = "That space was closed or deleted.\nEvery space is closed.\n  1. CSE 29\n  2. A new space\n> ";
	assert_eq!(screen.read_to(PROMPT), asked, "a refused space did not ask again");
	assert!(desk.app.stores.chats.list_chats().is_empty(), "a chat was made in a closed space");
	screen.type_line("1");
	assert_eq!(screen.read_to(PROMPT), format!("Reopened the space CSE 29.\n{ASK_TOPIC}\n> "));

	let desk = Desk::bare("gone-chat");
	let folder = desk.code.to_string_lossy().into_owned();
	let chat_id = desk.app.stores.chats.create_folder_chat("Swap", "chat", None, &folder, Vec::new()).unwrap()["id"].str_or_empty().to_owned();
	desk.app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap();
	let mut screen = desk.terminal();
	assert_eq!(screen.read_to(PROMPT), format!("godspeed\nBack in \"Swap\" with {teacher}.\nWhich space is it for?\n  1. CSE 29\n  2. A new space\n> "));
	assert_eq!(desk.app.stores.chats.delete_chat(&chat_id), Ok(true));
	screen.type_line("1");
	assert_eq!(screen.read_to(PROMPT), format!("That chat was deleted.\n{ASK_TOPIC}\n> "), "the deleted chat's question went on");
	desk.agent.push(vec![says("A loop repeats.")]);
	screen.type_line("Loops");
	assert_eq!(screen.read_to(PROMPT), "A loop repeats.\n\n> ", "the new chat did not begin in the space picked");
}

/// The window may delete the chat a terminal shows. The next line, and an empty Enter that would
/// send a kept one again, says so once and begins a new chat's questions, with nothing kept.
#[test]
fn a_line_to_a_chat_deleted_in_the_window_says_so_and_a_new_chat_begins() {
	let desk = Desk::new("deleted");
	let teacher = teacher_name(&desk.app);
	let folder = desk.code.to_string_lossy().into_owned();
	let deleted = format!("That chat was deleted.\nA new chat with {teacher}, in Code.\n{ASK_TOPIC}\n> ");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	desk.agent.push(vec![says("Where do we start?")]);
	screen.type_line("Teach me C");
	screen.read_to(PROMPT);
	let first = folder_chat(&desk.app, &folder).unwrap()["id"].str_or_empty().to_owned();

	// Signed out, a line waits for an empty Enter, and its chat goes meanwhile.
	teacher_on(&desk, desk.agent.signed_out_runtime());
	screen.type_line("What is a pointer?");
	screen.read_to(PROMPT);
	teacher_on(&desk, desk.agent.runtime());
	assert_eq!(desk.app.stores.chats.delete_chat(&first), Ok(true));
	screen.type_line("");
	assert_eq!(screen.read_to(PROMPT), deleted, "a deleted chat's line was offered again");
	screen.type_line("");
	assert_eq!(screen.read_to(PROMPT), "> ", "the deleted chat's line was kept");

	desk.agent.push(vec![says("A loop repeats.")]);
	screen.type_line("Loops");
	assert_eq!(screen.read_to(PROMPT), "A loop repeats.\n\n> ");
	let second = folder_chat(&desk.app, &folder).expect("the folder has its new chat")["id"].str_or_empty().to_owned();
	assert_ne!(second, first);
	assert_eq!(desk.app.stores.chats.delete_chat(&second), Ok(true));
	screen.type_line("When does it end?");
	assert_eq!(screen.read_to(PROMPT), deleted, "a line to a deleted chat did not say so");
}

/// A space named `name`, closed.
fn closed_space(app: &gs_services::App, name: &str) -> String {
	let space_id = app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].str_or_empty().to_owned();
	app.stores.spaces.update_space(&space_id, &json!({ "closed": true })).unwrap();
	space_id
}

fn is_closed(app: &gs_services::App, space_id: &str) -> bool {
	app.stores.spaces.get_space(space_id).unwrap()["closed"] == json!(true)
}

/// With every space closed, the terminal lists them as the Menu does, newest first: a listed
/// number reopens that space and the chat begins there, and the number after them is a new space.
#[test]
fn with_every_space_closed_a_number_reopens_that_space_and_the_last_one_is_a_new_space() {
	let desk = Desk::bare("closed");
	let teacher = teacher_name(&desk.app);
	let [algebra, physics] = ["Algebra", "Physics"].map(|name| closed_space(&desk.app, name));
	// Two spaces closed in the same millisecond tie on updatedAt and sort by random id.
	for (id, at) in [(&algebra, "2026-01-01T00:00:00.000Z"), (&physics, "2026-01-02T00:00:00.000Z")] {
		desk.app.stores.spaces.rewrite_space(id, |space| {
			let mut space = space.clone();
			space.try_set("updatedAt", at).unwrap();
			space
		}).unwrap();
	}
	let mut screen = desk.terminal();
	assert_eq!(screen.read_to(PROMPT), format!("godspeed\nA new chat with {teacher} in this folder.\nEvery space is closed.\n  1. Physics\n  2. Algebra\n  3. A new space\n> "));
	screen.type_line("Calculus");
	assert_eq!(screen.read_to(PROMPT), "Type a number from 1 to 3.\n> ", "words were taken as an answer");
	screen.type_line("2");
	assert_eq!(screen.read_to(PROMPT), format!("Reopened the space Algebra.\n{ASK_TOPIC}\n> "));
	assert!(!is_closed(&desk.app, &algebra) && is_closed(&desk.app, &physics), "the picked space did not reopen alone");
	assert_eq!(desk.app.stores.spaces.list_spaces().len(), 2, "a number made a space");
	desk.agent.push(vec![says("Do the same thing to both sides.")]);
	screen.type_line("Linear equations");
	assert_eq!(screen.read_to(PROMPT), "Do the same thing to both sides.\n\n> ");
	assert_eq!(folder_chat(&desk.app, &desk.code.to_string_lossy()).expect("the folder has its chat")["spaceId"], json!(algebra));

	// A folder's chat from before every chat had a space moves to the space it reopens.
	let desk = Desk::bare("closed-old");
	let folder = desk.code.to_string_lossy().into_owned();
	let chat_id = desk.app.stores.chats.create_folder_chat("Loops", "chat", None, &folder, Vec::new()).unwrap()["id"].str_or_empty().to_owned();
	let old = closed_space(&desk.app, "CSE 30");
	let mut screen = desk.terminal();
	assert_eq!(screen.read_to(PROMPT), format!("godspeed\nBack in \"Loops\" with {teacher}.\nEvery space is closed.\n  1. CSE 30\n  2. A new space\n> "));
	screen.type_line("1");
	assert_eq!(screen.read_to(PROMPT), format!("Reopened the space CSE 30.\nBack in \"Loops\" with {teacher}, in CSE 30.\n{HOW_TO_BEGIN_ANOTHER}\n\n> "));
	assert_eq!(desk.app.stores.chats.get_chat(&chat_id).unwrap()["spaceId"], json!(old));

	// The last number is a new space for the old chat, and the closed ones stay closed.
	let desk = Desk::bare("closed-new");
	let folder = desk.code.to_string_lossy().into_owned();
	let chat_id = desk.app.stores.chats.create_folder_chat("Loops", "study", None, &folder, Vec::new()).unwrap()["id"].str_or_empty().to_owned();
	let old = closed_space(&desk.app, "CSE 30");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	screen.type_line("2");
	assert_eq!(screen.read_to(PROMPT), format!("Back in \"Loops\" with {teacher}, in New space.\n{HOW_TO_BEGIN_ANOTHER}\n\n> "));
	assert!(is_closed(&desk.app, &old), "a new space reopened a closed one");
	let moved = desk.app.stores.chats.get_chat(&chat_id).unwrap();
	assert!(moved["spaceId"].as_str().is_some_and(|id| id != old), "the old chat did not move to a new space");
	assert!(gs_json::stringify(&moved["messages"]).contains("nobody has named it"), "the moved chat's space card does not ask the teacher for a name");
}

/// Space `name` with one topic, whose Quick check question, answered long ago, is due again.
fn space_with_a_due_question(app: &gs_services::App, name: &str) -> String {
	let topics = json!({ "goal": "C", "topics": [{ "id": "pth_ptr", "name": "Pointers", "covers": "Addresses." }] });
	let space_id = app.stores.spaces.create_space(&json!({ "name": name, "path": topics })).unwrap()["id"].str_or_empty().to_owned();
	let earlier = app.stores.chats.create_chat("Pointers before", None, Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
	let check = json!({ "type": "check", "nodeId": "pth_ptr", "standalone": true, "question": "What does a pointer hold?", "options": [{ "label": "An address" }, { "label": "A copy" }], "correctAnswer": "An address" });
	let answered = json!({ "kind": "quiz", "correct": true, "answeredAt": "2020-01-01T12:00:00.000Z", "answers": [{ "index": 1, "label": "An address" }] });
	let messages = [
		json!({ "role": "assistant", "id": "m1", "timestamp": 1, "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": check }] }),
		json!({ "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "isError": false, "timestamp": 2, "details": answered }),
	];
	app.stores.chats.save_messages(&earlier, &messages).unwrap();
	space_id
}

#[test]
fn a_folder_inside_a_spaces_linked_folder_begins_its_chat_there_and_opens_it_in_the_window() {
	let (desk, mut shell) = Desk::with_window("pa3");
	let teacher = teacher_name(&desk.app);
	let space_id = space_with_a_due_question(&desk.app, "CSE 29");
	desk.app.stores.spaces.create_space(&json!({ "name": "Spanish" })).unwrap();
	let course = desk.code.parent().unwrap().to_string_lossy().into_owned();
	desk.app.stores.spaces.update_space(&space_id, &json!({ "linkedFolder": course })).unwrap();
	let due = "1 Quick check question is due in CSE 29.";

	let mut screen = desk.terminal();
	assert_eq!(screen.read_to(PROMPT), format!("godspeed\nA new chat with {teacher}, in CSE 29.\n{due}\n{ASK_TOPIC}\n> "), "no space is asked");
	desk.agent.push(vec![says("A pointer holds an address.")]);
	screen.type_line("Pointers in C");
	assert_eq!(screen.read_to(PROMPT), "A pointer holds an address.\n\n> ");
	let chat = folder_chat(&desk.app, &desk.code.to_string_lossy()).expect("the folder has its chat");
	assert_eq!(chat["spaceId"], json!(space_id));

	let mut again = desk.terminal();
	assert_eq!(again.read_to(PROMPT), format!("godspeed\nBack in \"Pointers in C\" with {teacher}, in CSE 29.\n{due}\n{HOW_TO_BEGIN_ANOTHER}\n\nA pointer holds an address.\n\n> "));
	again.type_line("/open");
	assert_eq!(again.read_to(PROMPT), "> ");
	let Ok(ToShell::ShowWindow { page, learner_asked: true }) = shell.try_recv() else { panic!("the window was not asked to come forward") };
	assert_eq!(page, format!("/chat/{}?space={space_id}", chat["id"].str_or_empty()));
}

#[test]
fn a_space_picked_for_a_new_chat_says_what_is_due_in_it() {
	let desk = Desk::bare("cse29");
	let teacher = teacher_name(&desk.app);
	space_with_a_due_question(&desk.app, "CSE 29");
	let mut screen = desk.terminal();
	assert_eq!(screen.read_to(PROMPT), format!("godspeed\nA new chat with {teacher} in this folder.\nWhich space is it for?\n  1. CSE 29\n  2. A new space\n> "));
	screen.type_line("1");
	assert_eq!(screen.read_to(PROMPT), format!("1 Quick check question is due in CSE 29.\n{ASK_TOPIC}\n> "));
}

#[test]
fn a_folder_with_no_chat_goes_on_with_a_chat_of_its_space_picked_by_number() {
	let desk = Desk::bare("cse29");
	let teacher = teacher_name(&desk.app);
	let space_id = desk.app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
	let chat = |title: &str, kind: &str| desk.app.stores.chats.create_chat(title, Some(kind), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
	let older = chat("Arrays", "study");
	let said = json!({ "role": "assistant", "id": "m1", "timestamp": 1, "content": [{ "type": "text", "text": "An array decays to a pointer." }] });
	desk.app.stores.chats.save_messages(&older, &[said]).unwrap();
	std::thread::sleep(Duration::from_millis(5));
	chat("Structs", "study");
	chat("Lesson on malloc", "teach");

	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	screen.type_line("1");
	assert_eq!(screen.read_to(PROMPT), format!("{ASK_TOPIC}\nOr go on with one:\n  1. Structs\n  2. Arrays\n> "), "lessons stay in the window");
	screen.type_line("2");
	assert_eq!(screen.read_to(PROMPT), format!("Back in \"Arrays\" with {teacher}, in CSE 29.\n{HOW_TO_BEGIN_ANOTHER}\n\nAn array decays to a pointer.\n\n> "));
	let folder = desk.code.to_string_lossy().into_owned();
	assert_eq!(folder_chat(&desk.app, &folder).map(|chat| chat["id"].clone()), Some(json!(older)), "the folder goes on with it");
	desk.agent.push(vec![says("Index it like an array.")]);
	screen.type_line("And a pointer?");
	assert_eq!(screen.read_to(PROMPT), "Index it like an array.\n\n> ");
	assert_eq!(desk.terminal().read_to(PROMPT), format!("godspeed\nBack in \"Arrays\" with {teacher}, in CSE 29.\n{HOW_TO_BEGIN_ANOTHER}\n\nIndex it like an array.\n\n> "));
}

#[test]
fn a_number_that_is_not_on_the_list_of_chats_begins_no_chat() {
	let desk = Desk::bare("cse29-slip");
	let teacher = teacher_name(&desk.app);
	let space_id = desk.app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
	for title in ["Arrays", "Structs"] {
		desk.app.stores.chats.create_chat(title, Some("study"), Some(&space_id), None, &[]).unwrap();
		std::thread::sleep(Duration::from_millis(5));
	}
	let folder = desk.code.to_string_lossy().into_owned();

	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	screen.type_line("1.");
	assert_eq!(screen.read_to(PROMPT), format!("{ASK_TOPIC}\nOr go on with one:\n  1. Structs\n  2. Arrays\n> "), "a space is picked as the list writes its number");
	screen.type_line("7");
	assert_eq!(screen.read_to(PROMPT), "Type a number of the list, or what you want to work on.\n> ");
	assert!(folder_chat(&desk.app, &folder).is_none(), "no chat begins");
	assert!(!desk.agent.sent().iter().any(|message| message["type"].as_str() == Some("send")), "the teacher hears nothing");
	screen.type_line("1.");
	assert!(screen.read_to(PROMPT).starts_with(&format!("Back in \"Structs\" with {teacher}, in CSE 29.")));
}

/// For a second, no answer to a card reaches the stand-in agent, and the card still waits.
fn never_answered(desk: &Desk, chat_id: &str) {
	for _ in 0..200 {
		assert!(!desk.agent.sent().iter().any(|message| message["type"].as_str() == Some("approval")), "a card was answered");
		std::thread::sleep(Duration::from_millis(5));
	}
	assert_eq!(live_turn_work(&desk.app, chat_id).approvals.len(), 1, "the card still waits");
}

/// Waits until a permission card waits in chat `chat_id`.
fn card_waits(desk: &Desk, chat_id: &str) {
	for _ in 0..2000 {
		if !live_turn_work(&desk.app, chat_id).approvals.is_empty() {
			return;
		}
		std::thread::sleep(Duration::from_millis(5));
	}
	panic!("no card came");
}

#[test]
fn a_chat_gone_on_with_while_its_turn_waits_on_a_card_shows_that_card_before_a_y_answers_it() {
	let desk = Desk::bare("cse29");
	let teacher = teacher_name(&desk.app);
	let space_id = desk.app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
	let chat_id = desk.app.stores.chats.create_chat("Swap", Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
	desk.agent.push(vec![says("Let me compile it."), FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "gcc swap.c" }) }, says("It compiles.")]);
	let window = ChatInput::Text { text: "Check my swap".to_owned(), attachments: None, about: None };
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window, SentFrom::Window)).is_ok());
	card_waits(&desk, &chat_id);

	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	screen.type_line("1");
	assert_eq!(screen.read_to(PROMPT), format!("{ASK_TOPIC}\nOr go on with one:\n  1. Swap\n> "));
	// The y comes right after the pick, typed before the terminal showed anything of the chat: it
	// answers nothing.
	screen.type_line("1");
	screen.type_line("y");
	let shown = screen.read_to(PROMPT);
	let card = format!("{teacher} wants to run this command.\n  gcc swap.c\nAllow it? Type y or n.\n> ");
	assert!(shown.ends_with(&card), "the card shows: {shown:?}");
	assert!(shown.starts_with("Back in \"Swap\""), "{shown:?}");
	assert_eq!(shown.matches("Let me compile it.").count(), 1, "what the turn said so far comes once: {shown:?}");
	never_answered(&desk, &chat_id);
	screen.type_line("y");
	let after = screen.read_to(PROMPT);
	assert!(after.ends_with("It compiles.\n\n> "), "{after:?}");
}

#[test]
fn a_chat_asked_for_as_new_begins_beside_the_folders_chat_and_the_folder_goes_on_with_the_one_last_worked_in() {
	let desk = Desk::new("cse29");
	let teacher = teacher_name(&desk.app);
	// A chat's last change is kept to the millisecond.
	let later = || std::thread::sleep(Duration::from_millis(5));
	let back_in = |title: &str| format!("godspeed\nBack in \"{title}\" with {teacher}, in Code.\n{HOW_TO_BEGIN_ANOTHER}\n\n");

	let mut first = desk.terminal();
	first.read_to(PROMPT);
	desk.agent.push(vec![says("A pointer holds an address.")]);
	first.type_line("Pointers in C");
	first.read_to(PROMPT);

	later();
	let mut new = desk.opened(true);
	assert_eq!(new.read_to(PROMPT), format!("godspeed\nA new chat with {teacher}, in Code.\n{ASK_TOPIC}\n> "), "the folder's chat is not opened");
	new.type_line("/open");
	assert_eq!(new.read_to(PROMPT), "The chat begins with your first message.\n> ");
	desk.agent.push(vec![says("A struct groups values.")]);
	new.type_line("Structs");
	assert_eq!(new.read_to(PROMPT), "A struct groups values.\n\n> ");
	let folder = desk.code.to_string_lossy().into_owned();
	let in_folder: Vec<String> = desk.app.stores.chats.list_chats().iter().filter(|chat| chat["folder"].as_str() == Some(&folder)).map(|chat| chat["title"].str_or_empty().to_owned()).collect();
	assert_eq!(in_folder, ["Structs", "Pointers in C"], "both chats stay");
	assert_eq!(desk.terminal().read_to(PROMPT), format!("{}A struct groups values.\n\n> ", back_in("Structs")));

	// Work in the earlier chat makes it the folder's chat again.
	later();
	desk.agent.push(vec![says("It can also be null.")]);
	first.type_line("And?");
	first.read_to(PROMPT);
	assert_eq!(desk.terminal().read_to(PROMPT), format!("{}It can also be null.\n\n> ", back_in("Pointers in C")));
}

#[test]
fn a_message_sent_in_the_window_prints_before_its_reply_and_the_terminals_own_never_does() {
	let desk = Desk::new("window");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	desk.agent.push(vec![says("Where do we start?")]);
	screen.type_line("Teach me C");
	assert_eq!(screen.read_to(PROMPT), "Where do we start?\n\n> ", "its own words are not printed back");

	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();
	let asked = "What is a pointer, and why does C need them when other languages hide every address from you?";
	desk.agent.push(vec![says("A pointer holds an address.")]);
	let window = ChatInput::Text { text: asked.to_owned(), attachments: None, about: None };
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window, SentFrom::Window)).is_ok());
	assert_eq!(screen.read_to(PROMPT), format!("\nYou, in godspeed: {asked}\n\nA pointer holds an address.\n\n> "));

	// The same words typed here later are this terminal's own.
	desk.agent.push(vec![says("Again: an address.")]);
	screen.type_line(asked);
	assert_eq!(screen.read_to(PROMPT), "Again: an address.\n\n> ");
}

#[test]
fn a_window_message_that_repeats_a_terminal_line_or_brings_a_picture_still_prints() {
	let desk = Desk::new("repeat");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	desk.agent.push(vec![says("Shall we start with pointers?")]);
	screen.type_line("yes");
	assert_eq!(screen.read_to(PROMPT), "Shall we start with pointers?\n\n> ");
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();
	let window = |words: &str, attachments| ChatInput::Text { text: words.to_owned(), attachments, about: None };

	// A short word this terminal typed before, sent in the window, is the window's, each time.
	for reply in ["Pointers it is.", "Still pointers."] {
		desk.agent.push(vec![says(reply)]);
		assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window("yes", None), SentFrom::Window)).is_ok());
		assert_eq!(screen.read_to(PROMPT), format!("\nYou, in godspeed: yes\n\n{reply}\n\n> "));
	}

	// Words this terminal typed, sent in the window with a picture, are the window's.
	desk.agent.push(vec![says("Go on.")]);
	screen.type_line("ok");
	assert_eq!(screen.read_to(PROMPT), "Go on.\n\n> ");
	let dot = ChatAttachment { name: "dot.png".to_owned(), mime_type: "image/png".to_owned(), data: ONE_PIXEL_PNG.to_owned() };
	desk.agent.push(vec![says("A dot.")]);
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window("ok", Some(vec![dot])), SentFrom::Window)).is_ok());
	assert_eq!(screen.read_to(PROMPT), "\nYou, in godspeed: ok\nSent with a picture.\n\nA dot.\n\n> ");
}

#[test]
fn two_terminals_on_one_chat_each_print_the_others_message_once_and_never_their_own() {
	let desk = Desk::new("pair");
	let mut first = desk.terminal();
	first.read_to(PROMPT);
	desk.agent.push(vec![says("Where do we start?")]);
	first.type_line("Teach me C");
	first.read_to(PROMPT);
	let mut second = desk.terminal();
	second.read_to(PROMPT);

	desk.agent.push(vec![says("An address.")]);
	first.type_line("What is a pointer?");
	assert_eq!(first.read_to(PROMPT), "An address.\n\n> ");
	assert_eq!(second.read_to(PROMPT), "\nYou, in another terminal: What is a pointer?\n\nAn address.\n\n> ");
	desk.agent.push(vec![says("A block of values.")]);
	second.type_line("What is an array?");
	assert_eq!(second.read_to(PROMPT), "A block of values.\n\n> ");
	assert_eq!(first.read_to(PROMPT), "\nYou, in another terminal: What is an array?\n\nA block of values.\n\n> ");
}

#[test]
fn a_line_that_steers_a_turn_which_ends_at_once_is_never_printed_back() {
	let desk = Desk::new("steer");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	desk.agent.push(vec![says("Let me think."), FakeStep::Silence]);
	screen.type_line("Teach me C");
	assert_eq!(screen.read_to("Let me think."), "Let me think.");

	// The line steers the turn (the terminal reads its lines in order), which the learner stops at
	// once.
	screen.type_line("And arrays?");
	screen.send(&FromTerminal::Interrupt);
	let stopped = screen.read_to(PROMPT);
	assert!(stopped.ends_with("Stopped\n\n> ") && !stopped.contains("And arrays?"), "{stopped:?}");

	// The steer rides the next turn, and still never prints here.
	desk.agent.push(vec![says("Arrays next.")]);
	screen.type_line("Go on");
	assert_eq!(screen.read_to(PROMPT), "Arrays next.\n\n> ");
}

#[test]
fn an_answer_given_in_the_window_prints_with_its_number_and_verdict_before_the_teachers_words() {
	let desk = Desk::new("answered");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	let quiz = json!({ "question": "2 + 2?", "options": [{ "label": "3", "value": "A" }, { "label": "4", "value": "B" }], "explanation": "Two and two make four.", "correctAnswer": "B" });
	desk.agent.push(vec![FakeStep::Tool { name: "quiz".to_owned(), args: quiz }]);
	screen.type_line("Quiz me");
	screen.read_to(PROMPT);
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();
	let question = read_lesson(&desk.app, &chat_id).record.unwrap().pending.unwrap();
	let wrong_at = 1 - question.right_indices()[0];
	let (answer, _) = build_choice_answer(&question, &[wrong_at], false, None, "", None);

	desk.agent.push(vec![says("Count again.")]);
	let window = ChatInput::Answer { tool_call_id: question.tool_call_id.to_string(), answer };
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window, SentFrom::Window)).is_ok());
	assert_eq!(screen.read_to(PROMPT), format!("\nYou answered in godspeed: {}. 3\nWrong. The answer: 4\n\nCount again.\n\n> ", wrong_at + 1));
}

/// A picture of one pixel, base64.
const ONE_PIXEL_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

/// The teacher now runs on `runtime`, checked as the window checks it.
fn teacher_on(desk: &Desk, runtime: gs_runtime::Runtime) {
	use_runtime(&desk.app, runtime);
	check_health(&desk.app);
	for _ in 0..1000 {
		if health_view(&desk.app)["checking"] == json!(false) {
			return;
		}
		std::thread::sleep(Duration::from_millis(5));
	}
	panic!("the teacher's check never ended");
}

#[test]
fn a_teacher_that_is_not_signed_in_is_said_as_the_ask_box_says_it_and_the_line_waits_for_enter() {
	let desk = Desk::new("signed-out");
	teacher_on(&desk, desk.agent.signed_out_runtime());
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	let not_ready = "Sign in to Claude Code to start.\nOpen godspeed to sign in.\nThen press Enter here to send it.\n> ";
	screen.type_line("Teach me C");
	assert_eq!(screen.read_to(PROMPT), not_ready);
	assert!(folder_chat(&desk.app, &desk.code.to_string_lossy()).is_none(), "no chat begins");
	screen.type_line("");
	assert_eq!(screen.read_to(PROMPT), not_ready, "the kept line still waits");
	screen.type_line("/open");
	assert_eq!(screen.read_to(PROMPT), "The chat begins with your first message.\n> ");
	assert!(desk.agent.sent().is_empty(), "nothing reached the teacher");

	teacher_on(&desk, desk.agent.runtime());
	desk.agent.push(vec![says("Where do we start?")]);
	screen.type_line("");
	assert_eq!(screen.read_to(PROMPT), "Where do we start?\n\n> ", "an empty Enter sends the kept line");
	let chat = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap();
	assert_eq!(chat["title"], json!("Teach me C"));

	// Signed out again: a new line takes the kept one's place.
	teacher_on(&desk, desk.agent.signed_out_runtime());
	screen.type_line("What is a pointer?");
	assert_eq!(screen.read_to(PROMPT), not_ready);
	screen.type_line("What is an array?");
	assert_eq!(screen.read_to(PROMPT), not_ready);
	teacher_on(&desk, desk.agent.runtime());
	desk.agent.push(vec![says("A block of values.")]);
	screen.type_line("");
	assert_eq!(screen.read_to(PROMPT), "A block of values.\n\n> ");
	let learner: Vec<String> = read_lesson(&desk.app, chat["id"].str_or_empty()).record.unwrap().items.iter().filter_map(|item| match item { RecordItem::Learner(words, _) => Some(words.to_string()), _ => None }).collect();
	assert_eq!(learner, ["Teach me C", "What is an array?"]);
}

/// A terminal on chat `chat_id` that the test drives by its own calls, and what it prints.
fn bare_terminal(desk: &Desk, chat_id: &str) -> (Terminal, Screen) {
	let (mine, apps) = StdStream::pair().unwrap();
	mine.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
	apps.set_nonblocking(true).unwrap();
	let _runtime = RUNTIME.enter();
	let (_, out) = tokio::net::UnixStream::from_std(apps).unwrap().into_split();
	let mut terminal = Terminal::new(desk.app.clone(), out, desk.code.to_string_lossy().into_owned());
	terminal.show_chat(chat_id);
	(terminal, Screen { to_app: mine.try_clone().unwrap(), from_app: BufReader::new(mine), shown: 0 })
}

/// A bare terminal that showed chat `chat_id` up to its prompt, as one that heard its last turn settle.
fn caught_up(desk: &Desk, chat_id: &str) -> (Terminal, Screen) {
	let (mut terminal, mut printed) = bare_terminal(desk, chat_id);
	let last = SettledTurn { turn: turns_begun(&desk.app, chat_id), messages: None, failure: None };
	RUNTIME.block_on(terminal.settled(&last)).unwrap();
	printed.read_to(PROMPT);
	(terminal, printed)
}

/// Waits until the agent was sent `words`.
fn agent_heard(desk: &Desk, words: &str) {
	for _ in 0..2000 {
		if gs_json::stringify(&Json::Arr(desk.agent.sent())).contains(words) {
			return;
		}
		std::thread::sleep(Duration::from_millis(5));
	}
	panic!("the agent never heard {words:?}");
}

#[test]
fn a_line_that_meets_a_turn_begun_since_it_was_read_steers_that_turn_or_waits_for_enter() {
	let desk = Desk::new("tie");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	let ask = json!({ "question": "Which first?", "options": [{ "label": "Pointers" }, { "label": "Structs" }] });
	desk.agent.push(vec![says("Two ways in."), FakeStep::Tool { name: "ask_user_question".to_owned(), args: ask }]);
	screen.type_line("Teach me C");
	screen.read_to(PROMPT);
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();
	let (mut terminal, mut printed) = bare_terminal(&desk, &chat_id);
	let from = terminal.view.as_ref().unwrap().sent_from();
	let text = |words: &str| ChatInput::Text { text: words.to_owned(), attachments: None, about: None };
	let not_sent = "Your message didn't go through.\nPress Enter here to send it again.\n> ";

	// A turn with no session to steer: the message goes once more, and when that is turned away
	// too, it waits for Enter.
	let turn = begin_turn(&desk.app, &chat_id, TurnCause::Message).expect("no turn runs");
	RUNTIME.block_on(terminal.send_message(&chat_id, from, text("Why pointers?"), "Why pointers?")).unwrap();
	RUNTIME.block_on(terminal.give_owed_prompt()).unwrap();
	assert_eq!(printed.read_to(PROMPT), not_sent);
	assert_eq!(terminal.held, Some(HeldLine::Message("Why pointers?".to_owned())));

	// An answer cannot steer a turn, and its question may change: it waits for Enter.
	let question = read_lesson(&desk.app, &chat_id).record.unwrap().pending.unwrap();
	let Typed::Answer(answer, verdict) = typed_under(&question, "1", |_| None) else { panic!("1 answers the question") };
	let given = GivenAnswer { question, answer, verdict, words: "1".to_owned() };
	RUNTIME.block_on(terminal.submit_answer(&chat_id, from, given.clone())).unwrap();
	RUNTIME.block_on(terminal.give_owed_prompt()).unwrap();
	assert_eq!(printed.read_to(PROMPT), not_sent);
	assert_eq!(terminal.held, Some(HeldLine::Answer(given.clone())));
	// An empty Enter while that turn still runs sends it as the answer again, never as a message.
	RUNTIME.block_on(terminal.typed("", terminal.prints)).unwrap();
	RUNTIME.block_on(terminal.give_owed_prompt()).unwrap();
	assert_eq!(printed.read_to(PROMPT), not_sent);
	assert_eq!(terminal.held, Some(HeldLine::Answer(given.clone())));
	drop(turn);
	desk.agent.push(vec![says("Pointers it is."), FakeStep::Silence]);
	RUNTIME.block_on(terminal.typed("", terminal.prints)).unwrap();
	agent_heard(&desk, "Pointers");
	assert_eq!(terminal.held, None, "an empty Enter sent it");
	// An answer whose question no longer waits is not sent.
	terminal.held = Some(HeldLine::Answer(given));
	RUNTIME.block_on(terminal.typed("", terminal.prints)).unwrap();
	assert_eq!(printed.read_to(PROMPT), "That question is no longer waiting.\n> ");

	// A turn the teacher is in: the message steers it, as a line typed while the teacher works,
	// and nothing is said.
	RUNTIME.block_on(async {
		terminal.send_message(&chat_id, from, text("And arrays?"), "And arrays?").await.unwrap();
		terminal.say("next\n").await.unwrap();
	});
	assert_eq!(printed.read_to("next\n"), "next\n");
	assert_eq!(terminal.held, None, "the turn took it");
	assert!(abort_turn(&desk.app, &chat_id));
}

#[test]
fn a_permission_card_takes_y_or_n_and_a_file_change_in_the_folder_is_not_asked() {
	let desk = Desk::new("cards");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);

	desk.agent.push(vec![FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "gcc swap.c" }) }, says("It compiles.")]);
	screen.type_line("Check my swap");
	let card = screen.read_to(PROMPT);
	assert!(card.ends_with(&format!("{} wants to run this command.\n  gcc swap.c\nAllow it? Type y or n.\n> ", teacher_name(&desk.app))), "{card:?}");
	screen.type_line("maybe");
	assert_eq!(screen.read_to(PROMPT), "Type y or n.\n> ");
	// A terminal opened while the card waits shows it too.
	let waiting = desk.terminal().read_to(PROMPT);
	assert!(waiting.ends_with("gcc swap.c\nAllow it? Type y or n.\n> "), "{waiting:?}");
	screen.type_line("y");
	let after = screen.read_to(PROMPT);
	assert!(after.ends_with("It compiles.\n\n> "), "{after:?}");

	// So does one opened after the teacher spoke in that turn: the card comes last, under the words.
	desk.agent.push(vec![says("Let me run it."), FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "./swap" }) }, says("It ran.")]);
	screen.type_line("Run it");
	screen.read_to(PROMPT);
	let mut late = desk.terminal();
	let waiting = late.read_to(PROMPT);
	assert!(waiting.ends_with(&format!("Let me run it.\n{} wants to run this command.\n  ./swap\nAllow it? Type y or n.\n> ", teacher_name(&desk.app))), "{waiting:?}");
	late.type_line("y");
	assert!(screen.read_to(PROMPT).ends_with("It ran.\n\n> "));

	let file = desk.code.join("swap.c").to_string_lossy().into_owned();
	desk.agent.push(vec![FakeStep::Approval { tool: "Write".to_owned(), input: json!({ "file_path": file, "content": "void swap();" }) }, says("Your starter file is swap.c.")]);
	screen.type_line("Give me a problem");
	let wrote = screen.read_to(PROMPT);
	assert!(!wrote.contains("Allow it?"), "{wrote:?}");
	assert!(wrote.ends_with("Your starter file is swap.c.\n\n> "), "{wrote:?}");
}

#[test]
fn a_y_typed_before_its_card_was_printed_prints_the_card_and_answers_nothing() {
	let desk = Desk::new("unseen-card");
	let teacher = teacher_name(&desk.app);
	let chat_id = create_folder_chat(&desk.app, "Swap", Some(&desk.space()), &desk.code.to_string_lossy()).unwrap().unwrap()["id"].str_or_empty().to_owned();
	desk.agent.push(vec![FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "gcc swap.c" }) }, says("It compiles.")]);
	let window = ChatInput::Text { text: "Check my swap".to_owned(), attachments: None, about: None };
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window, SentFrom::Window)).is_ok());
	card_waits(&desk, &chat_id);

	// The y reaches the terminal before the card's news does.
	let printed = RUNTIME.block_on(async {
		let (mine, apps) = UnixStream::pair().unwrap();
		let (_from_screen, write) = apps.into_split();
		let mut terminal = Terminal::new(desk.app.clone(), write, desk.code.to_string_lossy().into_owned());
		terminal.show_chat(&chat_id);
		terminal.typed("y", terminal.prints).await.unwrap();
		drop(terminal);
		mine
	});
	assert_eq!(all_printed(printed), format!("{teacher} wants to run this command.\n  gcc swap.c\nAllow it? Type y or n.\n> "));
	assert!(!desk.agent.sent().iter().any(|message| message["type"].as_str() == Some("approval")), "{:?}", desk.agent.sent());
	assert_eq!(live_turn_work(&desk.app, &chat_id).approvals.len(), 1, "the card still waits");
	assert!(abort_turn(&desk.app, &chat_id));
}

#[test]
fn a_y_under_a_card_answered_in_the_window_is_no_message() {
	let desk = Desk::new("answered-elsewhere");
	let chat_id = create_folder_chat(&desk.app, "Swap", Some(&desk.space()), &desk.code.to_string_lossy()).unwrap().unwrap()["id"].str_or_empty().to_owned();
	let card = || FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "gcc swap.c" }) };
	desk.agent.push(vec![card(), FakeStep::Silence]);
	let window = ChatInput::Text { text: "Check my swap".to_owned(), attachments: None, about: None };
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window, SentFrom::Window)).is_ok());
	card_waits(&desk, &chat_id);
	let (mut terminal, mut printed) = bare_terminal(&desk, &chat_id);
	RUNTIME.block_on(terminal.show_work()).unwrap();
	printed.read_to(PROMPT);
	let waiting = live_turn_work(&desk.app, &chat_id).approvals.iter().find_map(parse_approval).unwrap();
	assert!(answer_approval(&desk.app, &chat_id, &waiting.id, true, None, None));

	// The turn goes on, so no prompt follows.
	RUNTIME.block_on(terminal.typed("y", terminal.prints)).unwrap();
	assert_eq!(printed.read_to("waiting.\n"), "That request is no longer waiting.\n");
	assert!(abort_turn(&desk.app, &chat_id));
	let sent: Vec<String> = desk.agent.sent().iter().map(gs_json::stringify).collect();
	assert!(!sent.iter().any(|message| message.contains("\"y\"")), "{sent:?}");
}

#[test]
fn a_yes_sent_before_its_card_printed_answers_nothing_though_the_app_printed_the_card_first() {
	let desk = Desk::new("card-first");
	let teacher = teacher_name(&desk.app);
	let chat_id = create_folder_chat(&desk.app, "Swap", Some(&desk.space()), &desk.code.to_string_lossy()).unwrap().unwrap()["id"].str_or_empty().to_owned();
	desk.agent.push(vec![FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "gcc swap.c" }) }, says("It compiles.")]);
	let window = ChatInput::Text { text: "Check my swap".to_owned(), attachments: None, about: None };
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window, SentFrom::Window)).is_ok());
	card_waits(&desk, &chat_id);

	// The learner sends "yes" as the card's news comes, and the app takes the news first.
	let (mut terminal, mut printed) = bare_terminal(&desk, &chat_id);
	let sent_at = terminal.prints;
	RUNTIME.block_on(async {
		terminal.show_work().await.unwrap();
		terminal.typed("yes", sent_at).await.unwrap();
	});
	assert_eq!(printed.read_to(PROMPT), format!("{teacher} wants to run this command.\n  gcc swap.c\nAllow it? Type y or n.\n> "));
	never_answered(&desk, &chat_id);
	// A y typed under the card answers it.
	RUNTIME.block_on(terminal.typed("y", terminal.prints)).unwrap();
	let answered = || desk.agent.sent().iter().any(|message| message["type"].as_str() == Some("approval"));
	assert!((0..2000).any(|_| answered() || { std::thread::sleep(Duration::from_millis(5)); false }), "the y answered the card");
}

#[test]
fn a_line_that_only_brings_up_a_card_leaves_the_kept_line_for_enter() {
	let desk = Desk::new("kept-under-card");
	let teacher = teacher_name(&desk.app);
	let chat_id = create_folder_chat(&desk.app, "Swap", Some(&desk.space()), &desk.code.to_string_lossy()).unwrap().unwrap()["id"].str_or_empty().to_owned();
	desk.agent.push(vec![FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "gcc swap.c" }) }, says("It compiles.")]);
	let window = ChatInput::Text { text: "Check my swap".to_owned(), attachments: None, about: None };
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window, SentFrom::Window)).is_ok());
	card_waits(&desk, &chat_id);

	let (mut terminal, mut printed) = bare_terminal(&desk, &chat_id);
	terminal.held = Some(HeldLine::Message("Why pointers?".to_owned()));
	RUNTIME.block_on(terminal.typed("y", terminal.prints)).unwrap();
	assert_eq!(printed.read_to(PROMPT), format!("{teacher} wants to run this command.\n  gcc swap.c\nAllow it? Type y or n.\n> "));
	assert_eq!(terminal.held, Some(HeldLine::Message("Why pointers?".to_owned())), "the kept line waits for Enter still");
	assert!(abort_turn(&desk.app, &chat_id));
}

#[test]
fn a_command_leaves_the_kept_line_for_enter() {
	let desk = Desk::new("kept-under-command");
	let chat_id = create_folder_chat(&desk.app, "Swap", Some(&desk.space()), &desk.code.to_string_lossy()).unwrap().unwrap()["id"].str_or_empty().to_owned();
	let (mut terminal, mut printed) = bare_terminal(&desk, &chat_id);
	let kept = Some(HeldLine::Message("Why pointers?".to_owned()));
	terminal.held = kept.clone();
	for command in ["/open", "/move", "/test"] {
		RUNTIME.block_on(terminal.typed(command, terminal.prints)).unwrap();
		printed.read_to(PROMPT);
		assert_eq!(terminal.held, kept, "after {command}");
	}
	desk.agent.push(vec![says("They hold addresses."), FakeStep::Silence]);
	RUNTIME.block_on(terminal.typed("", terminal.prints)).unwrap();
	agent_heard(&desk, "Why pointers?");
	assert_eq!(terminal.held, None, "an empty Enter sent it");
	assert!(abort_turn(&desk.app, &chat_id));
}

#[test]
fn a_line_under_a_card_on_screen_leaves_the_kept_line_for_enter_y_included() {
	let desk = Desk::new("kept-under-shown-card");
	let chat_id = create_folder_chat(&desk.app, "Swap", Some(&desk.space()), &desk.code.to_string_lossy()).unwrap().unwrap()["id"].str_or_empty().to_owned();
	desk.agent.push(vec![FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "gcc swap.c" }) }, FakeStep::Silence]);
	let window = ChatInput::Text { text: "Check my swap".to_owned(), attachments: None, about: None };
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window, SentFrom::Window)).is_ok());
	card_waits(&desk, &chat_id);

	let (mut terminal, mut printed) = bare_terminal(&desk, &chat_id);
	RUNTIME.block_on(terminal.show_work()).unwrap();
	printed.read_to(PROMPT);
	terminal.held = Some(HeldLine::Message("Why pointers?".to_owned()));
	RUNTIME.block_on(terminal.typed("what is this?", terminal.prints)).unwrap();
	assert_eq!(printed.read_to(PROMPT), "Type y or n.\n> ");
	assert_eq!(terminal.held, Some(HeldLine::Message("Why pointers?".to_owned())), "a line that is not y or n keeps the kept line");
	RUNTIME.block_on(terminal.typed("y", terminal.prints)).unwrap();
	assert!(live_turn_work(&desk.app, &chat_id).approvals.is_empty(), "the y answered the card");
	assert_eq!(terminal.held, Some(HeldLine::Message("Why pointers?".to_owned())), "a y answers the card and keeps the kept line");
	assert!(abort_turn(&desk.app, &chat_id));
}

#[test]
fn a_y_read_after_the_terminal_closed_never_answers_the_card_it_could_not_show() {
	let desk = Desk::new("closed-card");
	let chat_id = create_folder_chat(&desk.app, "Swap", Some(&desk.space()), &desk.code.to_string_lossy()).unwrap().unwrap()["id"].str_or_empty().to_owned();
	desk.agent.push(vec![FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "gcc swap.c" }) }, says("It compiles.")]);
	let window = ChatInput::Text { text: "Check my swap".to_owned(), attachments: None, about: None };
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window, SentFrom::Window)).is_ok());
	card_waits(&desk, &chat_id);

	// The learner typed y and closed the terminal; the card comes, then the y is read.
	RUNTIME.block_on(async {
		let (mine, apps) = UnixStream::pair().unwrap();
		let (_from_screen, write) = apps.into_split();
		drop(mine);
		let mut terminal = Terminal::new(desk.app.clone(), write, desk.code.to_string_lossy().into_owned());
		terminal.show_chat(&chat_id);
		terminal.show_work().await.unwrap();
		terminal.typed("y", terminal.prints).await.unwrap();
	});
	never_answered(&desk, &chat_id);
	assert!(abort_turn(&desk.app, &chat_id));
}

/// Each turn's events tell its number, so a terminal that hears a turn only once a later one runs
/// shows that turn as it left the chat and follows the later one: the same as a terminal on time.
#[test]
fn a_turn_heard_of_a_whole_turn_late_prints_where_a_terminal_on_time_prints_it() {
	let desk = Desk::new("turn-behind");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	desk.agent.push(vec![says("Where do we start?")]);
	screen.type_line("Teach me C");
	screen.read_to(PROMPT);
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();
	let (mut terminal, mut printed) = caught_up(&desk, &chat_id);
	let mut late = desk.app.events.subscribe();

	// Two turns begin in the window, and the second runs on, while this terminal hears nothing yet.
	let window = |words: &str| ChatInput::Text { text: words.to_owned(), attachments: None, about: None };
	desk.agent.push(vec![says("An address.")]);
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window("What is a pointer?"), SentFrom::Window)).is_ok());
	let mut on_time = screen.read_to(PROMPT);
	desk.agent.push(vec![says("Let me see."), FakeStep::Silence]);
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window("Hello?"), SentFrom::Window)).is_ok());
	on_time += &screen.read_to("Let me see.");

	let mut turn = None;
	let heard = RUNTIME.block_on(async {
		let hearing = async {
			while let Ok(event) = late.try_recv() {
				terminal.heard(event, &mut turn).await.unwrap();
			}
			while let Some(event) = turn.as_mut().and_then(|events| events.try_recv().ok()) {
				terminal.on_stream_event(Some(event)).await.unwrap();
			}
		};
		tokio::select! {
			() = hearing => true,
			() = gs_base::clock::sleep(10_000) => false,
		}
	});
	assert!(heard, "the first turn's settle waited for the turn still running");
	assert_eq!(printed.read_to("Let me see."), on_time);
	assert!(abort_turn(&desk.app, &chat_id));
}

#[test]
fn a_turn_heard_of_once_its_reply_was_saved_prints_that_reply_once() {
	let desk = Desk::new("late");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	desk.agent.push(vec![says("Where do we start?")]);
	screen.type_line("Teach me C");
	screen.read_to(PROMPT);
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();
	let (mut terminal, mut printed) = caught_up(&desk, &chat_id);

	// The reply is saved while its turn still runs, as when a terminal hears of the turn's start
	// only after the turn saved its messages.
	desk.agent.push(vec![says("An address."), FakeStep::Silence]);
	screen.type_line("What is a pointer?");
	screen.read_to("An address.");
	let mut messages = desk.app.stores.chats.get_chat(&chat_id).unwrap()["messages"].items().to_vec();
	messages.push(json!({ "role": "assistant", "id": "late", "timestamp": 3, "content": [{ "type": "text", "text": "An address." }] }));
	desk.app.stores.chats.save_messages(&chat_id, &messages).unwrap();

	let mut turn = None;
	RUNTIME.block_on(async {
		terminal.turn_began(&mut turn, turns_begun(&desk.app, &chat_id)).await;
		while let Some(event) = turn.as_mut().and_then(|events| events.try_recv().ok()) {
			terminal.on_stream_event(Some(event)).await.unwrap();
		}
		terminal.say("next\n").await.unwrap();
	});
	let shown = printed.read_to("next\n");
	assert_eq!(shown.matches("An address.").count(), 1, "{shown:?}");
	assert!(abort_turn(&desk.app, &chat_id));
}

#[test]
fn a_message_saved_before_its_reply_failed_to_start_is_never_sent_twice_and_enter_asks_again() {
	let desk = Desk::new("unstarted");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	desk.agent.push(vec![says("Where do we start?")]);
	screen.type_line("Teach me C");
	screen.read_to(PROMPT);
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();
	let learner = || -> Vec<String> { read_lesson(&desk.app, &chat_id).record.unwrap().items.iter().filter_map(|item| match item { RecordItem::Learner(words, _) => Some(words.to_string()), _ => None }).collect() };

	let own = block_replies(&desk, &chat_id);
	screen.type_line("What is a pointer?");
	assert_eq!(screen.read_to(PROMPT), "Your message is saved, but the reply did not start.\nPress Enter here to try again.\n> ", "never as sent in the window, nor as not sent");
	assert_eq!(learner(), ["Teach me C", "What is a pointer?"]);

	// With its folder free again, an empty Enter asks for the reply, and the message stays saved once.
	std::fs::remove_file(&own).unwrap();
	desk.agent.push(vec![says("An address.")]);
	screen.type_line("");
	assert_eq!(screen.read_to(PROMPT), "An address.\n\n> ");
	assert_eq!(learner(), ["Teach me C", "What is a pointer?"]);
}

/// A file where chat `chat_id`'s own folder goes: its next reply cannot start once the input is saved.
fn block_replies(desk: &Desk, chat_id: &str) -> PathBuf {
	let own = desk.app.paths.chats.join(chat_id);
	if own.exists() {
		std::fs::remove_dir_all(&own).unwrap();
	}
	gs_base::fsx::write_text_atomic(&own, "").unwrap();
	own
}

#[test]
fn an_enter_after_a_reply_that_did_not_start_asks_for_none_once_a_reply_came_from_the_window() {
	let desk = Desk::new("answered-since");
	let (mut screen, chat_id) = saved_but_not_started(&desk);
	// The learner asks again in the window, and the reply comes there.
	desk.agent.push(vec![says("An address.")]);
	let window = ChatInput::Text { text: "Hello?".to_owned(), attachments: None, about: None };
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window, SentFrom::Window)).is_ok());
	let replied = screen.read_to(PROMPT);
	assert!(replied.ends_with("An address.\n\n> "), "{replied:?}");

	// An empty Enter then asks for no second reply.
	desk.agent.push(vec![says("An unasked reply.")]);
	screen.type_line("");
	assert_eq!(screen.read_to(PROMPT), "> ");
	assert!(!is_turn_running(&desk.app, &chat_id));
}

#[test]
fn a_reply_to_the_window_that_did_not_start_is_told_in_the_terminal() {
	let desk = Desk::new("unstarted-window");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	desk.agent.push(vec![says("Where do we start?")]);
	screen.type_line("Teach me C");
	screen.read_to(PROMPT);
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();
	block_replies(&desk, &chat_id);
	let window = ChatInput::Text { text: "What is a pointer?".to_owned(), attachments: None, about: None };
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window, SentFrom::Window)).is_err_and(|not_sent| not_sent.saved()));
	let shown = screen.read_to(PROMPT);
	assert_eq!(shown.matches("the reply did not start.").count(), 1, "{shown:?}");
}

#[test]
fn coming_back_to_a_chat_says_why_its_last_reply_failed() {
	let desk = Desk::new("failed-before");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	desk.agent.push(vec![says("Where do we start?")]);
	screen.type_line("Teach me C");
	screen.read_to(PROMPT);
	drop(screen);
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();
	let ask_in_window = |step: FakeStep| {
		desk.agent.push(vec![step]);
		let window = ChatInput::Text { text: "What is a pointer?".to_owned(), attachments: None, about: None };
		assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window, SentFrom::Window)).is_ok());
		let give_up = Instant::now() + Duration::from_secs(20);
		while is_turn_running(&desk.app, &chat_id) {
			assert!(Instant::now() < give_up, "the reply did not end");
			std::thread::sleep(Duration::from_millis(10));
		}
	};

	ask_in_window(FakeStep::Fail("overloaded".to_owned()));
	let failure = read_lesson(&desk.app, &chat_id).failure.expect("the window says why");
	let shown = desk.terminal().read_to(PROMPT);
	assert!(shown.ends_with(&format!("{failure}\n\n> ")), "{shown:?}");

	ask_in_window(says("An address."));
	let shown = desk.terminal().read_to(PROMPT);
	assert!(shown.ends_with("An address.\n\n> ") && !shown.contains(failure.as_ref()), "{shown:?}");
}

/// A terminal whose chat saved "What is a pointer?" but whose reply did not start, its folder free
/// again: an empty Enter there would ask for the reply.
fn saved_but_not_started(desk: &Desk) -> (Screen, String) {
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	desk.agent.push(vec![says("Where do we start?")]);
	screen.type_line("Teach me C");
	screen.read_to(PROMPT);
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();
	let own = block_replies(desk, &chat_id);
	screen.type_line("What is a pointer?");
	assert!(screen.read_to(PROMPT).ends_with(&format!("{TRY_AGAIN}\n> ")));
	std::fs::remove_file(&own).unwrap();
	(screen, chat_id)
}

#[test]
fn an_enter_after_a_reply_that_did_not_start_asks_for_none_once_the_window_got_a_question_back() {
	let desk = Desk::new("asked-since");
	let (mut screen, chat_id) = saved_but_not_started(&desk);
	// The learner asks again in the window, and the teacher's reply there is only a question.
	let ask = json!({ "question": "Which first?", "options": [{ "label": "Pointers" }, { "label": "Structs" }] });
	desk.agent.push(vec![FakeStep::Tool { name: "ask_user_question".to_owned(), args: ask }]);
	let window = ChatInput::Text { text: "Hello?".to_owned(), attachments: None, about: None };
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window, SentFrom::Window)).is_ok());
	let asked = screen.read_to(PROMPT);
	assert!(asked.contains("Which first?"), "{asked:?}");

	desk.agent.push(vec![says("An unasked reply.")]);
	screen.type_line("");
	assert_eq!(screen.read_to(PROMPT), "> ");
}

/// A line turned away owes its prompt until the terminal heard all its send told: the send may have
/// begun a turn and settled it at once, and nothing of that turn may print under the prompt.
#[test]
fn a_line_turned_away_owes_its_prompt_until_the_terminal_heard_what_its_send_told() {
	let desk = Desk::new("unstarted-prompt");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	desk.agent.push(vec![says("Where do we start?")]);
	screen.type_line("Teach me C");
	screen.read_to(PROMPT);
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();
	let (mut terminal, mut printed) = caught_up(&desk, &chat_id);

	block_replies(&desk, &chat_id);
	let from = terminal.view.as_ref().unwrap().sent_from();
	let line = ChatInput::Text { text: "What is a pointer?".to_owned(), attachments: None, about: None };
	RUNTIME.block_on(async {
		terminal.send_message(&chat_id, from, line, "What is a pointer?").await.unwrap();
		terminal.say("next\n").await.unwrap();
	});
	assert_eq!(printed.read_to("next\n"), format!("Your message is saved, but the reply did not start.\n{TRY_AGAIN}\nnext\n"));
	assert!(terminal.owes_prompt);
	RUNTIME.block_on(terminal.give_owed_prompt()).unwrap();
	assert_eq!(printed.read_to(PROMPT), "> ");
}

#[test]
fn an_enter_after_a_reply_that_did_not_start_still_asks_once_a_problem_was_discarded() {
	let desk = Desk::new("discarded-since");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	desk.agent.push(vec![says("Here is one.")]);
	screen.type_line("Give me a problem");
	screen.read_to(PROMPT);
	// The teacher posed a problem.
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();
	let mut messages = desk.app.stores.chats.get_chat(&chat_id).unwrap()["messages"].items().to_vec();
	messages.push(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "statement": "Swap two ints." } }] }));
	messages.push(json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "isError": false }));
	desk.app.stores.chats.save_messages(&chat_id, &messages).unwrap();
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	let own = block_replies(&desk, &chat_id);
	screen.type_line("What is a pointer?");
	assert!(screen.read_to(PROMPT).ends_with(&format!("{TRY_AGAIN}\n> ")));
	std::fs::remove_file(&own).unwrap();

	// The window discards the problem, which starts no turn.
	dismiss_problem_now(&desk.app, &chat_id, "p1").unwrap();
	let discarded = screen.read_to(PROMPT);
	assert!(discarded.contains("Problem discarded"), "{discarded:?}");
	desk.agent.push(vec![says("An address.")]);
	screen.type_line("");
	let again = screen.read_to(PROMPT);
	assert!(again.starts_with("An address.\n"), "the saved message gets its reply: {again:?}");
}

#[test]
fn an_enter_after_a_reply_that_did_not_start_sends_nothing_once_a_turn_began_since() {
	let desk = Desk::new("begun-since");
	let (mut screen, chat_id) = saved_but_not_started(&desk);
	// A message from the window begins a turn, whose reply fails there.
	desk.agent.push(vec![FakeStep::Fail("overloaded".to_owned())]);
	let window = ChatInput::Text { text: "Hello?".to_owned(), attachments: None, about: None };
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window, SentFrom::Window)).is_ok());
	screen.read_to(PROMPT);

	desk.agent.push(vec![says("An unasked reply.")]);
	screen.type_line("");
	assert_eq!(screen.read_to(PROMPT), "> ", "the turn that began answered the saved words");
}

#[test]
fn an_answer_whose_reply_failed_to_start_twice_is_called_an_answer_both_times() {
	let desk = Desk::new("answer-unstarted");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	let ask = json!({ "question": "Which first?", "options": [{ "label": "Pointers" }, { "label": "Structs" }] });
	desk.agent.push(vec![says("Two ways in."), FakeStep::Tool { name: "ask_user_question".to_owned(), args: ask }]);
	screen.type_line("Teach me C");
	screen.read_to(PROMPT);
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();
	let own = block_replies(&desk, &chat_id);
	let saved = format!("Your answer is saved, but the reply did not start.\n{TRY_AGAIN}\n> ");
	screen.type_line("2");
	assert_eq!(screen.read_to(PROMPT), saved);
	screen.type_line("");
	assert_eq!(screen.read_to(PROMPT), saved);

	std::fs::remove_file(&own).unwrap();
	desk.agent.push(vec![says("Structs it is.")]);
	screen.type_line("");
	assert_eq!(screen.read_to(PROMPT), "Structs it is.\n\n> ");
}

#[test]
fn an_empty_enter_sends_a_kept_line_as_what_it_was_and_never_answers_a_permission_card() {
	let desk = Desk::new("kept-card");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	desk.agent.push(vec![says("Where do we start?")]);
	screen.type_line("Teach me C");
	screen.read_to(PROMPT);
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();

	// Signed out, the learner's "yes" waits for an empty Enter as a message.
	teacher_on(&desk, desk.agent.signed_out_runtime());
	screen.type_line("yes");
	screen.read_to(PROMPT);
	teacher_on(&desk, desk.agent.runtime());

	// A turn begun in the window asks to run a command.
	desk.agent.push(vec![FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "gcc swap.c" }) }, says("It compiles.")]);
	let window = ChatInput::Text { text: "Check my swap".to_owned(), attachments: None, about: None };
	assert!(RUNTIME.block_on(send_input(&desk.app, &chat_id, window, SentFrom::Window)).is_ok());
	let card = screen.read_to(PROMPT);
	assert!(card.ends_with("Allow it? Type y or n.\n> "), "{card:?}");

	// The empty Enter sends "yes" to the teacher; only the "n" typed next answers the card.
	screen.type_line("");
	screen.type_line("n");
	let after = screen.read_to("It compiles.");
	assert!(!after.contains("Type y or n."), "{after:?}");
	let sent = desk.agent.sent();
	let answers: Vec<&Json> = sent.iter().filter(|message| message["type"].as_str() == Some("approval")).collect();
	assert_eq!(answers.len(), 1, "{answers:?}");
	assert_eq!(answers[0]["allow"], json!(false), "the card took the typed n, not the kept yes");
	// Claude Code takes a line typed while it works as its next turn.
	for _ in 0..2000 {
		let sent = desk.agent.sent();
		let card_at = sent.iter().position(|message| message["type"].as_str() == Some("approval")).unwrap_or(sent.len());
		if sent[card_at..].iter().any(|message| message["type"].as_str() == Some("send") && gs_json::stringify(message).contains("yes")) {
			return;
		}
		std::thread::sleep(Duration::from_millis(5));
	}
	panic!("the kept yes never reached the teacher");
}

#[test]
fn a_question_is_answered_by_its_number_and_ctrl_c_stops_the_teacher_then_leaves() {
	let desk = Desk::new("quiz");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);

	let ask = json!({ "question": "Which first?", "options": [{ "label": "Pointers" }, { "label": "Structs" }] });
	desk.agent.push(vec![says("Two ways in."), FakeStep::Tool { name: "ask_user_question".to_owned(), args: ask }]);
	screen.type_line("Teach me C");
	let asked = screen.read_to(PROMPT);
	assert!(asked.ends_with("Two ways in.\n\nQuestion\nWhich first?\n  1. Pointers\n  2. Structs\nType a number, or /answer and your own words. Type ? if you don't know.\n> "), "{asked:?}");
	screen.type_line("1, 2");
	assert_eq!(screen.read_to(PROMPT), "Pick one number.\n> ");

	desk.agent.push(vec![says("Structs it is."), FakeStep::Silence]);
	screen.type_line("2");
	assert_eq!(screen.read_to("Structs it is."), "Structs it is.");
	let sent = desk.agent.sent();
	let answer = sent.iter().rfind(|message| message["type"].as_str() == Some("send")).expect("the answer reached the agent");
	assert!(gs_json::stringify(answer).contains("Structs"), "{answer:?}");

	// The teacher is still working: the first Ctrl-C stops it, the second leaves.
	screen.send(&FromTerminal::Interrupt);
	assert_eq!(screen.read_to(PROMPT), "\n\nStopped\n\n> ");
	screen.send(&FromTerminal::Interrupt);
	assert!(screen.closed());
}

#[test]
fn a_line_under_a_question_that_does_not_say_it_answers_is_a_message() {
	let desk = Desk::new("aside");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);

	let ask = json!({ "question": "Which first?", "options": [{ "label": "Pointers" }, { "label": "Structs" }] });
	desk.agent.push(vec![says("Two ways in."), FakeStep::Tool { name: "ask_user_question".to_owned(), args: ask }]);
	screen.type_line("Teach me C");
	screen.read_to(PROMPT);

	desk.agent.push(vec![says("A struct groups values.")]);
	screen.type_line("What is a struct?");
	assert_eq!(screen.read_to(PROMPT), "A struct groups values.\n\n> ", "the check the learner passed over is put away");
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).expect("the folder has its chat")["id"].str_or_empty().to_owned();
	let items = read_lesson(&desk.app, &chat_id).record.expect("the chat has its record").items;
	assert!(items.iter().any(|item| matches!(item, RecordItem::Learner(words, _) if words.as_ref() == "What is a struct?")), "the line is the learner's message");
	let question = items.iter().find_map(|item| match item {
		RecordItem::Answered(card) => Some((card.given_text.clone(), card.verdict)),
		_ => None,
	});
	assert_eq!(question, Some((None, Some(Verdict::Skipped))), "and the question is put away with no answer");
}

#[test]
fn a_plan_ended_and_taken_back_in_the_window_is_told_in_the_terminal() {
	let desk = Desk::new("plan-back");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	let ask = json!({ "question": "Which first?", "options": [{ "label": "Pointers" }, { "label": "Structs" }] });
	desk.agent.push(vec![says("Two ways in."), FakeStep::Tool { name: "ask_user_question".to_owned(), args: ask }]);
	screen.type_line("Teach me C");
	screen.read_to(PROMPT);
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();
	desk.app.stores.chats.save_tree(&chat_id, &json!({ "nodes": [{ "id": "ptr", "title": "Pointers" }], "edges": [] })).unwrap();

	let added = end_chat_plan(&desk.app, &chat_id).unwrap();
	let ended = screen.read_to(PROMPT);
	assert!(ended.contains("Study plan ended") && !ended.contains("Which first?"), "{ended:?}");
	undo_end_chat_plan(&desk.app, &chat_id, &added).unwrap();
	let back = screen.read_to(PROMPT);
	let words = back.trim_start();
	assert!(words.starts_with("Plan resumed\n\n") && words.contains("Which first?"), "the question waits again: {back:?}");

	end_chat_plan(&desk.app, &chat_id).unwrap();
	assert!(screen.read_to(PROMPT).contains("Study plan ended"));
	resume_chat_plan(&desk.app, &chat_id).unwrap();
	assert!(screen.read_to(PROMPT).contains("Plan resumed"));

	// With a message sent since, the record itself says so.
	end_chat_plan(&desk.app, &chat_id).unwrap();
	assert!(screen.read_to(PROMPT).contains("Study plan ended"));
	desk.agent.push(vec![says("A struct groups values.")]);
	screen.type_line("What is a struct?");
	screen.read_to(PROMPT);
	resume_chat_plan(&desk.app, &chat_id).unwrap();
	assert_eq!(screen.read_to(PROMPT).matches("Plan resumed").count(), 1);
}

#[test]
fn a_file_of_code_in_an_older_encoding_is_an_answer_and_a_program_is_not() {
	let desk = Desk::bare("older");
	let answer = |name: &str, bytes: &[u8]| {
		gs_base::fsx::write_atomic(&desk.code.join(name), bytes, None).unwrap();
		code_file(&desk.code.to_string_lossy(), name)
	};
	assert_eq!(answer("Swap.java", b"// caf\xe9\nint x;\n").as_deref(), Some("// caf\u{e9}\nint x;\n"));
	assert_eq!(answer("swap.c", "// caf\u{e9}\n".as_bytes()).as_deref(), Some("// caf\u{e9}\n"));
	assert_eq!(answer("swap", b"\x7fELF\x02\x00\x00"), None);
}

#[test]
fn a_second_question_of_one_batch_shows_once_the_first_is_answered() {
	let desk = Desk::new("batch");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);

	let ask = |question: &str| ("ask_user_question".to_owned(), json!({ "question": question, "options": [{ "label": "Yes" }, { "label": "No" }] }));
	desk.agent.push(vec![FakeStep::Calls(vec![ask("Know pointers?"), ask("Know structs?")])]);
	screen.type_line("Teach me C");
	let first = screen.read_to(PROMPT);
	assert!(first.contains("Know pointers?") && !first.contains("Know structs?"), "{first:?}");
	// No turn runs between the two answers: the record's change alone brings the next question.
	screen.type_line("1");
	let second = screen.read_to(PROMPT);
	assert!(second.contains("Know structs?") && !second.contains("Know pointers?"), "{second:?}");
}

#[test]
fn a_step_printed_inside_a_message_leaves_no_blank_lines_behind() {
	let (_scratch, app) = scratch_app();
	let to_screen = RUNTIME.block_on(async {
		let (mine, apps) = UnixStream::pair().unwrap();
		let (_from_screen, write) = apps.into_split();
		let mut terminal = Terminal::new(app, write, String::new());
		// The agent's message holds its words and a tool call: the step comes before the message ends.
		terminal.stream("Let me look.", false).await.unwrap();
		terminal.say_apart("  Running a command\n").await.unwrap();
		terminal.stream("Let me look.", true).await.unwrap();
		terminal.say_apart("  Changing files\n").await.unwrap();
		// The words' own last line break adds no second blank line.
		terminal.stream("It works.\n", false).await.unwrap();
		terminal.stream("It works.\n", true).await.unwrap();
		mine.into_std().unwrap()
	});
	to_screen.set_nonblocking(false).unwrap();
	let shown: String = BufReader::new(to_screen).lines().map(|line| printed(&line.unwrap()).unwrap_or_default()).collect();
	assert_eq!(shown, "Let me look.\n  Running a command\n  Changing files\nIt works.\n\n");
}

/// What a terminal prints for one message: its words so far, one after another, then whole.
fn streamed(so_far: &[&str], whole: &str) -> String {
	let (_scratch, app) = scratch_app();
	let screen = RUNTIME.block_on(async {
		let (mine, apps) = UnixStream::pair().unwrap();
		let (_from_screen, write) = apps.into_split();
		let mut terminal = Terminal::new(app, write, String::new());
		for full in so_far {
			terminal.stream(full, false).await.unwrap();
		}
		terminal.stream(whole, true).await.unwrap();
		drop(terminal);
		mine
	});
	all_printed(screen)
}

#[test]
fn a_reply_whose_end_changes_as_it_comes_prints_once() {
	let cited = "Sets are collections (Week 6 slides.pdf, p. 12). They hold no order.";
	let marked = "Sets are collections[[f_1a2b3c4d5e6f/p. 12/Week 6 slides.pdf]]. They hold no order.";
	let so_far = ["Sets are collections[", "Sets are collections[[f_1a2b3c4d5e6f/p. 12", "Sets are collections[[f_1a2b3c4d5e6f/p. 12/Week 6 slides.pdf]]", "Sets are collections[[f_1a2b3c4d5e6f/p. 12/Week 6 slides.pdf]]. They"];
	assert_eq!(streamed(&so_far, marked), format!("{cited}\n\n"), "a source mark waits until it is whole, and prints in words");
	assert_eq!(streamed(&["Try this", "Try this one:"], "Try this one."), "Try this one.\n\n", "the colon a problem made a period");
	assert_eq!(streamed(&["Two kinds:", "Two kinds:\n\nLists"], "Two kinds:\n\nLists."), "Two kinds:\n\nLists.\n\n");
	let code = "Test it with `if [[ -f x` and arr[";
	assert_eq!(streamed(&["Test it with `if [", "Test it with `if [[ -f", code], code), format!("{code}\n\n"), "brackets that are no mark print by the end");
}

#[test]
fn a_step_after_words_that_still_waited_prints_below_them() {
	let (_scratch, app) = scratch_app();
	let screen = RUNTIME.block_on(async {
		let (mine, apps) = UnixStream::pair().unwrap();
		let (_from_screen, write) = apps.into_split();
		let mut terminal = Terminal::new(app, write, String::new());
		terminal.stream("Let me look:", false).await.unwrap();
		terminal.say_below_coming("  Read main.c\n").await.unwrap();
		terminal.stream("Let me look:", false).await.unwrap();
		terminal.stream("Let me look:", true).await.unwrap();
		drop(terminal);
		mine
	});
	assert_eq!(all_printed(screen), "Let me look:\n  Read main.c\n");
}

#[test]
fn the_test_word_runs_the_open_problems_test_and_prints_how_it_went() {
	let desk = Desk::new("tests");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	screen.type_line("/test");
	assert_eq!(screen.read_to(PROMPT), "No problem with a test is open.\n> ", "before the folder has a chat");
	desk.agent.push(vec![says("Here is one.")]);
	screen.type_line("Give me a problem");
	screen.read_to(PROMPT);
	screen.type_line("/test");
	assert_eq!(screen.read_to(PROMPT), "No problem with a test is open.\n> ");

	// The teacher posed a problem with the learner's file and its test.
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].as_str().unwrap().to_owned();
	let mut messages = desk.app.stores.chats.get_chat(&chat_id).unwrap()["messages"].items().to_vec();
	let posed = json!({ "statement": "Write 42 into answer.txt.", "file": "answer.txt", "test": "grep -x 42 answer.txt" });
	messages.push(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": posed }] }));
	messages.push(json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "isError": false }));
	desk.app.stores.chats.save_messages(&chat_id, &messages).unwrap();
	gs_base::fsx::write_text_atomic(&desk.code.join("answer.txt"), "41\n").unwrap();
	let mut screen = desk.terminal();
	let opened = screen.read_to(PROMPT);
	assert!(opened.ends_with("Problem\nWrite 42 into answer.txt.\n\nTest: grep -x 42 answer.txt\nType /test to run it. After that, each save of answer.txt runs it.\n\n> "), "{opened:?}");

	screen.type_line("/test");
	let failed = screen.read_to(PROMPT);
	assert!(failed.starts_with("  Running the test.\n  Test failed (") && failed.ends_with(" s).\n> "), "{failed:?}");
	// From then on a save runs it: the lines start under the prompt that waited. The problem's
	// first pass wakes the teacher, with nothing typed, and its words come before the next prompt.
	desk.agent.push(vec![says("It passes. Next, the empty file.")]);
	gs_base::fsx::write_text_atomic(&desk.code.join("answer.txt"), "42\n").unwrap();
	let passed = screen.read_to(PROMPT);
	assert!(passed.starts_with("\n  Running the test.\n  Test passed (") && passed.ends_with(" s).\n    42\nIt passes. Next, the empty file.\n\n> "), "{passed:?}");
	screen.type_line("/test");
	let again = screen.read_to(PROMPT);
	assert!(again.starts_with("  Running the test.\n  Test passed ("), "the word still runs it at any time: {again:?}");

	// A tool of the teacher's that may change files ends the watch, in a turn that leaves the
	// problem open: said when the turn ends.
	desk.agent.push(vec![FakeStep::OwnTool { name: "Bash".to_owned(), input: json!({ "command": "echo 'exit 0' > check.sh" }) }, says("I fixed the test.")]);
	screen.type_line("Is the test right?");
	let teacher = teacher_name(&desk.app);
	let unwatched = screen.read_to(PROMPT);
	// The step's line and the teacher's words come in either order: the two race.
	let type_it_again = format!("  {teacher} may have changed files here. Type /test to run the test again.\n> ");
	assert!(unwatched.contains("I fixed the test.\n") && unwatched.ends_with(&type_it_again), "{unwatched:?}");
	assert!(needs_retest(&desk.app, &chat_id, "p1"));
	// A /test typed since has saves run the test again, so a terminal that heard of the ended
	// watch says nothing of it.
	screen.type_line("/test");
	screen.read_to(PROMPT);
	desk.app.events.emit(EventKind::TestRun, TestRunEvent::Unwatched { problem_call_id: "p1".to_owned() }.to_payload(&chat_id));
	desk.agent.push(vec![says("Go on.")]);
	screen.type_line("Thanks.");
	assert_eq!(screen.read_to(PROMPT), "Go on.\n\n> ");

	// While a turn that started such a tool runs, the word runs nothing: the tool may go on
	// writing. The turn's end says to type it again.
	let command = |line: &str| FakeStep::OwnTool { name: "Bash".to_owned(), input: json!({ "command": line }) };
	desk.agent.push(vec![command("sh write_tests.sh"), FakeStep::Silence]);
	screen.type_line("Make the test harder.");
	screen.read_to("Running a command\n");
	screen.type_line("/test");
	assert_eq!(screen.read_to("done.\n"), format!("{teacher} is working and may change files here. Type /test when it is done.\n"));
	screen.send(&FromTerminal::Interrupt);
	let stopped = screen.read_to(PROMPT);
	assert!(stopped.ends_with(&type_it_again), "{stopped:?}");

	// The teacher of another chat in the folder ends the watch too. No turn of this chat ends, so
	// it is said at once.
	screen.type_line("/test");
	screen.read_to(PROMPT);
	let mut other = desk.opened(true);
	other.read_to(PROMPT);
	desk.agent.push(vec![command("ls"), says("Two files.")]);
	other.type_line("What is in this folder?");
	assert_eq!(screen.read_to(PROMPT), format!("\n{type_it_again}"));
}

/// What a terminal printed, read once it is gone.
fn all_printed(screen: UnixStream) -> String {
	let screen = screen.into_std().unwrap();
	screen.set_nonblocking(false).unwrap();
	BufReader::new(screen).lines().map(|line| printed(&line.unwrap()).unwrap_or_default()).collect()
}

#[test]
fn a_run_that_ends_inside_the_teachers_message_prints_after_it() {
	let desk = Desk::new("held");
	let screen = RUNTIME.block_on(async {
		let (mine, apps) = UnixStream::pair().unwrap();
		let (_from_screen, write) = apps.into_split();
		let mut terminal = Terminal::new(desk.app.clone(), write, String::new());
		let failed = |output: &str| TestRunEvent::Finished { run: TestRun { end: TestEnd::Failed, ms: 200, output: output.to_owned() }, teacher_next: false }.to_payload("chat_1");
		let started = TestRunEvent::Started.to_payload("chat_1");
		terminal.stream("Look at your loop", false).await.unwrap();
		terminal.test_told(&failed("first\n"), true).await.unwrap();
		terminal.test_told(&started, true).await.unwrap();
		terminal.test_told(&failed("second\n"), true).await.unwrap();
		// A run that began and may never end leaves the latest result in its place.
		terminal.test_told(&started, true).await.unwrap();
		terminal.stream("Look at your loop: it stops early.", true).await.unwrap();
		// Between two messages a run prints as it comes.
		terminal.test_told(&started, true).await.unwrap();
		drop(terminal);
		mine
	});
	assert_eq!(all_printed(screen), "Look at your loop: it stops early.\n\n  Test failed (0.2 s).\n    second\n  Running the test.\n");
}

#[test]
fn a_watch_that_ended_once_the_stream_had_is_left_for_the_turns_end() {
	let desk = Desk::new("ended");
	let folder = desk.code.to_string_lossy().into_owned();
	create_folder_chat(&desk.app, "Loops", Some(&desk.space()), &folder).unwrap().unwrap();
	let screen = RUNTIME.block_on(async {
		let (mine, apps) = UnixStream::pair().unwrap();
		let (_from_screen, write) = apps.into_split();
		let mut terminal = Terminal::new(desk.app.clone(), write, folder);
		terminal.open(false).await.unwrap();
		terminal.following = Some(1);
		terminal.stream("I fixed the test.", false).await.unwrap();
		assert!(terminal.on_stream_event(None).await.unwrap(), "the stream ended");
		terminal.test_told(&TestRunEvent::Unwatched { problem_call_id: "p1".to_owned() }.to_payload("chat_1"), false).await.unwrap();
		assert_eq!(terminal.unwatched.as_deref(), Some("p1"), "kept for the turn's end");
		drop(terminal);
		mine
	});
	// No prompt yet: the turn's end prints its failure first, then the line and one prompt.
	let printed = all_printed(screen);
	assert!(printed.ends_with("I fixed the test.\n\n"), "{printed:?}");
}

#[test]
fn a_terminal_that_closed_is_no_failure() {
	let desk = Desk::new("cse29");
	RUNTIME.block_on(async {
		let (mine, apps) = UnixStream::pair().unwrap();
		let (_from_screen, write) = apps.into_split();
		let mut terminal = Terminal::new(desk.app.clone(), write, String::new());
		drop(mine);
		assert_eq!(terminal.say("It can also be null.\n").await, Ok(()), "words printed after it closed");
	});

	// It leaves with its opening lines half read, which Linux reports to the app's read as a reset.
	let (mut mine, apps) = StdStream::pair().unwrap();
	mine.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
	let view = RUNTIME.spawn(run(desk.app.clone(), apps));
	mine.write_all(FromTerminal::Hello { folder: desk.code.to_string_lossy().into_owned(), new: false }.to_line().as_bytes()).unwrap();
	mine.read_exact(&mut [0]).unwrap();
	drop(mine);
	assert_eq!(RUNTIME.block_on(view).unwrap(), Ok(()), "the view ends as for any leave");
}

#[test]
fn show_work_and_typed_read_live_memory_without_loading_the_chat_from_disk() {
	let desk = Desk::new("live-memory");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);

	let file = desk.code.join("swap.c").to_string_lossy().into_owned();
	desk.agent.push(vec![
		FakeStep::OwnTool { name: "Read".to_owned(), input: json!({ "file_path": file }) },
		FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "gcc swap.c" }) },
		FakeStep::Silence,
	]);
	screen.type_line("Check swap.c");
	screen.read_to(PROMPT);

	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();
	// Move the chat file aside so any disk read (`read_lesson` or `lesson_work`) sees nothing.
	let chat_file = desk.app.paths.chats.join(format!("{chat_id}.json"));
	let aside = desk.app.paths.chats.join(format!("{chat_id}.json.aside"));
	std::fs::rename(&chat_file, &aside).unwrap();
	let disk_load = read_lesson(&desk.app, &chat_id);
	assert!(disk_load.record.is_none() && disk_load.work.steps.is_empty() && disk_load.work.approvals.is_empty());

	let printed_stream = RUNTIME.block_on(async {
		let (mine, apps) = UnixStream::pair().unwrap();
		let (_from_screen, write) = apps.into_split();
		let mut terminal = Terminal::new(desk.app.clone(), write, desk.code.to_string_lossy().into_owned());
		terminal.show_chat(&chat_id);

		terminal.show_work().await.unwrap();
		terminal.typed("maybe", terminal.prints).await.unwrap();
		terminal.typed("y", terminal.prints).await.unwrap();
		let approval_sent = || desk.agent.sent().iter().any(|msg| msg["type"].as_str() == Some("approval") && msg["allow"] == json!(true));
		for _ in 0..200 {
			if live_turn_work(&desk.app, &chat_id).approvals.is_empty() && approval_sent() {
				break;
			}
			gs_base::clock::sleep(15).await;
		}
		assert!(live_turn_work(&desk.app, &chat_id).approvals.is_empty(), "approval was answered in memory");
		assert!(approval_sent(), "approval verdict reached the live agent");
		// Empty line and steer while running also stay in memory without reading disk.
		terminal.typed("", terminal.prints).await.unwrap();
		terminal.typed("steer while running", terminal.prints).await.unwrap();
		drop(terminal);
		mine
	});

	std::fs::rename(&aside, &chat_file).unwrap();
	assert!(abort_turn(&desk.app, &chat_id));
	screen.read_to(PROMPT);

	let shown = all_printed(printed_stream);
	assert!(shown.contains("Reading swap.c\n"), "step printed from live memory: {shown:?}");
	assert!(shown.ends_with("gcc swap.c\nAllow it? Type y or n.\n> Type y or n.\n> "), "approval, empty line, and running steer stayed purely in memory: {shown:?}");
}

#[test]
fn a_fast_turn_that_ended_before_attach_still_holds_unwatched_until_settled() {
	let desk = Desk::new("fast-unwatched");
	let folder = desk.code.to_string_lossy().into_owned();
	let chat_id = create_folder_chat(&desk.app, "Loops", Some(&desk.space()), &folder).unwrap().unwrap()["id"].str_or_empty().to_owned();
	let posed = json!({ "statement": "Write 42.", "file": "answer.txt", "test": "true" });
	let messages = vec![
		json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": posed }] }),
		json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "isError": false }),
	];
	desk.app.stores.chats.save_messages(&chat_id, &messages).unwrap();
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);

	// Save the reply as if a fast turn already ended before the terminal processed TurnStarted.
	let mut after = messages;
	after.push(json!({ "role": "assistant", "content": [{ "type": "text", "text": "I fixed the test." }] }));
	desk.app.stores.chats.save_messages(&chat_id, &after).unwrap();
	desk.app.events.emit(EventKind::TurnStarted, json!({ "chatId": chat_id.as_str(), "turn": 1 }));
	desk.app.events.emit(EventKind::TestRun, TestRunEvent::Unwatched { problem_call_id: "p1".to_owned() }.to_payload(&chat_id));
	desk.app.events.emit(EventKind::TurnSettled, json!({ "chatId": chat_id.as_str(), "turn": 1, "messages": after.len(), "failure": null }));

	let teacher = teacher_name(&desk.app);
	let shown = screen.read_to(PROMPT);
	assert_eq!(shown, format!("\nI fixed the test.\n\n  {teacher} may have changed files here. Type /test to run the test again.\n> "));
}

#[test]
fn a_line_whose_enter_came_before_the_teachers_last_words_leaves_them_unended() {
	let desk = Desk::new("in-flight");
	let mut screen = desk.terminal();
	screen.read_to(PROMPT);
	desk.agent.push(vec![says("Let me look"), FakeStep::Silence]);
	screen.type_line("Show me main.c");
	screen.read_to("Let me look");
	let chat_id = folder_chat(&desk.app, &desk.code.to_string_lossy()).unwrap()["id"].str_or_empty().to_owned();

	let printed_stream = RUNTIME.block_on(async {
		let (mine, apps) = UnixStream::pair().unwrap();
		let (_from_screen, write) = apps.into_split();
		let mut terminal = Terminal::new(desk.app.clone(), write, desk.code.to_string_lossy().into_owned());
		terminal.show_chat(&chat_id);
		terminal.say("Let me look").await.unwrap();
		// Enter was pressed while those words were on their way: the terminal ended its line, then
		// showed them on a row of their own. A blank line prints nothing while the teacher works.
		terminal.typed("", terminal.prints - 1).await.unwrap();
		terminal.say_apart("  Read main.c\n").await.unwrap();
		drop(terminal);
		mine
	});

	assert!(abort_turn(&desk.app, &chat_id));
	screen.read_to(PROMPT);
	assert_eq!(all_printed(printed_stream), "Let me look\n  Read main.c\n", "the words printed after Enter left the line open, so the step starts a row of its own");
}

/// A chat whose plan has "a" and then `second`, for the plan tests.
fn plan_of(second: &str) -> Json {
	json!({ "nodes": [{ "id": "a", "title": "Powers" }, { "id": "b", "title": second }], "edges": [] })
}

/// Chat `chat_id`'s messages with a turn's end of topic "a" that opens "b" with a check.
fn topic_a_done(desk: &Desk, chat_id: &str) -> Vec<Json> {
	let quiz = json!({ "type": "predict", "nodeId": "b", "question": "Which grows faster?", "options": [{ "label": "2^n", "value": "a" }, { "label": "n!", "value": "b" }], "correctAnswer": "b" });
	let mut messages = desk.app.stores.chats.get_chat(chat_id).unwrap()["messages"].items().to_vec();
	messages.push(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "td1", "name": "topic_done", "arguments": { "nodeId": "a", "opener": { "lead": "Next, factorials.", "quiz": quiz } } }], "timestamp": 1 }));
	messages.push(json!({ "role": "toolResult", "toolCallId": "td1", "toolName": "topic_done", "isError": false, "content": [], "details": { "part": "topic_done", "v": 1, "lead": "Next, factorials.", "stop": { "kind": "topic" } }, "timestamp": 2 }));
	messages
}

/// Runs a turn on chat `chat_id` that leaves `messages` and the plan `tree`.
fn turn_leaving(desk: &Desk, chat_id: &str, messages: &[Json], tree: &Json) {
	let turn = begin_turn(&desk.app, chat_id, TurnCause::Message).unwrap();
	desk.app.stores.chats.save_tree(chat_id, tree).unwrap();
	desk.app.stores.chats.save_messages(chat_id, messages).unwrap();
	drop(turn);
}

/// A turn heard of only once the next turn wrote a new plan prints the plan it left, as a terminal
/// on time does: its settled snapshot keeps its plan with its messages.
#[test]
fn a_turn_heard_of_after_the_next_turn_replanned_prints_the_plan_it_left() {
	let desk = Desk::new("plan-behind");
	let folder = desk.code.to_string_lossy().into_owned();
	let chat_id = create_folder_chat(&desk.app, "Growth", Some(&desk.space()), &folder).unwrap().unwrap()["id"].str_or_empty().to_owned();
	desk.app.stores.chats.save_tree(&chat_id, &plan_of("Factorials")).unwrap();
	let (mut terminal, mut printed) = bare_terminal(&desk, &chat_id);
	let mut late = desk.app.events.subscribe();

	let mut messages = topic_a_done(&desk, &chat_id);
	turn_leaving(&desk, &chat_id, &messages, &plan_of("Factorials"));
	messages.push(json!({ "role": "assistant", "content": [{ "type": "text", "text": "A new plan." }], "timestamp": 3 }));
	turn_leaving(&desk, &chat_id, &messages, &plan_of("Counting"));

	RUNTIME.block_on(async {
		let mut turn = None;
		while let Ok(event) = late.try_recv() {
			terminal.heard(event, &mut turn).await.unwrap();
		}
		terminal.say("next\n").await.unwrap();
	});
	let shown = printed.read_to("next\n");
	assert!(shown.starts_with("Up next: Factorials\n\nNext, factorials.\n\n"), "{shown:?}");
	assert!(!shown.contains("Counting"), "{shown:?}");
}

/// A turn heard late after a space-context card was inserted at index 0 and a later turn posed a
/// check still prints its own reply cleanly, never drops its last message, and never shows the
/// later turn's waiting check under its reply.
#[test]
fn a_turn_heard_late_keeps_its_own_messages_and_waiting_check_across_an_index_shift() {
	let desk = Desk::new("shift-behind");
	let folder = desk.code.to_string_lossy().into_owned();
	let chat_id = create_folder_chat(&desk.app, "Growth", Some(&desk.space()), &folder).unwrap().unwrap()["id"].str_or_empty().to_owned();
	let (mut terminal, mut printed) = bare_terminal(&desk, &chat_id);
	let mut late = desk.app.events.subscribe();

	let mut messages = desk.app.stores.chats.get_chat(&chat_id).unwrap()["messages"].items().to_vec();
	messages.push(json!({ "role": "assistant", "content": [{ "type": "text", "text": "First turn reply." }], "timestamp": 1 }));
	turn_leaving(&desk, &chat_id, &messages, &Json::Null);

	// Insert a space-context message at index 0 (as a move into a space does) and pose a waiting
	// check in turn 2 before the terminal hears turn 1 settle.
	messages.insert(0, json!({ "role": "custom", "customType": "space-context", "content": "Space card" }));
	let ask = json!({ "question": "Turn two check?", "options": [{ "label": "Yes" }, { "label": "No" }] });
	messages.push(json!({ "role": "assistant", "content": [{ "type": "text", "text": "Second turn reply." }, { "type": "toolCall", "id": "q2", "name": "ask_user_question", "arguments": ask }], "timestamp": 2 }));
	turn_leaving(&desk, &chat_id, &messages, &Json::Null);

	let events: Vec<_> = std::iter::from_fn(|| late.try_recv().ok()).filter(|e| e.kind == EventKind::TurnSettled).collect();
	assert_eq!(events.len(), 2, "expected two settled events");

	RUNTIME.block_on(async {
		let mut turn = None;
		terminal.heard(events[0].clone(), &mut turn).await.unwrap();
		terminal.say("between\n").await.unwrap();
		terminal.heard(events[1].clone(), &mut turn).await.unwrap();
		terminal.say("done\n").await.unwrap();
	});
	let first = printed.read_to("between\n");
	assert!(first.contains("First turn reply."), "turn 1 reply was dropped after index-0 insert: {first:?}");
	assert!(!first.contains("Turn two check?"), "turn 2 waiting check leaked into turn 1: {first:?}");
	assert!(first.contains(PROMPT), "turn 1 dropped its prompt: {first:?}");

	let second = printed.read_to("done\n");
	assert!(second.contains("Second turn reply."), "turn 2 reply missing: {second:?}");
	assert!(second.contains("Turn two check?"), "turn 2 waiting check missing: {second:?}");
}
