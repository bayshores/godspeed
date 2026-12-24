//! The "Mistakes to remember" lines: one per kind, the newest wording, the dates a kind came
//! back, and at most six kinds. A line is `- Bar count (Nov 20, again Nov 24): what went
//! wrong and the fix`.

use gs_base::text::capitalized;

use super::sections::item_words;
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

/// The marks Obsidian puts around words made bold, italic, struck through or highlighted.
const MARKS: [&str; 4] = ["**", "*", "~~", "=="];

/// The words without the pair of marks they start with. As in Markdown, a mark touches the words it
/// is around, so a kind such as "== vs =" or "**kwargs" keeps its signs. The pair is around the kind
/// or the whole line: a sign inside the text closes none, so "*p vs p: wrote int* p" keeps its own.
fn without_mark(words: &str) -> Option<String> {
	MARKS.into_iter().find_map(|mark| {
		let rest = words.strip_prefix(mark).filter(|rest| !rest.starts_with(char::is_whitespace))?;
		// The signs beside each other count as one, so the "**" in "f(**kwargs)" closes no "*".
		let is_sign = |c: char| mark.contains(c);
		let closes = |at: usize| {
			let (before, after) = (rest[..at].trim_end_matches(is_sign), rest[at..].trim_start_matches(is_sign));
			before.ends_with(|c: char| !c.is_whitespace()) && !after.starts_with(char::is_alphanumeric)
		};
		let (at, _) = rest.match_indices(mark).find(|(at, _)| closes(*at))?;
		let (inside, after) = (&rest[..at], &rest[at + mark.len()..]);
		(after.is_empty() || !inside.contains(": ")).then(|| format!("{inside}{after}"))
	})
}

/// The words without the marks around them.
fn plain_words(words: &str) -> String {
	let mut plain = words.to_owned();
	while let Some(next) = without_mark(&plain) {
		plain = next;
	}
	plain
}

/// The words without the box of a task. Any other sign in brackets is the kind's own, as in "[i] vs [i+1]".
fn unboxed(words: &str) -> &str {
	["[ ] ", "[x] ", "[X] "].iter().find_map(|task| words.strip_prefix(task)).unwrap_or(words)
}

/// A kind as stored: plain, trimmed, and with a capital first letter lowered unless the second is a
/// capital too ("Bar count" is "bar count", "NFA design" stays).
fn normal_kind(kind: &str) -> String {
	let kind = plain_words(&list_words(kind));
	let mut chars = kind.chars();
	match (chars.next(), chars.next()) {
		(Some(first), second) if first.is_uppercase() && !second.is_some_and(char::is_uppercase) => first.to_lowercase().chain(kind.chars().skip(1)).collect(),
		_ => kind,
	}
}

/// The kind, dates and text in the words of a line godspeed wrote. The last brackets before the
/// text hold the dates, since a kind can have brackets of its own. None for a line with no such
/// dates: the learner wrote it.
fn dated_parts(words: &str) -> Option<(&str, Vec<&str>, &str)> {
	let (head, text) = words.split_once("): ")?;
	let (kind, dates) = head.rsplit_once(" (")?;
	let dates: Vec<&str> = dates.split(", ").map(|d| d.strip_prefix("again ").unwrap_or(d)).collect();
	dates.iter().all(|date| is_date(date)).then_some((kind, dates, text))
}

/// A label such as "Nov 20".
fn is_date(label: &str) -> bool {
	label.split_once(' ').is_some_and(|(month, day)| MONTHS.contains(&month) && day.parse::<u8>().is_ok())
}

/// The kind a list line names: the words before the dates godspeed wrote, or in the learner's own
/// line the words up to " (" or ":". The learner's own line under another one is a remark on it, and
/// names none.
pub fn line_kind(line: &str) -> Option<String> {
	let words = plain_words(unboxed(item_words(line)?));
	let kind = match dated_parts(&words) {
		Some((kind, ..)) => kind,
		None if line.starts_with('\t') || line.starts_with("  ") => return None,
		None => {
			let end = words.find(" (").into_iter().chain(words.find(':')).min().unwrap_or(words.len());
			&words[..end]
		}
	};
	let kind = normal_kind(kind);
	(!kind.is_empty()).then_some(kind)
}

impl Entry {
	fn new(m: &Mistake) -> Entry {
		Entry { kind: normal_kind(&m.kind), dates: vec![m.date.clone()], text: list_words(&m.text), raw: None }
	}

	/// Its text is written back, so it is read as it stands, with every sign.
	fn parse(line: &str) -> Entry {
		let Some((kind, dates, text)) = item_words(line).and_then(dated_parts) else {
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
	let mut entries: Vec<Entry> = old_lines.iter().filter(|l| item_words(l).is_some()).map(|l| Entry::parse(l)).collect();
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
	let mut out = Vec::new();
	for m in new {
		let kind = normal_kind(&m.kind);
		if kinds.len() >= MAX_KINDS || kinds.iter().any(|k| same_kind(k, &kind)) {
			continue;
		}
		out.push(Entry::new(m).render());
		kinds.push(kind);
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
	fn a_line_the_learner_ticked_or_marked_keeps_its_kind() {
		for line in [
			"- [ ] Bar count (Nov 20): x",
			"- [x] Bar count (Nov 20): x",
			"- [x] Bar count",
			"- **Bar count** (Nov 20): x",
			"- **Bar count (Nov 20):** x",
			"- **Bar count (Nov 20)**: x",
			"- **Bar count:** x",
			"- ***Bar count***: x",
			"- *Bar count* (Nov 20): x",
			"- ==Bar count== (Nov 20): x",
			"- ~~Bar count (Nov 20): counted k bars~~",
			"- [x] ~~**Bar count** (Nov 20, again Nov 24): x~~",
			"* Bar count (Nov 20): x",
			"* **Bar count** (Nov 20): x",
			"+ [x] Bar count (Nov 20): x",
		] {
			assert_eq!(line_kind(line).as_deref(), Some("bar count"), "{line}");
			assert!(append_new(&lines(&[line]), &[m("Bar count", "again", "Nov 27")]).is_empty(), "{line}");
		}
		assert_eq!(line_kind("- [[Bars]] mixed up: x").as_deref(), Some("[[Bars]] mixed up"));
		assert_eq!(line_kind("- [Bars](a.md) mixed up").as_deref(), Some("[Bars](a.md) mixed up"));
		assert_eq!(line_kind("* * *"), None, "a rule is no mistake");
	}

	#[test]
	fn signs_that_belong_to_a_kind_are_not_marks() {
		for (kind, text) in [
			("== vs =", "wrote = for == in a test"),
			("**kwargs mix-up", "write f(**kwargs), not *kwargs"),
			("*args order", "put *args last"),
			("*p vs p", "declared int* p, q but q is no pointer"),
			("==None", "used x== None"),
			("a_b names", "x"),
			("[a, b] range", "x"),
			("[i] vs [i+1]", "read one past the end"),
			("[n] bounds", "x"),
		] {
			let first = merge_owned(&[], &[m(kind, text, "Nov 20")]);
			assert_eq!(first, [format!("- {} (Nov 20): {text}", capitalized(kind))]);
			assert_eq!(line_kind(&first[0]).as_deref(), Some(kind));
			assert_eq!(merge_owned(&first, &[m(kind, text, "Nov 24")]), [format!("- {} (Nov 20, again Nov 24): {text}", capitalized(kind))]);
			assert_eq!(merge_owned(&first, &[m("other", "x", "Nov 24")])[0], first[0]);
			assert!(append_new(&first, &[m(kind, text, "Nov 24")]).is_empty(), "{kind} is added twice");
		}
	}

	#[test]
	fn a_kind_the_teacher_marked_stays_one_kind() {
		let first = merge_owned(&[], &[m("**Bar count**", "old", "Nov 20")]);
		assert_eq!(merge_owned(&first, &[m("Bar count", "new", "Nov 24")]), ["- Bar count (Nov 20, again Nov 24): new"]);
	}

	#[test]
	fn remarks_under_a_mistake_are_not_kinds_but_a_mistake_moved_under_a_heading_line_is() {
		let theirs = lines(&["- Bar count (Nov 20): x", "\t- redo problem 4", "\t- ask in section", "- Sign error (Nov 20): x", "  - [ ] page 3", "    - and page 9"]);
		assert_eq!(append_new(&theirs, &[m("off by one", "x", "Nov 24")]), ["- Off by one (Nov 24): x"]);
		let grouped = lines(&["- Algebra", "\t- Bar count (Nov 20): x"]);
		assert_eq!(line_kind(&grouped[1]).as_deref(), Some("bar count"));
		assert!(append_new(&grouped, &[m("Bar count", "again", "Nov 24")]).is_empty());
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
