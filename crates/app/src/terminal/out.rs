//! What the chat command writes to the terminal: its one writer, the escape codes it sends, and its
//! exit code when a signal stops it.

use std::io::Write as _;
use std::process::ExitCode;

use tokio::signal::unix::SignalKind;

/// The shell's exit code for a command a signal stopped: 128 and the signal's number. Ctrl+C is
/// SIGINT, so 130.
pub(super) fn stopped_by(signal: SignalKind) -> ExitCode {
	u8::try_from(128 + signal.as_raw_value()).map_or(ExitCode::FAILURE, ExitCode::from)
}

/// A crossterm command as the escape code it writes, to go out with the rest through `print`.
pub(super) fn ansi(command: impl crossterm::Command) -> String {
	let mut code = String::new();
	// Writing to a String cannot fail.
	let _ = command.write_ansi(&mut code);
	code
}

#[expect(clippy::disallowed_methods, reason = "the chat, or the usage, is what the command was run to print")]
pub(crate) fn print(text: &str) {
	let mut out = std::io::stdout().lock();
	// A closed terminal has nowhere to print; the next read of the keyboard ends the run.
	let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
}
