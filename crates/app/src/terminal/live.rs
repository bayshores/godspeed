//! The chat in a terminal that can move its cursor: the terminal is held raw, each key and each of
//! the app's lines goes to the chat drawn under the terminal's scrollback (`tui`), and every way
//! out, a signal included, gives the terminal back.

use std::process::ExitCode;
use std::task::Poll;

use crossterm::event::{DisableBracketedPaste, EnableBracketedPaste, Event, EventStream, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags};
use futures_util::{Stream, StreamExt as _};
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::net::UnixStream;
use tokio::signal::unix::{SignalKind, signal};

use super::out::{ansi, print, stopped_by};
use super::tui::{Then, Tui};
use super::wire::{FromTerminal, broken, send};

/// The chat in this terminal, which it holds raw until the chat ends.
pub(super) async fn talk(stream: UnixStream, hello: FromTerminal) -> Result<ExitCode, String> {
	// Listening first: a signal before it would end the command with the terminal still raw.
	let stops = stop_signals()?;
	let _raw = RawTerminal::enter()?;
	let size = crossterm::terminal::size().map_err(|err| format!("godspeed cannot read this terminal's size: {err}"))?;
	talk_with(stream, hello, EventStream::new(), stops, size, print).await
}

/// The signals that end the command: `kill` and `timeout` (SIGTERM), a closed terminal (SIGHUP),
/// and SIGINT or SIGQUIT sent from outside, since in raw mode Ctrl+C and Ctrl+\ arrive as keys.
/// Caught, they leave the loop, so the chat and the terminal are given back.
fn stop_signals() -> Result<impl Stream<Item = SignalKind> + Unpin, String> {
	let mut listening = Vec::new();
	for kind in [SignalKind::terminate(), SignalKind::hangup(), SignalKind::interrupt(), SignalKind::quit()] {
		listening.push((kind, signal(kind).map_err(|err| format!("godspeed cannot listen for signals: {err}"))?));
	}
	Ok(futures_util::stream::poll_fn(move |cx| {
		let caught = listening.iter_mut().find_map(|(kind, listener)| listener.poll_recv(cx).is_ready().then_some(*kind));
		caught.map_or(Poll::Pending, |kind| Poll::Ready(Some(kind)))
	}))
}

/// The chat between the app and the terminal: what the app sends shows above the input, and each
/// key goes to the input. The screen is drawn after every event, so a print the app sent is on it
/// before the next key is read.
async fn talk_with(stream: UnixStream, hello: FromTerminal, mut keys: impl Stream<Item = std::io::Result<Event>> + Unpin, mut stops: impl Stream<Item = SignalKind> + Unpin, size: (u16, u16), show: impl FnMut(&str)) -> Result<ExitCode, String> {
	let (from_app, mut to_app) = stream.into_split();
	let mut from_app = BufReader::new(from_app).lines();
	send(&mut to_app, &hello).await?;
	let mut chat = OnScreen { tui: Tui::new(size), show };
	loop {
		(chat.show)(&chat.tui.draw());
		let then = tokio::select! {
			// A signal goes first. Then a key goes before a print that came with it, so a line's count
			// leaves out what was not on screen when Enter was pressed.
			biased;
			Some(signal) = stops.next() => Then::Leave(stopped_by(signal)),
			event = keys.next() => match event {
				Some(event) => chat.tui.event(event.map_err(|err| format!("godspeed cannot read the keyboard: {err}"))?),
				None => Then::Leave(ExitCode::SUCCESS),
			},
			line = from_app.next_line() => match line.map_err(broken)? {
				Some(line) => {
					chat.tui.app(&line);
					Then::Stay
				}
				None => Then::Leave(ExitCode::SUCCESS),
			},
		};
		match then {
			Then::Stay => {}
			// A long paste can wait here while the app is busy writing to the terminal, so the signals
			// are heard during the send too.
			Then::Send(message) => tokio::select! {
				biased;
				Some(signal) = stops.next() => return Ok(stopped_by(signal)),
				sent = send(&mut to_app, &message) => sent?,
			},
			// The chat stays in the app.
			Then::Leave(code) => return Ok(code),
		}
	}
}

/// The chat on the screen. Dropping it takes the input away and prints the line still coming and
/// the words not sent, on every way out of the loop, so an error prints under the chat and not over
/// the input.
struct OnScreen<F: FnMut(&str)> {
	tui: Tui,
	show: F,
}

impl<F: FnMut(&str)> Drop for OnScreen<F> {
	fn drop(&mut self) {
		// Rust has printed a panic's message over the rows already, and erasing them would take part of
		// it away. The terminal is still given back (`RawTerminal`).
		if !std::thread::panicking() {
			(self.show)(&self.tui.close());
		}
	}
}

/// The terminal as the chat needs it: keys one by one, and a paste whole. Dropping it gives the
/// terminal back as it was, also when a panic unwinds.
struct RawTerminal {
	/// The terminal was asked to tell Shift+Enter from Enter, and is told to stop.
	keyboard: bool,
}

impl RawTerminal {
	fn enter() -> Result<RawTerminal, String> {
		crossterm::terminal::enable_raw_mode().map_err(|err| format!("godspeed cannot take over this terminal: {err}"))?;
		// A terminal that does not answer the question knows no enhanced keys: Ctrl+J and a
		// backslash before Enter still make a new line.
		let keyboard = crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false);
		print(&taken(keyboard));
		Ok(RawTerminal { keyboard })
	}
}

impl Drop for RawTerminal {
	fn drop(&mut self) {
		print(&given_back(self.keyboard));
		if let Err(err) = crossterm::terminal::disable_raw_mode() {
			eprintln!("godspeed could not give the terminal back as it was ({err}). Type reset to fix it.");
		}
	}
}

/// What turns on whole pastes, and the keys that tell Shift+Enter from Enter where the terminal
/// knows them.
fn taken(keyboard: bool) -> String {
	let keys = if keyboard { ansi(PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)) } else { String::new() };
	ansi(EnableBracketedPaste) + &keys
}

/// What turns them off again. The key flags are popped only when they were pushed: a pop with
/// nothing pushed would take another program's.
fn given_back(keyboard: bool) -> String {
	let keys = if keyboard { ansi(PopKeyboardEnhancementFlags) } else { String::new() };
	keys + &ansi(DisableBracketedPaste)
}

#[cfg(test)]
mod tests;
