//! Legacy math delimiter compatibility (`transform_math_delimiters`) and display-only
//! tool-content recovery (`repair_math_for_display`).
//! Source records are never rewritten.

use super::spans::{ContentSpan, escaped, map_math_content, parse_fence_close, parse_fence_open, read_content_spans};
use super::tex_scan::{
	TexKind, can_parse_tex, known_tex_command, numeric_percent_escape, outside_tex_comments, recover_document_layout,
	tex_ranges,
};

fn line_prefix(text: &str, i: usize) -> &str {
	let start = text[..i].rfind('\n').map_or(0, |o| o + 1);
	&text[start..i]
}

fn indented(text: &str, i: usize) -> bool {
	let prefix = line_prefix(text, i);
	!prefix.is_empty() && prefix.bytes().all(|b| b == b' ' || b == b'\t')
}

fn block_position(text: &str, i: usize) -> bool {
	line_prefix(text, i).bytes().all(|b| b == b' ' || b == b'\t')
}

/// Replaces literal `\$` inside single-dollar math with `\text{\textdollar}` so the Markdown
/// parser does not close the inline math span early.
fn replace_escaped_dollars(content: &str) -> String {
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

/// Moves the `$$` of multi-line glued display blocks (`$$\begin{aligned}...\end{aligned}$$`) onto
/// lines of their own inside prose spans, leaving one-line `$$...$$`, already-framed blocks and
/// code spans untouched.
fn unglue_prose(prose: &str) -> String {
	if !prose.contains("$$") {
		return prose.to_owned();
	}
	let lines: Vec<&str> = prose.split('\n').collect();
	let mut out = Vec::with_capacity(lines.len() + 2);
	let mut i = 0;
	while i < lines.len() {
		let line = lines[i];
		let indent_len = line.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
		let rest = &line[indent_len..];
		if let Some(after_open) = rest.strip_prefix("$$")
			&& !after_open.is_empty()
			&& !after_open.as_bytes()[0].is_ascii_whitespace()
			&& !after_open.contains("$$")
		{
			let mut end = None;
			let mut j = i + 1;
			while j < lines.len() {
				let candidate = lines[j];
				if candidate.bytes().all(|b| b == b' ' || b == b'\t') {
					break;
				}
				let trimmed = candidate.trim_end_matches([' ', '\t']);
				if let Some(before_close) = trimmed.strip_suffix("$$") {
					if !before_close.contains("$$") {
						end = Some((j, before_close));
					}
					break;
				}
				if candidate.contains("$$") {
					break;
				}
				j += 1;
			}
			if let Some((close_ix, close_body)) = end {
				let indent = &line[..indent_len];
				out.push(format!("{indent}$$"));
				out.push(after_open.to_owned());
				for mid in &lines[i + 1..close_ix] {
					out.push((*mid).to_owned());
				}
				out.push(close_body.to_owned());
				out.push(format!("{indent}$$"));
				i = close_ix + 1;
				continue;
			}
		}
		out.push(line.to_owned());
		i += 1;
	}
	out.join("\n")
}

fn unglue_display_blocks(markdown: &str) -> String {
	if !markdown.contains("$$") {
		return markdown.to_owned();
	}
	let mut out = String::with_capacity(markdown.len());
	for span in read_content_spans(markdown) {
		match span {
			ContentSpan::Prose(raw) => out.push_str(&unglue_prose(&raw)),
			ContentSpan::Code { raw, .. } | ContentSpan::Math { raw, .. } => out.push_str(&raw),
		}
	}
	out
}

fn collapse_newlines(body: &str) -> String {
	let mut out = String::with_capacity(body.len());
	let mut first = true;
	for line in body.split('\n') {
		let trimmed = line.trim();
		if trimmed.is_empty() {
			continue;
		}
		if !first {
			out.push(' ');
		}
		out.push_str(trimmed);
		first = false;
	}
	out
}

/// `raw` with a backslash before each price's dollar that has another dollar after it, in `raw` or
/// in `rest`. The Markdown parser pairs any two dollars, so it would draw the words between two
/// prices as math.
fn escape_prices(raw: &str, rest: &str) -> String {
	let mut out = String::with_capacity(raw.len() + 2);
	for (at, c) in raw.char_indices() {
		let after = &raw[at + c.len_utf8()..];
		let price = c == '$' && !raw[..at].ends_with('$') && !escaped(raw, at) && after.starts_with(|c: char| c.is_ascii_digit());
		if price && (after.contains('$') || rest.contains('$')) {
			out.push('\\');
		}
		out.push(c);
	}
	out
}

/// Converts legacy `\(...\)` and `\[...\]` into dollar math, unglues multi-line `$$...$$` display
/// blocks, protects `\$` in single-dollar math, keeps prices as words and spaces `<` before
/// tag-like characters. Never touches code spans or fenced code blocks.
pub(crate) fn transform_math_delimiters(source: &str) -> String {
	let markdown = unglue_display_blocks(source);
	let mut out = String::with_capacity(markdown.len());
	let mut offset = 0;
	for span in read_content_spans(&markdown) {
		match span {
			ContentSpan::Prose(raw) => {
				offset += raw.len();
				out.push_str(&escape_prices(&raw, &markdown[offset..]));
			}
			ContentSpan::Code { raw, .. } => {
				offset += raw.len();
				out.push_str(&raw);
			}
			ContentSpan::Math { raw, open, body, close, .. } => {
				let start = offset;
				offset += raw.len();
				match open.as_str() {
					"$" => {
						out.push('$');
						out.push_str(&replace_escaped_dollars(&space_tags(&body)));
						out.push_str(&close);
					}
					"$$" => {
						out.push_str(&open);
						out.push_str(&space_tags(&body));
						out.push_str(&close);
					}
					"\\(" => {
						let trimmed = body.trim();
						if trimmed.is_empty() {
							out.push_str(&raw);
						} else {
							out.push_str("$$");
							out.push_str(&space_tags(trimmed));
							out.push_str("$$");
						}
					}
					"\\[" => {
						let trimmed = body.trim();
						if trimmed.is_empty() {
							out.push_str(&raw);
						} else if indented(&markdown, start) {
							out.push_str("$$");
							out.push_str(&space_tags(&collapse_newlines(trimmed)));
							out.push_str("$$");
						} else {
							let before = if block_position(&markdown, start) { "" } else { "\n\n" };
							let end = start + raw.len();
							let after = if end == markdown.len() || markdown.as_bytes()[end] == b'\n' { "" } else { "\n\n" };
							out.push_str(before);
							out.push_str("$$\n");
							out.push_str(&space_tags(trimmed));
							out.push_str("\n$$");
							out.push_str(after);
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

fn is_list_marker(line: &str) -> bool {
	let bytes = line.as_bytes();
	if matches!(bytes.first(), Some(b'-' | b'*' | b'+')) && matches!(bytes.get(1), Some(b' ' | b'\t')) {
		return true;
	}
	let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
	digits > 0 && digits <= 9 && matches!(bytes.get(digits), Some(b'.' | b')')) && matches!(bytes.get(digits + 1), Some(b' ' | b'\t'))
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
		assert_eq!(transform_math_delimiters("$0<r<n$"), "$0< r< n$");
		let glued = "watch:\n\n$$\\begin{aligned}\nT(3) &= T(2) + c\\\\\nT(1) &= K + c\n\\end{aligned}$$\n\nPlug back up.";
		assert_eq!(transform_math_delimiters(glued), "watch:\n\n$$\n\\begin{aligned}\nT(3) &= T(2) + c\\\\\nT(1) &= K + c\n\\end{aligned}\n$$\n\nPlug back up.");
		for unchanged in ["a $$x^2$$ b", "$$x^2$$", "$$\nx^2\n$$", "```\n$$a\nb$$\n```"] {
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
		for unchanged in ["It costs $5.", "$2x$ and $x$", "`$4` and $x$"] {
			assert_eq!(transform_math_delimiters(unchanged), unchanged);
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
