//! The loop with a scripted app on a socket pair, a scripted keyboard and signals, and every
//! drawing kept.

use std::future::Future;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio::io::{AsyncWriteExt as _, Lines};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use super::*;
use crate::terminal::wire::print_line;

/// Longer than any wait here can take, in milliseconds; a wait past it is a test that hangs.
const WAIT_MS: i64 = 5_000;

/// The app's side of a chat, and the keyboard, the signals and the screen of the terminal's side.
struct Rig {
	typing: Option<UnboundedSender<std::io::Result<Event>>>,
	stopping: UnboundedSender<SignalKind>,
	drawn: UnboundedReceiver<String>,
	app: Option<(Lines<BufReader<OwnedReadHalf>>, OwnedWriteHalf)>,
}

fn hello() -> FromTerminal {
	FromTerminal::Hello { folder: "/code".to_owned(), new: false }
}

/// A chat on a screen 40 columns wide and 12 rows high, not started until it is awaited.
fn rig() -> (impl Future<Output = Result<ExitCode, String>>, Rig) {
	let (terminal, app) = UnixStream::pair().unwrap();
	let (typing, mut typed) = mpsc::unbounded_channel();
	let (stopping, mut stopped) = mpsc::unbounded_channel();
	let (drawing, drawn) = mpsc::unbounded_channel::<String>();
	let keys = futures_util::stream::poll_fn(move |cx| typed.poll_recv(cx));
	let stops = futures_util::stream::poll_fn(move |cx| stopped.poll_recv(cx));
	let chat = talk_with(terminal, hello(), keys, stops, (40, 12), move |out: &str| drawing.send(out.to_owned()).unwrap());
	let (from_terminal, to_terminal) = app.into_split();
	(chat, Rig { typing: Some(typing), stopping, drawn, app: Some((BufReader::new(from_terminal).lines(), to_terminal)) })
}

fn runtime() -> tokio::runtime::Runtime {
	tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

impl Rig {
	fn keyboard(&self) -> &UnboundedSender<std::io::Result<Event>> {
		self.typing.as_ref().unwrap()
	}

	fn type_keys(&self, codes: impl IntoIterator<Item = KeyCode>) {
		for code in codes {
			self.keyboard().send(Ok(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)))).unwrap();
		}
	}

	fn close_keyboard(&mut self) {
		self.typing = None;
	}

	fn close_app(&mut self) {
		self.app = None;
	}

	async fn print(&mut self, text: &str) {
		self.app.as_mut().unwrap().1.write_all(print_line(text).as_bytes()).await.unwrap();
	}

	fn type_words(&self, words: &str) {
		self.type_keys(words.chars().map(KeyCode::Char));
	}

	async fn heard(&mut self) -> FromTerminal {
		let line = gs_base::clock::within(WAIT_MS, self.app.as_mut().unwrap().0.next_line()).await.expect("the terminal sent a line in time");
		FromTerminal::parse(&line.unwrap().unwrap()).unwrap()
	}

	async fn drawn_until(&mut self, words: &str) {
		let drawn = &mut self.drawn;
		gs_base::clock::within(WAIT_MS, async { while !drawn.recv().await.unwrap().contains(words) {} }).await.expect("the words were drawn in time");
	}

	/// The drawings not read yet, the last one last.
	fn last_drawn(&mut self) -> String {
		let mut last = String::new();
		while let Ok(out) = self.drawn.try_recv() {
			last = out;
		}
		last
	}
}

async fn in_time<T>(both: impl Future<Output = T>) -> T {
	gs_base::clock::within(WAIT_MS, both).await.expect("the chat ended in time")
}

#[test]
fn a_line_typed_after_a_print_counts_it() {
	runtime().block_on(async {
		let (chat, mut rig) = rig();
		let script = async {
			assert_eq!(rig.heard().await, hello());
			rig.type_keys([KeyCode::Char('n'), KeyCode::Enter]);
			assert_eq!(rig.heard().await, FromTerminal::Line { text: "n".to_owned(), shown: 0 }, "nothing was printed yet");
			rig.print("Allow it? Type y or n.\n> ").await;
			rig.drawn_until("Allow it?").await;
			rig.type_keys([KeyCode::Char('y'), KeyCode::Enter]);
			assert_eq!(rig.heard().await, FromTerminal::Line { text: "y".to_owned(), shown: 1 }, "a line typed once the print was drawn counts it");
			// The keyboard closes, and the command leaves.
			rig.close_keyboard();
		};
		let (ended, ()) = in_time(async { tokio::join!(chat, script) }).await;
		assert!(matches!(ended, Ok(code) if code == ExitCode::SUCCESS), "{ended:?}");
	});
}

#[test]
fn a_key_goes_before_a_print_that_came_with_it() {
	runtime().block_on(async {
		let (chat, mut rig) = rig();
		// The card and the answer are both waiting before the chat reads either. The yield lets the
		// runtime see the card arrive, as it has when a print and a key come together.
		rig.print("Allow it? Type y or n.\n> ").await;
		tokio::task::yield_now().await;
		rig.type_words("yes please");
		rig.type_keys([KeyCode::Enter]);
		let script = async {
			assert_eq!(rig.heard().await, hello());
			assert_eq!(rig.heard().await, FromTerminal::Line { text: "yes please".to_owned(), shown: 0 }, "the keys went first, so the card was not on screen when Enter was pressed");
			rig.close_keyboard();
		};
		let (ended, ()) = in_time(async { tokio::join!(chat, script) }).await;
		assert!(ended.is_ok(), "{ended:?}");
	});
}

#[test]
fn a_broken_keyboard_takes_the_input_away_and_keeps_the_line_still_coming() {
	runtime().block_on(async {
		let (chat, mut rig) = rig();
		let script = async {
			rig.print("A pointer holds").await;
			rig.drawn_until("A pointer holds").await;
			rig.keyboard().send(Err(std::io::Error::other("the keyboard went away"))).unwrap();
		};
		let (ended, ()) = in_time(async { tokio::join!(chat, script) }).await;
		assert_eq!(ended, Err("godspeed cannot read the keyboard: the keyboard went away".to_owned()));
		assert!(rig.last_drawn().ends_with("\u{1b}[JA pointer holds\r\n\u{1b}[?2026l"), "the input went away and the line still coming stayed, so the error prints under the chat");
	});
}

#[test]
fn a_signal_leaves_with_128_and_its_number_and_takes_the_input_away() {
	runtime().block_on(async {
		let (chat, mut rig) = rig();
		let script = async {
			rig.print("A pointer holds").await;
			rig.drawn_until("A pointer holds").await;
			rig.stopping.send(SignalKind::terminate()).unwrap();
			// The keyboard closes at the same moment: the signal goes first.
			rig.close_keyboard();
		};
		let (ended, ()) = in_time(async { tokio::join!(chat, script) }).await;
		assert_eq!(ended, Ok(ExitCode::from(143)), "SIGTERM is 15, so the shell sees 143");
		assert!(rig.last_drawn().ends_with("\u{1b}[JA pointer holds\r\n\u{1b}[?2026l"), "the input went away before the command left");
	});
}

#[test]
fn the_app_closing_the_chat_leaves_and_keeps_the_words_typed() {
	runtime().block_on(async {
		let (chat, mut rig) = rig();
		let script = async {
			assert_eq!(rig.heard().await, hello());
			rig.type_words("why");
			rig.drawn_until("> why").await;
			rig.close_app();
		};
		let (ended, ()) = in_time(async { tokio::join!(chat, script) }).await;
		assert_eq!(ended, Ok(ExitCode::SUCCESS), "the app closing the chat is no failure");
		assert!(rig.last_drawn().ends_with("\u{1b}[J> why\r\n\u{1b}[?2026l"), "the input's rules went, and the words not sent stay on the screen");
	});
}

#[test]
fn a_send_that_fails_ends_the_chat_with_the_error() {
	runtime().block_on(async {
		let (chat, mut rig) = rig();
		let script = async {
			assert_eq!(rig.heard().await, hello());
			// The app goes, and the line is typed before the chat sees it go.
			rig.close_app();
			rig.type_keys([KeyCode::Char('x'), KeyCode::Enter]);
		};
		let (ended, ()) = in_time(async { tokio::join!(chat, script) }).await;
		assert!(matches!(&ended, Err(err) if err.starts_with("the connection to godspeed broke")), "the failed send is the error the command prints: {ended:?}");
		assert!(rig.last_drawn().ends_with("\u{1b}[J▌ x\r\n\u{1b}[?2026l"), "the input went away before the error printed");
	});
}

#[test]
fn a_panic_draws_nothing_over_its_message() {
	let runtime = runtime();
	let (drawing, mut drawn) = mpsc::unbounded_channel::<String>();
	let chat = async {
		let (terminal, app) = UnixStream::pair().unwrap();
		let (typing, mut typed) = mpsc::unbounded_channel::<std::io::Result<Event>>();
		// The chat's own code panics while it handles a key.
		let keys = futures_util::stream::poll_fn(move |cx| typed.poll_recv(cx)).inspect(|event| {
			if matches!(event, Ok(Event::FocusLost)) {
				panic!("a bug in the chat");
			}
		});
		let stops = futures_util::stream::pending();
		let client = talk_with(terminal, hello(), keys, stops, (40, 12), move |out: &str| drawing.send(out.to_owned()).unwrap());
		let (_from_terminal, _to_terminal) = app.into_split();
		typing.send(Ok(Event::FocusLost)).unwrap();
		client.await
	};
	let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| runtime.block_on(chat)));
	assert!(caught.is_err(), "the chat panicked");
	let mut last = String::new();
	while let Ok(out) = drawn.try_recv() {
		last = out;
	}
	// Rust prints a panic's message before anything is dropped, so erasing the rows then would
	// take part of the message away.
	assert!(last.contains('─'), "nothing was drawn after the panic, so its message stays whole: {last:?}");
}

#[test]
fn the_terminal_is_given_back_with_the_key_flags_popped_only_when_pushed() {
	assert_eq!(taken(true), "\u{1b}[?2004h\u{1b}[>1u", "whole pastes, then the keys that tell Shift+Enter apart");
	assert_eq!(given_back(true), "\u{1b}[<1u\u{1b}[?2004l", "the key flags popped, then pastes as keys again");
	assert_eq!(taken(false), "\u{1b}[?2004h");
	assert_eq!(given_back(false), "\u{1b}[?2004l", "no flags were pushed, so none are popped");
}
