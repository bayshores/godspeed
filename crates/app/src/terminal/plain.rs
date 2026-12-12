//! The chat as plain lines, for a keyboard or a screen that is not a terminal (a pipe, a file) and
//! for a terminal that cannot move its cursor (`TERM=dumb`): the terminal's own line editing sends
//! each typed line, the tty's Ctrl+C is sent on, and what the app sends prints as it comes.

use std::process::ExitCode;

use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::net::UnixStream;
use tokio::signal::unix::{SignalKind, signal};

use super::out::{print, stopped_by};
use super::wire::{FromTerminal, broken, printed, send};

pub(super) async fn talk(stream: UnixStream, hello: FromTerminal) -> Result<ExitCode, String> {
	let (from_app, mut to_app) = stream.into_split();
	let mut from_app = BufReader::new(from_app).lines();
	let mut keyboard = BufReader::new(tokio::io::stdin()).lines();
	let mut interrupts = signal(SignalKind::interrupt()).map_err(broken)?;
	send(&mut to_app, &hello).await?;
	// A Ctrl+C the app has not answered yet: a second one leaves at once. The input's own copy of this
	// rule is `Tui::unanswered`.
	let mut unanswered = false;
	// How many of the app's prints are on screen; each typed line says so.
	let mut shown: u64 = 0;
	loop {
		tokio::select! {
			// A typed line goes out before a print that came with it, so its count leaves out what
			// was not on screen when Enter was pressed.
			biased;
			line = keyboard.next_line() => match line.map_err(broken)? {
				Some(text) => send(&mut to_app, &FromTerminal::Line { text, shown }).await?,
				// Ctrl+D leaves. The chat stays in the app.
				None => return Ok(ExitCode::SUCCESS),
			},
			line = from_app.next_line() => {
				let Some(line) = line.map_err(broken)? else { return Ok(ExitCode::SUCCESS) };
				unanswered = false;
				if let Some(text) = printed(&line) {
					print(&text);
					shown += 1;
				}
			}
			_ = interrupts.recv() => {
				if unanswered {
					return Ok(stopped_by(SignalKind::interrupt()));
				}
				unanswered = true;
				send(&mut to_app, &FromTerminal::Interrupt).await?;
			}
		}
	}
}
