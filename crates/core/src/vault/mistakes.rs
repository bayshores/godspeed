//! The "Mistakes to remember" lines: one per kind, the newest wording, the dates a kind came
//! back, and at most six kinds. A line is `- Bar count (Nov 20, again Nov 24): what went
//! wrong and the fix`.

use gs_base::text::capitalized;

use crate::spaces::today_note::MONTHS;

/// A mistake the teacher sends. `date` is a label such as "Nov 20".
#[derive(Debug, Clone, PartialEq)]
pub struct Mistake {
	pub kind: String,
	pub text: String,
	pub date: String,
}

pub const MAX_KINDS: usize = 6;

/// One written line, taken apart. `raw` holds a line godspeed cannot take apart, kept as it is.
#[derive(Debug, Clone)]
struct Entry {
	kind: String,
	dates: Vec<String>,
	text: String,
	raw: Option<String>,
}

/// The words as one list line, which ends at its first line break.
fn list_words(words: &str) -> String {
	words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A kind as stored: trimmed, and with a capital first letter lowered unless the second is a
/// capital too ("Bar count" is "bar count", "NFA design" stays).
fn normal_kind(kind: &str) -> String {
	let kind = list_words(kind);
	let mut chars = kind.chars();
	match (chars.next(), chars.next()) {
		(Some(first), second) if first.is_uppercase() && !second.is_some_and(char::is_uppercase) => first.to_lowercase().chain(kind.chars().skip(1)).collect(),
		_ => kind,
	}
}

/// The kind, dates and text of a line godspeed wrote. The last brackets before the text hold the
/// dates, since a kind can have brackets of its own. None for a line with no such dates: the
/// learner wrote it.
fn dated_parts(line: &str) -> Option<(&str, Vec<&str>, &str)> {
	let (head, text) = line.trim_start().strip_prefix("- ")?.split_once("): ")?;
	let (kind, dates) = head.rsplit_once(" (")?;
	let dates: Vec<&str> = dates.split(", ").map(|d| d.strip_prefix("again ").unwrap_or(d)).collect();
	dates.iter().all(|date| is_date(date)).then_some((kind, dates, text))
}

/// A label such as "Nov 20".
fn is_date(label: &str) -> bool {
	label.split_once(' ').is_some_and(|(month, day)| MONTHS.contains(&month) && day.parse::<u8>().is_ok())
}

/// The kind a list line names: the words before the dates godspeed wrote, or in the learner's own
/// line the words up to " (" or ":".
pub fn line_kind(line: &str) -> Option<String> {
	let rest = line.trim_start().strip_prefix("- ")?;
	let words = dated_parts(line).map_or_else(
		|| {
			let end = rest.find(" (").into_iter().chain(rest.find(':')).min().unwrap_or(rest.len());
			&rest[..end]
		},
		|(kind, ..)| kind,
	);
	let kind = normal_kind(words);
	(!kind.is_empty()).then_some(kind)
}

impl Entry {
	fn new(m: &Mistake) -> Entry {
		Entry { kind: normal_kind(&m.kind), dates: vec![m.date.clone()], text: list_words(&m.text), raw: None }
	}

	fn parse(line: &str) -> Entry {
		let Some((kind, dates, text)) = dated_parts(line) else {
			return Entry { kind: line_kind(line).unwrap_or_default(), dates: Vec::new(), text: String::new(), raw: Some(line.to_owned()) };
		};
		Entry { kind: normal_kind(kind), dates: dates.into_iter().map(str::to_owned).collect(), text: text.to_owned(), raw: None }
	}

	fn render(&self) -> String {
		if let Some(raw) = &self.raw {
			return raw.clone();
		}
		let dates: Vec<String> = self.dates.iter().enumerate().map(|(i, d)| if i == 0 { d.clone() } else { format!("again {d}") }).collect();
		format!("- {} ({}): {}", capitalized(&self.kind), dates.join(", "), self.text)
	}

	/// The kind came back: its wording and date are the newest.
	fn repeat(&mut self, m: &Mistake) {
		self.text = list_words(&m.text);
		if self.dates.last() != Some(&m.date) {
			self.dates.push(m.date.clone());
		}
	}
}

fn same_kind(a: &str, b: &str) -> bool {
	a.to_lowercase() == b.to_lowercase()
}

/// The lines for a godspeed-owned section: the old lines with `new` merged in, oldest first. A
/// kind that came back moves to the end, and past six kinds the oldest drop. `new` is oldest
/// first, so a later one has the newest wording.
pub(crate) fn merge_owned(old_lines: &[String], new: &[Mistake]) -> Vec<String> {
	let mut entries: Vec<Entry> = old_lines.iter().filter(|l| l.trim_start().starts_with("- ")).map(|l| Entry::parse(l)).collect();
	for m in new {
		let kind = normal_kind(&m.kind);
		match entries.iter().position(|e| same_kind(&e.kind, &kind)) {
			Some(at) => {
				let mut entry = entries.remove(at);
				if entry.raw.is_some() {
					entry = Entry::new(m);
				} else {
					entry.repeat(m);
				}
				entries.push(entry);
			}
			None => entries.push(Entry::new(m)),
		}
	}
	let drop = entries.len().saturating_sub(MAX_KINDS);
	entries.drain(..drop);
	entries.iter().map(Entry::render).collect()
}

/// The lines to add at the end of a section the learner owns: only kinds it does not show yet,
/// and none once it holds six. The learner's own lines are never read for wording or changed.
pub(crate) fn append_new(old_lines: &[String], new: &[Mistake]) -> Vec<String> {
	let mut kinds: Vec<String> = old_lines.iter().filter_map(|l| line_kind(l)).collect();
	let mut count = old_lines.iter().filter(|l| l.trim_start().starts_with("- ")).count();
	let mut out = Vec::new();
	for m in new {
		let kind = normal_kind(&m.kind);
		if count >= MAX_KINDS || kinds.iter().any(|k| same_kind(k, &kind)) {
			continue;
		}
		out.push(Entry::new(m).render());
		kinds.push(kind);
		count += 1;
	}
	out
}

#[cfg(test)]
mod tests {
	use super::*;

	fn m(kind: &str, text: &str, date: &str) -> Mistake {
		Mistake { kind: kind.to_owned(), text: text.to_owned(), date: date.to_owned() }
	}

	fn lines(of: &[&str]) -> Vec<String> {
		of.iter().map(|s| (*s).to_owned()).collect()
	}

	#[test]
	fn a_new_kind_is_one_line() {
		assert_eq!(merge_owned(&[], &[m("Bar count", "counted k bars", "Nov 20")]), ["- Bar count (Nov 20): counted k bars"]);
	}

	#[test]
	fn a_repeated_kind_keeps_one_line_with_the_newest_wording_and_each_date() {
		let first = merge_owned(&[], &[m("bar count", "old words", "Nov 20")]);
		let second = merge_owned(&first, &[m("Bar count", "new words", "Nov 24")]);
		assert_eq!(second, ["- Bar count (Nov 20, again Nov 24): new words"]);
		let third = merge_owned(&second, &[m("bar count", "newest", "Nov 24"), m("bar count", "newest", "Nov 27")]);
		assert_eq!(third, ["- Bar count (Nov 20, again Nov 24, again Nov 27): newest"]);
	}

	#[test]
	fn a_repeat_moves_to_the_end_and_the_oldest_kinds_drop_past_six() {
		let mut all = Vec::new();
		for (i, kind) in ["a", "b", "c", "d", "e", "f"].iter().enumerate() {
			all = merge_owned(&all, &[m(kind, "x", &format!("Nov {}", i + 1))]);
		}
		assert_eq!(all.len(), 6);
		all = merge_owned(&all, &[m("a", "x", "Nov 9")]);
		assert_eq!(all.last().unwrap(), "- A (Nov 1, again Nov 9): x");
		all = merge_owned(&all, &[m("g", "x", "Nov 10")]);
		assert_eq!(all.len(), 6);
		assert!(all.iter().all(|l| !l.starts_with("- B ")));
		assert!(all.last().unwrap().starts_with("- G "));
	}

	#[test]
	fn the_learners_lines_are_never_changed_only_added_to() {
		let theirs = lines(&["- bar count: I always forget the minus one", "- Mixed up C and P"]);
		let add = append_new(&theirs, &[m("Bar count", "counted k bars", "Nov 24"), m("sign error", "dropped a minus", "Nov 24")]);
		assert_eq!(add, ["- Sign error (Nov 24): dropped a minus"]);
	}

	#[test]
	fn a_full_learner_section_gets_no_more_lines() {
		let theirs: Vec<String> = (0..6).map(|i| format!("- own {i}")).collect();
		assert!(append_new(&theirs, &[m("new kind", "x", "Nov 1")]).is_empty());
	}

	#[test]
	fn a_line_godspeed_cannot_take_apart_is_kept_as_it_is() {
		let old = lines(&["- Hand written: no dates here"]);
		assert_eq!(merge_owned(&old, &[m("other", "x", "Nov 1")]), ["- Hand written: no dates here", "- Other (Nov 1): x"]);
	}

	#[test]
	fn a_kind_with_brackets_of_its_own_stays_one_kind() {
		let first = merge_owned(&[], &[m("Sign error (chain rule)", "old", "Nov 20"), m("Sign error (quotient rule)", "other", "Nov 20")]);
		let second = merge_owned(&first, &[m("Sign error (chain rule)", "new", "Nov 24")]);
		assert_eq!(second, ["- Sign error (quotient rule) (Nov 20): other", "- Sign error (chain rule) (Nov 20, again Nov 24): new"]);
		assert!(append_new(&second, &[m("Sign error (chain rule)", "again", "Nov 27")]).is_empty());
		assert_eq!(line_kind(&second[1]).as_deref(), Some("sign error (chain rule)"));
	}

	#[test]
	fn brackets_in_the_learners_own_line_are_not_read_as_dates() {
		assert_eq!(line_kind("- Bar count: I forget f (x): y").as_deref(), Some("bar count"));
		assert_eq!(line_kind("- Off by one: stop at (n - 1): not n").as_deref(), Some("off by one"));
		assert_eq!(line_kind("- Sign error (chain rule): mine").as_deref(), Some("sign error"));
	}

	#[test]
	fn a_text_with_a_line_break_is_one_line_and_stays_whole() {
		let first = merge_owned(&[], &[m("Sign error", "Dropped the minus.\nFix: write the sign first.", "Nov 20")]);
		assert_eq!(first, ["- Sign error (Nov 20): Dropped the minus. Fix: write the sign first."]);
		assert_eq!(merge_owned(&first, &[m("Bar count", "x", "Nov 24")])[0], first[0]);
		let again = merge_owned(&first, &[m("Sign error", "Lost it.\r\n- Again.", "Nov 24")]);
		assert_eq!(again, ["- Sign error (Nov 20, again Nov 24): Lost it. - Again."]);
		assert_eq!(append_new(&[], &[m("Sign error", "a\nb", "Nov 24")]), ["- Sign error (Nov 24): a b"]);
	}

	#[test]
	fn kind_names_normalise() {
		assert_eq!(normal_kind("  Bar   count "), "bar count");
		assert_eq!(normal_kind("NFA design"), "NFA design");
		assert_eq!(line_kind("- Bar count (Nov 20): x").as_deref(), Some("bar count"));
		assert_eq!(line_kind("- Plain: x").as_deref(), Some("plain"));
		assert_eq!(line_kind("not a list line"), None);
	}
}
