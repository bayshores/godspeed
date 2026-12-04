//! TeX command probes, environment/comment boundaries, and document-level escape layout recovery
//! shared by display-only tool-content recovery.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock, PoisonError};

use gs_json::Json;
use markdown::ParseOptions;
use markdown::mdast::Node;

use super::spans::{
	ContentSpan, escaped, leading_run, next_char_step, parse_fence_close, parse_fence_open, parse_mdast,
	read_content_spans,
};
use crate::math::{Placement, lay_out};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TexKind {
	Row,
	Encoded,
	Comment,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct TexRange {
	pub(super) start: usize,
	pub(super) end: usize,
	pub(super) kind: TexKind,
	pub(super) factor: usize,
}

/// Maximum entries retained in the global TeX command probe cache.
const MAX_TEX_COMMAND_CACHE: usize = 1024;

#[derive(Default)]
struct TexCommandCache {
	tick: u64,
	entries: HashMap<String, (u64, bool)>,
}

impl TexCommandCache {
	fn get(&mut self, name: &str) -> Option<bool> {
		let (used, known) = self.entries.get_mut(name)?;
		self.tick = self.tick.wrapping_add(1);
		*used = self.tick;
		Some(*known)
	}

	fn insert(&mut self, name: String, known: bool) {
		self.tick = self.tick.wrapping_add(1);
		let tick = self.tick;
		if self.entries.len() >= MAX_TEX_COMMAND_CACHE
			&& !self.entries.contains_key(&name)
			&& let Some(oldest) = self.entries.iter().min_by_key(|(_, (u, _))| *u).map(|(k, _)| k.clone())
		{
			self.entries.remove(&oldest);
		}
		self.entries.insert(name, (tick, known));
	}
}

/// Probes whether `name` is a known TeX command in RaTeX (missing-argument errors still count as known).
pub(super) fn known_tex_command(name: &str) -> bool {
	if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphabetic()) {
		return false;
	}
	static CACHE: OnceLock<Mutex<TexCommandCache>> = OnceLock::new();
	let cache = CACHE.get_or_init(|| Mutex::new(TexCommandCache::default()));
	if let Some(known) = cache.lock().unwrap_or_else(PoisonError::into_inner).get(name) {
		return known;
	}
	let probe = format!("\\{name}");
	let known = match ratex_parser::parse(&probe) {
		Ok(_) => true,
		Err(err) => !err.to_string().contains(&format!("Undefined control sequence: {probe}")),
	};
	cache.lock().unwrap_or_else(PoisonError::into_inner).insert(name.to_owned(), known);
	known
}

pub(super) fn can_parse_tex(body: &str, display: bool) -> bool {
	lay_out(body, if display { Placement::Display } else { Placement::Inline }).is_ok()
}

/// Whether the `%` at `percent` is an over-escaped numeric percentage (`60\\%`) rather than a comment.
pub(super) fn numeric_percent_escape(inner: &str, percent: usize) -> bool {
	let bytes = inner.as_bytes();
	let mut start = percent;
	while start > 0 && bytes[start - 1] == b'\\' {
		start -= 1;
	}
	let slashes = percent - start;
	if slashes < 2 || !slashes.is_multiple_of(2) {
		return false;
	}
	let before = inner[..start].trim_end_matches([' ', '\t']);
	if !before.as_bytes().last().is_some_and(u8::is_ascii_digit) {
		return false;
	}
	let tail = &inner[percent + 1..];
	if tail.chars().all(|c| c.is_whitespace() || matches!(c, '.' | ')' | ']' | '}')) {
		return true;
	}
	if tail.contains('\r') || tail.contains('\n') {
		return false;
	}
	!tail.trim_start_matches([' ', '\t']).as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
}

fn parse_env_marker(s: &str) -> Option<(bool, &str, usize)> {
	let (is_begin, rest, head) = if let Some(r) = s.strip_prefix("begin") {
		(true, r, 5)
	} else {
		let r = s.strip_prefix("end")?;
		(false, r, 3)
	};
	let ws = rest.len() - rest.trim_start().len();
	let after_ws = &rest[ws..];
	let inner = after_ws.strip_prefix('{')?;
	let close = inner.find(['{', '}'])?;
	if inner.as_bytes()[close] != b'}' || close == 0 {
		return None;
	}
	Some((is_begin, &inner[..close], head + ws + 1 + close + 1))
}

fn scan_braced_group_end(inner: &str, open_brace: usize) -> Option<usize> {
	let bytes = inner.as_bytes();
	let mut depth = 1usize;
	let mut j = open_brace + 1;
	while j < bytes.len() && depth > 0 {
		if bytes[j] == b'%' && !escaped(inner, j) {
			j = inner[j..].find('\n').map_or(inner.len(), |o| j + o + 1);
			continue;
		}
		if !escaped(inner, j) {
			match bytes[j] {
				b'{' => depth += 1,
				b'}' => depth -= 1,
				_ => {}
			}
		}
		j += next_char_step(inner, j);
	}
	(depth == 0).then_some(j)
}
pub(super) fn tex_ranges(inner: &str) -> Vec<TexRange> {
	let bytes = inner.as_bytes();
	let mut ranges: Vec<TexRange> = Vec::new();
	let mut stack: Vec<(String, usize, usize)> = Vec::new();
	let mut i = 0;

	while i < bytes.len() {
		if bytes[i] == b'%' && !escaped(inner, i) {
			let mut start = i;
			while start > 0 && bytes[start - 1] == b'\\' {
				start -= 1;
			}
			let factor = stack
				.last()
				.map(|f| f.2)
				.or_else(|| ranges.iter().rev().find(|r| r.kind == TexKind::Encoded && i >= r.start && i < r.end).map(|r| r.factor));
			let encoded_lit = factor.is_some_and(|f| f > 1 && (i - start) % f == 0 && ((i - start) / f) % 2 == 1);
			let native = stack.iter().any(|f| f.2 == 1) || ranges.iter().any(|r| r.kind == TexKind::Row && i >= r.start && i < r.end);
			if encoded_lit || (!native && numeric_percent_escape(inner, i)) {
				i += 1;
				continue;
			}
			let end = inner[i..].find('\n').map_or(inner.len(), |o| i + o + 1);
			ranges.push(TexRange { start: i, end, kind: TexKind::Comment, factor: 1 });
			i = end;
			continue;
		}
		if bytes[i] != b'\\' {
			i += next_char_step(inner, i);
			continue;
		}
		let count = leading_run(&bytes[i..], b'\\');
		let end = i + count;
		if let Some((is_begin, name, consumed)) = parse_env_marker(&inner[end..]) {
			let factor = if count % 2 == 1 { 1 } else { count };
			if is_begin {
				stack.push((name.to_owned(), i, factor));
			} else if stack.last().is_some_and(|top| top.0 == name && top.2 == factor)
				&& let Some((_, open_start, open_factor)) = stack.pop()
			{
				let kind = if open_factor == 1 { TexKind::Row } else { TexKind::Encoded };
				ranges.push(TexRange { start: open_start, end: end + consumed, kind, factor: open_factor });
			}
			i = end + consumed;
			continue;
		}
		if let Some(after_sub) = inner[end..].strip_prefix("substack") {
			let ws = after_sub.len() - after_sub.trim_start().len();
			let brace = end + "substack".len() + ws;
			if inner.as_bytes().get(brace) == Some(&b'{')
				&& let Some(group_end) = scan_braced_group_end(inner, brace)
			{
				let (kind, factor) = if count % 2 == 1 { (TexKind::Row, 1) } else { (TexKind::Encoded, count) };
				ranges.push(TexRange { start: i, end: group_end, kind, factor });
			}
		}
		i = end;
	}
	ranges.sort_by_key(|r| r.start);
	ranges
}

pub(super) fn outside_tex_comments(body: &str, mut transform: impl FnMut(&str) -> String) -> String {
	let mut from = 0;
	let mut out = String::with_capacity(body.len());
	for range in tex_ranges(body).into_iter().filter(|r| r.kind == TexKind::Comment) {
		out.push_str(&transform(&body[from..range.start]));
		out.push_str(&body[range.start..range.end]);
		from = range.end;
	}
	out.push_str(&transform(&body[from..]));
	out
}

/// Decodes one extra JSON-string layer from a complete standalone escaped code fence.
fn decode_escaped_code_fence(raw: &str) -> Option<String> {
	if raw.contains('\r') || raw.contains('\n') {
		return None;
	}
	let decoded = match gs_json::parse(&format!("\"{raw}\"")).ok()? {
		Json::Str(s) => s,
		_ => return None,
	};
	let lines: Vec<&str> = decoded.split('\n').map(|l| l.trim_end_matches('\r')).collect();
	if lines.len() < 2 {
		return None;
	}
	let (open_ch, open_len) = parse_fence_open(lines.first()?)?;
	let (close_ch, close_len) = parse_fence_close(lines.last()?)?;
	if close_ch != open_ch || close_len < open_len {
		return None;
	}
	let root = parse_mdast(&decoded, &ParseOptions::default())?;
	match root.children().map(Vec::as_slice) {
		Some([Node::Code(_)]) => Some(decoded),
		_ => None,
	}
}

fn collect_declared_n_macros(text: &str) -> HashSet<String> {
	let mut declared = HashSet::new();
	let bytes = text.as_bytes();
	let mut i = 0;
	while i < bytes.len() {
		if bytes[i] != b'\\' {
			i += next_char_step(text, i);
			continue;
		}
		let rest = &text[i + 1..];
		let after_cmd = ["newcommand", "renewcommand", "providecommand", "def", "gdef", "edef"]
			.iter()
			.find_map(|cmd| rest.strip_prefix(cmd));
		if let Some(mut after) = after_cmd {
			if let Some(r) = after.strip_prefix('*') {
				after = r;
			}
			after = after.trim_start();
			if let Some(r) = after.strip_prefix('{') {
				after = r.trim_start();
			}
			if let Some(after_bs) = after.strip_prefix('\\') {
				let word_len = after_bs.bytes().take_while(u8::is_ascii_alphabetic).count();
				let word = &after_bs[..word_len];
				if word.starts_with('n') && word.len() >= 2 {
					declared.insert(word.to_owned());
				}
			}
		}
		i += 1;
	}
	declared
}

fn looks_like_path(part: &str, offset: usize, token: &str) -> bool {
	let prefix = &part[..offset];
	let word_start = prefix.rfind(char::is_whitespace).map_or(0, |at| at + prefix[at..].chars().next().map_or(1, char::len_utf8));
	let combined = format!("{}{token}", &prefix[word_start..]);
	if combined.starts_with('/') || combined.starts_with("http://") || combined.starts_with("https://") {
		return true;
	}
	let b = combined.as_bytes();
	b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
}

fn decode_n_escapes(part: &str, known_n: &impl Fn(&str) -> bool) -> String {
	let bytes = part.as_bytes();
	let mut out = String::with_capacity(part.len());
	let mut i = 0;
	while i < bytes.len() {
		if bytes[i] == b'\\' {
			let slashes = leading_run(&bytes[i..], b'\\');
			let after = i + slashes;
			if after < bytes.len() && bytes[after] == b'n' {
				let word_len = bytes[after..].iter().take_while(|b| b.is_ascii_alphabetic()).count();
				let name = &part[after..after + word_len];
				let whole = &part[i..after + word_len];
				if slashes % 2 == 1 && !known_n(name) && !looks_like_path(part, i, whole) {
					out.push_str(&part[i..i + slashes - 1]);
					out.push('\n');
					out.push_str(&name[1..]);
				} else {
					out.push_str(whole);
				}
				i = after + word_len;
				continue;
			}
			out.push_str(&part[i..after]);
			i = after;
		} else {
			let step = next_char_step(part, i);
			out.push_str(&part[i..i + step]);
			i += step;
		}
	}
	out
}

fn line_prefix_is_short_indent(out: &str) -> bool {
	let line = out.rfind('\n').map_or(out, |at| &out[at + 1..]);
	line.len() <= 3 && line.bytes().all(|b| b == b' ' || b == b'\t')
}

fn scan_layout_evidence(candidates: &str, known_n: &impl Fn(&str) -> bool) -> (usize, bool) {
	let mut evidence = 0usize;
	let mut has_overescaped_cmd = false;
	let bytes = candidates.as_bytes();
	let mut i = 0;
	while i < bytes.len() {
		if bytes[i] != b'\\' {
			i += next_char_step(candidates, i);
			continue;
		}
		let slashes = leading_run(&bytes[i..], b'\\');
		let after = i + slashes;
		let word_len = bytes[after..].iter().take_while(|b| b.is_ascii_alphabetic()).count();
		if word_len > 0 {
			let word = &candidates[after..after + word_len];
			if !slashes.is_multiple_of(2) && word.starts_with('n') && !known_n(word) {
				evidence += 1;
			} else if slashes.is_multiple_of(2) && known_tex_command(word) {
				has_overescaped_cmd = true;
			}
		}
		i = after + word_len;
	}
	(evidence, has_overescaped_cmd)
}

/// Recovers literal `\n` document layout and extra-encoded fenced code blocks when structural
/// evidence is present. Known `n`-commands, paths, comments and native code stay untouched.
pub(super) fn recover_document_layout(text: &str) -> String {
	let spans = read_content_spans(text);
	let mut candidates = String::new();
	for span in &spans {
		match span {
			ContentSpan::Prose(raw) | ContentSpan::Math { raw, .. } => {
				if !candidates.is_empty() {
					candidates.push('\0');
				}
				candidates.push_str(raw);
			}
			ContentSpan::Code { .. } => {}
		}
	}
	let declared = collect_declared_n_macros(&candidates);
	let known_n = |name: &str| declared.contains(name) || known_tex_command(name);
	let (evidence, has_overescaped_cmd) = scan_layout_evidence(&candidates, &known_n);

	let recovered_fences: Vec<Option<String>> = spans
		.iter()
		.map(|span| match span {
			ContentSpan::Code { raw, escaped_fence: true } => decode_escaped_code_fence(raw),
			_ => None,
		})
		.collect();
	let has_escaped_fence = recovered_fences.iter().any(Option::is_some);
	let structural = has_escaped_fence || evidence >= 2 || candidates.contains("\\n\\n") || (evidence > 0 && has_overescaped_cmd);
	if !structural {
		return text.to_owned();
	}

	let projected: Vec<String> = spans
		.iter()
		.zip(recovered_fences)
		.map(|(span, fence)| match span {
			ContentSpan::Math { body, .. } => outside_tex_comments(body, |part| decode_n_escapes(part, &known_n)),
			ContentSpan::Code { raw, .. } => fence.unwrap_or_else(|| raw.clone()),
			ContentSpan::Prose(raw) => decode_n_escapes(raw, &known_n),
		})
		.collect();

	let mut out = String::with_capacity(text.len());
	for (ix, (span, body)) in spans.iter().zip(&projected).enumerate() {
		let next_starts_newline = spans.get(ix + 1).zip(projected.get(ix + 1)).is_some_and(|(next_span, next_body)| {
			let head = match next_span {
				ContentSpan::Math { open, .. } => open.as_str(),
				_ => next_body.as_str(),
			};
			head.starts_with('\n') || head.starts_with('\r')
		});
		match span {
			ContentSpan::Code { raw, .. } if body != raw => {
				if !line_prefix_is_short_indent(&out) {
					out.push_str("\n\n");
				}
				out.push_str(body);
				if spans.get(ix + 1).is_some() && !next_starts_newline {
					out.push_str("\n\n");
				}
			}
			ContentSpan::Math { open, body: orig, close, .. } if open.len() >= 2 && open.bytes().all(|b| b == b'$') && body != orig && body.contains('\n') => {
				if !line_prefix_is_short_indent(&out) {
					out.push_str("\n\n");
				}
				out.push_str(open);
				if !body.starts_with('\n') {
					out.push('\n');
				}
				out.push_str(body);
				if !body.ends_with('\n') {
					out.push('\n');
				}
				out.push_str(close);
				if spans.get(ix + 1).is_some() && !next_starts_newline {
					out.push_str("\n\n");
				}
			}
			ContentSpan::Math { open, close, .. } => {
				out.push_str(open);
				out.push_str(body);
				out.push_str(close);
			}
			ContentSpan::Prose(_) | ContentSpan::Code { .. } => out.push_str(body),
		}
	}
	out
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn tex_command_cache_evicts_when_full() {
		let mut cache = TexCommandCache::default();
		cache.insert("frac".to_owned(), true);
		for i in 0..MAX_TEX_COMMAND_CACHE {
			cache.insert(format!("cmd{i}"), false);
		}
		assert_eq!(cache.entries.len(), MAX_TEX_COMMAND_CACHE);
		assert!(cache.get("frac").is_none());
	}
}
