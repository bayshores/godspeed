//! The rows under the chat: a rule, the words being typed after the prompt, a rule. And the rows
//! of the chat that are drawn here, not by the terminal: the line still coming, and what the
//! learner sent.

use unicode_width::UnicodeWidthChar as _;

use crate::terminal::wire::PROMPT;

/// Rows of the input after the first start under its first character.
const INDENT: &str = "  ";
/// Beside each row of what the learner sent.
const SENT: &str = "▌ ";
/// The terminal's tab stops.
const TAB: usize = 8;
/// After a sign that is a letter of its own, this mark draws it as an emoji, two columns wide.
pub(super) const EMOJI_LOOK: char = '\u{fe0f}';

/// The input area: its rows, and where the cursor goes in them.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Area {
	pub(super) lines: Vec<String>,
	pub(super) row: usize,
	pub(super) col: usize,
}

/// Where a character of the input is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Spot {
	row: usize,
	col: usize,
}

/// The input area for `chars` with the cursor before character `cursor`, on a screen `width` by
/// `height`. Its rows stop a column short of the edge, so a window narrowed by a column does not wrap
/// them. An input taller than half the screen shows the rows around the cursor, since rows above the
/// screen's top can never be erased.
pub(super) fn input_area(chars: &[char], cursor: usize, (width, height): (usize, usize)) -> Area {
	let rule = "─".repeat(width.saturating_sub(1));
	let (rows, spots) = layout_input(chars, width);
	let at = spots[cursor.min(chars.len())];
	let most = (height / 2).max(1);
	let first = (at.row + 1).saturating_sub(most).min(rows.len().saturating_sub(most));
	let mut lines = vec![rule.clone()];
	lines.extend(rows.into_iter().skip(first).take(most));
	lines.push(rule);
	Area { lines, row: 1 + at.row - first, col: at.col }
}

/// What the learner sent, as the input showed it, with a bar beside every row.
pub(super) fn sent_rows(text: &str, width: usize) -> Vec<String> {
	let chars: Vec<char> = text.chars().collect();
	layout_input(&chars, width).0.iter().map(|row| format!("{SENT}{}", &row[PROMPT.len()..])).collect()
}

/// How many columns a character takes before the one that follows it.
fn columns(character: char, next: Option<&char>) -> usize {
	match character.width() {
		Some(1) if next == Some(&EMOJI_LOOK) => 2,
		width => width.unwrap_or(0),
	}
}

/// A line of the chat in rows cut where the terminal itself would wrap it, so it does not move once
/// it goes into the scrollback.
pub(super) fn line_rows(line: &str, width: usize) -> Vec<String> {
	if line.is_empty() {
		return Vec::new();
	}
	let (mut rows, mut row, mut col) = (Vec::new(), String::new(), 0);
	let mut characters = line.chars().peekable();
	while let Some(character) = characters.next() {
		if character == '\t' {
			// To the next tab stop, or to the last column.
			let stop = ((col / TAB + 1) * TAB).min(width.saturating_sub(1)).max(col);
			row.push_str(&" ".repeat(stop - col));
			col = stop;
			continue;
		}
		let wide = columns(character, characters.peek());
		if col + wide > width && col > 0 {
			rows.push(std::mem::take(&mut row));
			col = 0;
		}
		row.push(character);
		col += wide;
	}
	rows.push(row);
	rows
}

/// The input as rows after the prompt, wrapped between words, and the place of every character
/// and of the place after the last.
pub(super) fn layout_input(chars: &[char], width: usize) -> (Vec<String>, Vec<Spot>) {
	let room = width.saturating_sub(1).max(4);
	let mut rows = vec![PROMPT.to_owned()];
	let mut spots: Vec<Spot> = Vec::with_capacity(chars.len() + 1);
	let (mut col, mut space) = (INDENT.len(), None);
	for (index, &character) in chars.iter().enumerate() {
		let wide = if character == '\n' { 0 } else { columns(character, chars.get(index + 1)) };
		if col + wide > room {
			col = wrap_row(chars, (index, wide, room), space.take(), &mut rows, &mut spots);
		}
		spots.push(Spot { row: rows.len() - 1, col });
		match character {
			'\n' => {
				rows.push(INDENT.to_owned());
				(col, space) = (INDENT.len(), None);
				continue;
			}
			' ' => space = Some(index),
			_ => {}
		}
		let last = rows.len() - 1;
		rows[last].push(character);
		col += wide;
	}
	spots.push(Spot { row: rows.len() - 1, col });
	(rows, spots)
}

/// The row is full: a new one starts. The word being typed moves down with it when the row has a
/// space to break at. Returns the column to go on from.
fn wrap_row(chars: &[char], (index, wide, room): (usize, usize, usize), space: Option<usize>, rows: &mut Vec<String>, spots: &mut [Spot]) -> usize {
	let last = rows.len() - 1;
	let from = space.filter(|space| spots[*space].row == last).map_or(index, |space| space + 1);
	let moved: String = chars[from..index].iter().collect();
	let kept = rows[last].len() - moved.len();
	rows[last].truncate(kept);
	rows.push(format!("{INDENT}{moved}"));
	let mut col = INDENT.len();
	for each in from..index {
		spots[each] = Spot { row: last + 1, col };
		col += columns(chars[each], chars.get(each + 1));
	}
	if col + wide > room && col > INDENT.len() {
		rows.push(INDENT.to_owned());
		return INDENT.len();
	}
	col
}

#[cfg(test)]
mod tests {
	use unicode_width::UnicodeWidthStr as _;

	use super::*;

	fn chars(text: &str) -> Vec<char> {
		text.chars().collect()
	}

	#[test]
	fn a_long_input_wraps_between_words_under_the_prompt_and_every_character_has_a_place() {
		let (rows, spots) = layout_input(&chars(&"a".repeat(45)), 40);
		assert_eq!(rows, [format!("> {}", "a".repeat(37)), format!("  {}", "a".repeat(8))]);
		assert_eq!(spots[45], Spot { row: 1, col: 10 });
		let (rows, spots) = layout_input(&chars("one two three four"), 14);
		assert_eq!(rows, ["> one two ", "  three four"], "the word being typed moved down whole");
		assert_eq!((spots[18], spots[8]), (Spot { row: 1, col: 12 }, Spot { row: 1, col: 2 }));
		let (rows, spots) = layout_input(&chars("ab\ncd"), 40);
		assert_eq!(rows, ["> ab", "  cd"]);
		assert_eq!(spots[3], Spot { row: 1, col: 2 });
	}

	#[test]
	fn wide_characters_after_a_wrap_stay_inside_the_width() {
		let (_, spots) = layout_input(&chars("\u{26a0}\u{fe0f}a"), 40);
		assert_eq!(spots[2].col, INDENT.len() + 2, "a sign drawn as an emoji takes two columns");
		let (_, spots) = layout_input(&chars("ab \u{26a0}\u{fe0f}cde"), 9);
		assert_eq!(spots[6], Spot { row: 1, col: 5 }, "and still does once its word moved down a row");
		let (rows, spots) = layout_input(&chars(" abcd😀"), 8);
		assert!(rows.iter().all(|row| row.width() <= 7), "{rows:?}");
		assert!(spots.iter().all(|spot| spot.col <= 7), "{spots:?}");
	}

	#[test]
	fn the_area_is_a_rule_the_input_and_a_rule_a_column_short_of_the_edge() {
		let area = input_area(&chars("hi"), 1, (10, 20));
		assert_eq!(area, Area { lines: vec!["─".repeat(9), "> hi".to_owned(), "─".repeat(9)], row: 1, col: 3 });
	}

	#[test]
	fn an_input_taller_than_half_the_screen_shows_the_rows_around_the_cursor() {
		let text = chars("1\n2\n3\n4\n5\n6");
		let rule = "─".repeat(19);
		let rows = |shown: [&str; 3]| [rule.as_str(), shown[0], shown[1], shown[2], rule.as_str()].map(str::to_owned).to_vec();
		assert_eq!(input_area(&text, text.len(), (20, 6)), Area { lines: rows(["  4", "  5", "  6"]), row: 3, col: 3 }, "the last rows, where the cursor is");
		assert_eq!(input_area(&text, 0, (20, 6)), Area { lines: rows(["> 1", "  2", "  3"]), row: 1, col: 2 }, "the first rows, where the cursor is");
	}

	#[test]
	fn what_was_sent_keeps_its_rows_with_a_bar_beside_each() {
		assert_eq!(sent_rows("one two three four", 14), ["▌ one two ", "▌ three four"]);
		assert_eq!(sent_rows("int x;\n\nx++;", 40), ["▌ int x;", "▌ ", "▌ x++;"]);
	}

	#[test]
	fn a_line_still_coming_wraps_where_the_terminal_would() {
		assert_eq!(line_rows("", 10), Vec::<String>::new());
		assert_eq!(line_rows("abcdefghijkl", 5), ["abcde", "fghij", "kl"], "full rows, between letters");
		assert_eq!(line_rows("abcd日本", 5), ["abcd", "日本"], "a wide character that does not fit goes down whole");
		assert_eq!(line_rows("a\tb", 20), ["a       b"], "a tab goes to the next stop");
		assert_eq!(line_rows("ab\u{26a0}\u{fe0f}cdef", 5), ["ab\u{26a0}\u{fe0f}c", "def"], "a sign drawn as an emoji takes two columns");
		assert_eq!(line_rows("abcd\u{26a0}\u{fe0f}e", 5), ["abcd", "\u{26a0}\u{fe0f}e"], "and keeps its mark when it goes down");
	}
}
