//! Where the learner stands on a space's path. A path topic's id is the plan node of its Study
//! sessions, so each answer given there counts for it at once, before any fact is read. Study
//! moves on by the deadline rule: the first topic that is not strong and was not studied today.

use std::collections::{HashMap, HashSet};

use gs_base::locale;
use gs_json::{Json, Obj};

use super::answers::{HINTED_WEIGHT, Tally};
use super::memory::{mastery_status, recency_rate, topic_memory};
use super::progress::status_color;
use super::study::{is_latest_wrong, study_tier};

/// Key used to deduplicate answers shared between a Path node and its matching Graph topic.
fn answer_identity(a: &Json) -> (&str, &str, &str) {
	(a["chatId"].str_or_empty(), a["toolCallId"].str_or_empty(), a["answeredAt"].str_or_empty())
}

/// The Graph topic of each path topic's name, by path topic id, as a progress payload's `path`
/// names them.
pub fn graph_topics_of(path: &Json) -> HashMap<&str, &str> {
	path["topics"].items().iter().filter_map(|t| Some((t["id"].as_str()?, t["graphTopicId"].as_str()?))).collect()
}

/// `ids` with the Graph topic of each path topic among them (`graph_topics` by path topic): a
/// path topic and the Graph topic of its name are one topic, whichever id a lesson's plan used.
pub fn with_graph_topics(ids: &HashSet<String>, graph_topics: &HashMap<&str, &str>) -> HashSet<String> {
	let graph = ids.iter().filter_map(|id| graph_topics.get(id.as_str())).map(|id| (*id).to_owned());
	ids.iter().cloned().chain(graph).collect()
}

/// `{goal, topics: [{id, name, covers[, material][, after][, graphTopicId], answered, right[,
/// hinted][, partial], wrong, dontKnow, rate, status[, latestWrong: true], color}], nextId}` for a
/// saved path, over every graded answer of the space (reconciled with the answers of the Graph topic of the same name,
/// `graph_topics` by path topic, without double-counting) and `studied_today` (the plan nodes of
/// the Study sessions created today and the topics finished today).
pub(crate) fn path_progress(path: &Json, answers: &[&Json], graph_topics: &HashMap<&str, &str>, graph_answers: &HashMap<&str, Vec<&Json>>, studied_today: &HashSet<String>, today: &str) -> Json {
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
			let id = t["id"].str_or_empty();
			let direct = by_node.get(id).map_or(&[][..], Vec::as_slice);
			let graph_topic = graph_topics.get(id).copied();
			let extra = graph_topic.and_then(|topic| graph_answers.get(topic)).map_or(&[][..], Vec::as_slice);
			let combined: Vec<&Json> = if extra.is_empty() {
				direct.to_vec()
			} else {
				let mut merged = direct.to_vec();
				let mut seen: HashSet<(&str, &str, &str)> = direct
					.iter()
					.filter(|a| !a["chatId"].str_or_empty().is_empty() || !a["toolCallId"].str_or_empty().is_empty())
					.map(|a| answer_identity(a))
					.collect();
				for a in extra {
					let key = answer_identity(a);
					if (key.0.is_empty() && key.1.is_empty()) || seen.insert(key) {
						merged.push(a);
					}
				}
				merged.sort_by(|a, b| locale::compare(a["answeredAt"].str_or_empty(), b["answeredAt"].str_or_empty()));
				merged
			};
			let list = combined.as_slice();
			let mut tally = Tally::of(list.iter().copied());
			tally.rate = recency_rate(list, HINTED_WEIGHT);
			let ret = topic_memory(list, today).map(|(_, r)| r);
			let status = mastery_status(tally.rate, tally.answered, ret);
			let mut o = Obj::new();
			for key in ["id", "name", "covers"] {
				o.insert(key, t[key].clone());
			}
			o.insert_present("material", t.get("material"));
			o.insert_present("after", t.get("after"));
			if let Some(topic) = graph_topic {
				o.insert("graphTopicId", topic);
			}
			tally.insert_into(&mut o);
			o.insert("status", status.as_str());
			if is_latest_wrong(status.as_str(), list.last().and_then(|a| a["outcome"].as_str())) {
				o.insert("latestWrong", true);
			}
			o.insert("color", status_color(tally.rate, status));
			Json::Obj(o)
		})
		.collect();
	// A lesson on the Graph topic of its name studied the path topic too.
	let studied_as = |t: &Json| t["graphTopicId"].as_str().filter(|id| studied_today.contains(*id)).unwrap_or(t["id"].str_or_empty()).to_owned();
	let next = topics.iter().min_by_key(|t| study_tier(t["status"].str_or_empty(), &studied_as(t), studied_today)).map(|t| t["id"].clone());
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
		path_progress(&path(), &answers.iter().collect::<Vec<_>>(), &HashMap::new(), &HashMap::new(), &today_set, "2026-11-16")["nextId"].clone()
	}

	#[test]
	fn each_topic_counts_the_answers_on_its_node_with_min_evidence_floor() {
		let answers = [
			answer("pth_git", "right"),
			answer("pth_http", "wrong"),
			answer("pth_http", "right"),
			answer("tpc_other", "wrong"),
		];
		let got = path_progress(&path(), &answers.iter().collect::<Vec<_>>(), &HashMap::new(), &HashMap::new(), &HashSet::new(), "2026-11-16");
		assert_eq!(
			stringify(&got["topics"][0]),
			r#"{"id":"pth_git","name":"Git","covers":"Commits.","answered":1,"right":1,"wrong":0,"dontKnow":0,"rate":1,"status":"shaky","color":"var(--lh-ramp-4)"}"#,
			"one right answer alone stays shaky until reinforced"
		);
		assert_eq!((got["topics"][1]["status"].clone(), got["topics"][2]["status"].clone()), (json!("weak"), json!("untested")));
		let two_rights = [answer("pth_git", "right"), answer("pth_git", "right")];
		let got2 = path_progress(&path(), &two_rights.iter().collect::<Vec<_>>(), &HashMap::new(), &HashMap::new(), &HashSet::new(), "2026-11-16");
		assert_eq!(got2["topics"][0]["status"], json!("strong"), "two right answers reach strong");
		assert_eq!(got["goal"], json!("backend developer"));
	}

	#[test]
	fn a_weak_topic_is_latest_wrong_only_while_its_newest_answer_is() {
		let latest_wrong = |outcomes: &[&str]| {
			let answers: Vec<Json> = outcomes.iter().map(|o| answer("pth_git", o)).collect();
			let got = path_progress(&path(), &answers.iter().collect::<Vec<_>>(), &HashMap::new(), &HashMap::new(), &HashSet::new(), "2026-11-16");
			(got["topics"][0]["status"].clone(), got["topics"][0].get("latestWrong").cloned())
		};
		assert_eq!(latest_wrong(&["right", "wrong"]), (json!("weak"), Some(json!(true))));
		assert_eq!(latest_wrong(&["wrong", "wrong", "right"]), (json!("weak"), None));
		assert_eq!(latest_wrong(&[]), (json!("untested"), None));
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

	#[test]
	fn a_topic_names_what_it_builds_on_and_the_graph_topic_of_its_name() {
		let path = json!({ "goal": "x", "topics": [{ "id": "pth_a", "name": "A", "covers": "c" }, { "id": "pth_b", "name": "B", "covers": "c", "after": ["pth_a"] }] });
		let graph_right = answer("tpc_b", "right");
		let graph_answers = HashMap::from([("tpc_b", vec![&graph_right])]);
		let got = path_progress(&path, &[], &HashMap::from([("pth_b", "tpc_b")]), &graph_answers, &HashSet::new(), "2026-11-16");
		assert_eq!((got["topics"][0].get("after"), got["topics"][0].get("graphTopicId")), (None, None));
		assert_eq!((&got["topics"][1]["after"], &got["topics"][1]["graphTopicId"]), (&json!(["pth_a"]), &json!("tpc_b")));
		assert_eq!(got["topics"][1]["answered"], json!(1), "the graph topic's answers count for it");
	}
}
