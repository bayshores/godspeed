//! Pure matching of the open lesson's live learning context (`LessonFocus`) onto Space Sky topics
//! (`SkyHighlight`): maps active and completed study plan step titles (or the lesson title when no
//! study plan step matches) onto sky topic ids without false-positive highlights on generic titles.

use std::collections::{HashMap, HashSet};

use gpui_kit::SharedString;
use gs_base::text::composed;
use gs_core::study::homework::is_number;

use crate::records::graph::GraphTopicRecord;

/// Live learning context from the currently open lesson, read straight from `LessonPage`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LessonFocus {
	/// Title of the active study plan step, when a study plan is running.
	pub(crate) active_step: Option<SharedString>,
	/// Titles of steps already completed in the current study plan.
	pub(crate) done_steps: Vec<SharedString>,
	/// The lesson or chat title, used as fallback when no study plan step matches.
	pub(crate) lesson_title: Option<SharedString>,
}

/// Which topics in the sky are actively being learned vs completed in the current lesson.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SkyHighlight {
	pub(crate) active: HashSet<String>,
	pub(crate) done: HashSet<String>,
}

/// Common words ignored when matching a lesson step or chat title against sky topic names.
const STOP_WORDS: &[&str] = &[
	"a", "an", "the", "and", "or", "of", "in", "on", "to", "for", "with", "by", "from", "at", "as", "is", "are", "be", "vs",
	"how", "what", "why", "about", "into", "using", "intro", "introduction", "basic", "basics", "review", "practice",
	"problem", "problems", "check", "quiz", "help", "lesson", "chat", "study", "plan", "step", "part", "topic", "unit",
	"chapter", "section", "lecture", "note", "notes", "exam", "midterm", "final", "homework", "hw", "worksheet",
	"question", "questions", "quick", "general", "overview", "my", "me", "your", "this", "that", "it", "we", "i",
];

/// Prefixes like `"Step 2:"` or `"Part 1 -"` stripped before matching a step title.
const STEP_PREFIXES: &[&str] = &["step", "part", "topic", "unit", "module", "chapter", "section"];

/// Words that join two names, as in "Algebra 1 and 2".
const JOINING_WORDS: &[&str] = &["and", "or", "to", "vs"];

/// The one-letter words for "and" and "or" in Spanish, Portuguese and Italian.
const JOINING_LETTERS: &[&str] = &["y", "e", "o", "u"];

/// Words before the "I" of a person, as in "What should I know".
const BEFORE_A_PERSON: &[&str] = &[
	"do", "did", "can", "could", "should", "would", "will", "must", "have", "am", "when", "if", "what", "how", "why", "that", "everything", "where", "which", "before",
	"after", "because", "things",
];

/// Words after the "I" of a person, as in "Problems I missed". Any other "I" is a Roman number.
const AFTER_A_PERSON: &[&str] = &[
	"am", "was", "have", "had", "do", "did", "dont", "didnt", "can", "cant", "cannot", "could", "should", "would", "will", "must", "may", "need", "want", "know", "think",
	"missed", "forgot", "forget", "got", "get", "failed", "found", "find", "keep", "kept", "left", "start", "started", "finish", "finished", "learned", "still", "never",
	"always", "struggle", "struggled", "understand",
];

/// The lowercase alphanumeric words of `text`, with apostrophes folded and a Roman number as digits.
/// A single letter keeps the sign that makes it another name: "c#", "b♭", "c++" and "b+". With
/// them, the place of each word that a break stands before.
fn words_of(text: &str) -> (Vec<String>, Vec<usize>) {
	let cleaned: String = composed(text).chars().filter(|&ch| ch != '\'' && ch != '\u{2019}').collect();
	let mut words: Vec<String> = Vec::new();
	let mut breaks = Vec::new();
	let mut word = String::new();
	for (at, ch) in cleaned.char_indices() {
		if ch.is_alphanumeric() {
			word.push(ch);
			continue;
		}
		let is_letter = word.chars().count() == 1 && word.chars().all(char::is_alphabetic);
		match ch {
			'#' | '\u{266f}' if is_letter => word.push('#'),
			'\u{266d}' if is_letter => word.push(ch),
			'+' if is_letter && cleaned[at..].starts_with("++") => word.push_str("++"),
			// The plus of "n+1" stands between two values.
			'+' if is_letter && !cleaned[at + 1..].starts_with(char::is_alphanumeric) => word.push('+'),
			_ => {}
		}
		if !word.is_empty() {
			words.push(std::mem::take(&mut word).to_lowercase());
		}
		if is_break(ch, &cleaned[..at], &cleaned[at + ch.len_utf8()..]) {
			breaks.push(words.len());
		}
	}
	if !word.is_empty() {
		words.push(word.to_lowercase());
	}
	let is_one_of = |list: &[&str], word: Option<&String>| word.is_some_and(|word| list.contains(&word.as_str()));
	let is_person = |at: usize| words[at] == "i" && (at == 0 || is_one_of(AFTER_A_PERSON, words.get(at + 1)) || is_one_of(BEFORE_A_PERSON, words.get(at - 1)));
	let words = words.iter().enumerate().map(|(at, word)| if is_person(at) { word.clone() } else { in_digits(word).to_owned() }).collect();
	(words, breaks)
}

/// Whether `ch` ends one thought between `before` and `after`: a colon, a bracket, a long dash, or a
/// short one with a space on both sides. The comma of "Algebra 1, 2" and the dash of "Algebra 1-2" join.
fn is_break(ch: char, before: &str, after: &str) -> bool {
	let is_dash = matches!(ch, '-' | '\u{2010}'..='\u{2015}');
	let is_spaced = before.ends_with(char::is_whitespace) && after.starts_with(char::is_whitespace);
	":;(·)[]|".contains(ch) || is_dash && (is_spaced || ch > '\u{2013}')
}

/// `word`, or its digits when it is a Roman number: "Calculus II" is "Calculus 2". The letters V and
/// X stay, since they are names more often.
fn in_digits(word: &str) -> &str {
	match word {
		"i" => "1",
		"ii" => "2",
		"iii" => "3",
		"iv" => "4",
		"vi" => "6",
		"vii" => "7",
		"viii" => "8",
		"ix" => "9",
		_ => word,
	}
}

/// The number that a mark says beside its word. The V and X of "Factor V" are Roman numbers there.
fn number_of(mark: &str) -> Option<u8> {
	match mark {
		"v" => Some(5),
		"x" => Some(10),
		_ => mark.parse().ok(),
	}
}

/// Whether `word` is one letter, with its sign if it has one, or a number of one or two digits.
fn is_mark(word: &str) -> bool {
	word.len() < 2 || word.ends_with(['#', '\u{266d}', '+']) || (word.len() == 2 && is_number(word))
}

/// Whether two marks may be one name. A single plus is often left out, as in "K channels" for "K+
/// channels".
fn is_same_mark(a: &str, b: &str) -> bool {
	a == b || a.strip_suffix('+') == Some(b) || b.strip_suffix('+') == Some(a)
}

/// The words of a step or a topic name.
struct NameWords {
	all: Vec<String>,
	/// How many of `all` are a leading `"step N"`: two or none.
	prefix: usize,
	/// The places in `without_prefix` of the words that a break stands before.
	breaks: Vec<usize>,
}

impl NameWords {
	fn read(text: &str) -> NameWords {
		let (all, breaks) = words_of(text);
		let prefix = if all.len() >= 3 && STEP_PREFIXES.contains(&all[0].as_str()) && is_number(&all[1]) { 2 } else { 0 };
		// The "and" of "Algebra 1 (and 2)" and "Algebra (1) and (2)" joins what the bracket would part.
		let joins = |at: usize| all.get(at).is_some_and(|word| JOINING_WORDS.contains(&word.as_str()));
		let parts = |at: &&usize| !joins(**at) && !at.checked_sub(1).is_some_and(joins);
		let breaks = breaks.iter().filter(parts).filter_map(|at| at.checked_sub(prefix)).collect();
		NameWords { all, prefix, breaks }
	}

	fn without_prefix(&self) -> &[String] {
		&self.all[self.prefix..]
	}

	/// The marks, which `meaningful_tokens` leaves out, each with its place in `without_prefix`. The
	/// words "a" and "i" are none unless they end the name, as in "Vitamin A".
	fn marks(&self) -> impl Iterator<Item = (usize, &String)> {
		let words = self.without_prefix();
		words.iter().enumerate().filter(|(at, word)| is_mark(word) && (at + 1 == words.len() || !STOP_WORDS.contains(&word.as_str())))
	}

	/// Where `mark` stands in `without_prefix`. The "a" of "Hepatitis B: a quick check" is no mark.
	fn places_of(&self, mark: &str) -> impl Iterator<Item = usize> {
		let words = self.without_prefix();
		let is_name = |at: usize| words.get(at).is_some_and(|word| !is_mark(word) && !JOINING_WORDS.contains(&word.as_str()));
		let is_article = move |at: usize| words[at] == "a" && at > 0 && is_mark(&words[at - 1]) && is_name(at + 1);
		words.iter().enumerate().filter(move |(at, word)| is_same_mark(word, mark) && !is_article(*at)).map(|(at, _)| at)
	}

	/// The word that the mark at `at` belongs to, on the side `before` says, past joining words and
	/// other marks: "algebra" for both numbers of "Algebra 1 and 2". A mark behind a break is not
	/// passed, so the count of "Algebra 1: 2 questions" stands beside the 1.
	fn word_beside(&self, at: usize, before: bool) -> Option<String> {
		let words = self.without_prefix();
		let is_behind_a_break = |there: usize| self.breaks.iter().any(|&place| at.min(there) < place && place <= at.max(there));
		let is_beside = |&there: &usize| if is_mark(&words[there]) { is_behind_a_break(there) } else { !JOINING_WORDS.contains(&words[there].as_str()) };
		let there = if before { (0..at).rev().find(is_beside) } else { (at + 1..words.len()).find(is_beside) };
		Some(stem_token(&words[there?]))
	}

	/// Whether this name's mark at `at` stands in `step` beside the same word as here.
	fn is_in_place(&self, (at, mark): (usize, &String), step: &NameWords) -> bool {
		step.places_of(mark).any(|there| self.has_same_neighbor(at, step, there))
	}

	/// Whether the word at `there` in `step` stands beside the same word as this name's mark at `at`:
	/// the word before the mark, or the one after it when the mark comes first ("C major scale").
	fn has_same_neighbor(&self, at: usize, step: &NameWords, there: usize) -> bool {
		let neighbor = [true, false].into_iter().find_map(|before| Some((before, self.word_beside(at, before)?)));
		neighbor.is_some_and(|(before, word)| step.word_beside(there, before) == Some(word))
	}

	/// How well this topic name fits `step`, or None unless its prefix and marks all stand there. A
	/// prefix counts as a pair, so the plan's own `"Step 2"` never picks `"Unit 2"`. A name whose marks
	/// all stand beside their own neighbor fits best, so the 1 of "Algebra 2 (part 1)" never picks
	/// "Algebra 1". Then the most detailed name does, then the one whose marks are written the same.
	fn fit_in(&self, step: &NameWords) -> Option<(bool, usize, usize)> {
		let prefix = &self.all[..self.prefix];
		let stands = (prefix.is_empty() || step.all.windows(2).any(|pair| pair == prefix)) && self.marks().all(|(_, mark)| step.places_of(mark).next().is_some());
		let written_the_same = self.marks().filter(|(_, mark)| step.without_prefix().contains(mark)).count();
		stands.then(|| (self.has_marks_in_place(step), self.prefix + self.marks().count(), written_the_same))
	}

	/// Whether this name has marks and all of them stand in `step` beside the same word as here.
	fn has_marks_in_place(&self, step: &NameWords) -> bool {
		self.marks().next().is_some() && self.marks().all(|mark| self.is_in_place(mark, step))
	}

	/// Whether `step` names a sibling of this topic: `"Unit 2"` where this one has `"Unit 1"`, or
	/// the D major scale where this one is the C major scale.
	fn is_sibling_of(&self, step: &NameWords) -> bool {
		let prefix = &self.all[..self.prefix];
		let numbers_another = step.all.windows(2).any(|pair| prefix.first() == Some(&pair[0]) && is_number(&pair[1])) && !step.all.windows(2).any(|pair| pair == prefix);
		let marks_another = self.marks().any(|(at, mark)| {
			// The 3 of "Diabetes: 3 questions" is no other name for the 2 of "Type 2 diabetes", and the 1
			// of "Algebra 2 (part 1)" is not the 1 of "Algebra 1". "Type 1 and 2 errors" has both.
			let is_other_number = |other: &String| number_of(other).is_some_and(|number| number_of(mark).is_some_and(|own| own != number)) && self.places_of(other).next().is_none();
			if !self.is_in_place((at, mark), step) && step.marks().any(|(there, other)| is_other_number(other) && self.has_same_neighbor(at, step, there)) {
				return true;
			}
			if is_number(mark) {
				return false;
			}
			// "Ser o estar" is about the topic "Ser y estar", and the 3 of "3 problems" is no other name
			// for the C of "Pointers in C".
			let names_another = |other: &String| !is_number(other) && self.places_of(other).next().is_none() && ![mark, other].iter().all(|word| JOINING_LETTERS.contains(&word.as_str()));
			step.places_of(mark).next().is_none() && step.marks().any(|(_, other)| names_another(other))
		});
		numbers_another || marks_another
	}
}

/// Light English singularization so `"limits"` matches `"limit"` and `"probabilities"` matches
/// `"probability"` without over-stemming words like `"calculus"` or `"basis"`.
fn stem_token(word: &str) -> String {
	if word.len() > 4 && let Some(base) = word.strip_suffix("ies") {
		return format!("{base}y");
	}
	if word.len() >= 4 && !word.ends_with("ss") && !word.ends_with("us") && !word.ends_with("is") && let Some(base) = word.strip_suffix('s') {
		return base.to_owned();
	}
	word.to_owned()
}

/// Ordered, deduplicated stemmed meaningful tokens of `words`.
fn meaningful_tokens(words: &[String]) -> Vec<String> {
	let mut seen = HashSet::new();
	let mut out = Vec::new();
	for word in words {
		if is_mark(word) || STOP_WORDS.contains(&word.as_str()) {
			continue;
		}
		let stemmed = stem_token(word);
		if stemmed.len() >= 2 && !STOP_WORDS.contains(&stemmed.as_str()) && seen.insert(stemmed.clone()) {
			out.push(stemmed);
		}
	}
	out
}

/// Pre-tokenized view of one sky topic for matching against lesson titles and plan steps.
struct IndexedTopic<'a> {
	id: &'a str,
	name: NameWords,
	tokens: Vec<String>,
}

/// Matches one query (a plan step title, a lesson title, or a direct topic id) onto the best
/// matching sky topic id(s), returning empty on generic or unrelated titles to avoid false positives.
fn match_query(indexed: &[IndexedTopic<'_>], token_freq: &HashMap<&str, usize>, query: &str) -> Vec<String> {
	let trimmed = query.trim();
	if trimmed.is_empty() {
		return Vec::new();
	}
	if let Some(exact_id) = indexed.iter().find(|t| t.id.eq_ignore_ascii_case(trimmed)) {
		return vec![exact_id.id.to_owned()];
	}
	let step = NameWords::read(trimmed);
	if step.all.is_empty() {
		return Vec::new();
	}
	let same_name: Vec<String> = indexed.iter().filter(|t| t.name.all == step.all).map(|t| t.id.to_owned()).collect();
	if !same_name.is_empty() {
		return same_name;
	}
	let candidates: Vec<&IndexedTopic<'_>> = indexed.iter().filter(|t| !t.name.is_sibling_of(&step)).collect();
	let without_prefix: Vec<&IndexedTopic<'_>> = candidates.iter().copied().filter(|t| t.name.without_prefix() == step.without_prefix()).collect();
	if !without_prefix.is_empty() {
		return told_apart(&without_prefix, &step);
	}
	let q_tokens = meaningful_tokens(step.without_prefix());
	let q_set: HashSet<&str> = q_tokens.iter().map(String::as_str).collect();
	let scored: Vec<(u32, &IndexedTopic<'_>)> = candidates.iter().map(|t| (score_topic(&step, &q_tokens, &q_set, t, token_freq), *t)).filter(|(score, _)| *score > 0).collect();
	let best_score = scored.iter().map(|(score, _)| *score).max().unwrap_or(0);
	let best: Vec<&IndexedTopic<'_>> = scored.into_iter().filter(|(score, _)| *score == best_score).map(|(_, topic)| topic).collect();
	told_apart(&best, &step)
}

/// The ids of at most two of the equally `best` topics. Of those with the same tokens only the ones
/// that fit `step` best stay: "Algebra 2" before "Algebra". A dark sky is better than a wrong topic.
fn told_apart(best: &[&IndexedTopic<'_>], step: &NameWords) -> Vec<String> {
	let picked = best.iter().filter(|topic| {
		let twins: Vec<_> = best.iter().filter(|other| other.tokens.len() == topic.tokens.len() && other.tokens.iter().all(|tok| topic.tokens.contains(tok))).collect();
		let fit = topic.name.fit_in(step);
		twins.len() == 1 || (fit.is_some() && twins.iter().all(|other| other.name.fit_in(step) <= fit))
	});
	picked.map(|topic| topic.id.to_owned()).take(2).collect()
}

/// Scores how specifically `q_tokens` match `topic`, returning 0 when the overlap is too weak or
/// ambiguous to highlight confidently.
fn score_topic(step: &NameWords, q_tokens: &[String], q_set: &HashSet<&str>, topic: &IndexedTopic<'_>, token_freq: &HashMap<&str, usize>) -> u32 {
	let t_tokens = &topic.tokens;
	let shared = t_tokens.iter().filter(|tok| q_set.contains(tok.as_str())).count();
	if shared == 0 {
		return 0;
	}
	let starts_same = q_tokens.first() == t_tokens.first();
	// Tier 3 (highest): every meaningful token of the topic appears in the query
	// (e.g. "Bayes' rule with a medical test" contains "Bayes' rule"). A short one alone needs its
	// number or letter beside it, as in "Lab 10".
	if shared == t_tokens.len() && (t_tokens.len() >= 2 || t_tokens[0].len() >= 4 || topic.name.has_marks_in_place(step)) {
		let coverage = (shared * 100 / q_tokens.len().max(1)) as u32;
		return 30_000 + (shared as u32) * 1_000 + coverage + u32::from(starts_same) * 50;
	}
	// Tier 2: every meaningful token of the query appears in the topic
	// (e.g. "Limits" inside "Limits and limit laws").
	if shared == q_tokens.len() {
		let single_ok = q_tokens.len() >= 2
			|| (q_tokens[0].len() >= 4
				&& (t_tokens.len() <= 2 || starts_same || token_freq.get(q_tokens[0].as_str()).copied().unwrap_or(0) == 1));
		if single_ok {
			let coverage = (shared * 100 / t_tokens.len().max(1)) as u32;
			return 20_000 + (shared as u32) * 1_000 + coverage + u32::from(starts_same) * 50;
		}
	}
	// Tier 1: strong multi-token overlap, or a single unique leading domain term.
	let shorter = q_tokens.len().min(t_tokens.len());
	if shared >= 2 && shared * 2 >= shorter {
		let coverage = (shared * 100 / q_tokens.len().max(t_tokens.len()).max(1)) as u32;
		return 10_000 + (shared as u32) * 1_000 + coverage + u32::from(starts_same) * 50;
	}
	if shared == 1 && starts_same {
		let lead = q_tokens[0].as_str();
		if lead.len() >= 5 && token_freq.get(lead).copied().unwrap_or(0) == 1 {
			return 5_000 + (lead.len() as u32) * 10;
		}
	}
	0
}

/// Maps the open lesson's live context (`focus`) onto the sky's topics: active plan step(s)
/// highlight as `active`, completed plan steps as `done`, and `lesson_title` acts as fallback
/// only when no active plan step matched.
pub(crate) fn match_lesson_topics_slice(topics: &[GraphTopicRecord], focus: &LessonFocus) -> SkyHighlight {
	let indexed: Vec<IndexedTopic<'_>> = topics
		.iter()
		.filter(|t| !t.ungrouped && !t.members.is_empty())
		.map(|t| {
			let name = NameWords::read(&t.name);
			let tokens = meaningful_tokens(name.without_prefix());
			IndexedTopic { id: t.id.as_ref(), name, tokens }
		})
		.collect();
	if indexed.is_empty() {
		return SkyHighlight::default();
	}
	let mut token_freq: HashMap<&str, usize> = HashMap::new();
	for topic in &indexed {
		for tok in &topic.tokens {
			*token_freq.entry(tok.as_str()).or_insert(0) += 1;
		}
	}
	let mut active = HashSet::new();
	if let Some(step) = focus.active_step.as_deref() {
		active.extend(match_query(&indexed, &token_freq, step));
	}
	let mut done = HashSet::new();
	for step in &focus.done_steps {
		for id in match_query(&indexed, &token_freq, step) {
			if !active.contains(&id) {
				done.insert(id);
			}
		}
	}
	if active.is_empty() && let Some(title) = focus.lesson_title.as_deref() {
		for id in match_query(&indexed, &token_freq, title) {
			done.remove(&id);
			active.insert(id);
		}
	}
	SkyHighlight { active, done }
}

#[cfg(test)]
mod tests {
	use gs_core::study::progress::TopicStatus;

	use super::*;

	/// The names of the topics that light while `step` is the active one.
	fn lit(names: &[&'static str], step: &str) -> Vec<&'static str> {
		let topics: Vec<GraphTopicRecord> = names
			.iter()
			.map(|name| GraphTopicRecord {
				id: format!("id of {name}").into(),
				name: (*name).into(),
				members: vec!["f".into()],
				ungrouped: false,
				column: 0,
				status: TopicStatus::Untested,
				rate: None,
				right: 0,
				hinted: 0,
				partial: 0,
				answered: 0,
				sure_misses: 0,
			})
			.collect();
		let focus = LessonFocus { active_step: Some(step.to_owned().into()), done_steps: Vec::new(), lesson_title: None };
		let active = match_lesson_topics_slice(&topics, &focus).active;
		names.iter().copied().filter(|name| active.contains(&format!("id of {name}"))).collect()
	}

	#[test]
	fn topics_that_differ_by_one_letter_light_only_the_one_the_step_names() {
		let scales = ["C major scale", "G major scale", "D major scale"];
		assert_eq!(lit(&scales, "Build the D major scale"), ["D major scale"]);
		assert!(lit(&scales, "Build a major scale").is_empty());
		assert!(lit(&scales[..1], "Build the D major scale").is_empty(), "the space has no topic for the D major scale");
		assert_eq!(lit(&["Algebra 1", "Algebra 2"], "Algebra 2 review"), ["Algebra 2"]);
	}

	#[test]
	fn the_most_detailed_name_in_the_step_lights_before_a_plainer_one() {
		for (names, step, expected) in [
			(["Algebra", "Algebra 2"], "Algebra 2 review", "Algebra 2"),
			(["Algebra", "Algebra 2"], "Algebra review", "Algebra"),
			(["Cells", "T cells"], "How T cells work", "T cells"),
			(["Vocab", "Unit 2 vocab"], "Unit 2 vocab practice", "Unit 2 vocab"),
			(["Vitamin A", "Vitamin C"], "Vitamin A review", "Vitamin A"),
		] {
			assert_eq!(lit(&names, step), [expected], "{step}");
		}
		assert_eq!(lit(&["Probability", "Intro to probability"], "Practice with probability"), ["Probability", "Intro to probability"], "neither is a wrong topic");
	}

	#[test]
	fn a_sign_after_a_letter_makes_another_name() {
		let scales = ["C major scale", "C# major scale"];
		assert_eq!(lit(&scales, "C# major scale"), ["C# major scale"]);
		assert_eq!(lit(&scales, "Build the C\u{266f} major scale"), ["C# major scale"]);
		assert_eq!(lit(&scales, "C major scale"), ["C major scale"]);
		assert!(lit(&scales[1..], "C major scale").is_empty(), "the space has no topic for the C major scale");
		assert_eq!(lit(&["B major scale", "B\u{266d} major scale"], "Play the B\u{266d} major scale"), ["B\u{266d} major scale"]);
		assert_eq!(lit(&["C pointers", "C++ pointers"], "C++ pointers practice"), ["C++ pointers"]);
		assert_eq!(lit(&["K+ channels", "Pumps"], "How K channels work"), ["K+ channels"]);
		let trees = ["B trees", "B+ trees"];
		assert_eq!(lit(&trees, "B+ trees insertion"), ["B+ trees"]);
		assert_eq!(lit(&trees, "B trees insertion"), ["B trees"]);
	}

	#[test]
	fn a_number_lights_the_topic_only_beside_the_same_word() {
		let courses = ["Algebra 1", "Algebra 2"];
		for step in ["Algebra 2 (part 1)", "1. Algebra 2 review"] {
			assert_eq!(lit(&courses, step), ["Algebra 2"], "{step}");
		}
		let acts = ["Act 1 themes", "Act 2 themes"];
		assert_eq!(lit(&acts, "Act 2, scene 1: themes"), ["Act 2 themes"]);
		assert_eq!(lit(&["Algebra", "Algebra 2"], "Algebra 2 (part 1)"), ["Algebra 2"]);
		assert!(lit(&["Algebra 1", "Geometry"], "Algebra 2 (part 1)").is_empty(), "the space has no topic for Algebra 2");
		assert!(lit(&["Type 2 diabetes", "Asthma"], "Type 1 diabetes: 2 questions").is_empty(), "the space has no topic for type 1");
		assert_eq!(lit(&courses, "Algebra 1 and 2"), courses);
		assert_eq!(lit(&acts, "Themes of Acts 1 and 2"), acts);
		assert_eq!(lit(&["C major scale", "G major scale"], "C and G major scales"), ["C major scale", "G major scale"]);
		assert_eq!(lit(&["Vitamin A", "Vitamin C"], "Vitamins A and C"), ["Vitamin A", "Vitamin C"]);
	}

	#[test]
	fn a_count_after_a_numbered_name_lights_no_other_number() {
		let courses = ["Algebra 1", "Algebra 2"];
		for step in ["Algebra 1: 2 questions", "Algebra 1 (2 questions)", "Algebra 1 - 2 questions", "Algebra 1 \u{2013} 2 questions", "Algebra 1\u{2014}2 questions", "Algebra 1; 2 questions", "Algebra 1 [2 questions]", "Step 3: Algebra 1: 2 questions"] {
			assert_eq!(lit(&courses, step), ["Algebra 1"], "{step}");
		}
		assert_eq!(lit(&courses, "Algebra 2: 1 question"), ["Algebra 2"]);
		assert_eq!(lit(&["World War I", "World War II"], "World War I: 2 causes"), ["World War I"]);
		assert_eq!(lit(&["Lab 1", "Lab 3"], "Lab 1: 3 questions"), ["Lab 1"]);
		assert!(lit(&["Lab 3"], "Lab 1: 3 questions").is_empty(), "the space has no topic for lab 1");
		assert!(lit(&["Algebra 3 (2)"], "Algebra 3 (1) review").is_empty(), "the space has no topic for the first part");
		for step in ["Algebra 1 & 2 review", "Algebra 1, 2 review", "Algebra 1-2 review", "Algebra: 1 and 2", "Algebra 1 (and 2)", "Algebra (1) and (2)"] {
			assert_eq!(lit(&courses, step), courses, "{step}");
		}
		let kinds = ["Hepatitis A", "Hepatitis B", "Vitamin C"];
		assert_eq!(lit(&kinds, "Hepatitis A, B and C"), ["Hepatitis A", "Hepatitis B"]);
	}

	#[test]
	fn a_number_of_two_digits_or_in_roman_letters_is_a_name_too() {
		assert!(lit(&["Week 1 vocab"], "Week 10 vocab practice").is_empty(), "the space has no topic for week 10");
		assert_eq!(lit(&["Week 1 vocab", "Week 10 vocab"], "Week 10 vocab practice"), ["Week 10 vocab"]);
		assert_eq!(lit(&["World War I", "World War II"], "World War 2 causes"), ["World War II"]);
		assert!(lit(&["Calculus 1"], "Calculus II review").is_empty(), "the space has no topic for Calculus 2");
		assert_eq!(lit(&["Calculus 1", "Calculus 2"], "Calculus II review"), ["Calculus 2"]);
		let courses = ["Algebra 1", "Algebra 2"];
		for person in ["What should I know about algebra", "Algebra problems I missed", "Where I need help with algebra"] {
			assert!(lit(&courses, person).is_empty(), "the I of {person:?} is no number");
		}
		assert_eq!(lit(&["Type 1 vs type 2 errors", "Power"], "Type 2 errors"), ["Type 1 vs type 2 errors"]);
		assert_eq!(lit(&["World War I and II", "Rome"], "World War 2 causes"), ["World War I and II"]);
		let factors = ["Factor V Leiden", "Factor VIII"];
		assert_eq!(lit(&factors, "Factor V"), ["Factor V Leiden"]);
		assert!(!lit(&factors, "Factor V mutations").contains(&"Factor VIII"));
		assert!(lit(&["Henry IV"], "Henry V themes").is_empty(), "the space has no topic for Henry V");
	}

	#[test]
	fn a_short_name_lights_with_its_number() {
		assert_eq!(lit(&["Act I", "Act II", "Act III"], "Act II summary"), ["Act II"]);
		assert_eq!(lit(&["Lab 9", "Lab 10", "Lab 11"], "Lab 10 write-up"), ["Lab 10"]);
		assert!(lit(&["Lab 9"], "Lab safety").is_empty());
	}

	#[test]
	fn another_word_for_and_names_no_other_topic() {
		assert_eq!(lit(&["Ser y estar", "Saber y conocer"], "Ser o estar"), ["Ser y estar"]);
		assert!(lit(&["E minor scale"], "Build the D minor scale").is_empty(), "the space has no topic for the D minor scale");
	}

	#[test]
	fn a_count_or_an_article_in_a_step_names_no_other_topic() {
		let types = ["Type 2 diabetes", "Asthma"];
		assert_eq!(lit(&types, "Diabetes: 3 questions"), ["Type 2 diabetes"]);
		assert!(lit(&types, "Type 1 diabetes").is_empty(), "the space has no topic for type 1");
		assert_eq!(lit(&["Pointers in C", "Arrays"], "Pointers: 3 practice problems"), ["Pointers in C"]);
		assert_eq!(lit(&["Pointers in C", "Arrays"], "2. Pointers"), ["Pointers in C"]);
		assert_eq!(lit(&["Area of a circle", "Volume"], "Area of circles: 3 problems"), ["Area of a circle"]);
		assert_eq!(lit(&["Hepatitis A", "Hepatitis B"], "Hepatitis B: a quick check"), ["Hepatitis B"]);
		assert!(lit(&["Hepatitis A", "Asthma"], "Hepatitis B: a quick check").is_empty(), "the space has no topic for hepatitis B");
	}

	#[test]
	fn a_numbered_unit_lights_only_for_its_own_number() {
		let units = ["Unit 1 vocab", "Unit 2 vocab", "Unit 3 vocab"];
		assert_eq!(lit(&units, "Unit 2 vocab"), ["Unit 2 vocab"]);
		assert_eq!(lit(&units, "Step 1: Unit 2 vocab practice"), ["Unit 2 vocab"]);
		assert!(lit(&units, "Step 2: Vocab").is_empty(), "the plan's own number is no unit");
		assert!(lit(&units[..1], "Unit 2 vocab").is_empty(), "the space has no topic for unit 2");
		assert_eq!(lit(&units[..1], "Vocab practice"), ["Unit 1 vocab"]);
	}

	#[test]
	fn a_step_on_two_topics_lights_both() {
		assert_eq!(lit(&["Limits", "Derivatives", "Integrals"], "Compare limits and derivatives"), ["Limits", "Derivatives"]);
	}
}
