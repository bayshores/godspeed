//! Bars in the formulas of table rows. The Markdown parser cuts a row into cells at every bar
//! before it looks for math, so `| $P(A|B)$ | words |` would lose its last cell.

use std::ops::Range;

use super::spans::{ContentSpan, block_lead, container_lead, escaped, is_list_marker, parse_fence_open, read_content_spans};
use super::tex_scan::can_parse_tex;

/// How many columns a table's divider row such as `|---|:-:|` sets, or None for any other line.
fn divider_columns(row: &str) -> Option<usize> {
	let inner = row.strip_prefix('|').unwrap_or(row);
	let inner = inner.strip_suffix('|').unwrap_or(inner);
	let divides = |cell: &str| {
		let dashes = cell.trim();
		let dashes = dashes.strip_prefix(':').unwrap_or(dashes);
		let dashes = dashes.strip_suffix(':').unwrap_or(dashes);
		!dashes.is_empty() && dashes.bytes().all(|b| b == b'-')
	};
	(row.contains('|') && inner.split('|').all(divides)).then(|| inner.split('|').count())
}

/// How many cells the Markdown parser cuts `row` into.
fn cells(row: &str) -> usize {
	let bars = row.match_indices('|').filter(|&(at, _)| !escaped(row, at)).count();
	let closed = row.len() > 1 && row.ends_with('|') && !escaped(row, row.len() - 1);
	bars + 1 - usize::from(row.starts_with('|')) - usize::from(closed)
}

/// A table's row in the text, and whether it would be cut into more cells than its table has columns.
pub(super) struct TableRow {
	pub(super) place: Range<usize>,
	pub(super) overfull: bool,
}

/// The table rows of `markdown`, in order and without the divider rows. It reads the lines and not
/// the parsed text, since a header with a bar too many is not parsed as a table.
pub(super) fn table_rows(markdown: &str) -> Vec<TableRow> {
	let mut rows = Vec::new();
	let mut table: Option<(usize, bool)> = None;
	let mut above = (0..0, "");
	let mut at = 0;
	for line in markdown.split('\n') {
		let place = at..at + line.len();
		let quoted = line.trim_start().starts_with('>');
		let row = line.trim_start_matches([' ', '\t', '>']).trim_end();
		let ends_table = row.is_empty() || is_list_marker(row) || parse_fence_open(row).is_some();
		if let Some((columns, _)) = table.filter(|&(_, in_quote)| in_quote == quoted && !ends_table) {
			rows.push(TableRow { place: place.clone(), overfull: cells(row) > columns });
		} else {
			table = divider_columns(row).filter(|_| !above.1.is_empty()).map(|columns| (columns, quoted));
			if let Some((columns, _)) = table {
				rows.push(TableRow { place: above.0, overfull: cells(above.1) > columns });
			}
		}
		above = (place, &row[block_lead(row)..]);
		at += line.len() + 1;
	}
	rows
}

/// Whether the Markdown parser looks for no table in a line that starts as `row` does. `# ` starts a
/// real heading, and a formula in brackets is written with dollars later.
fn hides_table(row: &str) -> bool {
	let heading = row.trim_start_matches('#').starts_with(' ') && row.starts_with('#');
	!heading && (row.starts_with(['*', '_', '`', '~', '{', '#', 'e', 'i', '$']) || row.starts_with("\\(") || row.starts_with("\\["))
}

/// `markdown` with a bar at the start of each table row that the parser would else not read as one.
/// A line below a table that has a bar only in its code or formula is no row.
pub(super) fn open_rows(markdown: String) -> String {
	let starts = table_rows(&markdown).into_iter().filter_map(|TableRow { place, .. }| {
		let line = &markdown[place.clone()];
		let row = container_lead(line).0;
		(line.contains('|') && hides_table(&line[row..])).then_some(place.start + row..place.end)
	});
	let hidden: Vec<Range<usize>> = starts.collect();
	if hidden.is_empty() {
		return markdown;
	}
	let mut bars = Vec::new();
	let mut at = 0;
	for span in read_content_spans(&markdown) {
		let (ContentSpan::Prose(raw) | ContentSpan::Code { raw, .. } | ContentSpan::Math { raw, .. }) = &span;
		if matches!(span, ContentSpan::Prose(_)) {
			bars.extend(raw.match_indices('|').map(|(bar, _)| at + bar).filter(|&bar| !escaped(&markdown, bar)));
		}
		at += raw.len();
	}
	let mut out = String::with_capacity(markdown.len() + 2 * hidden.len());
	let mut from = 0;
	for row in hidden.into_iter().filter(|row| bars.iter().any(|bar| row.contains(bar))) {
		out.push_str(&markdown[from..row.start]);
		out.push_str("| ");
		from = row.start;
	}
	out.push_str(&markdown[from..]);
	out
}

/// `tex` with `bare` in place of each bar, and each `\|` as `\Vert `.
fn write_bars(tex: &str, bare: &str) -> String {
	let mut out = String::with_capacity(tex.len() + 8);
	let mut chars = tex.chars();
	while let Some(c) = chars.next() {
		match c {
			'|' => out.push_str(bare),
			'\\' => match chars.next() {
				Some('|') => out.push_str("\\Vert "),
				next => {
					out.push('\\');
					out.extend(next);
				}
			},
			_ => out.push(c),
		}
	}
	out
}

/// The formula `tex` of an overfull row, its bars written so that no cell is cut at them. A column
/// setting (`{c|c}`) and plain text in a formula take no `\vert`; their bars get the backslash that
/// the parser takes off again. A formula whose bars all have one already cuts no cell.
pub(super) fn keep_in_cell(tex: &str) -> String {
	if tex.contains('\n') || tex.match_indices('|').all(|(at, _)| escaped(tex, at)) {
		return tex.to_owned();
	}
	let named = write_bars(tex, "\\vert ");
	if can_parse_tex(&named, false) { named } else { write_bars(tex, "\\|") }
}

#[cfg(test)]
mod tests {
	use markdown::mdast::Node;

	use super::super::repair::transform_math_delimiters;
	use super::super::spans::{markdown_math_options, parse_mdast};

	/// Each cell of the tables `source` is drawn with: its words, and its formulas between dollars.
	fn drawn_rows(source: &str) -> Vec<Vec<String>> {
		fn words(node: &Node) -> String {
			match node {
				Node::Text(text) => text.value.clone(),
				Node::InlineMath(math) => format!("${}$", math.value),
				_ => node.children().into_iter().flatten().map(words).collect(),
			}
		}
		let mut rows = Vec::new();
		let mut pending = vec![parse_mdast(&transform_math_delimiters(source), &markdown_math_options()).expect("the text parses")];
		while let Some(node) = pending.pop() {
			if let Node::TableRow(row) = &node {
				rows.push(row.children.iter().map(words).collect());
			}
			pending.extend(node.children().into_iter().flatten().rev().cloned());
		}
		rows
	}

	#[test]
	fn a_bar_in_a_formula_cuts_no_cell_of_a_table_row() {
		for formula in ["$P(A|B)$", "$$P(A|B)$$", "$$ P(A|B) $$", r"\(P(A|B)\)"] {
			let table = format!("| Term | Meaning |\n|---|:-:|\n| {formula} | chance of A given B |\n| $x$ | a number |");
			let rows = [["Term", "Meaning"], [r"$P(A\vert B)$", "chance of A given B"], ["$x$", "a number"]];
			assert_eq!(drawn_rows(&table), rows, "{formula}");
			assert_eq!(drawn_rows(&format!("> {}", table.replace('\n', "\n> "))), rows, "{formula} in a quote");
			assert_eq!(drawn_rows(&format!("1. {}", table.replace('\n', "\n   "))), rows, "{formula} in a list step");
		}
	}

	#[test]
	fn a_bar_in_a_formula_of_the_header_keeps_the_table() {
		assert_eq!(drawn_rows("| $|x|$ | $x$ |\n|---|---|\n| 2 | -2 |"), [[r"$\vert x\vert $", "$x$"], ["2", "-2"]]);
		assert_eq!(drawn_rows("Size | $|x|$\n--- | ---\n2 | 3"), [["Size", r"$\vert x\vert $"], ["2", "3"]]);
	}

	#[test]
	fn a_norm_beside_a_plain_bar_stays_a_norm() {
		assert_eq!(drawn_rows("| a | b |\n|---|---|\n| $\\|x\\| \\le |y|$ | words |")[1], [r"$\Vert x\Vert  \le \vert y\vert $", "words"]);
	}

	#[test]
	fn bars_that_take_no_vert_command_are_drawn_as_written() {
		for formula in [r"$\begin{array}{c|c} 1 & 2 \end{array}$", r"$\text{A|B}$"] {
			assert_eq!(drawn_rows(&format!("| a | b |\n|---|---|\n| {formula} | words |"))[1], [formula, "words"]);
		}
	}

	#[test]
	fn a_bracket_formula_stays_in_its_cell() {
		let table = "| Area | \\[r^2\\] |\n|---|---|\n| \\[P(A|B)\\] | \\[x\\] |\n| a | b |";
		let rows = [["Area", "$r^2$"], [r"$P(A\vert B)$", "$x$"], ["a", "b"]];
		assert_eq!(drawn_rows(table), rows);
		assert_eq!(drawn_rows(&format!("> {}", table.replace('\n', "\n> "))), rows);
		assert_eq!(drawn_rows("a | b\n--- | ---\n\\[x\\] | 3"), [["a", "b"], ["$x$", "3"]]);
		assert_eq!(drawn_rows("> $x$ | b\n> --- | ---\n> $y$ | 3"), [["$x$", "b"], ["$y$", "3"]]);
		assert_eq!(transform_math_delimiters("| a | b |\n|---|---|\n| 1 | 2 |\n\\[|x|\\]"), "| a | b |\n|---|---|\n| 1 | 2 |\n$$\n|x|\n$$");
	}

	#[test]
	fn a_row_without_a_bar_at_its_edge_stays_in_its_table_whatever_it_starts_with() {
		for (first, drawn) in [("**a**", "a"), ("_a_", "a"), ("`a`", ""), ("~~a~~", "a"), ("{a", "{a"), ("#a", "#a"), ("else", "else"), ("i", "i"), ("$x$", "$x$"), (r"\(x\)", "$x$"), (r"\[x\]", "$x$")] {
			let table = format!("{first} | b\n--- | ---\n{first} | 1\nc | 2");
			let rows = [[drawn, "b"], [drawn, "1"], ["c", "2"]];
			assert_eq!(drawn_rows(&table), rows, "{first}");
			assert_eq!(drawn_rows(&format!("> {}", table.replace('\n', "\n> "))), rows, "{first} in a quote");
			assert_eq!(drawn_rows(&format!("Words\n\n1. {}", table.replace('\n', "\n   "))), rows, "{first} in a list step");
		}
	}

	#[test]
	fn every_other_bar_comes_out_as_it_went_in() {
		for unchanged in [
			"a | b\n--- | ---\n1 | 2\n**Note:** words",
			"a | b\n--- | ---\n1 | 2\n`x|y` and $x$ are words",
			"a | b\n--- | ---\n1 | 2\n# Title | more",
			"```\na | b\n--- | ---\n**c** | 2\n```",
			"    a | b\n    --- | ---\n    **c** | 2",
		] {
			assert_eq!(transform_math_delimiters(unchanged), unchanged);
		}
		for unchanged in [
			"| price in $ | cost in $ |\n|---|---|\n| 1 | 2 |",
			"| a | b |\n|---|---|\n| price in $ | cost in $ | more |",
			"|a|b|\n|---|---|\n|US$|CA$|",
			"| a | b |\n|---|---|\n| $P(A\\|B)$ | an escaped bar |",
			"| a | b |\n|---|---|\n| $P(A\\|B)$ | an escaped bar | more |",
			"| a | b |\n|---|---|\n| `$|x|$` | code |",
			"| a | b |\n|---|---|\n| 1 | 2 |\n\nSo $|x|$ and $P(A|B)$ and $\\|x\\|$.",
			"| a | b |\n|---|---|\n| 1 | 2 |\n- So $|x| + |y|$.",
			"```\n| a | b |\n|---|---|\n| $|x|$ | c |\n```",
			"| a | b |\n|---|---|\n| $P(A|B",
			"$|x|$ | is a size",
		] {
			assert_eq!(transform_math_delimiters(unchanged), unchanged);
		}
	}
}
