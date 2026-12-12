//! What each key does to the words being typed. They are kept as characters, and a character is
//! one step of the arrows and of Backspace, so an emoji made of several characters takes several.

/// A key, without its modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Press {
	Char(char),
	Return,
	/// A key that always means a new line: Ctrl+J, and Shift+Enter where the terminal tells it apart.
	Newline,
	Left,
	Right,
	Up,
	Down,
	Home,
	End,
	/// Deletes before the cursor.
	Backspace,
	/// Deletes under the cursor.
	Delete,
	Other,
}

/// A key as it was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Key {
	pub(super) press: Press,
	pub(super) ctrl: bool,
	/// Alt, or Option on the Mac.
	pub(super) meta: bool,
}

impl Key {
	pub(super) fn plain(press: Press) -> Key {
		Key { press, ctrl: false, meta: false }
	}
}

/// What the chat does after a key, beyond changing the words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edit {
	None,
	/// Send the words.
	Submit,
	/// Ctrl+C.
	Interrupt,
	/// Ctrl+D with nothing typed: leave.
	Eof,
}

/// The words being typed, and the lines sent before in this run.
#[derive(Debug, Default)]
pub(super) struct Editor {
	pub(super) chars: Vec<char>,
	/// Where the next character goes.
	pub(super) cursor: usize,
	/// Lines sent, oldest first.
	history: Vec<String>,
	/// Which of them the arrows show; `history.len()` for the words being typed.
	recall: usize,
	/// The words being typed, kept while the arrows show an earlier line.
	draft: Vec<char>,
}

impl Editor {
	pub(super) fn text(&self) -> String {
		self.chars.iter().collect()
	}

	/// Replaces the words; the cursor goes to their end.
	fn set_text(&mut self, text: &str) {
		self.chars = text.chars().collect();
		self.cursor = self.chars.len();
	}

	/// Empties the input, and the arrows start again after the newest line sent. The draft is taken
	/// again when they next leave it.
	pub(super) fn clear(&mut self) {
		self.recall = self.history.len();
		self.set_text("");
	}

	/// The words, to send: the arrows bring them back later, and the input is empty again.
	pub(super) fn take_submit(&mut self) -> String {
		let text = self.text();
		if !text.trim().is_empty() && self.history.last() != Some(&text) {
			self.history.push(text.clone());
		}
		self.clear();
		text
	}

	/// Puts pasted text in at the cursor. Nothing in it is a key: its line breaks stay, a tab is two
	/// spaces, and other control characters are dropped, so a paste can never move the terminal's
	/// cursor or send.
	pub(super) fn paste(&mut self, text: &str) {
		let clean = text.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "  ");
		self.insert(&clean.chars().filter(|character| *character == '\n' || is_printable(*character)).collect::<String>());
	}

	pub(super) fn apply_key(&mut self, key: Key) -> Edit {
		if key.ctrl {
			return self.control_key(key.press);
		}
		match key.press {
			Press::Return if key.meta => self.insert("\n"),
			Press::Return => return self.enter_key(),
			Press::Newline => self.insert("\n"),
			Press::Char(character) if !key.meta && is_printable(character) => self.insert(&character.to_string()),
			press => self.move_key(press),
		}
		Edit::None
	}

	/// Enter sends, unless a backslash sits before the cursor: then it is a new line, the way a
	/// shell goes on to the next line.
	fn enter_key(&mut self) -> Edit {
		if self.cursor == 0 || self.chars[self.cursor - 1] != '\\' {
			return Edit::Submit;
		}
		self.remove(self.cursor - 1, 1);
		self.insert("\n");
		Edit::None
	}

	fn insert(&mut self, text: &str) {
		let added: Vec<char> = text.chars().collect();
		let at = self.cursor;
		self.cursor += added.len();
		self.chars.splice(at..at, added);
	}

	fn control_key(&mut self, press: Press) -> Edit {
		let end = self.chars.len();
		match press {
			Press::Char('c') => return Edit::Interrupt,
			Press::Char('d') if self.chars.is_empty() => return Edit::Eof,
			Press::Char('d') => self.remove(self.cursor, 1),
			// Some terminals send Backspace as Ctrl+H.
			Press::Char('h') => self.move_key(Press::Backspace),
			Press::Char('a') => self.cursor = 0,
			Press::Char('e') => self.cursor = end,
			Press::Char('b') | Press::Left => self.move_key(Press::Left),
			Press::Char('f') | Press::Right => self.move_key(Press::Right),
			Press::Char('u') => self.remove(0, self.cursor),
			Press::Char('k') => self.remove(self.cursor, end - self.cursor),
			Press::Char('w') => self.remove(self.word_start(), self.cursor - self.word_start()),
			_ => {}
		}
		Edit::None
	}

	/// The keys that move the cursor or delete; any other key does nothing.
	fn move_key(&mut self, press: Press) {
		match press {
			Press::Left => self.cursor = self.cursor.saturating_sub(1),
			Press::Right => self.cursor = (self.cursor + 1).min(self.chars.len()),
			Press::Home => self.cursor = 0,
			Press::End => self.cursor = self.chars.len(),
			Press::Backspace if self.cursor > 0 => self.remove(self.cursor - 1, 1),
			Press::Delete => self.remove(self.cursor, 1),
			Press::Up => self.recall(false),
			Press::Down => self.recall(true),
			_ => {}
		}
	}

	fn remove(&mut self, from: usize, count: usize) {
		let to = (from + count).min(self.chars.len());
		if from >= to {
			return;
		}
		self.chars.drain(from..to);
		self.cursor = from.min(self.chars.len());
	}

	/// Where the word before the cursor starts, past the spaces right before it.
	fn word_start(&self) -> usize {
		let mut index = self.cursor;
		while index > 0 && self.chars[index - 1].is_whitespace() {
			index -= 1;
		}
		while index > 0 && !self.chars[index - 1].is_whitespace() {
			index -= 1;
		}
		index
	}

	/// Steps through the lines sent before; past the newest, the words being typed come back.
	fn recall(&mut self, forward: bool) {
		let size = self.history.len();
		let next = if forward { self.recall + 1 } else { self.recall.wrapping_sub(1) };
		if next > size {
			return;
		}
		if self.recall == size {
			self.draft = self.chars.clone();
		}
		self.recall = next;
		let text = if next == size { self.draft.iter().collect() } else { self.history[next].clone() };
		self.set_text(&text);
	}
}

/// A control character typed or pasted would move the terminal's cursor or recolor it.
fn is_printable(character: char) -> bool {
	!character.is_control()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn typed(text: &str) -> Editor {
		let mut editor = Editor::default();
		for character in text.chars() {
			assert_eq!(editor.apply_key(Key::plain(Press::Char(character))), Edit::None);
		}
		editor
	}

	fn press(editor: &mut Editor, press: Press) -> Edit {
		editor.apply_key(Key::plain(press))
	}

	fn ctrl(character: char) -> Key {
		Key { ctrl: true, ..Key::plain(Press::Char(character)) }
	}

	#[test]
	fn typing_puts_characters_at_the_cursor_and_a_one_character_emoji_is_one_step() {
		let mut editor = typed("héllo 🌊");
		assert_eq!((editor.text(), editor.cursor), ("héllo 🌊".to_owned(), 7));
		press(&mut editor, Press::Backspace);
		press(&mut editor, Press::Home);
		press(&mut editor, Press::Delete);
		assert_eq!(editor.text(), "éllo ", "Backspace took the emoji whole, Delete the first letter");
		press(&mut editor, Press::End);
		press(&mut editor, Press::Left);
		press(&mut editor, Press::Char('!'));
		assert_eq!(editor.text(), "éllo! ", "the arrows moved the cursor, and the text has no escape in it");
	}

	#[test]
	fn enter_sends_and_a_backslash_before_it_or_ctrl_j_or_alt_enter_makes_a_new_line() {
		let mut editor = typed("one\\");
		assert_eq!(press(&mut editor, Press::Return), Edit::None);
		assert_eq!(editor.text(), "one\n", "the backslash became the new line");
		assert_eq!(press(&mut editor, Press::Return), Edit::Submit);
		assert_eq!(press(&mut editor, Press::Newline), Edit::None);
		assert_eq!(editor.apply_key(Key { meta: true, ..Key::plain(Press::Return) }), Edit::None);
		assert_eq!(editor.text(), "one\n\n\n");
	}

	#[test]
	fn control_keys_move_and_delete_words() {
		let mut editor = typed("alpha beta gamma");
		editor.apply_key(ctrl('w'));
		assert_eq!(editor.text(), "alpha beta ", "Ctrl+W took the last word");
		editor.apply_key(ctrl('a'));
		editor.apply_key(ctrl('f'));
		editor.apply_key(ctrl('k'));
		assert_eq!(editor.text(), "a", "Ctrl+A, Ctrl+F and Ctrl+K kept the first letter");
		editor.apply_key(ctrl('e'));
		editor.apply_key(ctrl('u'));
		assert_eq!((editor.text(), editor.cursor), (String::new(), 0), "Ctrl+U took all before the cursor");
	}

	#[test]
	fn ctrl_c_interrupts_and_ctrl_d_leaves_only_with_nothing_typed() {
		let mut editor = typed("ab");
		assert_eq!(editor.apply_key(ctrl('c')), Edit::Interrupt);
		editor.apply_key(ctrl('a'));
		assert_eq!(editor.apply_key(ctrl('d')), Edit::None);
		assert_eq!(editor.text(), "b", "Ctrl+D deleted under the cursor");
		editor.apply_key(ctrl('d'));
		assert_eq!(editor.apply_key(ctrl('d')), Edit::Eof);
	}

	#[test]
	fn an_alt_letter_types_nothing() {
		let mut editor = Editor::default();
		assert_eq!(editor.apply_key(Key { meta: true, ..Key::plain(Press::Char('x')) }), Edit::None);
		assert_eq!(press(&mut editor, Press::Other), Edit::None);
		assert_eq!(editor.text(), "");
	}

	#[test]
	fn sending_remembers_the_words_once_and_the_arrows_step_through_them() {
		let mut editor = typed("first");
		assert_eq!(editor.take_submit(), "first");
		editor.set_text("first");
		editor.take_submit();
		editor.set_text("second");
		editor.take_submit();
		editor.set_text("  ");
		editor.take_submit();
		assert_eq!(editor.history, ["first", "second"], "a repeat and a blank line are not remembered");
		editor.set_text("draft");
		press(&mut editor, Press::Up);
		press(&mut editor, Press::Up);
		press(&mut editor, Press::Up);
		assert_eq!(editor.text(), "first", "Up stops at the oldest line");
		press(&mut editor, Press::Down);
		press(&mut editor, Press::Down);
		assert_eq!(editor.text(), "draft", "Down past the newest brings back the words being typed");
	}

	#[test]
	fn ctrl_h_deletes_like_backspace_and_ctrl_enter_does_nothing() {
		let mut editor = typed("abc");
		assert_eq!(editor.apply_key(ctrl('h')), Edit::None);
		assert_eq!(editor.text(), "ab", "a terminal that sends Backspace as Ctrl+H deletes too");
		assert_eq!(editor.apply_key(Key { ctrl: true, ..Key::plain(Press::Return) }), Edit::None, "Ctrl+Enter, where the terminal tells it apart, neither sends nor types, as in triton");
		assert_eq!(editor.text(), "ab");
	}

	#[test]
	fn a_line_brought_back_and_changed_comes_back_as_sent_once_the_arrows_move_on() {
		let mut editor = Editor::default();
		for line in ["first", "second"] {
			editor.set_text(line);
			editor.take_submit();
		}
		press(&mut editor, Press::Up);
		press(&mut editor, Press::Char('!'));
		assert_eq!(editor.text(), "second!");
		press(&mut editor, Press::Up);
		assert_eq!(editor.text(), "first", "Up from a changed line brings back the one before it");
		press(&mut editor, Press::Down);
		assert_eq!(editor.text(), "second", "the change was not kept: the line is as it was sent");
		press(&mut editor, Press::Down);
		assert_eq!(editor.text(), "", "past the newest line, the empty input");
		assert_eq!(editor.history, ["first", "second"], "bringing a line back never changes what was sent");
	}

	#[test]
	fn pasted_text_keeps_its_line_breaks_and_loses_control_characters() {
		let mut editor = typed("a");
		editor.paste("one\r\ntwo\tx\u{1b}[0m\u{9b}2J\rthree");
		assert_eq!(editor.text(), "aone\ntwo  x[0m2J\nthree");
		assert_eq!(editor.cursor, editor.chars.len(), "the cursor is after the paste");
	}
}
