//! Where the learner stands on a space's path. A path topic's id is the plan node of its Study
//! sessions, so each answer given there counts for it at once, before any fact is read. Study
//! moves on by the deadline rule: the first topic that is not strong and was not studied today.

use std::collections::{HashMap, HashSet};

use gs_json::{Json, Obj};

use super::answers::{HINTED_WEIGHT, Tally};
use super::memory::{mastery_status, recency_rate, topic_memory};
use super::progress::status_color;
use super::study::study_tier;

/// `{goal, topics: [{id, name, covers, answered, right[, hinted], wrong, dontKnow, rate, status,
/// color}], nextId}` for a saved path, over every graded answer of the space and the plan nodes
/// of today's Study sessions.
pub(crate) fn path_progress(path: &Json, answers: &[&Json], studied_today: &HashSet<String>, today: &str) -> Json {
	let mut by_node: HashMap<&str, Vec<&Json>> = HashMap::new();
	for a in answers {
		if let Some(node) = a["nodeId"].as_str() {
			by_node.entry(node).or_default().push(a);
		}
	}
	let topics: Vec<Json> = path["topics"]
		.items()
		.iter()
		.map(|t| {
			let list = by_node.get(t["id"].str_or_empty()).map_or(&[][..], Vec::as_slice);
			let mut tally = Tally::of(list.iter().copied());
			tally.rate = recency_rate(list, HINTED_WEIGHT);
			let ret = topic_memory(list, today).map(|(_, r)| r);
			let status = mastery_status(tally.rate, tally.answered, ret);
			let mut o = Obj::new();
			for key in ["id", "name", "covers"] {
				o.insert(key, t[key].clone());
			}
			tally.insert_into(&mut o);
			o.insert("status", status.as_str());
			o.insert("color", status_color(tally.rate, status));
			Json::Obj(o)
		})
		.collect();
	let next = topics.iter().min_by_key(|t| study_tier(t["status"].str_or_empty(), t["id"].str_or_empty(), studied_today)).map(|t| t["id"].clone());
	let mut out = Obj::new();
	out.insert("goal", path["goal"].clone());
	out.insert("topics", topics);
	out.insert("nextId", next.unwrap_or(Json::Null));
	Json::Obj(out)
}

#[cfg(test)]
mod tests {
	use gs_json::{json, stringify};

	use super::*;

	fn path() -> Json {
		json!({ "goal": "backend developer", "topics": [
			{ "id": "pth_git", "name": "Git", "covers": "Commits." },
			{ "id": "pth_http", "name": "HTTP", "covers": "Methods." },
			{ "id": "pth_sql", "name": "SQL", "covers": "Joins." },
		] })
	}

	fn answer(node: &str, outcome: &str) -> Json {
		json!({ "nodeId": node, "outcome": outcome })
	}

	fn next(answers: &[Json], today: &[&str]) -> Json {
		let today_set: HashSet<String> = today.iter().map(|s| (*s).to_owned()).collect();
		path_progress(&path(), &answers.iter().collect::<Vec<_>>(), &today_set, "2026-11-16")["nextId"].clone()
	}

	#[test]
	fn each_topic_counts_the_answers_on_its_node_with_min_evidence_floor() {
		let answers = [
			answer("pth_git", "right"),
			answer("pth_http", "wrong"),
			answer("pth_http", "right"),
			answer("tpc_other", "wrong"),
		];
		let got = path_progress(&path(), &answers.iter().collect::<Vec<_>>(), &HashSet::new(), "2026-11-16");
		assert_eq!(
			stringify(&got["topics"][0]),
			r#"{"id":"pth_git","name":"Git","covers":"Commits.","answered":1,"right":1,"wrong":0,"dontKnow":0,"rate":1,"status":"shaky","color":"var(--lh-ramp-4)"}"#,
			"one right answer alone stays shaky until reinforced"
		);
		assert_eq!((got["topics"][1]["status"].clone(), got["topics"][2]["status"].clone()), (json!("weak"), json!("untested")));
		let two_rights = [answer("pth_git", "right"), answer("pth_git", "right")];
		let got2 = path_progress(&path(), &two_rights.iter().collect::<Vec<_>>(), &HashSet::new(), "2026-11-16");
		assert_eq!(got2["topics"][0]["status"], json!("strong"), "two right answers reach strong");
		assert_eq!(got["goal"], json!("backend developer"));
	}

	#[test]
	fn study_moves_on_to_the_first_topic_not_strong_and_not_studied_today() {
		assert_eq!(next(&[], &[]), json!("pth_git"));
		assert_eq!(next(&[answer("pth_git", "right"), answer("pth_git", "right")], &[]), json!("pth_http"));
		assert_eq!(next(&[answer("pth_git", "right"), answer("pth_git", "right")], &["pth_http"]), json!("pth_sql"));
		assert_eq!(next(&[answer("pth_git", "right"), answer("pth_git", "right")], &["pth_http", "pth_sql"]), json!("pth_http"), "then the first studied today that is not strong");
		let all = [
			answer("pth_git", "right"), answer("pth_git", "right"),
			answer("pth_http", "right"), answer("pth_http", "right"),
			answer("pth_sql", "right"), answer("pth_sql", "right"),
		];
		assert_eq!(next(&all, &[]), json!("pth_git"), "with every topic strong, the first");
	}
}
