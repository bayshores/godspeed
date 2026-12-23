//! One session over the picked topics (study.ts). At the start the picked facts become the
//! session's topics, in the order the space covered them, each with its material (from the topic
//! grouper) and where the learner stands on it; the study prompt's move table picks each topic's
//! move from that pair. A session with no space topics gets the no-topics note instead, and the
//! agent writes its plan.
//!
//! A study topic is `{ id, name[, material], status[, latestWrong: true],
//! factIds }`: the plan node id (the space topic's id, or `FREE_TOPIC_ID` for a mock question
//! with no topic), its name, its material, its status from the learner's track record, whether it
//! is weak with a wrong newest answer, and the picked facts in it.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use gs_base::{locale, time};
use gs_json::{Json, Obj, json};

use super::fact_progress::topic_facts;
use super::progress::days_between;
use super::deadline_plan::plan_days;
use crate::spaces::file_series::date_in_name;
use crate::spaces::today_note::local_day;
use crate::session::plan_tree::create_tree;

/// The plan node of a mock question gone over with no topic of its own.
pub const FREE_TOPIC_ID: &str = "topic";

/// A session holds at most this many facts.
pub const MAX_STUDY_FACTS: usize = 64;

/// A typed goal's fact search reads this many hits for its nearest topics.
pub const NEAREST_FACTS: usize = 8;

/// The no-topics note names at most this many nearest topics.
const NEAREST_TOPICS: usize = 3;

/// A weak topic whose newest answer was not right or solved with hints: taught first again (the
/// status is a lifetime rate, so a topic can stay weak after the learner has caught up).
pub fn is_latest_wrong(status: &str, latest: Option<&str>) -> bool {
	status == "weak" && !matches!(latest, Some("right" | "hinted"))
}

/// Whether a progress topic's newest answer was wrong on a topic still weak (see `is_latest_wrong`).
pub(crate) fn is_topic_latest_wrong(t: &Json) -> bool {
	is_latest_wrong(t["status"].str_or_empty(), t["answers"].items().last().and_then(|a| a["outcome"].as_str()))
}

/// A progress topic (`{ id, name[, material], status, answers }`) as a study topic over `fact_ids`.
fn study_topic(t: &Json, fact_ids: Vec<Json>) -> Json {
	let mut o = Obj::new();
	o.insert("id", t["id"].clone());
	o.insert("name", t["name"].clone());
	if let Some(material) = t["material"].as_str().filter(|m| !m.is_empty()) {
		o.insert("material", material);
	}
	o.insert("status", t["status"].clone());
	if is_topic_latest_wrong(t) {
		o.insert("latestWrong", true);
	}
	o.insert("factIds", fact_ids);
	Json::Obj(o)
}

/// Each fact's place in the space's order: the files sorted the way the deadline page lists
/// space days (dated files by date, then undated ones by name), and a fact sits where the file it
/// came from sits. Facts born in a lesson have no place.
pub fn fact_space_order(facts: &[Json], files: &[Json]) -> HashMap<String, usize> {
	let dated: Vec<(&Json, Option<String>)> = files.iter().map(|f| (f, date_in_name(f["name"].str_or_empty()))).collect();
	let mut with_date: Vec<&(&Json, Option<String>)> = dated.iter().filter(|d| d.1.is_some()).collect();
	with_date.sort_by(|a, b| locale::compare(a.1.as_deref().unwrap_or(""), b.1.as_deref().unwrap_or("")));
	let mut without: Vec<&(&Json, Option<String>)> = dated.iter().filter(|d| d.1.is_none()).collect();
	without.sort_by(|a, b| locale::compare_numeric(a.0["name"].str_or_empty(), b.0["name"].str_or_empty()));
	let mut rank_of: HashMap<&str, usize> = HashMap::new();
	for (i, d) in with_date.into_iter().chain(without).enumerate() {
		if let Some(source) = d.0["sourceId"].as_str() {
			rank_of.insert(source, i);
		}
	}
	let mut out = HashMap::new();
	for fact in facts {
		if let (Some(id), Some(rank)) = (fact["id"].as_str(), fact["born"].as_str().and_then(|b| rank_of.get(b))) {
			out.insert(id.to_owned(), *rank);
		}
	}
	out
}

fn fact_ids(topic: &Json) -> Vec<&str> {
	topic["factIds"].items().iter().filter_map(Json::as_str).collect()
}

/// Topics sorted by their earliest fact's place in the space; facts from no space file go last
/// and ties keep their order.
fn in_space_order(topics: Vec<Json>, space_order: &HashMap<String, usize>) -> Vec<Json> {
	let rank = |t: &Json| fact_ids(t).iter().map(|id| space_order.get(*id).map_or(f64::INFINITY, |&r| r as f64)).fold(f64::INFINITY, f64::min);
	let mut ranked: Vec<(f64, Json)> = topics.into_iter().map(|t| (rank(&t), t)).collect();
	ranked.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal));
	ranked.into_iter().map(|(_, t)| t).collect()
}

/// The session's topics: the picked facts grouped by their space topic, in space order (a topic
/// sits at its earliest fact; facts from no space file go last; ties keep the order the facts were
/// picked in). Empty when no picked fact is in a topic: the "Ungrouped" bucket is none.
///
/// `topics` are progress topics: `{ id, name, members[, material], status, answers }`.
pub fn study_topics(picked: &[String], topics: &[Json], space_order: &HashMap<String, usize>) -> Vec<Json> {
	let mut topic_of: HashMap<&str, &Json> = HashMap::new();
	for t in topics.iter().filter(|t| !t["ungrouped"].truthy()) {
		for id in t["members"].items().iter().filter_map(Json::as_str) {
			topic_of.insert(id, t);
		}
	}
	let mut groups: Vec<Json> = Vec::new();
	let mut group_at: HashMap<&str, usize> = HashMap::new();
	for id in picked {
		let Some(topic) = topic_of.get(id.as_str()) else { continue };
		let topic_id = topic["id"].str_or_empty();
		match group_at.get(topic_id) {
			None => {
				group_at.insert(topic_id, groups.len());
				groups.push(study_topic(topic, vec![Json::from(id.as_str())]));
			}
			Some(&i) => {
				if !fact_ids(&groups[i]).contains(&id.as_str())
					&& let Some(list) = groups[i].get_mut("factIds").and_then(Json::as_arr_mut)
				{
					list.push(Json::from(id.as_str()));
				}
			}
		}
	}
	in_space_order(groups, space_order)
}

/// The space topics nearest a typed goal: the topics of its fact search's `hits`, best hit first.
/// The "Ungrouped" bucket is no topic.
pub fn nearest_topics(hits: &[String], topics: &[Json]) -> Vec<Json> {
	let mut near: Vec<Json> = Vec::new();
	for hit in hits {
		let Some(topic) = topics.iter().find(|t| !t["ungrouped"].truthy() && t["members"].items().iter().any(|m| m.as_str() == Some(hit.as_str()))) else { continue };
		if near.iter().all(|n| n["id"] != topic["id"]) {
			let mut shown = study_topic(topic, Vec::new());
			// The answers its status is computed from, so a status on one answer reads as that.
			if let Some(o) = shown.as_obj_mut() {
				o.insert("answered", topic["answers"].items().len());
			}
			near.push(shown);
		}
		if near.len() == NEAREST_TOPICS {
			break;
		}
	}
	near
}

/// Where a topic stands on a Study click that moves on, lowest first: not strong and not studied
/// today, then not strong but studied today, then strong.
pub(crate) fn study_tier(status: &str, id: &str, studied_today: &HashSet<String>) -> u8 {
	if status == "strong" {
		2
	} else if studied_today.contains(id) {
		1
	} else {
		0
	}
}

/// A session on space topics (a Study start on topics or on a deadline): each topic with its
/// facts, the ones to fix first. Whole topics fill the session until the next one would pass
/// `MAX_STUDY_FACTS` facts (always at least one; one bigger than that keeps its first
/// `MAX_STUDY_FACTS` facts), and the kept ones are listed in space order.
///
/// A deadline start passes `studied_today` (the plan nodes of the Study sessions created today
/// and the topics finished today), so each Study click moves on: first the topics that are not
/// strong and were not studied today, then not strong but studied today, then strong, each group
/// in space order.
/// `topics` are progress topics (as in `study_topics`); `facts` are the progress payload's facts.
pub fn topic_study(topic_ids: &[String], topics: &[Json], facts: &[Json], space_order: &HashMap<String, usize>, studied_today: Option<&HashSet<String>>) -> Vec<Json> {
	let mut by_id: HashMap<&str, &Json> = HashMap::new();
	for t in topics {
		by_id.insert(t["id"].str_or_empty(), t);
	}
	let mut seen: HashSet<&str> = HashSet::new();
	let mut found = Vec::new();
	for id in topic_ids {
		if !seen.insert(id.as_str()) {
			continue;
		}
		if let Some(t) = by_id.get(id.as_str()) {
			let ids: Vec<Json> = topic_facts(facts, t).iter().map(|f| f["id"].clone()).collect();
			found.push(study_topic(t, ids));
		}
	}
	let candidates = in_space_order(found, space_order);
	let tier = |t: &Json| studied_today.map_or(0, |today| study_tier(t["status"].str_or_empty(), t["id"].str_or_empty(), today));
	let mut order: Vec<usize> = (0..candidates.len()).collect();
	order.sort_by_key(|&i| tier(&candidates[i]));
	let mut kept = vec![false; candidates.len()];
	let mut count = 0;
	let mut kept_any = false;
	for i in order {
		let size = fact_ids(&candidates[i]).len();
		if kept_any && count + size > MAX_STUDY_FACTS {
			break;
		}
		kept[i] = true;
		kept_any = true;
		count += size;
	}
	candidates
		.into_iter()
		.zip(kept)
		.filter(|(_, keep)| *keep)
		.map(|(mut t, _)| {
			if let Some(list) = t.get_mut("factIds").and_then(Json::as_arr_mut) {
				list.truncate(MAX_STUDY_FACTS);
			}
			t
		})
		.collect()
}

/// A Study start's title on space topics, which a start on picked topics also sends as its first
/// message.
pub fn study_title(topics: &[Json]) -> String {
	let names: Vec<&str> = topics.iter().map(|t| t["name"].str_or_empty()).collect();
	format!("Study: {}", names.join(", "))
}

/// "procedure, weak (latest wrong)": what the study prompt's move table reads.
fn material_and_standing(t: &Json) -> String {
	let material = t["material"].as_str().filter(|m| !m.is_empty()).map_or_else(String::new, |m| format!("{m}, "));
	let latest = if t["latestWrong"].truthy() { " (latest wrong)" } else { "" };
	format!("{material}{}{latest}", t["status"].str_or_empty())
}

/// The study context's model-facing text: names, standings and fact ids only (the graph context
/// above it carries the statements).
pub fn study_context_text(topics: &[Json]) -> String {
	let mut lines = vec!["[Study plan] \u{2014} this session's topics, in the order the space covered them, each with its plan node, its material and where the learner stands from their track record:".to_owned()];
	for (i, t) in topics.iter().enumerate() {
		let ids = fact_ids(t);
		let facts = if ids.is_empty() { ", no facts picked".to_owned() } else { format!(", facts {}", ids.join(", ")) };
		lines.push(format!("{}. {} \u{2014} node {}, {}{facts}", i + 1, t["name"].str_or_empty(), t["id"].str_or_empty(), material_and_standing(t)));
	}
	lines.join("\n")
}

/// Leading text of `no_topics_text`, shared with `session::plan` so a topicless study-context card
/// is never mistaken for an app-born plan tree.
pub(crate) const NO_TOPICS_PREFIX: &str = "[Study plan] \u{2014} no space topics for this:";

/// Reconstructs the app-born plan tree from a `study_context_text` card so plan-boundary replay
/// still knows the original node list even after a later `plan_init` replaces `record["tree"]` or
/// when a fold only sees `messages`.
pub(crate) fn study_context_tree(content: &str) -> Option<Json> {
	if content.starts_with(NO_TOPICS_PREFIX) {
		return None;
	}
	let mut nodes = Vec::new();
	for line in content.lines().skip(1) {
		let Some((_, rest)) = line.split_once(". ") else { continue };
		let Some((title, tail)) = rest.rsplit_once(" \u{2014} node ") else { continue };
		let id = tail.split(',').next().unwrap_or_default().trim();
		if !id.is_empty() {
			nodes.push(json!({ "id": id, "title": title }));
		}
	}
	(!nodes.is_empty()).then(|| json!({ "nodes": nodes, "edges": [] }))
}

/// The study context of a session with no space topics: the agent writes the plan for `subject`.
/// `nearest` are the space topics its fact search found (see `nearest_topics`), listed with where
/// he stands on each.
pub fn no_topics_text(subject: &str, nearest: &[Json]) -> String {
	let mut text = format!(
		"{NO_TOPICS_PREFIX} {subject}. You write the plan. Write 1 to 2 opening sentences to the learner first before any tool call (emit zero narration about tool calls or plan creation: never say \"Setting up the plan map...\" or announce the plan). Then use `search_graph` if you have it and need what their files and lessons cover (a fact with `asked: never` is not held, so ask a question on it before building on it), and call `plan_init` silently in that same reply to start the first node. \
		Map from what they hold to their goal, max 8 nodes, `-->` = must come first. Every node untested, no material named. \
		Answers show map wrong, or they ask to change it: `plan_init` again, same slugs for nodes already worked on."
	);
	if !nearest.is_empty() {
		text.push_str("\nNearest space topics by search (drop any that don't fit), where they stand from their track record:");
		for t in nearest {
			let count = match t["answered"].as_i64().unwrap_or(0) {
				0 => String::new(),
				1 => ", 1 answer".to_owned(),
				n => format!(", {n} answers"),
			};
			text.push_str(&format!("\n- {}: {}{count}", t["name"].str_or_empty(), material_and_standing(t)));
		}
	}
	text
}

/// The plan the app writes for a study session: one node per topic, in space order (the step bar
/// keeps authored order when there are no edges).
pub fn study_plan_tree(topics: &[Json]) -> Result<Json, String> {
	let nodes: Vec<Json> = topics.iter().map(|t| json!({ "id": t["id"], "title": t["name"] })).collect();
	create_tree(&nodes, &[])
}

/// A strong topic with no question from earlier is checked again once its newest answer is this
/// many days old.
const RECHECK_DAYS: i64 = 7;

/// The topic ids a deadline's Study button studies: today's planned topics and the strong ones
/// not answered for `RECHECK_DAYS` days, or all its topics once every one is strong, the plan is
/// over, or today has nothing left. A topic in `reviewed` (it has a question from earlier it may still be asked) comes
/// back through review instead, so it is never rechecked here. `deadline` is a progress deadline (`date`, `topics` of
/// `{ id, name, rate, status }`); `topics` are the progress topics (`id`, `status`, `answers` oldest
/// first).
pub fn deadline_study_topic_ids(today: &str, deadline: &Json, topics: &[Json], reviewed: &HashSet<String>) -> Vec<String> {
	let deadline_topics = deadline["topics"].items();
	let id_of = |t: &Json| t["id"].str_or_empty().to_owned();
	let plan = plan_days(today, deadline["date"].str_or_empty(), deadline_topics);
	// Today is empty once every topic left was finished today: Study takes them all again.
	let Some(day) = plan.first().filter(|d| !d["topics"].items().is_empty()) else { return deadline_topics.iter().map(id_of).collect() };
	let in_deadline: HashSet<&str> = deadline_topics.iter().filter_map(|t| t["id"].as_str()).collect();
	let due_again = |t: &&Json| {
		let newest = t["answers"].items().last().and_then(|a| a["answeredAt"].as_str()).filter(|at| !at.is_empty());
		// An unreadable time is NaN days old in JS, which never reaches the limit.
		let old_enough = newest.and_then(time::parse_date).is_some_and(|ms| days_between(&local_day(ms), today) >= RECHECK_DAYS);
		t["id"].as_str().is_some_and(|id| in_deadline.contains(id) && !reviewed.contains(id)) && t["status"].as_str() == Some("strong") && old_enough
	};
	day["topics"].items().iter().chain(topics.iter().filter(due_again)).map(id_of).collect()
}

#[cfg(test)]
mod tests {
	use gs_json::stringify;

	use super::*;

	fn topic(id: &str, status: &str, members: &[&str]) -> Json {
		json!({ "id": id, "name": id.to_uppercase(), "members": members, "status": status, "answers": [] })
	}

	fn ids(topics: &[Json]) -> Vec<String> {
		topics.iter().map(|t| t["id"].as_str().unwrap().to_owned()).collect()
	}

	#[test]
	fn latest_wrong_is_weak_without_a_right_newest_answer() {
		assert!(is_latest_wrong("weak", Some("wrong")));
		assert!(is_latest_wrong("weak", Some("dontKnow")));
		assert!(is_latest_wrong("weak", None));
		assert!(!is_latest_wrong("weak", Some("right")));
		assert!(!is_latest_wrong("shaky", Some("wrong")));
	}

	#[test]
	fn picked_facts_group_by_topic_in_space_order() {
		let mut weak = topic("t1", "weak", &["a", "b"]);
		weak.as_obj_mut().unwrap().insert("material", "procedure");
		weak.as_obj_mut().unwrap().insert("answers", json!([{ "outcome": "right" }, { "outcome": "wrong" }]));
		let topics = [weak, topic("t2", "strong", &["c"]), topic("t3", "untested", &["d"])];
		let order: HashMap<String, usize> = [("c", 0), ("a", 1)].map(|(k, v)| (k.to_owned(), v)).into();
		let picked = ["a", "b", "a", "c", "d", "zzz"].map(String::from);
		let got = study_topics(&picked, &topics, &order);
		assert_eq!(ids(&got), ["t2", "t1", "t3"]);
		assert_eq!(stringify(&got[1]), r#"{"id":"t1","name":"T1","material":"procedure","status":"weak","latestWrong":true,"factIds":["a","b"]}"#);
		assert_eq!(stringify(&got[0]), r#"{"id":"t2","name":"T2","status":"strong","factIds":["c"]}"#);
		assert!(study_topics(&["nope".to_owned()], &topics, &order).is_empty());

		let mut loose = topic("ungrouped", "untested", &["z"]);
		loose.as_obj_mut().unwrap().insert("ungrouped", true);
		let topics = [loose, topic("t2", "strong", &["c"])];
		assert!(study_topics(&["z".to_owned()], &topics, &order).is_empty(), "a fact in no topic yet");
		assert_eq!(ids(&study_topics(&["z", "c"].map(String::from), &topics, &order)), ["t2"]);
	}

	#[test]
	fn the_text_lists_each_topic_with_its_material_and_standing() {
		let got = [
			json!({ "id": "t1", "name": "Sums", "material": "procedure", "status": "weak", "latestWrong": true, "factIds": ["a", "b"] }),
			json!({ "id": "topic", "name": "Free", "status": "weak", "factIds": [] }),
		];
		assert_eq!(study_title(&got), "Study: Sums, Free");
		assert_eq!(
			study_context_text(&got),
			"[Study plan] \u{2014} this session's topics, in the order the space covered them, each with its plan node, its material and where the learner stands from their track record:\n1. Sums \u{2014} node t1, procedure, weak (latest wrong), facts a, b\n2. Free \u{2014} node topic, weak, no facts picked"
		);
		assert_eq!(
			study_context_tree(&study_context_text(&got)),
			Some(json!({ "nodes": [{ "id": "t1", "title": "Sums" }, { "id": "topic", "title": "Free" }], "edges": [] }))
		);
		assert_eq!(study_context_tree(&no_topics_text("Sums", &[])), None);
	}

	#[test]
	fn with_no_topics_the_agent_writes_the_plan() {
		let text = no_topics_text("Bayes' rule", &[]);
		assert!(text.starts_with("[Study plan] \u{2014} no space topics for this: Bayes' rule. You write the plan."), "{text}");
		assert!(
			text.contains("Write 1 to 2 opening sentences to the learner first before any tool call")
				&& text.contains("emit zero narration about tool calls or plan creation")
				&& text.contains("a fact with `asked: never` is not held, so ask a question on it before building on it")
				&& text.contains("call `plan_init` silently in that same reply to start the first node")
				&& !text.contains("before writing any prose")
				&& text.contains("max 8 nodes")
				&& text.ends_with("same slugs for nodes already worked on."),
			"{text}"
		);
	}

	#[test]
	fn a_typed_goal_gets_the_topics_of_its_best_hits_with_his_standing() {
		let mut shell = topic("t2", "weak", &["c"]);
		shell.as_obj_mut().unwrap().insert("material", "procedure");
		shell.as_obj_mut().unwrap().insert("answers", json!([{ "outcome": "wrong" }]));
		let mut rest = topic("ungrouped", "untested", &["z"]);
		rest.as_obj_mut().unwrap().insert("ungrouped", true);
		let mut strong = topic("t3", "strong", &["d"]);
		strong.as_obj_mut().unwrap().insert("answers", json!([{ "outcome": "right" }, { "outcome": "right" }]));
		let topics = [topic("t1", "untested", &["a", "b"]), shell, strong, topic("t4", "shaky", &["e"]), rest];
		let hits = ["z", "c", "a", "b", "nope", "d", "e"].map(String::from);
		let near = nearest_topics(&hits, &topics);
		assert_eq!(ids(&near), ["t2", "t1", "t3"], "best hit first, a topic once, Ungrouped never, three at most");
		let text = no_topics_text("Forks", &near);
		assert!(
			text.ends_with("same slugs for nodes already worked on.\nNearest space topics by search (drop any that don't fit), where they stand from their track record:\n- T2: procedure, weak (latest wrong), 1 answer\n- T1: untested\n- T3: strong, 2 answers"),
			"{text}"
		);
		assert!(nearest_topics(&["nope".to_owned()], &topics).is_empty());
	}

	#[test]
	fn sessions_stop_before_passing_the_fact_cap() {
		let many: Vec<String> = (0..40).map(|i| format!("f{i}")).collect();
		let more: Vec<String> = (0..40).map(|i| format!("g{i}")).collect();
		let topics = [json!({ "id": "t1", "name": "A", "members": many, "status": "weak", "answers": [] }), json!({ "id": "t2", "name": "B", "members": more, "status": "weak", "answers": [] })];
		let facts: Vec<Json> = many.iter().chain(&more).map(|id| json!({ "id": id, "name": id, "answers": [] })).collect();
		let picked = ["t1", "t2"].map(String::from);
		let got = topic_study(&picked, &topics, &facts, &HashMap::new(), None);
		assert_eq!(ids(&got), ["t1"]);
		let today: HashSet<String> = ["t1".to_owned()].into();
		let got = topic_study(&picked, &topics, &facts, &HashMap::new(), Some(&today));
		assert_eq!(ids(&got), ["t2"]);
	}

	#[test]
	fn strong_topics_come_last_on_a_deadline_start() {
		let topics = [topic("t1", "strong", &["a"]), topic("t2", "shaky", &["b"])];
		let facts = [json!({ "id": "a", "topicId": "t1" }), json!({ "id": "b", "topicId": "t2" })];
		let picked = ["t1", "t2"].map(String::from);
		let caps: Vec<Json> = (0..64).map(|i| json!({ "id": format!("b{i}"), "topicId": "t2" })).collect();
		let big = [topic("t1", "strong", &["a"]), json!({ "id": "t2", "name": "T2", "members": caps.iter().map(|f| f["id"].clone()).collect::<Vec<_>>(), "status": "shaky", "answers": [] })];
		let all: Vec<Json> = facts.iter().cloned().chain(caps).collect();
		assert_eq!(ids(&topic_study(&picked, &topics, &facts, &HashMap::new(), Some(&HashSet::new()))), ["t1", "t2"]);
		assert_eq!(ids(&topic_study(&picked, &big, &all, &HashMap::new(), Some(&HashSet::new()))), ["t2"]);
	}

	#[test]
	fn a_deadline_studies_todays_topics_or_all_of_them() {
		let deadline = json!({ "date": "2026-11-12", "topics": [{ "id": "a", "name": "A", "rate": 0.1 }, { "id": "b", "name": "B", "rate": 0.2 }] });
		assert_eq!(deadline_study_topic_ids("2026-11-10", &deadline, &[], &HashSet::new()), ["a"]);
		let over = json!({ "date": "2026-11-01", "topics": deadline["topics"] });
		assert_eq!(deadline_study_topic_ids("2026-11-10", &over, &[], &HashSet::new()), ["a", "b"]);
	}

	#[test]
	fn a_deadline_rechecks_strong_topics_not_answered_for_a_week() {
		let deadline = json!({ "date": "2026-11-20", "topics": [{ "id": "a", "name": "A", "rate": 0.1 }, { "id": "s", "name": "S", "rate": 0.9 }, { "id": "r", "name": "R", "rate": 0.9 }] });
		let strong = |id: &str, at: &str| json!({ "id": id, "status": "strong", "answers": [{ "outcome": "right", "answeredAt": "2026-10-01T12:00:00.000Z" }, { "outcome": "right", "answeredAt": at }] });
		let topics = [
			strong("s", "2026-11-03T12:00:00.000Z"),
			strong("r", "2026-11-04T12:00:00.000Z"),
			strong("elsewhere", "2026-10-01T12:00:00.000Z"),
			json!({ "id": "n", "status": "strong", "answers": [] }),
			json!({ "id": "a", "status": "weak", "answers": [{ "outcome": "wrong", "answeredAt": "2026-10-01T12:00:00.000Z" }] }),
		];
		assert_eq!(deadline_study_topic_ids("2026-11-10", &deadline, &topics, &HashSet::new()), ["a", "s"]);
		assert_eq!(deadline_study_topic_ids("2026-11-11", &deadline, &topics, &HashSet::new()), ["a", "s", "r"]);
		let reviewed: HashSet<String> = ["s".to_owned()].into();
		assert_eq!(deadline_study_topic_ids("2026-11-11", &deadline, &topics, &reviewed), ["a", "r"], "a topic with a question from earlier comes back through review");
	}
}
