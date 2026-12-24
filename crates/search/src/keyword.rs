//! Keyword ranking as MiniSearch 7 does it for `new MiniSearch({ fields: ["text"], idField: "id" })`
//! searched with `combineWith: "OR"`:
//! words split at spaces and punctuation, lowercased, exact matches only, BM25+ with k 1.2, b 0.7,
//! d 0.5, summed over the query's words and multiplied by how many distinct words matched.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use gs_base::re::Re;
use gs_base::text::{composed, is_unspaced, split_word_break};

use crate::log::js_log;

const K: f64 = 1.2;
const B: f64 = 0.7;
const D: f64 = 0.5;

/// The index over (id, text) pairs.
pub struct KeywordIndex {
	ids: Vec<String>,
	/// Distinct raw words per document (before lowercasing, the empty word counted).
	lengths: Vec<f64>,
	/// The running average of `lengths`, rounded the way MiniSearch adds one document at a time.
	average: f64,
	/// Each word's documents in the order they were added, with how often it occurs.
	postings: HashMap<String, Vec<(usize, u32)>>,
}

/// `text` as the keyword index reads it. The index splits words only at spaces and punctuation, so:
/// - each Markdown mark that is not punctuation, and each tab and page break, is a space, or `malloc`
///   in backticks would be another word than malloc;
/// - a soft hyphen, which books hide inside long words, is taken out, and so are the other hidden
///   marks that hold a word together;
/// - a zero-width space, which text from web pages holds, is a space;
/// - a word split at a line end is there whole too, beside its halves, which may be words of their
///   own (`well-known`);
/// - an accent is joined to its letter, however the text keeps it;
/// - each character of a language with no space between words, such as Chinese or Thai, is its own
///   word, or a whole sentence would be one;
/// - each arrow, emoji and other picture is its own word, or `ATP→ADP` would be one.
///
/// Every text the app indexes goes through this, and so does every query. `tokenize` itself splits
/// as MiniSearch does, which its recorded cases check.
pub(crate) fn without_marks(text: &str) -> String {
	let text = composed(text);
	let mut out = String::with_capacity(text.len());
	for (at, ch) in text.char_indices() {
		let from = text[at..].chars();
		if let Some(length) = split_word_break(out.chars().next_back(), from.clone()) {
			let half = out.trim_end_matches(char::is_alphanumeric).len();
			let whole: String = out[half..].chars().chain(from.skip(length).filter(|&c| !is_hidden_joiner(c)).take_while(|c| c.is_alphanumeric())).collect();
			out.extend([" ", whole.as_str(), " "]);
		}
		match ch {
			_ if is_hidden_joiner(ch) => {}
			// The last two are the hidden marks after many emoji and arrows.
			'`' | '=' | '|' | '~' | '^' | '$' | '<' | '>' | '\t' | '\u{b}' | '\u{c}' | '\u{200b}' | '\u{fe0e}' | '\u{fe0f}' => out.push(' '),
			_ if is_unspaced(ch) || is_picture(ch) => out.extend([' ', ch, ' ']),
			_ => out.push(ch),
		}
	}
	out
}

/// A character with no width that stands inside a word without ending it: the soft hyphen, the word
/// joiner, the byte order mark and the marks that set the direction of the text.
fn is_hidden_joiner(ch: char) -> bool {
	matches!(ch, '\u{ad}' | '\u{2060}' | '\u{feff}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// An arrow, an emoji or another picture, such as a check mark. Math signs and the sharp and flat of
/// music are none, so `n+1`, `C♯` and `B♭` stay whole.
fn is_picture(ch: char) -> bool {
	matches!(ch,
		// Arrows.
		'\u{2190}'..='\u{21ff}' | '\u{27f0}'..='\u{27ff}' | '\u{2900}'..='\u{297f}' | '\u{2b00}'..='\u{2bff}'
		// The frame of a keycap emoji, technical signs, shapes and check marks.
		| '\u{20e3}' | '\u{2300}'..='\u{23ff}' | '\u{2500}'..='\u{266c}' | '\u{2670}'..='\u{27bf}'
		// Emoji.
		| '\u{1f000}'..='\u{1faff}')
}

pub(crate) fn tokenize(text: &str) -> Vec<String> {
	static SPACE_OR_PUNCTUATION: LazyLock<Re> = LazyLock::new(|| Re::new(r"[\n\r\p{Z}\p{P}]+", "u"));
	SPACE_OR_PUNCTUATION.split(text).into_iter().flatten().collect()
}

/// A keyword index over (id, text) pairs; a repeated id fails like MiniSearch's `add`.
pub fn keyword_index<'a>(docs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<KeywordIndex, String> {
	let mut index = KeywordIndex { ids: Vec::new(), lengths: Vec::new(), average: 0.0, postings: HashMap::new() };
	let mut seen = HashSet::new();
	for (id, text) in docs {
		if !seen.insert(id) {
			return Err(format!("MiniSearch: duplicate ID {id}"));
		}
		let doc = index.ids.len();
		index.ids.push(id.to_owned());
		let tokens = tokenize(text);
		let length = tokens.iter().collect::<HashSet<_>>().len() as f64;
		let count = doc as f64;
		index.average = (index.average * count + length) / (count + 1.0);
		index.lengths.push(length);
		for token in tokens {
			let term = token.to_lowercase();
			if term.is_empty() {
				continue;
			}
			let posting = index.postings.entry(term).or_default();
			match posting.last_mut() {
				Some((d, n)) if *d == doc => *n += 1,
				_ => posting.push((doc, 1)),
			}
		}
	}
	Ok(index)
}

/// One document's running result: its score and the distinct query words that matched.
struct Hit {
	doc: usize,
	score: f64,
	words: Vec<String>,
}

impl KeywordIndex {
	/// `index.search(query, { combineWith: "OR" })` as (id, score), best first.
	pub fn search(&self, query: &str) -> Vec<(&str, f64)> {
		let mut hits: Vec<Hit> = Vec::new();
		let mut at: HashMap<usize, usize> = HashMap::new();
		for word in tokenize(query).iter().map(|t| t.to_lowercase()).filter(|t| !t.is_empty()) {
			let Some(posting) = self.postings.get(&word) else { continue };
			let idf = self.idf(posting.len() as f64);
			for &(doc, freq) in posting {
				let score = self.bm25(idf, f64::from(freq), self.lengths[doc]);
				match at.get(&doc) {
					Some(&i) => {
						let hit = &mut hits[i];
						hit.score += score;
						if !hit.words.contains(&word) {
							hit.words.push(word.clone());
						}
					}
					None => {
						at.insert(doc, hits.len());
						hits.push(Hit { doc, score, words: vec![word.clone()] });
					}
				}
			}
		}
		let mut out: Vec<(&str, f64)> = hits.iter().map(|h| (self.ids[h.doc].as_str(), h.score * h.words.len().max(1) as f64)).collect();
		out.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
		out
	}

	/// How many documents contain `term` (lowercased), or None when absent.
	pub(crate) fn doc_freq(&self, term: &str) -> Option<usize> {
		self.postings.get(term).map(Vec::len)
	}

	/// How rare a word is, from how many documents hold it.
	fn idf(&self, matching: f64) -> f64 {
		let total = self.ids.len() as f64;
		js_log(1.0 + (total - matching + 0.5) / (matching + 0.5))
	}

	fn bm25(&self, idf: f64, freq: f64, length: f64) -> f64 {
		idf * (D + freq * (K + 1.0) / (freq + K * (1.0 - B + B * length / self.average)))
	}
}

/// Ids in BM25+ order for the query's words without their marks (any word may match), at most `n`.
pub(crate) fn keyword_ranking(index: &KeywordIndex, query: &str, n: usize) -> Vec<String> {
	index.search(&without_marks(query)).into_iter().take(n).map(|(id, _)| id.to_owned()).collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn index(docs: &[(&'static str, &'static str)]) -> KeywordIndex {
		keyword_index(docs.iter().copied()).unwrap()
	}

	#[test]
	fn words_split_at_spaces_and_punctuation() {
		assert_eq!(tokenize(".Hi, there!"), vec!["", "Hi", "there", ""]);
		assert_eq!(tokenize(""), vec![""]);
	}

	#[test]
	fn more_matching_words_rank_higher() {
		let i = index(&[("a", "the cat sat"), ("b", "the cat and the hat"), ("c", "dogs")]);
		let ranked = keyword_ranking(&i, "Cat hat", 10);
		assert_eq!(ranked, vec!["b", "a"]);
		assert!(keyword_ranking(&i, "", 10).is_empty());
		assert!(keyword_ranking(&i, "zebra", 10).is_empty());
		assert_eq!(keyword_ranking(&i, "the", 1), vec!["b"]);
	}

	#[test]
	fn a_soft_hyphen_does_not_split_a_word() {
		let text = without_marks("photo\u{ad}syn\u{ad}thesis");
		let i = keyword_index([("a", text.as_str())]).unwrap();
		assert_eq!(keyword_ranking(&i, "photosynthesis", 5), vec!["a"]);
		assert_eq!(keyword_ranking(&i, "photo\u{ad}synthesis", 5), vec!["a"]);
	}

	#[test]
	fn a_hidden_mark_is_no_part_of_a_word() {
		assert_eq!(tokenize(&without_marks("\u{200b}cortisol\u{200b}rises")), vec!["", "cortisol", "rises"]);
		assert_eq!(tokenize(&without_marks("\u{feff}photo\u{2060}synthesis")), vec!["photosynthesis"]);
		assert_eq!(tokenize(&without_marks("\u{200e}cortisol\u{200f} \u{2068}rises\u{2069}")), vec!["cortisol", "rises"]);
		assert_eq!(tokenize(&without_marks("photo-\nsyn\u{2060}thesis")), vec!["photo", "photosynthesis", "synthesis"]);
		assert_eq!(tokenize(&without_marks("one.\n\u{c}Chapter two\u{b}begins")), vec!["one", "Chapter", "two", "begins"]);
		// Persian words hold this one, and it stays.
		assert_eq!(tokenize(&without_marks("\u{645}\u{6cc}\u{200c}\u{631}\u{648}\u{645}")).len(), 1);
	}

	#[test]
	fn a_word_split_at_a_line_end_is_found_whole_and_by_its_halves() {
		assert_eq!(tokenize(&without_marks("regu-\nlarization helps")), vec!["regu", "regularization", "larization", "helps"]);
		assert_eq!(tokenize(&without_marks("a well-known fact")), vec!["a", "well", "known", "fact"]);
		let split = without_marks("a well-\nknown photo\u{ad}syn-\nthe\u{ad}sis");
		let i = keyword_index([("a", split.as_str())]).unwrap();
		assert_eq!(keyword_ranking(&i, "photosynthesis", 5), vec!["a"]);
		assert_eq!(keyword_ranking(&i, "known", 5), vec!["a"]);
	}

	#[test]
	fn a_repeated_id_fails() {
		let err = keyword_index([("x", "a"), ("x", "b")]).err();
		assert_eq!(err.as_deref(), Some("MiniSearch: duplicate ID x"));
	}
}
