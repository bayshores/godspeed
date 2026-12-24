//! Legacy math delimiter compatibility (`transform_math_delimiters`) and display-only
//! tool-content recovery (`repair_math_for_display`).
//! Source records are never rewritten.

use std::ops::Range;

use super::spans::{
	ContentSpan, code_ranges, container_lead, escaped, is_list_marker, map_math_content, parse_fence_close, parse_fence_open,
	read_content_spans,
};
use super::table_bars::{keep_in_cell, open_rows, table_rows};
use super::tex_scan::{
	TexKind, can_parse_tex, known_tex_command, numeric_percent_escape, outside_tex_comments, recover_document_layout,
	tex_ranges,
};

fn line_prefix(text: &str, i: usize) -> &str {
	let start = text[..i].rfind('\n').map_or(0, |o| o + 1);
	&text[start..i]
}

/// What a line starts with to stay in the quotes and list steps that `lead` opens.
fn next_lead(lead: &str) -> String {
	lead.chars().map(|c| if matches!(c, '\t' | '>') { c } else { ' ' }).collect()
}

/// `line` without the first quote marks it starts with, at most `most`, and how many were taken off.
pub(super) fn strip_quotes(line: &str, most: usize) -> (&str, usize) {
	let mut rest = line;
	for taken in 0..most {
		let Some(quoted) = rest.trim_start_matches([' ', '\t']).strip_prefix('>') else { return (rest, taken) };
		rest = quoted;
	}
	(rest, most)
}

/// Replaces literal `\$` inside math in a line with `\text{\textdollar}`: the Markdown parser knows
/// no escape there, so it would count that dollar with the ones that close the math.
pub(super) fn replace_escaped_dollars(content: &str) -> String {
	let bytes = content.as_bytes();
	let mut out = String::with_capacity(content.len());
	let mut i = 0;
	while i < bytes.len() {
		if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1] == b'$' && !escaped(content, i) {
			out.push_str("\\text{\\textdollar}");
			i += 2;
		} else {
			let step = content[i..].chars().next().map_or(1, char::len_utf8);
			out.push_str(&content[i..i + step]);
			i += step;
		}
	}
	out
}

/// Inserts a space after `<` before an HTML tag start character (`$0<r<n$` -> `$0< r< n$`) so
/// Markdown does not consume the formula as an inline HTML tag.
fn space_tags(body: &str) -> String {
	let bytes = body.as_bytes();
	let mut out = String::with_capacity(body.len());
	let mut i = 0;
	while i < bytes.len() {
		if bytes[i] == b'<' && i + 1 < bytes.len() && (bytes[i + 1].is_ascii_alphabetic() || matches!(bytes[i + 1], b'!' | b'/' | b'?')) {
			out.push_str("< ");
			i += 1;
		} else {
			let step = body[i..].chars().next().map_or(1, char::len_utf8);
			out.push_str(&body[i..i + step]);
			i += step;
		}
	}
	out
}

/// The number of dollars on a line that holds only a display block's dollars.
fn lone_dollars(line: &str) -> Option<usize> {
	let run = line.trim();
	(run.len() >= 2 && run.bytes().all(|b| b == b'$')).then_some(run.len())
}

/// The last row of a glued display block, and what follows the `$$` that closes it.
fn closing_row(line: &str) -> Option<(&str, &str)> {
	if let Some(row) = line.trim_end().strip_suffix("$$").filter(|row| !row.contains("$$") && !escaped(line, row.len())) {
		return Some((row, ""));
	}
	let (row, after) = line.split_once("$$")?;
	(!escaped(line, row.len()) && !after.starts_with('$') && !after.contains("$$")).then_some((row, after))
}

/// How many of the lines `after` belong to the multi-line display block that `first` opens, or 0
/// when it opens none.
fn display_rows(first: &str, after: &[&str]) -> usize {
	let close = if let Some(open) = lone_dollars(first) {
		// The rows may be glued to the `$$` that closes them, but a blank line ends such a search.
		let rows = if open == 2 { after.iter().take_while(|line| !line.trim().is_empty()).count() } else { 0 };
		let closes = |(at, line): (usize, &&str)| lone_dollars(line).is_some_and(|run| run >= open) || (at < rows && closing_row(line).is_some());
		after.iter().enumerate().position(closes)
	} else if let Some(row) = first.strip_prefix("$$").filter(|row| !row.starts_with([' ', '\t']) && !row.contains("$$")) {
		let end = after.iter().position(|line| line.trim().is_empty() || line.contains("$$"));
		// With a dollar in its first row the parser reads math within a sentence, whose words may go on.
		end.filter(|&at| closing_row(after[at]).is_some_and(|(_, words)| words.is_empty() || !row.contains('$')))
	} else {
		None
	};
	close.map_or(0, |at| at + 1)
}

/// Whether `step` starts with a number other than 1, which starts no list right below words.
fn is_later_step(step: &str) -> bool {
	is_list_marker(step) && !step.starts_with(['-', '*', '+']) && !step.starts_with("1.") && !step.starts_with("1)")
}

/// Whether `line` leaves the list step that `lead` opens: it starts a step of its own further left.
fn leaves_step(line: &str, lead: &str) -> bool {
	let marker = line.trim_start_matches([' ', '\t', '>']);
	is_list_marker(marker) && line.len() - marker.len() < next_lead(lead).len()
}

/// How many bytes of words stand, after its `lead`, on the line at `ix` that ends in the `$$` of a
/// display block, when a lone `$$` below closes that block. An odd number of `$$` before it, on its
/// line or in the lines above, means that a formula is still open there. The `lines` hold no code.
fn words_before_block(lines: &[&str], ix: usize, lead: &str) -> Option<usize> {
	let words = lines[ix][lead.len()..].trim_end().strip_suffix("$$").filter(|words| !words.trim().is_empty() && !words.ends_with(['$', '\\']))?;
	let marks = |line: &str| line.matches("$$").count();
	let open = lines[..ix].iter().rev().take_while(|line| !line.trim().is_empty()).map(|line| marks(line)).sum::<usize>();
	let after = &lines[ix + 1..];
	let close = after.iter().position(|line| line.contains("$$") || line.trim().is_empty() || leaves_step(line, lead))?;
	let closes = after[close].trim_start_matches([' ', '\t', '>']).trim_end() == "$$";
	(open.is_multiple_of(2) && marks(words).is_multiple_of(2) && close > 0 && closes).then_some(words.trim_end().len())
}

/// `words` with a backslash before a mark that would start a list, a heading or a quote there.
fn as_words(words: &str) -> String {
	let mark = words.starts_with(['#', '>']) || (is_list_marker(words) && !words.starts_with(|c: char| c.is_ascii_digit()));
	if mark { format!("\\{words}") } else { words.to_owned() }
}

/// Moves the `$$` of multi-line glued display blocks (`$$\begin{aligned}...\end{aligned}$$`) onto
/// lines of their own and keeps every row inside the block's quote and list step. Punctuation after
/// the block joins its last row, and words before or after it get their own line. One-line `$$...$$`, blocks
/// already on lines of their own and code stay untouched.
fn unglue_display_blocks(markdown: &str) -> String {
	if !markdown.contains("$$") {
		return markdown.to_owned();
	}
	let code = code_ranges(markdown);
	let in_code = |start: usize, end: usize| code.iter().any(|range| range.start < end && start < range.end);
	// The same text with each byte of code an x, so that no `$$` in it counts.
	let mut bare = markdown.to_owned();
	for range in &code {
		let hidden: String = markdown[range.clone()].bytes().map(|b| if b == b'\n' { '\n' } else { 'x' }).collect();
		bare.replace_range(range.clone(), &hidden);
	}
	let bare: Vec<&str> = bare.split('\n').collect();
	let lines: Vec<&str> = markdown.split('\n').collect();
	let mut out = Vec::with_capacity(lines.len() + 2);
	let mut i = 0;
	let mut at = 0;
	while i < lines.len() {
		let (lead, quotes) = container_lead(lines[i]);
		let (lead, content) = lines[i].split_at(lead);
		let words = words_before_block(&bare, i, lead).map(|len| &content[..len]);
		let formula = if words.is_some() { "$$" } else { content };
		let opens = words.is_some() || (formula.starts_with("$$") && !in_code(at, at + lines[i].len()));
		// A line with fewer quote marks ends the quote, and the block with it.
		let in_quote = lines[i + 1..].iter().map(|line| strip_quotes(line, quotes)).take_while(|&(_, taken)| opens && taken == quotes);
		let rows: Vec<&str> = in_quote.map(|(row, _)| row).collect();
		let rows = &rows[..display_rows(formula, &rows)];
		let last = i + rows.len();
		let end = at + lines[i..=last].iter().map(|line| line.len() + 1).sum::<usize>();
		let closing = rows.last().filter(|row| words.is_some() || lone_dollars(formula).is_none() || lone_dollars(row).is_none()).and_then(|row| closing_row(row));
		// Code in the words before the block is none of the block's.
		let start = at + words.map_or(0, |words| lead.len() + words.len());
		if let Some((row, after)) = closing.filter(|(_, after)| !in_code(start, end - 1 - after.len())) {
			// A row that starts left of its list step would end the step, and the block with it.
			let indent = next_lead(lead);
			let inside = |marks: &str, row: &str| {
				let line = format!("{marks}{row}");
				if line.starts_with(&indent) { line } else { format!("{indent}{row}") }
			};
			let marks = |ix: usize| &lines[i + 1 + ix][..lines[i + 1 + ix].len() - rows[ix].len()];
			if let Some(words) = words {
				out.push(format!("{lead}{words}"));
			}
			out.push(format!("{}$$", if words.is_some() { &indent } else { lead }));
			let first = &formula[2..];
			if !first.trim().is_empty() {
				out.push(format!("{indent}{first}"));
			}
			for (ix, row) in rows[..rows.len() - 1].iter().enumerate() {
				out.push(inside(marks(ix), row));
			}
			let after = after.trim_start();
			let words = after.trim_start_matches(['.', ',', ';', ':', '!', '?', ')']);
			let row = format!("{row}{}", &after[..after.len() - words.len()]);
			if !row.trim().is_empty() {
				out.push(inside(marks(rows.len() - 1), &row));
			}
			out.push(format!("{indent}$$"));
			let words = words.trim_start();
			if !words.is_empty() {
				out.push(format!("{indent}{}", as_words(words)));
			}
		} else {
			out.extend(lines[i..=last].iter().map(|line| (*line).to_owned()));
		}
		i = last + 1;
		at = end;
	}
	out.join("\n")
}

/// The rows of the formula `body` that hold something. Each line after the first starts with
/// `quotes` quote marks, which are no part of the formula.
pub(super) fn formula_rows(body: &str, quotes: usize) -> Vec<&str> {
	let rows = body.split('\n').enumerate().map(|(ix, line)| strip_quotes(line, if ix == 0 { 0 } else { quotes }).0.trim());
	rows.filter(|row| !row.is_empty()).collect()
}

/// `body` on one line, its rows read as `formula_rows` does. A comment would take in all that is
/// joined after it, so it goes.
fn collapse_newlines(body: &str, quotes: usize) -> String {
	if !body.contains('\n') {
		return body.trim().to_owned();
	}
	let mut rows = String::with_capacity(body.len());
	let mut from = 0;
	for comment in tex_ranges(body).into_iter().filter(|range| range.kind == TexKind::Comment) {
		rows.push_str(&body[from..comment.start]);
		rows.push('\n');
		from = comment.end;
	}
	rows.push_str(&body[from..]);
	formula_rows(&rows, quotes).join(" ")
}

/// The formula `body` between the marks `open` in a sentence whose line starts with `before`. One row
/// that starts with a mark Markdown reads first, such as `+ b`, would start a list or a quote and cut
/// the formula, so the rows are joined then. Dollars with a space or a line break inside them may stand
/// around a real list, so those rows stay.
fn keep_in_sentence(body: String, open: &str, before: &str) -> String {
	let (lead, quotes) = container_lead(before);
	let marked = |row: &str| row.starts_with('>') || row.starts_with("# ") || (is_list_marker(row) && !is_later_step(row));
	let mut rows = body.split('\n').skip(1);
	let cut = rows.clone().any(|row| marked(strip_quotes(row, quotes).0.trim_start())) && !rows.any(|row| leaves_step(row, &before[..lead]));
	let formula = open == "\\(" || body.trim() == body;
	if cut && formula { collapse_newlines(&body, quotes) } else { body }
}

/// The display block that holds `formula`, which stands after `before` on its line, and the line
/// break that sets words after the block apart from it. In a quote or a list step each of its lines
/// starts as that container's lines do, since any other line would end it.
fn display_block(before: &str, formula: &str) -> (String, String) {
	let (lead, _) = container_lead(before);
	let line = format!("\n{}", next_lead(&before[..lead]));
	let gap = if lead == 0 { "\n\n".to_owned() } else { line.clone() };
	let first = if lead == before.len() { "" } else { &gap };
	(format!("{first}$${line}{}{line}$$", formula.replace('\n', &line)), gap)
}

/// Whether the step that `marker` opens under the text `above` is only words: right below words the
/// parser starts no list at another number than 1. A step of a list that began above is real.
fn step_is_words(above: &str, marker: &str) -> bool {
	let step = |line: &str| line.trim_start_matches([' ', '\t', '>']).to_owned();
	let lines: Vec<&str> = above.rsplit('\n').take_while(|line| !line[container_lead(line).0..].trim().is_empty()).collect();
	let (Some(nearest), Some(first)) = (lines.first(), lines.last()) else { return false };
	// A line set in less than the step above it is out of that step once a formula there has closed.
	let set_in = lines.iter().filter(|line| is_list_marker(&step(line))).map(|line| container_lead(line).0).min().unwrap_or_default();
	let under_words = container_lead(nearest).0 < set_in.max(marker.len() - step(marker).len() + 1);
	let in_list = is_list_marker(&step(first)) || lines.iter().map(|line| step(line)).any(|step| is_list_marker(&step) && !is_later_step(&step));
	is_later_step(&step(marker)) && (under_words || !in_list)
}

/// Whether the word that `before` ends with is a web address so far, which a bracket it did not open
/// or a table's bar ends. The Markdown parser takes no backslash off in one, and finds no math there.
pub(super) fn in_web_address(before: &str) -> bool {
	let word = before.rsplit(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '|')).next().unwrap_or_default().to_ascii_lowercase();
	let address = ["http://", "https://", "www."].iter().filter_map(|start| word.rfind(start).filter(|at| word[at + start.len()..].starts_with(char::is_alphanumeric))).min().map(|at| &word[at..]);
	address.is_some_and(|address| address.matches(')').count() <= address.matches('(').count())
}

/// The words `place` of `text`, which holds code at `code`, with a backslash before each price's
/// dollar. The Markdown parser pairs any two dollars, so it would draw the words between two prices
/// as math. A lone price gets its backslash too: one that came with a later dollar would change a
/// paragraph already shown, and all below it would be written out again.
fn escape_prices(text: &str, place: Range<usize>, code: &[Range<usize>]) -> String {
	let mut out = String::with_capacity(place.len() + 2);
	for (ix, c) in text[place.clone()].char_indices() {
		let at = place.start + ix;
		let before = &text[..at];
		if c == '$' && text[at + 1..].starts_with(|c: char| c.is_ascii_digit()) && !before.ends_with('$') && !escaped(text, at) && !in_web_address(before) && !code.iter().any(|range| range.contains(&at)) {
			out.push('\\');
		}
		out.push(c);
	}
	out
}

/// Converts legacy `\(...\)` and `\[...\]` into dollar math, unglues multi-line `$$...$$` display
/// blocks, protects `\$` in math in a line, keeps prices as words, spaces `<` before tag-like
/// characters and keeps a formula in one table cell. Never touches code spans or fenced code blocks.
pub(crate) fn transform_math_delimiters(source: &str) -> String {
	let markdown = open_rows(unglue_display_blocks(source));
	let mut out = String::with_capacity(markdown.len());
	let mut offset = 0;
	let rows = table_rows(&markdown);
	// This runs for every piece of a growing reply, so code is looked for only where a price needs it.
	let priced = markdown.contains('`') && markdown.split('$').skip(1).any(|after| after.starts_with(|c: char| c.is_ascii_digit()));
	let code = if priced { code_ranges(&markdown) } else { Vec::new() };
	let row_at = |at: usize| rows.get(rows.partition_point(|row| row.place.end <= at)).filter(|row| row.place.start <= at);
	let in_cell = |tex: String, at: usize| {
		let row = row_at(at).filter(|row| row.overfull);
		// The parser finds no code in a row it cuts at the bars, so code is told by its open mark.
		if row.is_some_and(|row| markdown[row.place.start..at].matches('`').count().is_multiple_of(2)) { keep_in_cell(&tex) } else { tex }
	};
	// A formula alone on the line below a table is a block of its own, so a bar must stand beside it.
	let beside_bar = |start: usize, end: usize| {
		row_at(start).is_some_and(|row| markdown[row.place.start..start].contains('|') || markdown.get(end..row.place.end).is_some_and(|after| after.contains('|')))
	};
	let mut after_block = false;
	for span in read_content_spans(&markdown) {
		let opens_line = std::mem::take(&mut after_block);
		match span {
			ContentSpan::Prose(raw) => {
				let words = escape_prices(&markdown, offset..offset + raw.len(), &code);
				offset += raw.len();
				out.push_str(&if opens_line { as_words(words.trim_start()) } else { words });
			}
			ContentSpan::Code { raw, .. } => {
				offset += raw.len();
				out.push_str(&raw);
			}
			ContentSpan::Math { raw, open, body, close, display } => {
				let start = offset;
				offset += raw.len();
				let before = line_prefix(&markdown, start);
				let body = if display { body } else { keep_in_sentence(body, &open, before) };
				match open.as_str() {
					"$" | "$$" => {
						out.push_str(&open);
						let formula = space_tags(&body);
						// The close of a block stands on its own line, so no dollar in it is taken for that.
						let formula = if display { formula } else { replace_escaped_dollars(&formula) };
						// Two lone dollars in neighboring cells have a space at the edge between them.
						out.push_str(&if open == "$$" || body.trim() == body { in_cell(formula, start) } else { formula });
						out.push_str(&close);
					}
					"\\(" | "\\[" => {
						let (lead, quotes) = container_lead(before);
						// Read from what is written so far, where a formula's rows stand apart from the words.
						let above = out.strip_suffix(before).and_then(|above| above.strip_suffix('\n'));
						let under_words = lead == before.len() && above.is_some_and(|above| step_is_words(above, before));
						let in_line = !display || beside_bar(start, offset) || (lead > 0 && before.trim().is_empty()) || under_words;
						let formula = if in_line && (display || lead == before.len()) {
							// At the start of a line, `$$` with a line break before its close opens a block.
							collapse_newlines(&body, quotes)
						} else if in_line || lead == 0 {
							body.trim().to_owned()
						} else {
							formula_rows(&body, quotes).join("\n")
						};
						if formula.is_empty() {
							out.push_str(&raw);
						} else if in_line {
							out.push_str("$$");
							out.push_str(&in_cell(replace_escaped_dollars(&space_tags(&formula)), start));
							out.push_str("$$");
						} else {
							let (block, gap) = display_block(before, &space_tags(&formula));
							out.push_str(&block);
							let rest = markdown[offset..].split('\n').next().unwrap_or_default();
							after_block = lead > 0 && !rest.trim().is_empty();
							if after_block || (lead == 0 && !rest.is_empty()) {
								out.push_str(&gap);
							}
						}
					}
					_ => out.push_str(&raw),
				}
			}
		}
	}
	out
}

fn debris_prefix(ch: u8) -> Option<&'static str> {
	match ch {
		b'\x08' => Some("\\b"),
		b'\t' => Some("\\t"),
		b'\x0b' => Some("\\v"),
		b'\x0c' => Some("\\f"),
		b'\r' => Some("\\r"),
		_ => None,
	}
}

fn restore_control_debris(part: &str) -> String {
	let bytes = part.as_bytes();
	let mut restored = String::with_capacity(part.len());
	let mut i = 0;
	while i < bytes.len() {
		let Some(prefix) = debris_prefix(bytes[i]) else {
			let step = part[i..].chars().next().map_or(1, char::len_utf8);
			restored.push_str(&part[i..i + step]);
			i += step;
			continue;
		};
		let is_crlf = bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n');
		let word_len = if is_crlf { 0 } else { bytes[i + 1..].iter().take_while(|b| b.is_ascii_alphabetic()).count() };
		let known = word_len > 0 && known_tex_command(&format!("{}{}", &prefix[1..], &part[i + 1..i + 1 + word_len]));
		if known {
			restored.push_str(prefix);
		} else {
			restored.push(bytes[i] as char);
		}
		i += 1;
	}
	restored
}

fn restore_inline_lf_commands(restored: &str) -> String {
	let bytes = restored.as_bytes();
	let mut out = String::with_capacity(restored.len());
	let mut j = 0;
	while j < bytes.len() {
		if bytes[j] != b'\n' {
			let step = restored[j..].chars().next().map_or(1, char::len_utf8);
			out.push_str(&restored[j..j + step]);
			j += step;
			continue;
		}
		let word_len = bytes[j + 1..].iter().take_while(|b| b.is_ascii_alphabetic()).count();
		let suffix = &restored[j + 1..j + 1 + word_len];
		if word_len > 0 && known_tex_command(&format!("n{suffix}")) {
			out.push_str("\\n");
			out.push_str(suffix);
			j += 1 + word_len;
		} else {
			out.push('\n');
			j += 1;
		}
	}
	out
}

/// Recovers JSON-swallowed command prefixes (`\b`, `\t`, `\v`, `\f`, `\r`, and inline `\n` + known
/// `n`-command) inside math spans, never inside code or genuine TeX comments.
pub(crate) fn restore_math_escapes(text: &str) -> String {
	if !text.bytes().any(|b| matches!(b, b'\x08' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')) {
		return text.to_owned();
	}
	map_math_content(text, |body, display| {
		outside_tex_comments(body, |part| {
			let restored = restore_control_debris(part);
			if display { restored } else { restore_inline_lf_commands(&restored) }
		})
	})
}

fn is_command_symbol(b: u8) -> bool {
	matches!(b, b',' | b';' | b':' | b'!' | b'|' | b'{' | b'}' | b'%')
}

fn recover_command_runs(inner: &str, display: bool) -> String {
	let ranges = tex_ranges(inner);
	let bytes = inner.as_bytes();
	let mut recovered = String::with_capacity(inner.len());
	let mut i = 0;

	while i < bytes.len() {
		if bytes[i] != b'\\' {
			let step = inner[i..].chars().next().map_or(1, char::len_utf8);
			recovered.push_str(&inner[i..i + step]);
			i += step;
			continue;
		}
		let run = bytes[i..].iter().take_while(|&&b| b == b'\\').count();
		let after = i + run;
		let protected = ranges.iter().any(|r| i >= r.start && i < r.end && matches!(r.kind, TexKind::Row | TexKind::Comment));
		if protected || run % 2 != 0 {
			recovered.push_str(&inner[i..after]);
			i = after;
			continue;
		}
		let next = bytes.get(after).copied();
		let encoded = ranges.iter().rev().find(|r| r.kind == TexKind::Encoded && i >= r.start && i < r.end);
		let word_len = bytes[after..].iter().take_while(|b| b.is_ascii_alphabetic()).count();
		let word = (word_len > 0).then(|| &inner[after..after + word_len]);

		let replacement = if let Some(enc) = encoded {
			let factor = enc.factor;
			let rows = run % (2 * factor) == 0;
			let cmd = word.map_or_else(|| next.is_some_and(is_command_symbol), known_tex_command);
			if run % factor == 0 && (rows || cmd) { Some(run / factor) } else { None }
		} else if next == Some(b'%') {
			numeric_percent_escape(inner, after).then_some(1)
		} else if let Some(word) = word {
			(word.len() > 1 && known_tex_command(word)).then_some(1)
		} else {
			next.is_some_and(is_command_symbol).then_some(1)
		};

		match replacement {
			Some(n) => {
				for _ in 0..n {
					recovered.push('\\');
				}
			}
			None => recovered.push_str(&inner[i..after]),
		}
		i = after;
	}

	if recovered != inner && !can_parse_tex(&recovered, display) && can_parse_tex(inner, display) {
		inner.to_owned()
	} else {
		recovered
	}
}

fn heal_overescaped_commands(text: &str) -> String {
	if text.contains("\\\\") { map_math_content(text, recover_command_runs) } else { text.to_owned() }
}

fn split_important_callout(line: &str) -> Option<(&str, &str)> {
	let indent_len = line.bytes().take_while(|&b| b == b' ').count();
	if indent_len > 3 {
		return None;
	}
	let after_quote = line[indent_len..].strip_prefix('>')?;
	let after_ws = after_quote.trim_start_matches([' ', '\t']);
	if after_ws.starts_with('>') || after_ws.len() < 12 || !after_ws.as_bytes()[..12].eq_ignore_ascii_case(b"[!important]") {
		return None;
	}
	let rest = &after_ws[12..];
	if !rest.starts_with([' ', '\t']) {
		return None;
	}
	let body = rest.trim_start_matches([' ', '\t']);
	(!body.is_empty()).then_some((&line[..indent_len], body))
}

/// Rewrites single-line top-level blockquote alerts (`> [!IMPORTANT] Some text`) into the
/// multi-line GitHub alert form (`> [!IMPORTANT]\n> Some text`) outside fenced code blocks and
/// list-indented continuations so `gpui-base`'s `block_surface` recognizes both forms. Leaves
/// escaped markers, nested quotes, and non-matching blockquotes untouched.
pub(super) fn normalize_callouts(text: &str) -> String {
	if !text.as_bytes().windows(12).any(|w| w.eq_ignore_ascii_case(b"[!important]")) {
		return text.to_owned();
	}
	let mut out = String::with_capacity(text.len() + 16);
	let mut fence: Option<(u8, usize)> = None;
	let mut in_list = false;
	let mut first = true;
	for raw_line in text.split('\n') {
		if !first {
			out.push('\n');
		}
		first = false;
		let (line, cr) = match raw_line.strip_suffix('\r') {
			Some(stripped) => (stripped, "\r"),
			None => (raw_line, ""),
		};
		if let Some((marker, open_len)) = fence {
			if let Some((close_marker, close_len)) = parse_fence_close(line)
				&& close_marker == marker
				&& close_len >= open_len
			{
				fence = None;
			}
			out.push_str(raw_line);
			continue;
		}
		if let Some(opened) = parse_fence_open(line) {
			fence = Some(opened);
			out.push_str(raw_line);
			continue;
		}
		let indent_len = line.bytes().take_while(|&b| b == b' ').count();
		let trimmed = &line[indent_len..];
		if !trimmed.is_empty() && indent_len == 0 {
			in_list = is_list_marker(trimmed);
		}
		if !(in_list && indent_len > 0)
			&& let Some((indent, body)) = split_important_callout(line)
		{
			out.push_str(indent);
			out.push_str("> [!IMPORTANT]");
			out.push_str(cr);
			out.push('\n');
			out.push_str(indent);
			out.push_str("> ");
			out.push_str(body);
			out.push_str(cr);
			continue;
		}
		out.push_str(raw_line);
	}
	out
}

/// Display-only recovery for tool-authored questions, problems and saved answers.
pub(crate) fn repair_math_for_display(text: &str) -> String {
	heal_overescaped_commands(&restore_math_escapes(&recover_document_layout(text)))
}

#[cfg(test)]
mod tests {
	use markdown::mdast::Node;

	use super::super::spans::{markdown_math_options, parse_mdast};
	use super::*;

	#[test]
	fn document_layout_and_display_framing_recover_without_breaking_n_commands() {
		let source = r"First.\n\nSecond: $\nabla f\neq0$.\n\n$$\n\frac{1}{2}\n$$";
		assert_eq!(repair_math_for_display(source), "First.\n\nSecond: $\\nabla f\\neq0$.\n\n$$\n\\frac{1}{2}\n$$");
	}

	#[test]
	fn literal_document_escapes_fused_to_matrix_use_document_context() {
		let source = r"Jacobian:\n\n$$\nJ=\begin{pmatrix}1&2\\3&4\end{pmatrix}\n$$";
		assert_eq!(repair_math_for_display(source), "Jacobian:\n\n$$\nJ=\\begin{pmatrix}1&2\\\\3&4\\end{pmatrix}\n$$");
	}

	#[test]
	fn encoded_environments_decode_row_separators_by_factor_and_keep_native_rows() {
		for (source, expected) in [
			(r"$\\begin{pmatrix}a&b\\\\c&d\\end{pmatrix}$", r"$\begin{pmatrix}a&b\\c&d\end{pmatrix}$"),
			(r"$\\begin{pmatrix}a&b\\\\\\nabla f&d\\end{pmatrix}$", r"$\begin{pmatrix}a&b\\\nabla f&d\end{pmatrix}$"),
			(r"$\\substack{a\\\\beta}$", r"$\substack{a\\beta}$"),
		] {
			assert_eq!(repair_math_for_display(source), expected);
			assert_eq!(repair_math_for_display(expected), expected);
		}
		let native_sub = r"$\substack{a\\beta}$";
		assert_eq!(repair_math_for_display(native_sub), native_sub);
	}

	#[test]
	fn json_debris_recovers_known_commands_and_keeps_display_newlines() {
		assert_eq!(repair_math_for_display("$\nabla f$"), r"$\nabla f$");
		assert_eq!(repair_math_for_display("$x+\ny$"), "$x+\ny$");
		assert_eq!(repair_math_for_display("$x+\nu$"), r"$x+\nu$");
		assert_eq!(repair_math_for_display("$$\nabla f\n$$"), "$$\nabla f\n$$");
		assert_eq!(repair_math_for_display("$$\nx\t+\ty\n$$"), "$$\nx\t+\ty\n$$");
		assert_eq!(repair_math_for_display("$a\to b$"), r"$a\to b$");
		assert_eq!(repair_math_for_display("$\x08eta + \x0crac{1}{2} + \right$"), r"$\beta + \frac{1}{2} + \right$");
		assert_eq!(repair_math_for_display("$$\r\nx+1\r\n$$"), "$$\r\nx+1\r\n$$");
	}

	#[test]
	fn percentages_comments_paths_and_declared_macros_stay_accurate() {
		assert_eq!(repair_math_for_display(r"$60\\%$"), r"$60\%$");
		assert_eq!(repair_math_for_display(r"$50\\%+10\\%=60\\%$"), r"$50\%+10\%=60\%$");
		let row_comment = "$60\\\\% explanation\nx$";
		assert_eq!(repair_math_for_display(row_comment), row_comment);
		let win_path = r"Path C:\new\notes; symbols $\nu+\ni+\neq+\nabla f$.\n\nNext paragraph.";
		assert_eq!(repair_math_for_display(win_path), "Path C:\\new\\notes; symbols $\\nu+\\ni+\\neq+\\nabla f$.\n\nNext paragraph.");
		let macro_src = r"$\newcommand{\nThing}{x}\nThing$.\n\nNext.";
		assert_eq!(repair_math_for_display(macro_src), "$\\newcommand{\\nThing}{x}\\nThing$.\n\nNext.");
	}

	#[test]
	fn parseable_tex_is_never_degraded_and_code_blocks_stay_untouched() {
		let ok_source = r"$x\\frac{a}$";
		assert_eq!(repair_math_for_display(ok_source), ok_source);

		let code = "```text\n\\(x\nabla\\)\n\\n\\n\n```\n`\\n\\n $60\\\\%$ \\(x\\)`";
		assert_eq!(repair_math_for_display(code), code);
		assert_eq!(restore_math_escapes(code), code);
		assert_eq!(transform_math_delimiters(code), code);

		let escaped_fence = r"```python\ndef solve(n):\n    return n * 2\n```";
		assert_eq!(repair_math_for_display(escaped_fence), "```python\ndef solve(n):\n    return n * 2\n```");
	}

	#[test]
	fn transform_math_delimiters_converts_legacy_unglues_and_protects_dollars_and_tags() {
		assert_eq!(transform_math_delimiters(r"See \(x^2\) now."), "See $$x^2$$ now.");
		assert_eq!(transform_math_delimiters("See \\[x^2\\] now."), "See \n\n$$\nx^2\n$$\n\n now.");
		assert_eq!(transform_math_delimiters("  \\[a +\nb\\]"), "  $$a + b$$");
		assert_eq!(transform_math_delimiters(r"Cost is $\$5 + \$10$."), r"Cost is $\text{\textdollar}5 + \text{\textdollar}10$.");
		assert_eq!(transform_math_delimiters(r"\(200\$\) and \(x\)"), r"$$200\text{\textdollar}$$ and $$x$$");
		assert_eq!(transform_math_delimiters(r"So $$P = 5\$$$ now"), r"So $$P = 5\text{\textdollar}$$ now");
		assert_eq!(transform_math_delimiters("$$\nP = 5\\$\n$$"), "$$\nP = 5\\$\n$$");
		assert_eq!(transform_math_delimiters("$0<r<n$"), "$0< r< n$");
		let glued = "watch:\n\n$$\\begin{aligned}\nT(3) &= T(2) + c\\\\\nT(1) &= K + c\n\\end{aligned}$$\n\nPlug back up.";
		assert_eq!(transform_math_delimiters(glued), "watch:\n\n$$\n\\begin{aligned}\nT(3) &= T(2) + c\\\\\nT(1) &= K + c\n\\end{aligned}\n$$\n\nPlug back up.");
		for unchanged in ["a $$x^2$$ b", "$$x^2$$", "$$\nx^2\n$$", "```\n$$a\nb$$\n```"] {
			assert_eq!(transform_math_delimiters(unchanged), unchanged);
		}
	}

	/// The lists, list steps, display formulas and words a reply is drawn as, in reading order.
	fn drawn_blocks(source: &str) -> Vec<String> {
		fn walk(node: &Node, out: &mut Vec<String>) {
			match node {
				Node::List(_) => out.push("list".to_owned()),
				Node::ListItem(_) => out.push("step".to_owned()),
				Node::Math(math) => out.push(math.value.lines().map(str::trim).collect::<Vec<_>>().join(" ")),
				Node::Text(text) => out.push(text.value.clone()),
				_ => {}
			}
			for child in node.children().into_iter().flatten() {
				walk(child, out);
			}
		}
		let root = parse_mdast(&transform_math_delimiters(source), &markdown_math_options()).expect("the text parses");
		let mut out = Vec::new();
		walk(&root, &mut out);
		out
	}

	#[test]
	fn a_glued_formula_stays_inside_its_list_step() {
		let formula = r"\begin{aligned} a &= b \\ c &= d \end{aligned}";
		for source in [
			"1. Expand:\n\n   $$\\begin{aligned}\n   a &= b \\\\\n   c &= d\n   \\end{aligned}$$\n\n2. Next step",
			"1. Expand:\n\n   $$\\begin{aligned}\na &= b \\\\\nc &= d\n\\end{aligned}$$\n\n2. Next step",
			"10. Expand:\n\n    $$\\begin{aligned}\n    a &= b \\\\\n    c &= d\n    \\end{aligned}$$\n\n11. Next step",
		] {
			assert_eq!(drawn_blocks(source), ["list", "step", "Expand:", formula, "step", "Next step"], "{source}");
		}
		let on_the_marker_line = "1. $$\\begin{aligned}\n   a &= b \\\\\n   c &= d\n   \\end{aligned}$$\n2. Next step";
		assert_eq!(drawn_blocks(on_the_marker_line), ["list", "step", formula, "step", "Next step"]);
	}

	#[test]
	fn a_glued_formula_is_healed_beside_framed_formulas_and_code() {
		let glued = "$$\\begin{aligned}\na &= b\n\\end{aligned}$$";
		let formula = r"\begin{aligned} a &= b \end{aligned}";
		assert_eq!(drawn_blocks(&format!("{glued}\n\nSo\n\n$$\nx = 1\n$$\n\nDone")), [formula, "So", "x = 1", "Done"]);
		assert_eq!(drawn_blocks(&format!("$$\nx = 1\n$$\n\nSo\n\n{glued}\n\nDone")), ["x = 1", "So", formula, "Done"]);
		assert_eq!(drawn_blocks("$$a\n= b\n$$\n\nDone"), ["a = b", "Done"]);
		let code = "\n\n```\n$$x\ny$$\n```";
		assert_eq!(transform_math_delimiters(&format!("{glued}{code}")), format!("$$\n\\begin{{aligned}}\na &= b\n\\end{{aligned}}\n$${code}"));
	}

	#[test]
	fn words_after_a_glued_formula_stay_words() {
		let glued = "$$\\begin{aligned}\na &= b\n\\end{aligned}$$";
		let formula = r"\begin{aligned} a &= b \end{aligned}";
		for (after, mark, words) in [
			(".", ".", None),
			(", where b is `3`", ",", Some("where b is ")),
			(" where $5 is the price", "", Some("where $5 is the price")),
			(" - which is b", "", Some("- which is b")),
		] {
			let mut drawn = vec![format!("{formula}{mark}")];
			drawn.extend(words.map(str::to_owned));
			drawn.push("Done".to_owned());
			assert_eq!(drawn_blocks(&format!("{glued}{after}\n\nDone")), drawn, "{after}");
		}
		assert_eq!(drawn_blocks("$$a\n= b\n$$.\n\nDone"), ["a = b .", "Done"]);
		assert_eq!(drawn_blocks("$$\na = b\n$$.\n\nDone"), ["a = b .", "Done"]);
		assert_eq!(drawn_blocks("$$\na = b$$\n\nDone"), ["a = b", "Done"]);
		assert_eq!(drawn_blocks("$$\na\n= b$$ where b is 3\n\nDone"), ["a = b", "where b is 3", "Done"]);
		let opened_in_a_step = "1. Expand:\n\n   $$\n   a = b\n   $$, so a is b\n\n2. Next step";
		assert_eq!(drawn_blocks(opened_in_a_step), ["list", "step", "Expand:", "a = b ,", "so a is b", "step", "Next step"]);
		let in_a_step = "1. Expand:\n\n   $$\\begin{aligned}\n   a &= b\n   \\end{aligned}$$, so a is b\n\n2. Next step";
		let with_comma = format!("{formula},");
		assert_eq!(drawn_blocks(in_a_step), ["list", "step", "Expand:", with_comma.as_str(), "so a is b", "step", "Next step"]);
	}

	#[test]
	fn a_formula_that_opens_at_the_end_of_a_sentence_ends_where_it_closes() {
		assert_eq!(drawn_blocks("We get: $$\nx = a + b\n$$\n\nRest."), ["We get:", "x = a + b", "Rest."]);
		assert_eq!(drawn_blocks("Use `f`: $$\nx\n+ 2\n$$\nRest."), ["Use ", ":", "x + 2", "Rest."]);
		assert_eq!(drawn_blocks("Write `$$` then:\nWe get: $$\nx\n$$\nRest."), ["Write ", " then:\nWe get:", "x", "Rest."]);
		assert_eq!(drawn_blocks("With $$a$$ we get: $$\nx\n$$\nRest."), ["With ", " we get:", "x", "Rest."]);
		assert_eq!(drawn_blocks("1. We get: $$\nx\n$$\n2. Next"), ["list", "step", "We get:", "x", "step", "Next"]);
		assert_eq!(drawn_blocks("> We get: $$\n> x\n> $$\n>\n> Rest."), ["We get:", "x", "Rest."]);
		for unchanged in [
			"It costs 5 $$",
			"It costs 5 $$\n\nx\n$$\ny\n$$",
			"```\nWe get: $$\nx\n$$\n```",
			"- Taco: $$\n- Nobu: $$",
			"- Taco: $$\n- Nobu\n$$\nx\n$$",
			"So $$a\nb$$\nis\n$$\nc\n$$",
			"> We get: $$\n> x\n$$\ny\n$$",
			"So $$a\nb$$ and $$\nc\n$$",
			"See `a $$\nx\n$$\nb` there",
		] {
			assert_eq!(transform_math_delimiters(unchanged), unchanged);
		}
	}

	#[test]
	fn a_formula_in_a_sentence_whose_next_row_starts_with_a_mark_stays_whole() {
		for (source, expected) in [
			("So $$x = 1\n+ 2$$ is done", "So $$x = 1 + 2$$ is done"),
			("See \\(a\n- b\\) then", "See $$a - b$$ then"),
			("$a\n+ b$ ok", "$a + b$ ok"),
			("So $a\n> b$ ok", "So $a > b$ ok"),
			("> So $a\n> * b$ ok", "> So $a * b$ ok"),
			("- So $a\n  + b$ ok", "- So $a + b$ ok"),
		] {
			assert_eq!(transform_math_delimiters(source), expected);
		}
		for unchanged in ["Here $$x +\ny$$ is short.", "Set $HOME\n- then $PATH", "- Set $a\n- b$ now", "Taco $$\n- Nobu $$", "Key: $$ means mid-priced\n- Nobu: $$\n- Taco: $", "So $a\n12. b$ ok"] {
			assert_eq!(transform_math_delimiters(unchanged), unchanged);
		}
	}

	#[test]
	fn a_glued_formula_stays_inside_its_quote() {
		for (source, expected) in [
			("> $$\\begin{aligned}\n> a &= b\n> \\end{aligned}$$\n> more", "> $$\n> \\begin{aligned}\n> a &= b\n> \\end{aligned}\n> $$\n> more"),
			("> [!IMPORTANT]\n> $$a &= é\n> = d$$\n> Use it.", "> [!IMPORTANT]\n> $$\n> a &= é\n> = d\n> $$\n> Use it."),
			("> $$\n> a\n> = b$$\n> more", "> $$\n> a\n> = b\n> $$\n> more"),
			("> 1. $$a\n>    = b$$\n> 2. Next", "> 1. $$\n>    a\n>    = b\n>    $$\n> 2. Next"),
			("1. Key:\n   > $$a\n   > = b$$\n2. Next", "1. Key:\n   > $$\n   > a\n   > = b\n   > $$\n2. Next"),
			("> $$a\n> = b$$, so - c\n\nDone", "> $$\n> a\n> = b,\n> $$\n> so - c\n\nDone"),
			("> $$a\n> = b$$ - which is c", "> $$\n> a\n> = b\n> $$\n> \\- which is c"),
			("> $$a\n> > b$$", "> $$\n> a\n> > b\n> $$"),
			("> $$a\n>> b$$", "> $$\n> a\n> > b\n> $$"),
		] {
			assert_eq!(transform_math_delimiters(source), expected, "{source}");
		}
	}

	#[test]
	fn a_bracket_formula_stays_inside_its_quote_or_list_step() {
		for (source, expected) in [
			("> \\[\n> a > b\n> \\]\n> next", "> $$\n> a > b\n> $$\n> next"),
			("> \\[a\n>\n> > b\\]", "> $$\n> a\n> > b\n> $$"),
			("> The rule: \\[x\\] where é is $5\n> Use it.", "> The rule: \n> $$\n> x\n> $$\n> where é is \\$5\n> Use it."),
			("> \\[x\\] > y", "> $$\n> x\n> $$\n> \\> y"),
			("> \\[x\\] $y$ - z", "> $$\n> x\n> $$\n> $y$ - z"),
			("- \\[x\\]", "- $$\n  x\n  $$"),
			("1. Expand:\n   So \\[x\\]\n2. Next", "1. Expand:\n   So \n   $$\n   x\n   $$\n2. Next"),
			("1. > \\[x\n   > + y\\]", "1. > $$\n   > x\n   > + y\n   > $$"),
			("\\[\na\n> b\n\\]", "$$\na\n> b\n$$"),
			("> \\[\n> \n> \\]", "> \\[\n> \n> \\]"),
			("Steps:\n2. \\[x\\]\n\nMore", "Steps:\n2. $$x$$\n\nMore"),
			("> So\n> 2. \\[x\\]", "> So\n> 2. $$x$$"),
			("- a\n  2. \\[x\\]", "- a\n  2. $$x$$"),
			("1. a\n2. \\[x\\]", "1. a\n2. $$\n   x\n   $$"),
			("- 1. a\n  2. \\[x\\]", "- 1. a\n  2. $$\n     x\n     $$"),
			("   So\n2. \\[x\\]", "   So\n2. $$x$$"),
			("\\[x\n+ 1\\] so\n2. \\[y\\]", "$$\nx\n+ 1\n$$\n\n so\n2. $$y$$"),
			("So\n2. a\n3. \\[x\\]", "So\n2. a\n3. $$x$$"),
			("1. \\[x\\]\n  so\n2. \\[y\\]\n3. b", "1. $$\n   x\n   $$\n  so\n2. $$y$$\n3. b"),
			("1. a\n   - b\n   c\n2. \\[x\\]", "1. a\n   - b\n   c\n2. $$\n   x\n   $$"),
			("2. a\n3. \\[x\\]", "2. a\n3. $$\n   x\n   $$"),
			("1. a\n   b\n2. \\[x\\]", "1. a\n   b\n2. $$\n   x\n   $$"),
			("Steps:\n\n2. \\[x\\]", "Steps:\n\n2. $$\n   x\n   $$"),
		] {
			assert_eq!(transform_math_delimiters(source), expected, "{source}");
		}
		assert_eq!(drawn_blocks("Steps:\n2. \\[x\\]\n\nMore").last().map(String::as_str), Some("More"));
		assert_eq!(drawn_blocks("- Inner: \\[x=1\\]\n- Next"), ["list", "step", "Inner:", "x=1", "step", "Next"]);
		assert_eq!(drawn_blocks("1. Expand: \\[x\\] - which\n2. Next"), ["list", "step", "Expand:", "x", "- which", "step", "Next"]);
	}

	#[test]
	fn a_finished_paragraph_keeps_its_bytes_while_more_is_written() {
		for (reply, finished) in [
			("It costs $40.\n\nMore words.\n\nLet $x$ be", "It costs \\$40.\n\n"),
			("Café 価格 $4 é.\n\n> 面積 \\[é\n> > b\\] だ $7\n\nLet $x$ be", "Café 価格 \\$4 é.\n\n"),
			("> 面積 \\[é\n> > b\\] だ\n\n> $$é\n> = b$$ だ $7\n\n| é | \\[é\\] |\n|---|---|\n| $5 | \\[é|b\\] |", "> 面積 \n> $$\n> é\n> > b\n> $$\n> だ\n\n"),
		] {
			let whole = transform_math_delimiters(reply);
			assert!(whole.starts_with(finished), "{whole}");
			let written = reply.find("\n\n").expect("a finished paragraph") + 2;
			for end in (0..reply.len()).filter(|&end| reply.is_char_boundary(end)) {
				let shown = transform_math_delimiters(&reply[..end]);
				assert!(end < written || shown.starts_with(finished), "{shown}");
			}
		}
	}

	#[test]
	fn a_formula_over_two_lines_that_starts_a_line_stays_in_its_sentence() {
		for (source, expected) in [
			("\\(a +\nb\\) then words", "$$a + b$$ then words"),
			("1. \\(a +\n   b\\) then words", "1. $$a + b$$ then words"),
			("> \\(a +\n> b\\) then words", "> $$a + b$$ then words"),
			("> \\(a\n> > b\\) then words", "> $$a > b$$ then words"),
			("> > \\(a +\n> > b\\) then words", "> > $$a + b$$ then words"),
			("> \\(\n> a\n> \\) then words", "> $$a$$ then words"),
			("\\(a + % first\nb\\) then words", "$$a + b$$ then words"),
			("  \\[a + % first\nb\\]", "  $$a + b$$"),
			("\\(5\\% +\nb\\) then words", "$$5\\% + b$$ then words"),
			("\\(a +  b\\) then words", "$$a +  b$$ then words"),
			("See \\(a +\nb\\) then words", "See $$a +\nb$$ then words"),
			("> See \\(a +\n> b\\) then words", "> See $$a +\n> b$$ then words"),
			("\\(a +\nb", "\\(a +\nb"),
		] {
			assert_eq!(transform_math_delimiters(source), expected, "{source}");
		}
		let root = parse_mdast(&transform_math_delimiters("\\(a +\nb\\) then words"), &markdown_math_options()).expect("the text parses");
		let Some([Node::Paragraph(paragraph)]) = root.children().map(Vec::as_slice) else { panic!("one paragraph, not {root:?}") };
		assert!(matches!(paragraph.children.as_slice(), [Node::InlineMath(_), Node::Text(words)] if words.value == " then words"));
	}

	#[test]
	fn a_reply_without_a_glued_formula_comes_out_as_it_went_in() {
		for unchanged in [
			"$$\na\n\nb\n$$\n\nSo\n\n$$\nc\n$$",
			"1. $$\n   x\n   $$\n\nThen $y$.",
			"> $$\n> x\n> $$",
			"$$\r\nx\r\n$$\r\n\r\nDone\r\n",
			"Here $$x +\ny$$ is short.",
			"$$\n\\frac{1",
			"$$\\begin{aligned}\na &= b",
			"```sh\necho $$\n$$a\nb$$\n```\n\n$$\nx\n$$",
			"Code:\n\n    $$a\n    b$$\n\nDone",
			"`$$` and `echo $$`\n$$x$$",
			"$$x stays open\n```sh\necho $$\n```",
			"$$\\text{for $x$}\n= b$$ is short.",
			"$$a\n= b$",
			"$$a\n= \\$$ b",
			"$$a\n= 5\\$$",
			"$$\na\n= 5\\$$\n$$",
			"$$\na\n\nb$$ c\n$$",
			"$$$\na$$ b\n$$$",
		] {
			assert_eq!(transform_math_delimiters(unchanged), unchanged);
		}
	}

	#[test]
	fn two_prices_in_a_sentence_never_become_math() {
		let drawn_math = |source: &str| {
			let mut math = Vec::new();
			let mut pending = vec![parse_mdast(&transform_math_delimiters(source), &markdown_math_options()).expect("the text parses")];
			while let Some(node) = pending.pop() {
				if let Node::InlineMath(found) = &node {
					math.push(found.value.clone());
				}
				pending.extend(node.children().cloned().unwrap_or_default());
			}
			math
		};
		for prices in ["A coffee costs $4 and a muffin costs $3.", "$5-$10", "$4, then $3 and $2", r"$4 and \$3"] {
			assert_eq!(drawn_math(prices), Vec::<String>::new(), "{prices}");
		}
		assert_eq!(drawn_math("It costs $4 and $x$ more, $2y$ in all"), ["2y", "x"]);
		assert_eq!(drawn_math("The fixed cost is $500 ($F$) and each unit costs $20 ($v$)."), ["v", "F"]);
		for unchanged in ["$2x$ and $x$", "`$4` and $x$", r"It costs \$5.", "See https://shop.de/?p=$5 and www.shop.de/$5.", "See https://en.wikipedia.org/wiki/A_(b)?x=$5"] {
			assert_eq!(transform_math_delimiters(unchanged), unchanged);
		}
		assert_eq!(transform_math_delimiters("It costs $5."), r"It costs \$5.");
		assert_eq!(transform_math_delimiters("[Tickets](https://shop.de)-$5"), r"[Tickets](https://shop.de)-\$5");
		for (source, expected) in [
			(r#"In a script $1 is the first argument, so `echo "$1"` prints it."#, r#"In a script \$1 is the first argument, so `echo "$1"` prints it."#),
			("It costs $5. Run `echo $1 $2` now.", r"It costs \$5. Run `echo $1 $2` now."),
			("It costs $5. `echo $1` `ls`", r"It costs \$5. `echo $1` `ls`"),
			("It costs $5. Run ``echo $1`` now.", r"It costs \$5. Run ``echo $1`` now."),
			("```sh\na\n\nb\n```\nOne is $5 and two are $9. Run `b`.", "```sh\na\n\nb\n```\nOne is \\$5 and two are \\$9. Run `b`."),
			("It goes to https://$1/$2 now.", r"It goes to https://\$1/\$2 now."),
			("|a|b|\n|---|---|\n|https://a.de|$5 to $6|", "|a|b|\n|---|---|\n|https://a.de|\\$5 to \\$6|"),
			("A lone ` mark, then $5.\n\nAnother ` mark", "A lone ` mark, then \\$5.\n\nAnother ` mark"),
		] {
			assert_eq!(transform_math_delimiters(source), expected);
		}
	}

	#[test]
	fn normalize_callouts_rewrites_single_line_alerts_and_keeps_code_and_escapes() {
		assert_eq!(normalize_callouts("> [!IMPORTANT] Key idea."), "> [!IMPORTANT]\n> Key idea.");
		assert_eq!(normalize_callouts("  > [!important]\tWatch the sign."), "  > [!IMPORTANT]\n  > Watch the sign.");
		assert_eq!(normalize_callouts("> [!IMPORTANT] First line.\n> Second line."), "> [!IMPORTANT]\n> First line.\n> Second line.");
		assert_eq!(normalize_callouts("> [!IMPORTANT]\n> Already multi-line."), "> [!IMPORTANT]\n> Already multi-line.");
		assert_eq!(normalize_callouts("> \\[!IMPORTANT] Escaped stays literal."), "> \\[!IMPORTANT] Escaped stays literal.");
		assert_eq!(normalize_callouts("> > [!IMPORTANT] Nested stays literal."), "> > [!IMPORTANT] Nested stays literal.");
		assert_eq!(normalize_callouts("> Ordinary quote."), "> Ordinary quote.");
		let list_nested = "- Note:\n  > [!IMPORTANT] Check the sign.";
		assert_eq!(normalize_callouts(list_nested), list_nested);
		let loose_nested = "1. Note:\n\n   > [!IMPORTANT] Check the sign.\n\n> [!IMPORTANT] Top level.";
		assert_eq!(normalize_callouts(loose_nested), "1. Note:\n\n   > [!IMPORTANT] Check the sign.\n\n> [!IMPORTANT]\n> Top level.");
		let fenced = "```md\n> [!IMPORTANT] Inside code.\n```\n~~~text\n> [!IMPORTANT] Also code.\n~~~\n> [!IMPORTANT] Outside.";
		assert_eq!(normalize_callouts(fenced), "```md\n> [!IMPORTANT] Inside code.\n```\n~~~text\n> [!IMPORTANT] Also code.\n~~~\n> [!IMPORTANT]\n> Outside.");
	}
}
