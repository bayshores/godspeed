//! A space's path: the goal the learner works toward and the topics toward it, in order, as the
//! agent writes them with `create_space` and `update_space`. It is the subject's map: a topic may
//! name the topics it builds on (`after`). Sending a path replaces the list. A topic keeps its id
//! while its name stays, so the answers given on it keep counting.

use std::collections::{HashMap, HashSet};

use gs_base::text;
use gs_json::{Json, Obj, json};

use crate::contracts::graph::TOPIC_MATERIALS;
use crate::contracts::space::{MAX_PATH_TOPICS, PATH_GOAL_MAX};
use crate::graph::topics::{clean_topic_name, topic_name_problem};

/// Longest "covers" line, in characters.
pub const PATH_COVERS_MAX: usize = 200;

/// One of `TOPIC_MATERIALS`, or None when omitted or unknown.
fn clean_material(v: &Json) -> Option<&'static str> {
	let raw = v.as_str()?;
	TOPIC_MATERIALS.iter().copied().find(|known| *known == raw)
}

fn path_topic_json(id: &str, name: &str, covers: &str, material: Option<&str>, after: Vec<&str>) -> Json {
	let mut o = Obj::new();
	o.insert("id", id);
	o.insert("name", name);
	o.insert("covers", covers);
	if let Some(m) = material {
		o.insert("material", m);
	}
	if !after.is_empty() {
		o.insert("after", after);
	}
	Json::Obj(o)
}

/// What each topic builds on, as places in the path, kept in order while they close no loop:
/// `wants[at]` is what topic `at` names, places out of the path or the topic itself are dropped,
/// and a later one that would make a topic build on itself through others is dropped too.
fn builds_on(wants: &[Vec<usize>]) -> Vec<Vec<usize>> {
	let mut kept: Vec<Vec<usize>> = vec![Vec::new(); wants.len()];
	for (at, want) in wants.iter().enumerate() {
		for &on in want {
			if on < wants.len() && !kept[at].contains(&on) && !reaches(&kept, on, at) {
				kept[at].push(on);
			}
		}
	}
	kept
}

/// Whether topic `from` builds on topic `to`, itself or through others.
fn reaches(kept: &[Vec<usize>], from: usize, to: usize) -> bool {
	let mut seen = vec![false; kept.len()];
	let mut todo = vec![from];
	while let Some(at) = todo.pop() {
		if at == to {
			return true;
		}
		if !std::mem::replace(&mut seen[at], true) {
			todo.extend(&kept[at]);
		}
	}
	false
}

/// A saved path, field by field: `{goal, topics: [{id, name, covers[, material][, after]}]}`, or
/// None with no goal or no topic. `after` keeps only ids of the path's topics that close no loop.
pub(crate) fn read_path(v: &Json) -> Option<Json> {
	let goal = v["goal"].as_str().filter(|g| !g.is_empty())?;
	let kept: Vec<&Json> = v["topics"].items().iter().filter(|t| t["id"].as_str().is_some() && t["name"].as_str().is_some() && t["covers"].as_str().is_some()).collect();
	let place: HashMap<&str, usize> = kept.iter().enumerate().map(|(at, t)| (t["id"].str_or_empty(), at)).collect();
	let wants: Vec<Vec<usize>> = kept.iter().map(|t| t["after"].items().iter().filter_map(|id| place.get(id.as_str()?).copied()).collect()).collect();
	let after = builds_on(&wants);
	let topics: Vec<Json> = kept
		.iter()
		.zip(&after)
		.map(|(t, on)| path_topic_json(t["id"].str_or_empty(), t["name"].str_or_empty(), t["covers"].str_or_empty(), clean_material(&t["material"]), on.iter().map(|&at| kept[at]["id"].str_or_empty()).collect()))
		.collect();
	(!topics.is_empty()).then(|| json!({ "goal": goal, "topics": topics }))
}

/// A path as sent, ready to save, and the names of the old topics it left off.
#[derive(Debug, PartialEq)]
pub struct CleanPath {
	pub path: Json,
	pub removed: Vec<String>,
}

/// The `path` argument checked against the space's `old` path: each topic takes the id of the
/// old topic with its name (case does not matter), else `new_id()`. A topic's `after` names other
/// topics of the same path; names not on it, and ones that would close a loop, are dropped, and the
/// rest are saved as ids. Left out, `after` and `material` keep the old topic's. Err says what to fix.
pub fn clean_path(raw: &Json, old: Option<&Json>, mut new_id: impl FnMut() -> String) -> Result<CleanPath, String> {
	let goal = clean_topic_name(raw["goal"].str_or_empty());
	if goal.is_empty() || text::len16(&goal) > PATH_GOAL_MAX {
		return Err(format!("Give the path a goal of 1 to {PATH_GOAL_MAX} characters that reads after \"Path to\", e.g. \"backend developer\"."));
	}
	let sent = raw["topics"].items();
	if sent.is_empty() || sent.len() > MAX_PATH_TOPICS {
		return Err(format!("A path has 1 to {MAX_PATH_TOPICS} topics."));
	}
	let old_topics = old.map_or(&[][..], |p| p["topics"].items());
	let old_topic = |key: &str| old_topics.iter().find(|t| t["name"].str_or_empty().to_lowercase() == key);
	let mut used: HashSet<String> = old_topics.iter().filter_map(|t| t["id"].as_str().map(str::to_owned)).collect();
	let mut names = HashSet::new();
	let mut topics = Vec::new();
	let mut ids = Vec::new();
	for t in sent {
		let name = clean_topic_name(t["name"].str_or_empty());
		if let Some(problem) = topic_name_problem(&name) {
			return Err(problem);
		}
		let key = name.to_lowercase();
		if !names.insert(key.clone()) {
			return Err(format!("\"{name}\" is on the path twice."));
		}
		let covers = clean_topic_name(t["covers"].str_or_empty());
		if covers.is_empty() {
			return Err(format!("Say in one line what \"{name}\" covers."));
		}
		let id = match old_topic(&key).and_then(|t| t["id"].as_str()) {
			Some(id) => id.to_owned(),
			None => loop {
				let id = new_id();
				if used.insert(id.clone()) {
					break id;
				}
			},
		};
		let covers = text::slice16(&covers, 0, Some(PATH_COVERS_MAX as i64));
		let material = clean_material(&t["material"]).or_else(|| clean_material(&old_topic(&key)?["material"]));
		topics.push((name, covers, material));
		ids.push(id);
	}
	let place: HashMap<String, usize> = topics.iter().enumerate().map(|(at, (name, ..))| (name.to_lowercase(), at)).collect();
	let old_name = |id: &Json| old_topics.iter().find(|t| t["id"] == *id).and_then(|t| t["name"].as_str()).map(str::to_owned);
	// A topic sent without after keeps what it built on, so a path sent again whole (a grown
	// path, a renamed topic) keeps its map.
	let names_after = |t: &Json, key: &str| -> Vec<String> {
		match t.get("after").filter(|after| !after.is_null()) {
			Some(after) => after.items().iter().filter_map(|name| name.as_str().map(str::to_owned)).collect(),
			None => old_topic(key).map_or_else(Vec::new, |old| old["after"].items().iter().filter_map(old_name).collect()),
		}
	};
	let wants: Vec<Vec<usize>> = sent.iter().zip(&topics).map(|(t, (name, ..))| names_after(t, &name.to_lowercase()).iter().filter_map(|on| place.get(&clean_topic_name(on).to_lowercase()).copied()).collect()).collect();
	let topics: Vec<Json> = topics
		.iter()
		.zip(builds_on(&wants))
		.zip(&ids)
		.map(|(((name, covers, material), on), id)| path_topic_json(id, name, covers, *material, on.iter().map(|&at| ids[at].as_str()).collect()))
		.collect();
	let removed = old_topics.iter().map(|t| t["name"].str_or_empty()).filter(|n| !names.contains(&n.to_lowercase())).map(str::to_owned).collect();
	Ok(CleanPath { path: json!({ "goal": goal, "topics": topics }), removed })
}

/// What a path Study session's teacher reads under its plan: where the topic sits on the path
/// and what it covers.
pub fn path_lesson_note(goal: &str, position: usize, total: usize, covers: &str) -> String {
	format!("[Path] Topic {position} of {total} on their path to {goal}. It covers: {covers}")
}

#[cfg(test)]
mod tests {
	use gs_json::stringify;

	use super::*;

	fn ids() -> impl FnMut() -> String {
		let mut n = 0;
		move || {
			n += 1;
			format!("pth_{n}")
		}
	}

	#[test]
	fn a_saved_path_reads_field_by_field() {
		let saved = json!({ "goal": "backend developer", "topics": [{ "id": "pth_1", "name": "Git", "covers": "Commits.", "extra": 1 }, { "id": 2, "name": "SQL", "covers": "" }], "x": 1 });
		assert_eq!(stringify(&read_path(&saved).unwrap()), r#"{"goal":"backend developer","topics":[{"id":"pth_1","name":"Git","covers":"Commits."}]}"#);
		assert!(read_path(&json!({ "goal": "", "topics": saved["topics"] })).is_none());
		assert!(read_path(&json!({ "goal": "x", "topics": [] })).is_none());
		assert!(read_path(&Json::Null).is_none());
	}

	#[test]
	fn a_sent_path_keeps_the_ids_of_names_it_keeps_and_names_what_it_left_off() {
		let first = clean_path(&json!({ "goal": " backend \n developer ", "topics": [{ "name": "Git", "covers": "Commits,\n branches." }, { "name": "HTTP", "covers": "Methods." }] }), None, ids()).unwrap();
		assert_eq!(stringify(&first.path), r#"{"goal":"backend developer","topics":[{"id":"pth_1","name":"Git","covers":"Commits, branches."},{"id":"pth_2","name":"HTTP","covers":"Methods."}]}"#);
		assert!(first.removed.is_empty());
		let again = clean_path(&json!({ "goal": "backend developer", "topics": [{ "name": "SQL", "covers": "Joins." }, { "name": "http", "covers": "Verbs." }] }), Some(&first.path), ids()).unwrap();
		assert_eq!(stringify(&again.path["topics"]), r#"[{"id":"pth_3","name":"SQL","covers":"Joins."},{"id":"pth_2","name":"http","covers":"Verbs."}]"#, "a new id never takes an old one");
		assert_eq!(again.removed, ["Git"]);
	}

	#[test]
	fn a_path_with_a_bad_goal_topic_or_count_is_refused() {
		let topic = json!({ "name": "Git", "covers": "Commits." });
		let refused = |raw: Json| clean_path(&raw, None, ids()).unwrap_err();
		assert!(refused(json!({ "goal": "", "topics": [topic] })).starts_with("Give the path a goal"));
		assert!(refused(json!({ "goal": "x".repeat(41), "topics": [topic] })).starts_with("Give the path a goal"));
		assert_eq!(refused(json!({ "goal": "x", "topics": [] })), "A path has 1 to 40 topics.");
		assert_eq!(refused(json!({ "goal": "x", "topics": vec![topic.clone(); 41] })), "A path has 1 to 40 topics.");
		assert_eq!(refused(json!({ "goal": "x", "topics": [topic, { "name": " GIT ", "covers": "Again." }] })), "\"GIT\" is on the path twice.");
		assert!(refused(json!({ "goal": "x", "topics": [{ "name": "one two three four five", "covers": "c" }] })).contains("has 5 words"));
		assert_eq!(refused(json!({ "goal": "x", "topics": [{ "name": "Git", "covers": " \n" }] })), "Say in one line what \"Git\" covers.");
	}

	#[test]
	fn a_path_topic_keeps_a_known_material_and_drops_unknown_values() {
		let built = clean_path(
			&json!({ "goal": "systems", "topics": [
				{ "name": "TCP handshake", "covers": "SYN, SYN-ACK, ACK.", "material": "procedure" },
				{ "name": "Idempotency", "covers": "Safe retries.", "material": "unknown" },
			] }),
			None,
			ids(),
		)
		.unwrap();
		assert_eq!(built.path["topics"][0]["material"], json!("procedure"));
		assert_eq!(built.path["topics"][1].get("material"), None);
		let read = read_path(&built.path).unwrap();
		assert_eq!(read["topics"][0]["material"], json!("procedure"));
		assert_eq!(read["topics"][1].get("material"), None);
	}

	#[test]
	fn a_topic_builds_on_topics_of_its_path_by_name_and_never_in_a_loop() {
		let topic = |name: &str, after: Json| json!({ "name": name, "covers": "c", "after": after });
		let built = clean_path(
			&json!({ "goal": "probability", "topics": [
				topic("Counting", json!(["Counting", "Calculus"])),
				topic("Sets", json!([])),
				topic("Probability", json!([" counting ", "Sets", "sets"])),
				topic("Bayes", json!(["Probability", "Bayes"])),
				topic("Sets again", json!(["Bayes"])),
			] }),
			None,
			ids(),
		)
		.unwrap();
		let after: Vec<Json> = built.path["topics"].items().iter().map(|t| t.get("after").cloned().unwrap_or(Json::Null)).collect();
		assert_eq!(after, [Json::Null, Json::Null, json!(["pth_1", "pth_2"]), json!(["pth_3"]), json!(["pth_4"])], "itself, names off the path and repeats are dropped");
		let looped = clean_path(&json!({ "goal": "x", "topics": [topic("A", json!(["C"])), topic("B", json!(["A"])), topic("C", json!(["B"]))] }), None, ids()).unwrap();
		let after: Vec<Json> = looped.path["topics"].items().iter().map(|t| t.get("after").cloned().unwrap_or(Json::Null)).collect();
		assert_eq!(after, [json!(["pth_3"]), json!(["pth_1"]), Json::Null], "the link that closes the loop is dropped");
	}

	#[test]
	fn a_path_sent_again_without_after_keeps_its_links_and_an_empty_after_drops_them() {
		let topic = |name: &str, after: Json| json!({ "name": name, "covers": "c", "after": after });
		let first = clean_path(&json!({ "goal": "x", "topics": [topic("A", json!([])), topic("B", json!(["A"])), topic("C", json!(["A", "B"]))] }), None, ids()).unwrap();
		let grown = clean_path(
			&json!({ "goal": "x", "topics": [
				{ "name": "A", "covers": "c" },
				{ "name": "C", "covers": "c" },
				topic("B", json!([])),
				topic("D", json!(["C"])),
			] }),
			Some(&first.path),
			ids(),
		)
		.unwrap();
		let after: Vec<Json> = grown.path["topics"].items().iter().map(|t| t.get("after").cloned().unwrap_or(Json::Null)).collect();
		assert_eq!(after, [Json::Null, json!(["pth_1", "pth_2"]), Json::Null, json!(["pth_3"])], "C keeps its links by name, B's are dropped, D is new");
	}

	#[test]
	fn a_path_sent_again_without_a_material_keeps_the_topics_own() {
		let first = clean_path(&json!({ "goal": "x", "topics": [{ "name": "A", "covers": "c", "material": "procedure" }, { "name": "B", "covers": "c", "material": "term" }] }), None, ids()).unwrap();
		let grown = clean_path(&json!({ "goal": "x", "topics": [{ "name": "a", "covers": "c" }, { "name": "B", "covers": "c", "material": "proof" }, { "name": "C", "covers": "c" }] }), Some(&first.path), ids()).unwrap();
		let kinds: Vec<Json> = grown.path["topics"].items().iter().map(|t| t.get("material").cloned().unwrap_or(Json::Null)).collect();
		assert_eq!(kinds, [json!("procedure"), json!("proof"), Json::Null]);
	}

	#[test]
	fn a_saved_path_keeps_what_its_topics_build_on_when_it_is_on_the_path() {
		let saved = json!({ "goal": "x", "topics": [
			{ "id": "a", "name": "A", "covers": "c", "after": ["b", "gone", 3] },
			{ "id": "b", "name": "B", "covers": "c", "after": ["a"] },
			{ "id": "c", "name": "C", "covers": "c" },
		] });
		let read = read_path(&saved).unwrap();
		assert_eq!(read["topics"][0]["after"], json!(["b"]));
		assert_eq!(read["topics"][1].get("after"), None, "a loop read from the file is cut");
		assert_eq!(read["topics"][2].get("after"), None, "an older path without after reads as before");
	}

	#[test]
	fn the_lesson_note_names_the_place_and_what_it_covers() {
		assert_eq!(path_lesson_note("backend developer", 4, 28, "Methods, status codes, headers."), "[Path] Topic 4 of 28 on their path to backend developer. It covers: Methods, status codes, headers.");
	}
}
