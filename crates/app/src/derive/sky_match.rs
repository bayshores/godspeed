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

/// The lowercase alphanumeric words of a step or a topic name, with apostrophes folded.
struct NameWords {
	all: Vec<String>,
	/// How many of `all` are a leading `"step N"`: two or none.
	prefix: usize,
}

impl NameWords {
	fn read(text: &str) -> NameWords {
		let cleaned: String = composed(text).chars().filter(|&ch| ch != '\'' && ch != '\u{2019}').collect();
		let all: Vec<String> = cleaned
			.split(|ch: char| !ch.is_alphanumeric())
			.filter(|word| !word.is_empty())
			.map(|word| word.to_lowercase())
			.collect();
		let prefix = if all.len() >= 3 && STEP_PREFIXES.contains(&all[0].as_str()) && is_number(&all[1]) { 2 } else { 0 };
		NameWords { all, prefix }
	}

	fn without_prefix(&self) -> &[String] {
		&self.all[self.prefix..]
	}

	/// The one-letter words and one-digit numbers, which `meaningful_tokens` leaves out, without the
	/// words "a" and "i" unless they end the name, as in "Vitamin A".
	fn marks(&self) -> impl Iterator<Item = &String> {
		let words = self.without_prefix();
		words.iter().enumerate().filter(|(at, word)| word.len() < 2 && (at + 1 == words.len() || !STOP_WORDS.contains(&word.as_str()))).map(|(_, word)| word)
	}

	/// How much of this name sets it apart from others with the same tokens.
	fn detail(&self) -> usize {
		self.prefix + self.marks().count()
	}

	/// Whether this topic name's prefix and marks all stand in `step`. A prefix counts as a pair,
	/// so the plan's own `"Step 2"` never picks `"Unit 2"`.
	fn stands_in(&self, step: &NameWords) -> bool {
		let prefix = &self.all[..self.prefix];
		(prefix.is_empty() || step.all.windows(2).any(|pair| pair == prefix)) && self.marks().all(|mark| step.without_prefix().contains(mark))
	}

	/// Whether `step` names a sibling of this topic: `"Unit 2"` where this one has `"Unit 1"`, or
	/// the D major scale where this one is the C major scale.
	fn is_sibling_of(&self, step: &NameWords) -> bool {
		let prefix = &self.all[..self.prefix];
		let numbers_another = step.all.windows(2).any(|pair| prefix.first() == Some(&pair[0]) && is_number(&pair[1])) && !step.all.windows(2).any(|pair| pair == prefix);
		// The 3 of "3 problems" is no other name for the C of "Pointers in C".
		let marks_another = self.marks().filter(|mark| !step.without_prefix().contains(mark)).any(|mark| {
			step.marks().any(|other| is_number(other) == is_number(mark) && !self.without_prefix().contains(other))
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
		if word.len() < 2 || STOP_WORDS.contains(&word.as_str()) {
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
	let scored: Vec<(u32, &IndexedTopic<'_>)> = candidates.iter().map(|t| (score_topic(&q_tokens, &q_set, t, token_freq), *t)).filter(|(score, _)| *score > 0).collect();
	let best_score = scored.iter().map(|(score, _)| *score).max().unwrap_or(0);
	let best: Vec<&IndexedTopic<'_>> = scored.into_iter().filter(|(score, _)| *score == best_score).map(|(_, topic)| topic).collect();
	told_apart(&best, &step)
}

/// The ids of at most two of the equally `best` topics. Of those with the same tokens only the ones
/// whose prefix and marks stand in `step` stay, and of these the most detailed: "Algebra 2" before
/// "Algebra". A dark sky is better than a wrong topic.
fn told_apart(best: &[&IndexedTopic<'_>], step: &NameWords) -> Vec<String> {
	let picked = best.iter().filter(|topic| {
		let twins: Vec<_> = best.iter().filter(|other| other.tokens.len() == topic.tokens.len() && other.tokens.iter().all(|tok| topic.tokens.contains(tok))).collect();
		twins.len() == 1 || (topic.name.stands_in(step) && !twins.iter().any(|other| other.name.stands_in(step) && other.name.detail() > topic.name.detail()))
	});
	picked.map(|topic| topic.id.to_owned()).take(2).collect()
}

/// Scores how specifically `q_tokens` match `topic`, returning 0 when the overlap is too weak or
/// ambiguous to highlight confidently.
fn score_topic(q_tokens: &[String], q_set: &HashSet<&str>, topic: &IndexedTopic<'_>, token_freq: &HashMap<&str, usize>) -> u32 {
	let t_tokens = &topic.tokens;
	let shared = t_tokens.iter().filter(|tok| q_set.contains(tok.as_str())).count();
	if shared == 0 {
		return 0;
	}
	let starts_same = q_tokens.first() == t_tokens.first();
	// Tier 3 (highest): every meaningful token of the topic appears in the query
	// (e.g. "Bayes' rule with a medical test" contains "Bayes' rule").
	if shared == t_tokens.len() && (t_tokens.len() >= 2 || t_tokens[0].len() >= 4) {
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
	fn a_count_or_an_article_in_a_step_names_no_other_topic() {
		assert_eq!(lit(&["Pointers in C", "Arrays"], "Pointers: 3 practice problems"), ["Pointers in C"]);
		assert_eq!(lit(&["Pointers in C", "Arrays"], "2. Pointers"), ["Pointers in C"]);
		assert_eq!(lit(&["Area of a circle", "Volume"], "Area of circles: 3 problems"), ["Area of a circle"]);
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
