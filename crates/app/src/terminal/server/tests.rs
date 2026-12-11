//! A terminal's chat end to end: the wire's lines in, printed text out, against the services on a
//! scratch folder with a stand-in agent.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::UnixStream as StdStream;
use std::path::PathBuf;
use std::time::Duration;

use gs_core::session::problem_testing::TestEnd;
use gs_json::json;
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_services::app::agents::use_runtime;

use super::*;
use crate::derive::lesson::Verdict;
use crate::records::feed::tests::{RUNTIME, Scratch, scratch_app};
use crate::records::lesson_items::RecordItem;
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
	fn new(label: &str) -> Desk {
		let (scratch, app) = scratch_app();
		let agent = FakeAgent::default();
		use_runtime(&app, agent.runtime());
		let code = app.paths.home.join(label);
		std::fs::create_dir_all(&code).unwrap();
		Desk { app, agent, code: code.canonicalize().unwrap(), _scratch: scratch }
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
		let mut screen = Screen { to_app: mine.try_clone().unwrap(), from_app: BufReader::new(mine) };
		screen.send(&FromTerminal::Hello { folder: self.code.to_string_lossy().into_owned(), new });
		screen
	}
}

/// The terminal's side of the wire.
struct Screen {
	to_app: StdStream,
	from_app: BufReader<StdStream>,
}

impl Screen {
	fn send(&mut self, message: &FromTerminal) {
		self.to_app.write_all(message.to_line().as_bytes()).unwrap();
	}

	fn type_line(&mut self, text: &str) {
		self.send(&FromTerminal::Line(text.to_owned()));
	}

	/// Everything printed from now until the printed text ends with `end`.
	fn read_to(&mut self, end: &str) -> String {
		let mut shown = String::new();
		while !shown.ends_with(end) {
			let mut line = String::new();
			match self.from_app.read_line(&mut line) {
				Ok(read) if read > 0 => shown.push_str(&printed(line.trim_end()).unwrap_or_default()),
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
	let desk = Desk::new("cse29");
	let space_id = desk.app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
	let teacher = teacher_name(&desk.app);

	let mut screen = desk.terminal();
	assert_eq!(screen.read_to(PROMPT), format!("godspeed\nA new chat with {teacher} in this folder.\nWhich space is it for?\n  1. CSE 29\n  0. No space\n> "));
	screen.type_line("7");
	assert_eq!(screen.read_to(PROMPT), "Type a number from 0 to 1.\n> ");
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
	assert_eq!(second.read_to(PROMPT), format!("godspeed\nBack in \"Pointers in C\" with {teacher}.\n{HOW_TO_BEGIN_ANOTHER}\n\nA pointer holds an address.\n\n> "));
	desk.agent.push(vec![says("It can also be null.")]);
	screen.type_line("And?");
	assert_eq!(screen.read_to(PROMPT), "It can also be null.\n\n> ");
	assert_eq!(second.read_to(PROMPT), "\nIt can also be null.\n\n> ", "apart from the prompt it stood at");
}

#[test]
fn a_chat_asked_for_as_new_begins_beside_the_folders_chat_and_the_folder_goes_on_with_the_one_last_worked_in() {
	let desk = Desk::new("cse29");
	let teacher = teacher_name(&desk.app);
	// A chat's last change is kept to the millisecond.
	let later = || std::thread::sleep(Duration::from_millis(5));
	let back_in = |title: &str| format!("godspeed\nBack in \"{title}\" with {teacher}.\n{HOW_TO_BEGIN_ANOTHER}\n\n");

	let mut first = desk.terminal();
	first.read_to(PROMPT);
	desk.agent.push(vec![says("A pointer holds an address.")]);
	first.type_line("Pointers in C");
	first.read_to(PROMPT);

	later();
	let mut new = desk.opened(true);
	assert_eq!(new.read_to(PROMPT), format!("godspeed\nA new chat with {teacher} in this folder.\n{ASK_TOPIC}\n> "), "the folder's chat is not opened");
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
	create_folder_chat(&desk.app, "Loops", None, &folder).unwrap();
	let screen = RUNTIME.block_on(async {
		let (mine, apps) = UnixStream::pair().unwrap();
		let (_from_screen, write) = apps.into_split();
		let mut terminal = Terminal::new(desk.app.clone(), write, folder);
		terminal.open(false).await.unwrap();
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
		terminal.chat_id = Some(chat_id.clone());

		terminal.show_work().await.unwrap();
		terminal.typed("maybe").await.unwrap();
		terminal.typed("y").await.unwrap();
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
		terminal.typed("").await.unwrap();
		terminal.typed("steer while running").await.unwrap();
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
	let chat_id = create_folder_chat(&desk.app, "Loops", None, &folder).unwrap()["id"].str_or_empty().to_owned();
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
	desk.app.events.emit(EventKind::TurnStarted, json!({ "chatId": chat_id.as_str() }));
	desk.app.events.emit(EventKind::TestRun, TestRunEvent::Unwatched { problem_call_id: "p1".to_owned() }.to_payload(&chat_id));
	desk.app.events.emit(EventKind::TurnSettled, json!({ "chatId": chat_id.as_str() }));

	let teacher = teacher_name(&desk.app);
	let shown = screen.read_to(PROMPT);
	assert_eq!(shown, format!("\nI fixed the test.\n\n  {teacher} may have changed files here. Type /test to run the test again.\n> "));
}
