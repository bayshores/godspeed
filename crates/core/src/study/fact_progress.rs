//! A fact's mark, a topic's facts to fix first, and how much of each study file came up in a
//! lesson (progress.ts: facts, files).

use std::collections::{HashMap, HashSet};

use gs_base::locale;
use gs_json::{Json, Obj};

use crate::contracts::space::display_name;
use crate::spaces::file_state::FileKind;

/// A fact's mark: its latest answer's outcome, or None when untested.
pub fn fact_mark(fact: &Json) -> Option<&str> {
	fact["answers"].items().last().and_then(|a| a["outcome"].as_str())
}

/// Latest answer wrong first, then "I don't know", then solved with hints, then right, then
/// untested.
fn mark_order(mark: Option<&str>) -> u8 {
	match mark {
		Some("wrong") => 0,
		Some("dontKnow") => 1,
		Some("hinted") => 2,
		Some("right") => 3,
		_ => 4,
	}
}

/// A topic's facts, the ones to fix first; ties by name.
pub(crate) fn topic_facts<'a>(facts: &'a [Json], topic: &Json) -> Vec<&'a Json> {
	let members: HashSet<&str> = topic["members"].items().iter().filter_map(Json::as_str).collect();
	let mut out: Vec<&Json> = facts.iter().filter(|f| f["id"].as_str().is_some_and(|id| members.contains(id))).collect();
	out.sort_by(|a, b| {
		mark_order(fact_mark(a)).cmp(&mark_order(fact_mark(b))).then_with(|| locale::compare(a["name"].str_or_empty(), b["name"].str_or_empty()))
	});
	out
}

/// A provenance point from a lesson (not a notes or file source).
pub(crate) fn from_lesson(point: &Json) -> bool {
	!point["chatId"].str_or_empty().starts_with("src_")
}

/// Where a fact comes from: "lessons", "files" (notes and space files), or "both".
pub fn fact_from(fact: &Json) -> &'static str {
	let points = fact["provenance"].items();
	match (points.iter().any(from_lesson), points.iter().any(|p| !from_lesson(p))) {
		(true, true) => "both",
		(true, false) => "lessons",
		_ => "files",
	}
}

/// Every lesson and file that teaches a fact, each once: the one it was born in and those that
/// taught it again, whose repeat is only a line on the fact.
pub(crate) fn sources_of(fact: &Json) -> HashSet<&str> {
	fact["provenance"].items().iter().filter_map(|point| point["chatId"].as_str()).filter(|source| !source.is_empty()).collect()
}

/// Coverage for every study file, in the space's file order: `{ fileId, name, facts, inLessons,
/// share }`. A fact two files teach counts for both.
pub(crate) fn file_coverage(files: &[Json], facts: &[Json]) -> Vec<Json> {
	let mut by_source: HashMap<&str, (usize, usize)> = HashMap::new();
	for fact in facts {
		let in_lesson = fact["provenance"].items().iter().any(from_lesson);
		for source in sources_of(fact) {
			let entry = by_source.entry(source).or_default();
			entry.0 += 1;
			if in_lesson {
				entry.1 += 1;
			}
		}
	}
	files
		.iter()
		.filter(|f| FileKind::of(f) == Some(FileKind::Study))
		.map(|f| {
			let (facts, in_lessons) = f["sourceId"].as_str().and_then(|s| by_source.get(s)).copied().unwrap_or_default();
			let mut o = Obj::new();
			o.insert("fileId", f["id"].clone());
			o.insert("name", f["name"].clone());
			o.insert("displayName", display_name(f["name"].str_or_empty()));
			o.insert("facts", facts);
			o.insert("inLessons", in_lessons);
			o.insert("share", (facts > 0).then(|| in_lessons as f64 / facts as f64));
			Json::Obj(o)
		})
		.collect()
}

/// "Next up": the earliest study file that has facts but none of them came up in a lesson yet.
pub(crate) fn next_up_file(coverage: &[Json]) -> Option<&Json> {
	coverage.iter().find(|f| f["facts"].as_f64().is_some_and(|n| n > 0.0) && f["inLessons"].as_f64() == Some(0.0))
}

#[cfg(test)]
mod tests {
	use gs_json::{json, stringify};

	use super::*;

	#[test]
	fn topic_facts_put_misses_first_then_name() {
		let facts = [
			json!({ "id": "a", "name": "Zed", "answers": [{ "outcome": "right" }] }),
			json!({ "id": "b", "name": "Bee", "answers": [] }),
			json!({ "id": "c", "name": "Cee", "answers": [{ "outcome": "right" }, { "outcome": "wrong" }] }),
			json!({ "id": "d", "name": "Dee", "answers": [{ "outcome": "dontKnow" }] }),
			json!({ "id": "e", "name": "Elsewhere", "answers": [] }),
			json!({ "id": "f", "name": "Aye", "answers": [{ "outcome": "right" }] }),
		];
		let topic = json!({ "members": ["a", "b", "c", "d", "f"] });
		let ids: Vec<_> = topic_facts(&facts, &topic).iter().map(|f| f["id"].as_str().unwrap()).collect();
		assert_eq!(ids, ["c", "d", "f", "a", "b"]);
	}

	#[test]
	fn a_fact_comes_from_files_lessons_or_both() {
		assert_eq!(fact_from(&json!({ "provenance": [{ "chatId": "src_a" }] })), "files");
		assert_eq!(fact_from(&json!({ "provenance": [{ "chatId": "chat1" }] })), "lessons");
		assert_eq!(fact_from(&json!({ "provenance": [{ "chatId": "src_a" }, { "chatId": "chat1" }] })), "both");
	}

	#[test]
	fn coverage_counts_lessons_and_picks_the_next_file() {
		let facts = [
			json!({ "id": "1", "provenance": [{ "chatId": "src_a" }, { "chatId": "chat1" }] }),
			json!({ "id": "2", "provenance": [{ "chatId": "src_a" }] }),
			json!({ "id": "3", "provenance": [{ "chatId": "src_b" }] }),
			json!({ "id": "4", "provenance": [] }),
		];
		let files = [
			json!({ "id": "f1", "name": "A", "kind": "study", "sourceId": "src_a" }),
			json!({ "id": "f2", "name": "Info", "kind": "info", "sourceId": "src_i" }),
			json!({ "id": "f3", "name": "B", "kind": "study", "sourceId": "src_b" }),
			json!({ "id": "f4", "name": "C", "kind": "study", "sourceId": "src_c" }),
		];
		let cov = file_coverage(&files, &facts);
		assert_eq!(stringify(&Json::from(cov.clone())), r#"[{"fileId":"f1","name":"A","displayName":"A","facts":2,"inLessons":1,"share":0.5},{"fileId":"f3","name":"B","displayName":"B","facts":1,"inLessons":0,"share":0},{"fileId":"f4","name":"C","displayName":"C","facts":0,"inLessons":0,"share":null}]"#);
		assert_eq!(next_up_file(&cov).map(|f| f["fileId"].as_str().unwrap()), Some("f3"));
	}

	#[test]
	fn a_fact_taught_again_counts_once_for_each_file_that_teaches_it() {
		let facts = [json!({ "id": "1", "provenance": [{ "chatId": "src_a", "messageId": "m1" }, { "chatId": "src_b", "messageId": "m2" }, { "chatId": "src_b", "messageId": "m3" }] })];
		let files = [
			json!({ "id": "f1", "name": "A", "kind": "study", "sourceId": "src_a" }),
			json!({ "id": "f2", "name": "B", "kind": "study", "sourceId": "src_b" }),
		];
		let counts: Vec<_> = file_coverage(&files, &facts).iter().map(|f| f["facts"].as_f64()).collect();
		assert_eq!(counts, [Some(1.0), Some(1.0)]);
	}
}
