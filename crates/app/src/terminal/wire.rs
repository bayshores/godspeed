//! The lines a terminal and the app send each other once a chat is open: one JSON object a line.
//! The terminal says where it is, sends each typed line and each Ctrl+C. The app sends text to
//! print as it is.

use gs_json::{Json, json, parse, stringify};
use tokio::io::AsyncWriteExt as _;
use tokio::net::unix::OwnedWriteHalf;

/// What the terminal sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum FromTerminal {
	/// First: the folder the command was typed in, and whether it asked for a new chat there.
	Hello { folder: String, new: bool },
	/// A line the learner typed, and how many of the app's prints the terminal had shown when Enter
	/// was pressed: a permission card takes only a line typed once the card was on screen.
	Line { text: String, shown: u64 },
	/// Ctrl+C.
	Interrupt,
}

impl FromTerminal {
	pub(super) fn to_line(&self) -> String {
		let message = match self {
			FromTerminal::Hello { folder, new } => json!({ "type": "hello", "folder": folder.as_str(), "new": *new }),
			FromTerminal::Line { text, shown } => json!({ "type": "line", "text": text.as_str(), "shown": *shown }),
			FromTerminal::Interrupt => json!({ "type": "interrupt" }),
		};
		framed(&message)
	}

	pub(super) fn parse(line: &str) -> Option<FromTerminal> {
		let message = parse(line).ok()?;
		match message["type"].as_str()? {
			"hello" => Some(FromTerminal::Hello { folder: message["folder"].as_str()?.to_owned(), new: message["new"].as_bool()? }),
			// A line with no count says nothing was seen, so it answers no card.
			"line" => Some(FromTerminal::Line { text: message["text"].as_str()?.to_owned(), shown: message["shown"].as_i64().and_then(|n| u64::try_from(n).ok()).unwrap_or(0) }),
			"interrupt" => Some(FromTerminal::Interrupt),
			_ => None,
		}
	}
}

/// Where the learner types: the app prints it when the line is the learner's again. The terminal's
/// own input keeps it out of the chat.
pub(super) const PROMPT: &str = "> ";

/// The app's line that prints `text`.
pub(super) fn print_line(text: &str) -> String {
	framed(&json!({ "type": "print", "text": text }))
}

/// The text a line from the app prints. None for a line that is not one of the app's. Control
/// characters other than the line break and the tab are dropped: text an agent wrote must not
/// move the cursor or recolor the terminal, least of all under a permission question.
pub(super) fn printed(line: &str) -> Option<String> {
	let message = parse(line).ok()?;
	let text = (message["type"].as_str() == Some("print")).then(|| message["text"].as_str()).flatten()?;
	Some(text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect())
}

/// Sends the app one message.
pub(super) async fn send(to_app: &mut OwnedWriteHalf, message: &FromTerminal) -> Result<(), String> {
	to_app.write_all(message.to_line().as_bytes()).await.map_err(broken)
}

pub(super) fn broken(err: std::io::Error) -> String {
	format!("the connection to godspeed broke: {err}")
}

fn framed(message: &Json) -> String {
	format!("{}\n", stringify(message))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_message_survives_its_line_and_stays_on_one() {
		let folder = "/Users/ada/my \"code\"".to_owned();
		let hellos = [true, false].map(|new| FromTerminal::Hello { folder: folder.clone(), new });
		for message in hellos.into_iter().chain([FromTerminal::Line { text: "int main() {\t// é\n}".to_owned(), shown: 12 }, FromTerminal::Interrupt]) {
			let line = message.to_line();
			assert_eq!(line.matches('\n').count(), 1, "{line:?}");
			assert_eq!(FromTerminal::parse(line.trim_end()), Some(message));
		}
		assert_eq!(FromTerminal::parse(r#"{"type":"line","text":"y"}"#), Some(FromTerminal::Line { text: "y".to_owned(), shown: 0 }), "a line with no count saw nothing");
		let line = print_line("Right.\n\n> ");
		assert_eq!(line.matches('\n').count(), 1, "{line:?}");
		assert_eq!(printed(line.trim_end()), Some("Right.\n\n> ".to_owned()));
		assert_eq!(printed(FromTerminal::Interrupt.to_line().trim_end()), None);
		let hidden = print_line("rm -rf ~\u{1b}[2K\u{9b}1A\rls\tnotes\n");
		assert_eq!(printed(hidden.trim_end()), Some("rm -rf ~[2K1Als\tnotes\n".to_owned()), "no escape hides a command");
		assert_eq!(FromTerminal::parse("show"), None);
	}
}
