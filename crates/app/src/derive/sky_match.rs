//! Pure matching of the open lesson's live learning context (`LessonFocus`) onto Space Sky topics
//! (`SkyHighlight`): maps active and completed study plan step titles (or the lesson title when no
//! study plan step matches) onto sky topic ids without false-positive highlights on generic titles.

use std::collections::{HashMap, HashSet};

use gpui_kit::SharedString;
use gs_base::text::composed;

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

/// Lowercase alphanumeric words of `text` with apostrophes folded and leading `"step N"` stripped.
fn normalize_words(text: &str) -> Vec<String> {
	let cleaned: String = composed(text).chars().filter(|&ch| ch != '\'' && ch != '\u{2019}').collect();
	let mut words: Vec<String> = cleaned
		.split(|ch: char| !ch.is_alphanumeric())
		.filter(|word| !word.is_empty())
		.map(|word| word.to_lowercase())
		.collect();
	if words.len() >= 3 && STEP_PREFIXES.contains(&words[0].as_str()) && words[1].chars().all(|ch| ch.is_ascii_digit()) {
		words.drain(0..2);
	}
	words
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
	words: Vec<String>,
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
	let q_words = normalize_words(trimmed);
	if q_words.is_empty() {
		return Vec::new();
	}
	let exact_name: Vec<String> = indexed.iter().filter(|t| t.words == q_words).map(|t| t.id.to_owned()).collect();
	if !exact_name.is_empty() {
		return exact_name;
	}
	let q_tokens = meaningful_tokens(&q_words);
	if q_tokens.is_empty() {
		return Vec::new();
	}
	let q_set: HashSet<&str> = q_tokens.iter().map(String::as_str).collect();
	let mut best_score = 0u32;
	let mut matches: Vec<(u32, String)> = Vec::new();
	for topic in indexed {
		if topic.tokens.is_empty() {
			continue;
		}
		let score = score_topic(&q_tokens, &q_set, topic, token_freq);
		if score > 0 {
			best_score = best_score.max(score);
			matches.push((score, topic.id.to_owned()));
		}
	}
	if best_score == 0 {
		return Vec::new();
	}
	matches.into_iter().filter(|(score, _)| *score == best_score).map(|(_, id)| id).take(2).collect()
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
			let words = normalize_words(&t.name);
			let tokens = meaningful_tokens(&words);
			IndexedTopic { id: t.id.as_ref(), words, tokens }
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
