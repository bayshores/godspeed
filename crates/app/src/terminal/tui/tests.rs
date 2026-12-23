//! The chat in the terminal: keys and the app's lines in, the screen they leave out.

use std::collections::BTreeSet;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

use super::*;
use crate::terminal::wire::print_line;

/// A terminal for the tests, holding what was written to it: the scrollback, then the rows under
/// it, and the cursor. Endless unless given a size; with one, a row wraps when a character comes
/// after its last column, and the cursor cannot go up past the window's top row, as in a real
/// terminal. It knows the codes the chat writes and no others.
#[derive(Default)]
struct FakeTerminal {
	rows: Vec<String>,
	row: usize,
	col: usize,
	/// The rows the terminal itself wrapped off the end of the row above.
	wrapped: BTreeSet<usize>,
	/// Columns and rows of the window.
	size: Option<(usize, usize)>,
	/// The window's first row; the rows above it are the scrollback.
	top: usize,
	/// Inside a synchronized update.
	updating: bool,
}

/// What a terminal does with the rows it holds when its window gets another width.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rewraps {
	EveryRow,
	/// VS Code's terminal cuts the row the cursor is on and wraps the others.
	AllButTheCursors,
	/// xterm cuts every row.
	Nothing,
}

impl FakeTerminal {
	fn sized(columns: usize, rows: usize) -> FakeTerminal {
		FakeTerminal { size: Some((columns, rows)), ..FakeTerminal::default() }
	}

	/// The window takes a new number of rows. The rows written stay where they are, and the cursor
	/// with them.
	fn resize_rows(&mut self, rows: usize) {
		let (columns, _) = self.size.unwrap();
		self.size = Some((columns, rows));
	}

	/// The window takes a new number of columns. A row that is wrapped takes its cursor with it, and
	/// the pieces of a row wrapped before are joined first.
	fn resize_columns(&mut self, columns: usize, rewraps: Rewraps) {
		let (_, height) = self.size.unwrap();
		self.size = Some((columns, height));
		// Each row as it was written, and the cursor's place in it.
		let mut written: Vec<(String, Option<usize>)> = Vec::new();
		for (index, row) in self.rows.iter().enumerate() {
			if !self.wrapped.contains(&index) {
				written.push((String::new(), None));
			}
			let (text, cursor) = written.last_mut().unwrap();
			if index == self.row {
				*cursor = Some(text.chars().count() + self.col);
			}
			text.push_str(row);
		}
		self.rows.clear();
		self.wrapped.clear();
		for (text, cursor) in written {
			let chars: Vec<char> = text.chars().collect();
			let cut = rewraps == Rewraps::Nothing || (rewraps == Rewraps::AllButTheCursors && cursor.is_some());
			let pieces = if cut { 1 } else { chars.len().div_ceil(columns).max(1) };
			let first = self.rows.len();
			self.rows.extend((0..pieces).map(|piece| chars.iter().skip(piece * columns).take(columns).collect::<String>()));
			self.wrapped.extend(first + 1..first + pieces);
			if let Some(at) = cursor {
				let piece = (at / columns).min(pieces - 1);
				(self.row, self.col) = (first + piece, (at - piece * columns).min(columns));
			}
		}
		self.top = self.rows.len().saturating_sub(height);
	}

	/// Writes `out`: text, and the cursor moves, the erase and the synchronized updates the chat uses.
	fn write(&mut self, out: &str) {
		let mut rest = out;
		while let Some(character) = rest.chars().next() {
			if let Some(after) = rest.strip_prefix("\u{1b}[") {
				let (private, after) = after.strip_prefix('?').map_or((false, after), |after| (true, after));
				let digits = after.bytes().take_while(u8::is_ascii_digit).count();
				let code = after[digits..].chars().next().unwrap();
				let count: usize = after[..digits].parse().unwrap_or(1);
				match (private, count, code) {
					(true, 2026, 'h') => self.updating = true,
					(true, 2026, 'l') => self.updating = false,
					(false, _, 'A') => self.row = self.row.saturating_sub(count).max(self.top),
					(false, _, 'C') => self.col = self.size.map_or(self.col + count, |(columns, _)| (self.col + count).min(columns - 1)),
					(false, _, 'J') => {
						self.rows.truncate(self.row + 1);
						self.wrapped.retain(|row| *row <= self.row);
						let col = self.col;
						let line = self.line();
						*line = line.chars().take(col).collect();
					}
					_ => panic!("the chat wrote a code the test does not know: {code}"),
				}
				rest = &after[digits + code.len_utf8()..];
				continue;
			}
			match character {
				'\r' => self.col = 0,
				'\n' => self.down(),
				_ => {
					if self.size.is_some_and(|(columns, _)| self.col >= columns) {
						self.down();
						self.col = 0;
						self.wrapped.insert(self.row);
					}
					let col = self.col;
					let line = self.line();
					let mut chars: Vec<char> = line.chars().collect();
					chars.resize(chars.len().max(col), ' ');
					if col < chars.len() {
						chars[col] = character;
					} else {
						chars.push(character);
					}
					*line = chars.into_iter().collect();
					self.col += 1;
				}
			}
			rest = &rest[character.len_utf8()..];
		}
		assert!(!self.updating, "a write leaves no synchronized update open");
	}

	/// To the next row; past the window's last row, the window scrolls.
	fn down(&mut self) {
		self.row += 1;
		if let Some((_, rows)) = self.size {
			self.top = self.top.max((self.row + 1).saturating_sub(rows));
		}
	}

	fn line(&mut self) -> &mut String {
		if self.rows.len() <= self.row {
			self.rows.resize(self.row + 1, String::new());
		}
		&mut self.rows[self.row]
	}

	/// The rows, the scrollback included, and the cursor's place.
	fn shows(&self) -> (Vec<&str>, (usize, usize)) {
		(self.rows.iter().map(String::as_str).collect(), (self.row, self.col))
	}
}

/// A chat on a screen 20 columns wide and 12 rows high, drawn once.
fn opened() -> (Tui, FakeTerminal) {
	let (mut tui, mut terminal) = (Tui::new((20, 12)), FakeTerminal::default());
	terminal.write(&tui.draw());
	(tui, terminal)
}

fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
	Event::Key(KeyEvent::new(code, modifiers))
}

fn press(tui: &mut Tui, code: KeyCode) -> Then {
	tui.event(key(code, KeyModifiers::NONE))
}

fn kind(tui: &mut Tui, text: &str) {
	for character in text.chars() {
		assert!(matches!(press(tui, KeyCode::Char(character)), Then::Stay), "typing {character:?} sent nothing");
	}
}

fn ctrl(tui: &mut Tui, character: char) -> Then {
	tui.event(key(KeyCode::Char(character), KeyModifiers::CONTROL))
}

fn sent(then: Then) -> FromTerminal {
	match then {
		Then::Send(message) => message,
		other => panic!("nothing was sent: {other:?}"),
	}
}

const RULE: &str = "───────────────────";

#[test]
fn a_print_while_typing_lands_above_the_rule_and_the_words_stay() {
	let (mut tui, mut terminal) = opened();
	kind(&mut tui, "what is");
	terminal.write(&tui.draw());
	tui.app(&print_line("Pointers hold\n"));
	terminal.write(&tui.draw());
	assert_eq!(terminal.shows(), (vec!["Pointers hold", RULE, "> what is", RULE], (2, 9)), "the print went above the rule and the typed words stayed whole");
	kind(&mut tui, "?");
	terminal.write(&tui.draw());
	assert_eq!(sent(press(&mut tui, KeyCode::Enter)), FromTerminal::Line { text: "what is?".to_owned(), shown: 1 });
}

#[test]
fn a_paste_of_three_lines_is_one_line_on_the_wire() {
	let (mut tui, mut terminal) = opened();
	assert!(matches!(tui.event(Event::Paste("int x;\r\nx++;\nreturn x;".to_owned())), Then::Stay), "a paste sends nothing");
	terminal.write(&tui.draw());
	assert_eq!(terminal.shows().0, [RULE, "> int x;", "  x++;", "  return x;", RULE], "the paste sits in the input whole");
	assert_eq!(sent(press(&mut tui, KeyCode::Enter)), FromTerminal::Line { text: "int x;\nx++;\nreturn x;".to_owned(), shown: 0 });
	terminal.write(&tui.draw());
	assert_eq!(terminal.shows().0, ["▌ int x;", "▌ x++;", "▌ return x;", RULE, "> ", RULE], "what was sent stays in the chat with a bar");
}

#[test]
fn ctrl_c_with_words_clears_them_and_sends_nothing() {
	let (mut tui, mut terminal) = opened();
	kind(&mut tui, "oops");
	assert!(matches!(ctrl(&mut tui, 'c'), Then::Stay), "Ctrl+C with words typed sends nothing");
	terminal.write(&tui.draw());
	assert_eq!(terminal.shows().0, [RULE, "> ", RULE], "the words are gone");
	assert_eq!(sent(ctrl(&mut tui, 'c')), FromTerminal::Interrupt, "with nothing typed it stops the teacher");
	assert!(matches!(ctrl(&mut tui, 'c'), Then::Leave(code) if code == ExitCode::from(130)), "a second one the app has not answered leaves, as Ctrl+C does in a shell");
}

#[test]
fn ctrl_c_and_ctrl_d_work_on_a_russian_keyboard_layout() {
	let (mut tui, _) = opened();
	kind(&mut tui, "привет");
	assert!(matches!(ctrl(&mut tui, '\u{441}'), Then::Stay));
	assert_eq!(tui.editor.text(), "", "the key marked C is Ctrl+C on any layout");
	assert_eq!(sent(ctrl(&mut tui, '\u{441}')), FromTerminal::Interrupt);
	assert!(matches!(ctrl(&mut tui, '\u{441}'), Then::Leave(code) if code == ExitCode::from(130)));

	let (mut tui, _) = opened();
	assert!(matches!(ctrl(&mut tui, '\u{432}'), Then::Leave(code) if code == ExitCode::SUCCESS), "the key marked D leaves with nothing typed");
}

#[test]
fn ctrl_c_on_a_line_brought_back_starts_the_arrows_again_after_the_newest_line() {
	let (mut tui, _) = opened();
	for line in ["first", "second"] {
		kind(&mut tui, line);
		sent(press(&mut tui, KeyCode::Enter));
	}
	kind(&mut tui, "draft");
	press(&mut tui, KeyCode::Up);
	press(&mut tui, KeyCode::Up);
	assert_eq!(tui.editor.text(), "first");
	assert!(matches!(ctrl(&mut tui, 'c'), Then::Stay));
	press(&mut tui, KeyCode::Up);
	assert_eq!(tui.editor.text(), "second", "Up after Ctrl+C brings back the newest line");
	press(&mut tui, KeyCode::Down);
	assert_eq!(tui.editor.text(), "", "Down past the newest line brings back the empty input, not the words before Ctrl+C");
}

#[test]
fn an_answered_ctrl_c_needs_another_two_to_leave_and_ctrl_d_leaves_with_nothing_typed() {
	let (mut tui, _) = opened();
	assert_eq!(sent(ctrl(&mut tui, 'c')), FromTerminal::Interrupt);
	tui.app(&print_line("Stopped.\n"));
	assert_eq!(sent(ctrl(&mut tui, 'c')), FromTerminal::Interrupt, "the app answered, so this one only stops");
	kind(&mut tui, "x");
	assert!(matches!(ctrl(&mut tui, 'd'), Then::Stay), "Ctrl+D with words typed deletes");
	press(&mut tui, KeyCode::Backspace);
	assert!(matches!(ctrl(&mut tui, 'd'), Then::Leave(code) if code == ExitCode::SUCCESS));
}

#[test]
fn an_arrow_never_reaches_the_text() {
	let (mut tui, _) = opened();
	kind(&mut tui, "ab");
	press(&mut tui, KeyCode::Left);
	kind(&mut tui, "X");
	press(&mut tui, KeyCode::Home);
	kind(&mut tui, ">");
	assert_eq!(sent(press(&mut tui, KeyCode::Enter)), FromTerminal::Line { text: ">aXb".to_owned(), shown: 0 }, "the arrows moved the cursor and typed nothing");
	press(&mut tui, KeyCode::Up);
	assert_eq!(sent(press(&mut tui, KeyCode::Enter)), FromTerminal::Line { text: ">aXb".to_owned(), shown: 0 }, "Up brought back the line sent");
}

#[test]
fn a_new_line_key_makes_a_second_line_and_enter_sends_both() {
	let (mut tui, mut terminal) = opened();
	kind(&mut tui, "one");
	assert!(matches!(tui.event(key(KeyCode::Enter, KeyModifiers::SHIFT)), Then::Stay));
	kind(&mut tui, "two\\");
	assert!(matches!(press(&mut tui, KeyCode::Enter), Then::Stay), "a backslash before Enter makes a new line");
	ctrl(&mut tui, 'j');
	kind(&mut tui, "three");
	terminal.write(&tui.draw());
	assert_eq!(terminal.shows().0, [RULE, "> one", "  two", "  ", "  three", RULE]);
	assert_eq!(sent(press(&mut tui, KeyCode::Enter)), FromTerminal::Line { text: "one\ntwo\n\nthree".to_owned(), shown: 0 });
}

#[test]
fn the_apps_prompt_stays_out_of_the_chat_and_each_print_counts() {
	let (mut tui, mut terminal) = opened();
	tui.app(&print_line("Which space?\n  1. CSE 29\n> "));
	tui.app(&print_line("> "));
	tui.app(r#"{"type":"other"}"#);
	terminal.write(&tui.draw());
	assert_eq!(terminal.shows().0, ["Which space?", "  1. CSE 29", RULE, "> ", RULE], "no prompt in the chat");
	kind(&mut tui, "1");
	assert_eq!(sent(press(&mut tui, KeyCode::Enter)), FromTerminal::Line { text: "1".to_owned(), shown: 2 }, "both prints count, the other line does not");
}

#[test]
fn a_line_still_coming_shows_above_the_input_and_goes_into_the_chat_when_it_ends() {
	let (mut tui, mut terminal) = opened();
	tui.app(&print_line("A pointer holds an "));
	terminal.write(&tui.draw());
	assert_eq!(terminal.shows().0, ["A pointer holds an ", RULE, "> ", RULE], "the words so far, above the input");
	tui.app(&print_line("address of memory."));
	terminal.write(&tui.draw());
	assert_eq!(terminal.shows().0, ["A pointer holds an a", "ddress of memory.", RULE, "> ", RULE], "wrapped where the terminal wraps");
	tui.app(&print_line("\n\n"));
	terminal.write(&tui.draw());
	assert_eq!(terminal.shows().0, ["A pointer holds an address of memory.", "", RULE, "> ", RULE], "the ended line is the terminal's own");
}

#[test]
fn words_sent_while_the_teacher_writes_go_under_the_words_so_far() {
	let (mut tui, mut terminal) = opened();
	tui.app(&print_line("A pointer"));
	kind(&mut tui, "why");
	sent(press(&mut tui, KeyCode::Enter));
	tui.app(&print_line(" holds an address.\n"));
	terminal.write(&tui.draw());
	assert_eq!(terminal.shows().0, ["A pointer", "▌ why", " holds an address.", RULE, "> ", RULE]);
}

#[test]
fn a_line_taller_than_the_room_left_shows_its_last_rows() {
	let (mut tui, mut terminal) = (Tui::new((10, 6)), FakeTerminal::default());
	tui.app(&print_line(&"abcdefghij".repeat(4)));
	terminal.write(&tui.draw());
	assert_eq!(terminal.shows().0, ["abcdefghij", "abcdefghij", "─────────", "> ", "─────────"], "two rows fit above the input of three rows in six");
}

/// A chat drawn in a window `columns` wide and 12 rows high: a line the app printed, the line
/// `coming`, and `words` typed. `rewraps` is what the chat takes its terminal for.
fn chat(columns: u16, rewraps: bool, (coming, words): (&str, &str)) -> (Tui, FakeTerminal) {
	let (mut tui, mut terminal) = (Tui::in_terminal((columns, 12), rewraps), FakeTerminal::sized(usize::from(columns), 12));
	tui.app(&print_line("Which file?\n"));
	tui.app(&print_line(coming));
	kind(&mut tui, words);
	terminal.write(&tui.draw());
	(tui, terminal)
}

fn resize(tui: &mut Tui, terminal: &mut FakeTerminal, columns: u16, rewraps: Rewraps) {
	terminal.resize_columns(usize::from(columns), rewraps);
	tui.event(Event::Resize(columns, 12));
}

#[test]
fn a_narrower_window_draws_the_rows_again_at_its_width_and_leaves_no_copies() {
	// Three rows of words at 40 columns, and two of the line still coming.
	let long_words = format!("{}{}{}", "a".repeat(37), "b".repeat(37), "c".repeat(10));
	let long_line = "abcdefghij".repeat(8);
	for typed in [("", "hi"), ("", long_words.as_str()), (long_line.as_str(), "hi")] {
		for (columns, rewraps) in [39, 30, 20].into_iter().flat_map(|columns| [Rewraps::EveryRow, Rewraps::AllButTheCursors].map(|rewraps| (columns, rewraps))) {
			let (mut tui, mut terminal) = chat(40, true, typed);
			assert_eq!(tui.draw(), "", "nothing changed, so nothing is written");
			resize(&mut tui, &mut terminal, columns, rewraps);
			terminal.write(&tui.draw());
			assert_eq!(terminal.shows(), chat(columns, true, typed).1.shows(), "{columns} columns: as in a chat opened at that width");
		}
	}
}

#[test]
fn a_cursors_row_that_wraps_never_costs_a_line_of_the_chat() {
	let words = "a".repeat(34);
	let typed = ("", words.as_str());
	let (_, opened) = chat(20, true, typed);
	let (mut tui, mut terminal) = chat(40, true, typed);
	resize(&mut tui, &mut terminal, 20, Rewraps::AllButTheCursors);
	terminal.write(&tui.draw());
	assert_eq!(terminal.shows(), opened.shows(), "a terminal that leaves the cursor's row alone keeps no copy");

	let (mut tui, mut terminal) = chat(40, true, typed);
	resize(&mut tui, &mut terminal, 20, Rewraps::EveryRow);
	terminal.write(&tui.draw());
	let (rows, _) = terminal.shows();
	assert_eq!(rows[..2], ["Which file?", "────────────────────"], "one that wraps it keeps a piece of the rule, and the chat");
	assert_eq!(rows[2..], opened.shows().0[1..]);
}

#[test]
fn a_terminal_that_cuts_its_rows_off_keeps_the_chat_when_it_gets_narrower() {
	let typed = ("The teacher is still writing this", "hi");
	let (mut tui, mut terminal) = chat(40, false, typed);
	resize(&mut tui, &mut terminal, 20, Rewraps::Nothing);
	terminal.write(&tui.draw());
	assert_eq!(terminal.shows(), chat(20, false, typed).1.shows());
}

#[test]
fn only_the_width_at_the_next_drawing_counts() {
	let line = "abcdefghij".repeat(8);
	let typed = (line.as_str(), "hi");
	// Narrower twice, narrower and back, narrower and then wider than before, and wider.
	for widths in [vec![30, 20], vec![20, 40], vec![20, 60], vec![60]] {
		let (mut tui, mut terminal) = chat(40, true, typed);
		for columns in &widths {
			resize(&mut tui, &mut terminal, *columns, Rewraps::EveryRow);
		}
		terminal.write(&tui.draw());
		assert_eq!(terminal.shows(), chat(widths[widths.len() - 1], true, typed).1.shows(), "{widths:?}");
	}
}

#[test]
fn leaving_takes_the_rules_away_and_keeps_the_line_still_coming_and_the_words_not_sent() {
	let (mut tui, mut terminal) = opened();
	tui.app(&print_line("Done"));
	kind(&mut tui, "bye");
	terminal.write(&tui.draw());
	terminal.write(&tui.close());
	assert_eq!(terminal.shows(), (vec!["Done", "> bye"], (2, 0)), "the words not sent stay as they were typed, and the cursor waits on the row after them");
}

#[test]
fn a_blank_enter_ends_the_line_still_coming() {
	let (mut tui, mut terminal) = opened();
	tui.app(&print_line("Let me look"));
	terminal.write(&tui.draw());
	assert_eq!(sent(press(&mut tui, KeyCode::Enter)), FromTerminal::Line { text: String::new(), shown: 1 }, "an empty Enter is sent");
	tui.app(&print_line("  Read main.c\n"));
	terminal.write(&tui.draw());
	assert_eq!(terminal.shows().0, ["Let me look", "  Read main.c", RULE, "> ", RULE], "the app counts the line as ended, so what it prints next starts a row of its own");
}

/// Types `words` a key at a time, drawn after each key as the loop draws.
fn type_drawn(tui: &mut Tui, terminal: &mut FakeTerminal, words: &str) {
	for character in words.chars() {
		press(tui, KeyCode::Char(character));
		terminal.write(&tui.draw());
	}
}

#[test]
fn a_window_2_rows_high_prints_only_the_chat_and_leaves_no_copies() {
	let (mut tui, mut terminal) = (Tui::new((20, 2)), FakeTerminal::sized(20, 2));
	terminal.write(&tui.draw());
	tui.app(&print_line("Which file?\n"));
	terminal.write(&tui.draw());
	type_drawn(&mut tui, &mut terminal, "main.c");
	assert_eq!(sent(press(&mut tui, KeyCode::Enter)), FromTerminal::Line { text: "main.c".to_owned(), shown: 1 }, "typing still works");
	terminal.write(&tui.draw());
	assert_eq!(terminal.shows().0, ["Which file?", "▌ main.c"], "no rule or input row is left in the scrollback");
}

#[test]
fn a_window_3_columns_wide_prints_only_the_chat_and_leaves_no_copies() {
	let (mut tui, mut terminal) = (Tui::new((3, 12)), FakeTerminal::sized(3, 12));
	terminal.write(&tui.draw());
	type_drawn(&mut tui, &mut terminal, "abcdef");
	assert_eq!(sent(press(&mut tui, KeyCode::Enter)), FromTerminal::Line { text: "abcdef".to_owned(), shown: 0 }, "typing still works");
	terminal.write(&tui.draw());
	// The terminal wraps the sent rows, as it wraps any line of the chat wider than the window.
	assert_eq!(terminal.shows().0, ["▌ a", "b", "▌ c", "d", "▌ e", "f"], "no rule or input row is left in the scrollback");
}

#[test]
fn a_small_window_grown_back_shows_the_words_typed_in_it_and_leaves_nothing_behind() {
	let (mut tui, mut terminal) = (Tui::new((20, 2)), FakeTerminal::sized(20, 2));
	tui.app(&print_line("Which file?\n"));
	terminal.write(&tui.draw());
	type_drawn(&mut tui, &mut terminal, "main");
	tui.event(Event::Resize(20, 12));
	terminal.resize_rows(12);
	terminal.write(&tui.draw());
	assert_eq!(terminal.shows(), (vec!["Which file?", RULE, "> main", RULE], (2, 6)), "the input shows under the chat with the words typed while it was hidden");
}

#[test]
fn every_row_drawn_fits_the_window_with_the_cursor_inside_it() {
	// A window under the smallest gets no rows, so this holds at every size.
	for (columns, rows) in (1..=12).flat_map(|columns| (1..=8).map(move |rows| (columns, rows))) {
		let mut tui = Tui::new((columns, rows));
		tui.app(&print_line(&"teacher ".repeat(20)));
		// The last row of the words fills the input's width at 5 columns, so the cursor goes after it.
		tui.event(Event::Paste("a long line of words\nb\nc\nd\ne\nef".to_owned()));
		tui.draw();
		let (lines, (row, col)) = tui.screen.drawn.clone();
		assert!(lines.len() <= usize::from(rows), "{columns} by {rows}: {} rows drawn", lines.len());
		assert!(lines.iter().all(|line| line.chars().count() <= usize::from(columns)), "{columns} by {rows}: a row wider than the window: {lines:?}");
		assert!(lines.is_empty() || (row < lines.len() && col < usize::from(columns)), "{columns} by {rows}: the cursor is outside the window at {row}, {col}");
	}
}
