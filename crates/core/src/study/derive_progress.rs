//! Every number the Overview and the topic Graph show, derived from what the app records
//! (progress.ts: deriveProgress). Nothing here is saved.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use gs_base::locale;
use gs_json::{Json, Obj};

use super::answers::{HINTED_WEIGHT, Tally, answer_ref, facts_by_message, facts_for_answer, is_overconfident};
use super::calibration::calibration;
use super::continue_study::{continue_study_for, ended_today_for, insert_stopping_place, lesson_finished};
use super::fact_progress::{file_coverage, from_lesson, next_up_file, sources_of};
use super::homework::{latest_homework, problems_done};
use super::memory::{mastery_status, recency_rate, topic_memory};
use super::path_progress::{path_progress, with_graph_topics};
use super::progress::{days_between, status_color};
use super::topic_links::{TopicLink, topic_columns, topic_links};
use super::work_on_next::{TopicView, status_counts, work_on_next};
use crate::contracts::chat::ChatKind;
use crate::contracts::space::compare_deadlines;
use crate::graph::session_clusters::birth_session_of;
use crate::graph::topics::{MIN_FACTS_FOR_TOPICS, resolve_topics};
use crate::mocks::mock::takes_mocks;
use crate::records::newer_first;
use crate::spaces::problem_list::{ListOwner, lesson_list_owner};

/// Maps each Path topic id to the matching grouped Graph topic id by normalized name.
fn path_to_graph_map<'a>(path: &'a Json, resolved: &'a [Json]) -> HashMap<&'a str, &'a str> {
	let graph_id_by_name: HashMap<String, &str> = resolved
		.iter()
		.filter(|t| !t["ungrouped"].truthy())
		.filter_map(|t| Some((t["name"].as_str()?.trim().to_lowercase(), t["id"].as_str()?)))
		.collect();
	path["topics"]
		.items()
		.iter()
		.filter_map(|pt| {
			let pid = pt["id"].as_str()?;
			let gid = graph_id_by_name.get(&pt["name"].as_str()?.trim().to_lowercase())?;
			Some((pid, *gid))
		})
		.collect()
}

/// The progress payload of one space, built from `input`.
///
/// `input` is `{ spaceId, today, facts, chains, topics, files, deadlines, lessons[,
/// deadlineSessions, homeworkSessions, mockAnswers, finishedToday, grouping, path, studiedToday,
/// aboutDeadlines, openMockDeadlines] }`; `aboutDeadlines` are the ids of the deadlines whose "What
/// it's like" file reads as text, which a mock can be written from, `openMockDeadlines` the ids of
/// the deadlines with an unfinished mock, and each lesson carries its collected `answers` (and `deadlineId`, `pendingQuestion`,
/// `pendingProblem`, and its `plan` state when it has a plan), `mockAnswers` are graded mock
/// questions, which count for their facts but belong to no lesson, and `finishedToday` are the
/// topic ids with a
/// topic stop in a Study session today (a deadline topic among them carries `finishedToday: true`,
/// so its plan moves on). A space's `path` comes with `studiedToday`, the plan nodes of the
/// Study sessions created today and the topics finished today, and the payload then has `path` too.
pub fn derive_progress(input: &Json) -> Json {
	let facts = input["facts"].items();
	let fact_ids: Vec<String> = facts.iter().map(|f| f["id"].str_or_empty().to_owned()).collect();
	let snapshot = Some(&input["topics"]).filter(|t| !t.is_null());
	let resolved = resolve_topics(snapshot, &fact_ids);
	let mut topic_of_fact: HashMap<String, String> = HashMap::new();
	for t in &resolved {
		for id in t["members"].items().iter().filter_map(Json::as_str) {
			topic_of_fact.insert(id.to_owned(), t["id"].str_or_empty().to_owned());
		}
	}

	// Answers, per lesson and for the whole space. A repeated lesson id keeps its first place and
	// its last answers, like a Map.
	let lessons = input["lessons"].items();
	let mut titles: HashMap<&str, &Json> = HashMap::new();
	let mut lesson_at: HashMap<&str, usize> = HashMap::new();
	let mut by_lesson: Vec<&[Json]> = Vec::new();
	for l in lessons {
		let id = l["id"].str_or_empty();
		titles.insert(id, &l["title"]);
		match lesson_at.get(id) {
			Some(&i) => by_lesson[i] = l["answers"].items(),
			None => {
				lesson_at.insert(id, by_lesson.len());
				by_lesson.push(l["answers"].items());
			}
		}
	}
	let mut all_answers: Vec<&Json> = by_lesson.iter().flat_map(|a| a.iter()).chain(input["mockAnswers"].items()).collect();
	all_answers.sort_by(|a, b| locale::compare(a["answeredAt"].str_or_empty(), b["answeredAt"].str_or_empty()));

	// Answer to facts to topics. An answer whose facts are in no topic yet (a study answer before
	// its lesson's facts are extracted, or while they wait in Ungrouped) counts for its plan node
	// when that is a topic (or a Path topic matching a grouped Graph topic by name), once.
	let index = facts_by_message(facts);
	let topic_ids_known: HashSet<&str> = resolved.iter().filter(|t| !t["ungrouped"].truthy()).filter_map(|t| t["id"].as_str()).collect();
	let path_to_graph = path_to_graph_map(&input["path"], &resolved);
	let mut fact_answers: HashMap<String, Vec<&Json>> = HashMap::new();
	let mut topic_answers: HashMap<&str, Vec<&Json>> = HashMap::new();
	for answer in &all_answers {
		let mut topics_hit: Vec<&str> = Vec::new();
		for id in facts_for_answer(answer, &index) {
			if let Some(topic) = topic_of_fact.get(&id)
				&& !topics_hit.contains(&topic.as_str())
			{
				topics_hit.push(topic);
			}
			fact_answers.entry(id).or_default().push(answer);
		}
		if !topics_hit.iter().any(|t| topic_ids_known.contains(t))
			&& let Some(node) = answer["nodeId"].as_str()
		{
			if topic_ids_known.contains(node) {
				topics_hit = vec![node];
			} else if let Some(&graph_id) = path_to_graph.get(node) {
				topics_hit = vec![graph_id];
			}
		}
		for topic in topics_hit {
			topic_answers.entry(topic).or_default().push(answer);
		}
	}

	let today = input["today"].str_or_empty();
	let links = topic_links(input["chains"].items(), &topic_of_fact);
	let topic_ids: Vec<String> = resolved.iter().map(|t| t["id"].str_or_empty().to_owned()).collect();
	let columns = topic_columns(&topic_ids, &links);
	let topics = topic_rows(&resolved, &topic_ids, &topic_answers, &columns, today);

	let fact_rows = fact_rows(facts, &topic_of_fact, &fact_answers);

	let files = file_coverage(input["files"].items(), facts);

	let lesson_rows = lesson_rows(input, &by_lesson, &lesson_at);
	let file_work = file_work(input, &lesson_rows);

	let grouped: Vec<(&Json, TopicView)> = topics.iter().filter(|t| !t["ungrouped"].truthy()).map(|t| (t, TopicView::of(t))).collect();
	let sessions = sessions_with_problems(input["deadlineSessions"].items(), &lesson_rows);
	let deadlines = deadline_rows(input, &sessions, &grouped, &links, &path_to_graph);

	let grouped_views: Vec<&TopicView> = grouped.iter().map(|(_, v)| v).collect();
	let mut overall = Obj::new();
	overall.insert("topicIds", grouped.iter().map(|(t, _)| t["id"].clone()).collect::<Json>());
	overall.insert("counts", status_counts(grouped_views.iter().map(|v| &v.status)));
	overall.insert("workOnNext", work_on_next(&grouped_views, &links));

	let mut out = Obj::new();
	out.insert("spaceId", input["spaceId"].clone());
	out.insert("today", input["today"].clone());
	out.insert("topicsAt", input["topics"]["at"].clone());
	out.insert("grouping", input["grouping"].as_bool() == Some(true));
	out.insert("minFactsForTopics", MIN_FACTS_FOR_TOPICS);
	out.insert("topics", topics);
	out.insert("topicLinks", links.iter().map(TopicLink::to_json).collect::<Json>());
	out.insert("facts", fact_rows);
	let next_up = next_up_file(&files).cloned();
	out.insert("files", files);
	out.insert("nextUp", next_up);
	out.insert("fileWork", file_work);
	out.insert("lessons", lesson_rows);
	out.insert("calibration", calibration(&all_answers, |id| titles.get(id).and_then(|t| t.as_str()).unwrap_or(id).to_owned()));
	out.insert("deadlines", deadlines);
	out.insert("overall", Json::Obj(overall));
	out.insert("totals", Tally::of(all_answers.iter().copied()).to_json());
	if input["path"].as_obj().is_some() {
		out.insert("path", path_progress(&input["path"], &all_answers, &path_to_graph, &topic_answers, &input["studiedToday"].strs().into_iter().map(str::to_owned).collect(), today));
	}
	Json::Obj(out)
}

/// One row per topic: its tally over the answers that hit it, recency-weighted mastery with
/// forgetting decay and minimum-evidence floor, and its column in the graph.
fn topic_rows(resolved: &[Json], topic_ids: &[String], topic_answers: &HashMap<&str, Vec<&Json>>, columns: &HashMap<String, i64>, today: &str) -> Vec<Json> {
	resolved
		.iter()
		.zip(topic_ids)
		.map(|(t, id)| {
			let answers = topic_answers.get(id.as_str()).map_or(&[][..], Vec::as_slice);
			let mut tally = Tally::of(answers.iter().copied());
			tally.rate = recency_rate(answers, HINTED_WEIGHT);
			let ret = topic_memory(answers, today).map(|(_, r)| r);
			let status = mastery_status(tally.rate, tally.answered, ret);
			let mut o = Obj::new();
			o.insert("id", t["id"].clone());
			o.insert("name", t["name"].clone());
			o.insert("members", t["members"].clone());
			if t["ungrouped"].truthy() {
				o.insert("ungrouped", true);
			}
			o.insert_present("material", t.get("material"));
			tally.insert_into(&mut o);
			o.insert("status", status.as_str());
			o.insert("color", status_color(tally.rate, status));
			o.insert("overconfident", is_overconfident(answers));
			o.insert("answers", answers.iter().map(|a| answer_ref(a)).collect::<Json>());
			o.insert("column", columns.get(id).copied().unwrap_or(0));
			Json::Obj(o)
		})
		.collect()
}

/// One row per fact: where it sits, where it was born, and the answers that touched it.
fn fact_rows(facts: &[Json], topic_of_fact: &HashMap<String, String>, fact_answers: &HashMap<String, Vec<&Json>>) -> Vec<Json> {
	facts
		.iter()
		.map(|f| {
			let id = f["id"].str_or_empty();
			let mut o = Obj::new();
			o.insert("id", f["id"].clone());
			o.insert("name", f["name"].clone());
			o.insert("statement", f["statement"].clone());
			if let Some(topic) = topic_of_fact.get(id) {
				o.insert("topicId", topic.as_str());
			}
			o.insert("born", birth_session_of(f));
			o.insert("inLessons", f["provenance"].items().iter().any(from_lesson));
			o.insert("answers", fact_answers.get(id).map_or(Json::Arr(vec![]), |a| a.iter().map(|x| answer_ref(x)).collect()));
			Json::Obj(o)
		})
		.collect()
}

/// The problem list a lesson works on (`lesson_list_owner`); empty for any other lesson.
fn lesson_problems<'a>(lesson: &Json, deadlines: &HashMap<&str, &'a Json>, files: &HashMap<&str, &'a Json>) -> &'a [Json] {
	let list = match lesson_list_owner(lesson) {
		Some(ListOwner::Deadline(id)) => deadlines.get(id),
		Some(ListOwner::File(id)) => files.get(id),
		None => None,
	};
	list.map_or(&[], |holder| holder["problems"].items())
}

/// One row per lesson, newest first, each tallied over its own answers, with where its plan
/// stands (`step`), how many of its problems are done (`problems`), whether it is `unfinished`
/// and then where it stopped (`stop`, `inTopic`), and the deadline it was started from.
fn lesson_rows(input: &Json, by_lesson: &[&[Json]], lesson_at: &HashMap<&str, usize>) -> Vec<Json> {
	let deadlines: HashMap<&str, &Json> = input["deadlines"].items().iter().map(|d| (d["id"].str_or_empty(), d)).collect();
	let files: HashMap<&str, &Json> = input["files"].items().iter().map(|f| (f["id"].str_or_empty(), f)).collect();
	let mut rows: Vec<Json> = input["lessons"]
		.items()
		.iter()
		.map(|l| {
			let answers = by_lesson[lesson_at[l["id"].str_or_empty()]];
			let tally = Tally::of(answers);
			let mut o = Obj::new();
			o.insert("chatId", l["id"].clone());
			o.insert("title", l["title"].clone());
			o.insert("kind", if l["kind"].is_null() { Json::from("teach") } else { l["kind"].clone() });
			o.insert("updatedAt", l["updatedAt"].clone());
			o.insert("answers", answers.iter().map(answer_ref).collect::<Json>());
			o.insert("right", tally.right);
			if tally.hinted > 0 {
				o.insert("hinted", tally.hinted);
			}
			o.insert("answered", tally.answered);
			o.insert("score", tally.rate);
			let plan = &l["plan"];
			if plan["total"].as_f64().is_some_and(|t| t > 0.0) {
				o.insert("step", gs_json::json!({ "done": plan["done"], "total": plan["total"] }));
			}
			let problems = problems_done(&Json::Arr(lesson_problems(l, &deadlines, &files).to_vec()));
			if is_unfinished(l, &tally, input, &deadlines, problems.as_ref()) {
				o.insert("unfinished", true);
				insert_stopping_place(&mut o, plan);
			}
			o.insert_present("problems", problems.as_ref());
			o.insert_present("deadlineId", l.get("deadlineId"));
			Json::Obj(o)
		})
		.collect();
	rows.sort_by(newer_first);
	rows
}

/// One row per file with a problem list, in space order: how many of its problems are done and
/// the lesson its blocks reopen, an unfinished one first, then the newest (`rows` are newest
/// first). A lesson is on the file that is its first, and a homework lesson
/// on its deadline's assignment sheet, where that sheet's Study goes.
fn file_work(input: &Json, rows: &[Json]) -> Vec<Json> {
	let first_file: HashMap<&str, &str> = input["lessons"].items().iter().filter_map(|l| Some((l["id"].as_str()?, l["fileIds"][0].as_str()?))).collect();
	let sheet_of: HashMap<&str, &str> = input["deadlines"].items().iter().filter_map(|d| Some((d["id"].as_str()?, d["assignmentFileId"].as_str()?))).collect();
	let file_of = |row: &Json| {
		let id = row["chatId"].str_or_empty();
		match row["kind"].as_str() {
			Some("homework") => row["deadlineId"].as_str().and_then(|d| sheet_of.get(d)).copied(),
			_ => first_file.get(id).copied(),
		}
	};
	input["files"]
		.items()
		.iter()
		.filter_map(|f| {
			let id = f["id"].as_str()?;
			let problems = problems_done(&f["problems"])?;
			let on_file: Vec<&Json> = rows.iter().filter(|r| file_of(r) == Some(id)).collect();
			let lesson = on_file.iter().find(|r| r["unfinished"].truthy()).or_else(|| on_file.first());
			let mut o = Obj::new();
			o.insert("fileId", id);
			o.insert("problems", problems);
			o.insert_present("lessonId", lesson.map(|r| &r["chatId"]));
			Some(Json::Obj(o))
		})
		.collect()
}

/// Whether a lesson is left to go back to. A homework lesson, only its deadline's latest, while
/// the deadline is not done and not every problem is (`problems`). A lesson on files with listed
/// problems while one is not done. Any other lesson with a plan until the plan is ended or
/// finished; a plain chat only while a non-ignorable question or a problem waits; other kinds with
/// no plan while something waits or nothing is answered yet.
fn is_unfinished(lesson: &Json, tally: &Tally, input: &Json, deadlines: &HashMap<&str, &Json>, problems: Option<&Json>) -> bool {
	if let Some(deadline_id) = lesson["deadlineId"].as_str()
		&& ChatKind::of(lesson) == ChatKind::Homework
	{
		// No problems posted yet is not every problem done.
		let open = deadlines.get(deadline_id).is_some_and(|d| !d["done"].truthy() && !lesson_finished(problems, &Json::Null));
		return open && latest_homework(deadline_id, input["homeworkSessions"].items()).as_deref() == lesson["id"].as_str();
	}
	match (lesson.get("plan"), problems) {
		(None, None) => lesson["pendingQuestion"].truthy() || lesson["pendingProblem"].truthy() || (ChatKind::of(lesson) != ChatKind::Chat && tally.answered == 0),
		(plan, _) => !lesson_finished(problems, plan.unwrap_or(&Json::Null)),
	}
}

/// The deadlines' Study sessions, each with the `problems` its lesson's row counts, if any.
fn sessions_with_problems(sessions: &[Json], lesson_rows: &[Json]) -> Vec<Json> {
	sessions
		.iter()
		.map(|session| {
			let row = lesson_rows.iter().find(|row| row["chatId"] == session["chatId"]);
			let mut with = session.as_obj().cloned().unwrap_or_default();
			with.insert_present("problems", row.and_then(|row| row.get("problems")));
			Json::Obj(with)
		})
		.collect()
}

/// The deadlines, soonest first: the topics each one's files teach, how ready they are, and what
/// to work on next. `fileFacts` counts a fact that several of its files teach once. The "Ungrouped"
/// bucket is never a recommendation. `path_to_graph` is the Graph topic of each path topic's name:
/// finishing the path topic finishes it.
fn deadline_rows(input: &Json, deadline_sessions: &[Json], grouped: &[(&Json, TopicView)], links: &[TopicLink], path_to_graph: &HashMap<&str, &str>) -> Vec<Json> {
	let facts = input["facts"].items();
	let taught_by: HashMap<&str, HashSet<&str>> = facts.iter().map(|f| (f["id"].str_or_empty(), sources_of(f))).collect();
	let input_files = input["files"].items();
	let source_of_file: HashMap<&str, &str> = input_files.iter().filter_map(|f| Some((f["id"].as_str()?, f["sourceId"].as_str()?))).collect();
	let name_of_file: HashMap<&str, &Json> = input_files.iter().filter_map(|f| Some((f["id"].as_str()?, &f["name"]))).collect();
	let today = input["today"].str_or_empty();
	let homework_sessions = input["homeworkSessions"].items();
	let finished_today = with_graph_topics(&input["finishedToday"].strs().into_iter().map(str::to_owned).collect(), path_to_graph);
	let about: HashSet<&str> = input["aboutDeadlines"].items().iter().filter_map(Json::as_str).collect();
	let open_mocks: HashSet<&str> = input["openMockDeadlines"].items().iter().filter_map(Json::as_str).collect();

	let mut sorted_deadlines: Vec<&Json> = input["deadlines"].items().iter().collect();
	sorted_deadlines.sort_by(|a, b| compare_deadlines(a, b));
	sorted_deadlines
		.into_iter()
		.map(|d| {
			let file_ids: Vec<&Json> = d["fileIds"].items().iter().collect();
			let sources: HashSet<&str> = file_ids.iter().filter_map(|id| id.as_str().and_then(|id| source_of_file.get(id).copied())).filter(|s| !s.is_empty()).collect();
			let taught_here = |fact: &str| taught_by.get(fact).is_some_and(|by| !by.is_disjoint(&sources));
			let covered: Vec<&(&Json, TopicView)> = grouped.iter().filter(|(t, _)| t["members"].items().iter().filter_map(Json::as_str).any(taught_here)).collect();
			let views: Vec<&TopicView> = covered.iter().map(|(_, v)| v).collect();
			let mut weakest = covered.clone();
			weakest.sort_by(|(_, a), (_, b)| a.rate.unwrap_or(0.0).partial_cmp(&b.rate.unwrap_or(0.0)).unwrap_or(Ordering::Equal).then_with(|| locale::compare(&a.name, &b.name)));
			let deadline_id = d["id"].str_or_empty();
			let rates = views.iter().map(|t| t.rate.unwrap_or(0.0)).fold(0.0, |sum, r| sum + r);

			let mut o = Obj::new();
			o.insert("id", d["id"].clone());
			o.insert("kind", d["kind"].clone());
			o.insert("name", d["name"].clone());
			o.insert("date", d["date"].clone());
			o.insert_present("time", d.get("time"));
			o.insert("done", d["done"].clone());
			// A mock can be opened: its unfinished one goes on, or while the deadline is open a new
			// one is written from its topics' facts or what its about file says.
			let can_write = !d["done"].truthy() && (!views.is_empty() || about.contains(deadline_id));
			if takes_mocks(&d["kind"]) && (open_mocks.contains(deadline_id) || can_write) {
				o.insert("canTakeMock", true);
			}
			o.insert("daysUntil", days_between(today, d["date"].str_or_empty()));
			o.insert(
				"files",
				file_ids
					.iter()
					.map(|id| {
						let name = id.as_str().and_then(|i| name_of_file.get(i)).filter(|n| !n.is_null()).map_or_else(|| (*id).clone(), |n| (*n).clone());
						let mut f = Obj::new();
						f.insert("id", (*id).clone());
						f.insert("name", name);
						Json::Obj(f)
					})
					.collect::<Json>(),
			);
			o.insert("fileFacts", taught_by.keys().filter(|fact| taught_here(fact)).count());
			o.insert("topicIds", covered.iter().map(|(t, _)| t["id"].clone()).collect::<Json>());
			o.insert("counts", status_counts(views.iter().map(|v| &v.status)));
			o.insert("workOnNext", work_on_next(&views, links));
			o.insert("ready", (!views.is_empty()).then(|| rates / views.len() as f64));
			o.insert(
				"topics",
				weakest
					.iter()
					.map(|(topic, view)| deadline_topic(view, topic["members"].items(), taught_here, finished_today.contains(view.id.as_str())))
					.collect::<Json>(),
			);
			if let Some(next) = continue_study_for(deadline_id, deadline_sessions) {
				o.insert("continueStudy", next);
			}
			if ended_today_for(deadline_id, deadline_sessions, today) {
				o.insert("studyEndedToday", true);
			}
			if let Some(done) = problems_done(&d["problems"]) {
				o.insert("problems", done);
			}
			if let Some(chat) = latest_homework(deadline_id, homework_sessions) {
				o.insert("continueHomework", chat);
			}
			Json::Obj(o)
		})
		.collect()
}

/// `{id, name, rate, status[, finishedToday: true][, taughtFacts]}` for one topic of a deadline.
/// `taughtFacts` names the topic's facts that the deadline's files teach, in member order, and is
/// left out when they teach every one.
fn deadline_topic(view: &TopicView, members: &[Json], taught_here: impl Fn(&str) -> bool, finished_today: bool) -> Json {
	let mut o = Obj::new();
	o.insert("id", view.id.as_str());
	o.insert("name", view.name.as_str());
	o.insert("rate", view.rate);
	o.insert("status", view.status.as_str());
	if finished_today {
		o.insert("finishedToday", true);
	}
	let taught: Vec<Json> = members.iter().filter(|id| id.as_str().is_some_and(&taught_here)).cloned().collect();
	if taught.len() < members.len() {
		o.insert("taughtFacts", taught);
	}
	Json::Obj(o)
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::study::study::deadline_study_topic_ids;

	/// A space with one lesson per `lessons` entry and the given deadlines and sessions; its lesson
	/// rows by chat id.
	fn rows(lessons: Json, deadlines: Json, deadline_sessions: Json, homework_sessions: Json) -> HashMap<String, Json> {
		let input = json!({
			"spaceId": "spc_a", "today": "2026-11-16", "facts": [], "chains": [], "topics": null, "files": [],
			"deadlines": deadlines, "lessons": lessons, "deadlineSessions": deadline_sessions, "homeworkSessions": homework_sessions,
		});
		derive_progress(&input)["lessons"].items().iter().map(|r| (r["chatId"].str_or_empty().to_owned(), r.clone())).collect()
	}

	fn lesson(id: &str, kind: &str, extra: Json) -> Json {
		let mut l = json!({ "id": id, "title": id, "kind": kind, "updatedAt": "2026-11-16T10:00:00.000Z", "answers": [], "pendingQuestion": false, "pendingProblem": false });
		for (k, v) in extra.as_obj().unwrap().iter() {
			l.as_obj_mut().unwrap().insert(k.clone(), v.clone());
		}
		l
	}

	fn answered(chat: &str) -> Json {
		json!([{ "chatId": chat, "messageId": "m1", "contextMessageIds": [], "toolCallId": "q1", "tool": "quiz", "outcome": "right", "answeredAt": "2026-11-16T10:00:00.000Z" }])
	}

	#[test]
	fn a_lesson_with_a_plan_shows_its_step_and_is_unfinished_until_the_plan_is() {
		let stop = json!({ "at": "2026-11-16T10:00:00.000Z", "next": "Cross-validation" });
		let r = rows(
			json!([
				lesson("mid", "study", json!({ "plan": { "done": 1, "total": 3, "inTopic": "Regularization" } })),
				lesson("ended", "study", json!({ "plan": { "done": 2, "total": 3, "endedAt": "2026-11-16T11:00:00.000Z" } })),
				lesson("out", "teach", json!({ "plan": { "done": 2, "step": 3, "total": 3, "inTopic": "Model selection" } })),
				lesson("skipped", "study", json!({ "plan": { "done": 3, "step": 3, "total": 3, "stop": stop } })),
			]),
			json!([]), json!([]), json!([]),
		);
		assert_eq!((r["mid"]["step"].clone(), r["mid"]["unfinished"].clone()), (json!({ "done": 1, "total": 3 }), json!(true)), "mid-way");
		assert_eq!((r["ended"]["step"].clone(), r["ended"].get("unfinished")), (json!({ "done": 2, "total": 3 }), None), "reached its end");
		assert_eq!((r["out"]["step"].clone(), r["out"].get("unfinished")), (json!({ "done": 2, "total": 3 }), None), "at its last step: the blocks are the ticked steps");
		assert_eq!(r["skipped"]["unfinished"], json!(true), "a stop with a skipped topic left");
		assert_eq!((r["mid"]["inTopic"].clone(), r["mid"].get("stop")), (json!("Regularization"), None), "the topic it is in");
		assert_eq!(r["skipped"]["stop"], stop, "the stop it waits at");
		assert_eq!(r["out"].get("inTopic"), None, "a finished lesson says no place");
		assert_eq!(r["mid"].get("deadlineId"), None);
	}

	#[test]
	fn each_of_a_deadlines_study_lessons_is_unfinished_by_its_own_plan() {
		let plan = json!({ "done": 1, "total": 3 });
		let session = |id: &str, at: &str| json!({ "chatId": id, "deadlineId": "d1", "updatedAt": at, "done": 1, "total": 3 });
		let r = rows(
			json!([lesson("old", "study", json!({ "deadlineId": "d1", "plan": plan })), lesson("new", "study", json!({ "deadlineId": "d1", "plan": plan }))]),
			json!([{ "id": "d1", "kind": "exam", "name": "Midterm", "date": "2026-12-01", "done": false }]),
			json!([session("old", "2026-11-01"), session("new", "2026-11-02")]),
			json!([]),
		);
		assert_eq!(r["old"]["unfinished"], json!(true), "the one not worked in last stays to go back to");
		assert_eq!((r["new"]["unfinished"].clone(), r["new"]["deadlineId"].clone()), (json!(true), json!("d1")));
	}

	#[test]
	fn the_latest_homework_lesson_is_unfinished_while_a_problem_is_undone() {
		let homework = |done: bool, problems: Json| json!([{ "id": "d1", "kind": "homework", "name": "HW6", "date": "2026-12-01", "done": done, "problems": problems }]);
		let sessions = json!([{ "chatId": "old", "deadlineId": "d1", "createdAt": "2026-11-01" }, { "chatId": "new", "deadlineId": "d1", "createdAt": "2026-11-02" }]);
		let lessons = json!([lesson("old", "homework", json!({ "deadlineId": "d1" })), lesson("new", "homework", json!({ "deadlineId": "d1" }))]);
		let undone = json!([{ "number": "1", "done": true }, { "number": "2", "done": false }]);
		let r = rows(lessons.clone(), homework(false, undone.clone()), json!([]), sessions.clone());
		assert_eq!((r["old"].get("unfinished"), r["new"]["unfinished"].clone()), (None, json!(true)), "the latest, a problem undone");
		let all_done = json!([{ "number": "1", "done": true }, { "number": "2", "done": true }]);
		assert_eq!(rows(lessons.clone(), homework(false, all_done), json!([]), sessions.clone())["new"].get("unfinished"), None, "every problem done");
		assert_eq!(rows(lessons.clone(), homework(true, undone), json!([]), sessions.clone())["new"].get("unfinished"), None, "the deadline is done");
		assert_eq!(rows(lessons, homework(false, json!([])), json!([]), sessions)["new"]["unfinished"], json!(true), "no problems posted yet");
	}

	#[test]
	fn a_lesson_on_files_carries_its_first_files_problems_and_is_unfinished_while_one_is_undone() {
		let files = json!([
			{ "id": "f_test", "name": "Practice midterm.pdf", "problems": [{ "number": "1", "done": true }, { "number": "2", "done": false }] },
			{ "id": "f_done", "name": "Quiz.pdf", "problems": [{ "number": "1", "done": true }] },
			{ "id": "f_notes", "name": "Notes.pdf" },
		]);
		let plan = json!({ "done": 3, "total": 3, "endedAt": "2026-11-16T11:00:00.000Z" });
		let input = json!({
			"spaceId": "spc_a", "today": "2026-11-16", "facts": [], "chains": [], "topics": null, "files": files, "deadlines": [], "deadlineSessions": [], "homeworkSessions": [],
			"lessons": [
				lesson("test", "study", json!({ "fileIds": ["f_test", "f_notes"], "plan": plan })),
				lesson("quiz", "study", json!({ "fileIds": ["f_done"] })),
				lesson("notes", "study", json!({ "fileIds": ["f_notes"], "plan": plan })),
			],
		});
		let out = derive_progress(&input);
		let r: HashMap<&str, &Json> = out["lessons"].items().iter().map(|l| (l["chatId"].str_or_empty(), l)).collect();
		assert_eq!((r["test"]["problems"].clone(), r["test"]["unfinished"].clone()), (json!({ "done": 1, "total": 2 }), json!(true)), "a problem undone, though the plan ended");
		assert_eq!((r["quiz"]["problems"].clone(), r["quiz"].get("unfinished")), (json!({ "done": 1, "total": 1 }), None), "every problem done");
		assert_eq!((r["notes"].get("problems"), r["notes"].get("unfinished")), (None, None), "no problems: the plan decides");
	}

	#[test]
	fn a_deadlines_study_session_with_listed_problems_goes_on_until_each_is_done() {
		let continued = |problem_done: bool, plan: Json| {
			let mut session = json!({ "chatId": "test", "deadlineId": "d1", "updatedAt": "2026-11-16T10:00:00.000Z" });
			session.as_obj_mut().unwrap().extend(plan.as_obj().cloned().unwrap());
			let input = json!({
				"spaceId": "spc_a", "today": "2026-11-16", "facts": [], "chains": [], "topics": null, "homeworkSessions": [], "deadlineSessions": [session],
				"files": [{ "id": "f_test", "name": "Practice midterm.pdf", "problems": [{ "number": "1", "done": true }, { "number": "2", "done": problem_done }] }],
				"deadlines": [{ "id": "d1", "kind": "exam", "name": "Midterm", "date": "2026-12-01", "done": false }],
				"lessons": [lesson("test", "study", json!({ "fileIds": ["f_test"], "deadlineId": "d1", "plan": plan }))],
			});
			let out = derive_progress(&input);
			let (deadline, row) = (&out["deadlines"].items()[0], &out["lessons"].items()[0]);
			assert_eq!(deadline.get("continueStudy").is_some(), row["unfinished"].truthy(), "the deadline's key and the lesson's row disagree");
			deadline["continueStudy"]["chatId"].as_str() == Some("test")
		};
		let first_step = json!({ "done": 0, "step": 1, "total": 3 });
		let last_step = json!({ "done": 3, "step": 3, "total": 3 });
		assert!(!continued(true, first_step.clone()), "every problem done on the plan's first step");
		assert!(!continued(true, json!({})), "every problem done with no plan");
		assert!(continued(false, last_step), "a problem open on the plan's last step");
		assert!(continued(false, first_step));
	}

	#[test]
	fn each_file_with_problems_gets_its_blocks_and_the_lesson_they_reopen() {
		let undone = json!([{ "number": "1", "done": true }, { "number": "2", "done": false }]);
		let at = |day: &str| format!("2026-11-{day}T10:00:00.000Z");
		let input = json!({
			"spaceId": "spc_a", "today": "2026-11-16", "facts": [], "chains": [], "topics": null, "deadlineSessions": [],
			"files": [
				{ "id": "f_test", "name": "Midterm 2022.pdf", "problems": undone },
				{ "id": "f_key", "name": "Midterm 2022 key.pdf" },
				{ "id": "f_hw", "name": "HW6.pdf", "problems": undone },
				{ "id": "f_new", "name": "Quiz.pdf", "problems": [{ "number": "1", "done": false }] },
				{ "id": "f_notes", "name": "Notes.pdf", "problems": [] },
			],
			"deadlines": [{ "id": "d1", "kind": "homework", "name": "HW6", "date": "2026-12-01", "done": false, "assignmentFileId": "f_hw" }],
			"homeworkSessions": [{ "chatId": "hw", "deadlineId": "d1", "createdAt": "2026-11-01" }],
			"lessons": [
				lesson("old", "study", json!({ "fileIds": ["f_test"], "updatedAt": at("10") })),
				lesson("newer", "study", json!({ "fileIds": ["f_test", "f_key"], "answers": answered("newer"), "updatedAt": at("12") })),
				lesson("key", "study", json!({ "fileIds": ["f_key"], "updatedAt": at("11") })),
				lesson("hw", "homework", json!({ "deadlineId": "d1", "updatedAt": at("09") })),
			],
		});
		let out = derive_progress(&input);
		assert_eq!(
			out["fileWork"],
			json!([
				{ "fileId": "f_test", "problems": { "done": 1, "total": 2 }, "lessonId": "newer" },
				{ "fileId": "f_hw", "problems": { "done": 1, "total": 2 }, "lessonId": "hw" },
				{ "fileId": "f_new", "problems": { "done": 0, "total": 1 } },
			]),
			"the newest unfinished lesson, homework on its sheet, no row for a file without problems, a lesson on it or not",
		);
	}

	#[test]
	fn a_homework_lesson_carries_its_deadlines_problems() {
		let r = rows(
			json!([lesson("hw", "homework", json!({ "deadlineId": "d1" }))]),
			json!([{ "id": "d1", "kind": "homework", "name": "HW6", "date": "2026-12-01", "done": false, "problems": [{ "number": "1", "done": true }, { "number": "2", "done": false }] }]),
			json!([]),
			json!([{ "chatId": "hw", "deadlineId": "d1", "createdAt": "2026-11-01" }]),
		);
		assert_eq!(r["hw"]["problems"], json!({ "done": 1, "total": 2 }));
	}

	#[test]
	fn a_lesson_with_no_plan_is_unfinished_while_something_waits_or_nothing_is_answered() {
		let r = rows(
			json!([
				lesson("waiting", "teach", json!({ "answers": answered("waiting"), "pendingQuestion": true })),
				lesson("problem", "practice", json!({ "answers": answered("problem"), "pendingProblem": true })),
				lesson("fresh", "teach", json!({})),
				lesson("done", "teach", json!({ "answers": answered("done") })),
				lesson("homework", "homework", json!({})),
			]),
			json!([]), json!([]), json!([]),
		);
		assert_eq!(r["waiting"]["unfinished"], json!(true), "a question waits");
		assert_eq!(r["problem"]["unfinished"], json!(true), "a problem waits");
		assert_eq!(r["fresh"]["unfinished"], json!(true), "nothing answered yet");
		assert_eq!(r["done"].get("unfinished"), None, "answered, nothing waits");
		assert_eq!(r["done"].get("step"), None, "no plan, no step");
		assert_eq!(r["homework"]["unfinished"], json!(true), "homework with no deadline follows the no-plan rule");
	}

	#[test]
	fn plain_chats_and_ended_plans_are_not_unfinished_unless_a_real_wait_remains() {
		let r = rows(
			json!([
				lesson("plain_chat", "study", json!({})),
				lesson("legacy_talk", "talk", json!({})),
				lesson("ignorable_check", "study", json!({ "pendingQuestion": false })),
				lesson("waiting_chat", "study", json!({ "pendingQuestion": true })),
				lesson("problem_chat", "study", json!({ "pendingProblem": true })),
				lesson("ended_plan", "study", json!({ "plan": { "done": 1, "total": 3, "ended": true, "inTopic": "Limits" } })),
				lesson("running_plan", "study", json!({ "plan": { "done": 1, "total": 3, "inTopic": "Limits" } })),
			]),
			json!([]), json!([]), json!([]),
		);
		assert_eq!(r["plain_chat"].get("unfinished"), None, "planless chat with nothing waiting is not unfinished");
		assert_eq!(r["legacy_talk"].get("unfinished"), None, "legacy talk chat follows Chat kind");
		assert_eq!(r["ignorable_check"].get("unfinished"), None, "ignorable check leaves pendingQuestion false");
		assert_eq!(r["waiting_chat"]["unfinished"], json!(true), "non-ignorable waiting question keeps chat unfinished");
		assert_eq!(r["problem_chat"]["unfinished"], json!(true), "open problem keeps chat unfinished");
		assert_eq!(r["ended_plan"].get("unfinished"), None, "ended plan clears unfinished");
		assert_eq!(r["ended_plan"].get("inTopic"), None, "ended plan reports no stopping place");
		assert_eq!(r["running_plan"]["unfinished"], json!(true), "running plan stays unfinished");
	}

	#[test]
	fn a_graded_mock_question_counts_for_its_facts_topic_but_is_no_lesson() {
		let input = json!({
			"spaceId": "spc_a", "today": "2026-11-13",
			"facts": [{ "id": "f_a", "name": "Token bucket", "statement": "A token bucket refills at a fixed rate.", "provenance": [] }],
			"chains": [], "topics": { "topics": [{ "id": "t_limits", "name": "Rate limiting", "members": ["f_a"] }] },
			"files": [], "deadlines": [], "lessons": [],
			"mockAnswers": [{ "chatId": "mock_0a1b2c3d", "toolCallId": "q1", "tool": "mock", "factIds": ["f_a"], "outcome": "right", "answeredAt": "2026-11-12T10:00:00.000Z" }],
		});
		let progress = derive_progress(&input);
		assert_eq!((progress["topics"][0]["answered"].clone(), progress["topics"][0]["right"].clone()), (json!(1), json!(1)));
		assert_eq!(progress["facts"][0]["answers"].as_arr().unwrap().len(), 1);
		assert_eq!(progress["lessons"], json!([]));
	}

	#[test]
	fn a_deadline_plans_and_studies_a_topic_right_only_once_or_faded() {
		let answer = |id: &str, fact: &str, outcome: &str, day: &str| json!({ "chatId": "mock_0a1b2c3d", "toolCallId": id, "tool": "mock", "factIds": [fact], "outcome": outcome, "answeredAt": format!("{day}T12:00:00") });
		let fact = |id: &str| json!({ "id": id, "name": id, "statement": id, "provenance": [{ "chatId": "src_1", "messageId": "" }] });
		let deadline_with = |right: Json| {
			let mut answers = vec![answer("q1", "f_a", "wrong", "2026-11-12")];
			answers.extend(right.items().iter().cloned());
			let progress = derive_progress(&json!({
				"spaceId": "spc_a", "today": "2026-11-13", "facts": [fact("f_a"), fact("f_b")], "chains": [],
				"topics": { "topics": [{ "id": "t_a", "name": "A", "members": ["f_a"] }, { "id": "t_b", "name": "B", "members": ["f_b"] }] },
				"files": [{ "id": "file_1", "name": "Week 1.pdf", "sourceId": "src_1" }],
				"deadlines": [{ "id": "d1", "kind": "exam", "name": "Final", "date": "2026-11-14", "done": false, "fileIds": ["file_1"] }],
				"lessons": [], "mockAnswers": answers,
			}));
			(progress["deadlines"][0].clone(), progress["topics"].items().to_vec())
		};
		for (right, why) in [
			(json!([answer("q2", "f_b", "right", "2026-11-12")]), "right only once"),
			(json!([answer("q2", "f_b", "right", "2026-01-10"), answer("q3", "f_b", "right", "2026-01-11")]), "faded since January"),
		] {
			let (deadline, topics) = deadline_with(right);
			let last = &deadline["topics"][1];
			assert_eq!((last["id"].clone(), last["rate"].clone(), last["status"].clone()), (json!("t_b"), json!(1.0), json!("shaky")), "{why}");
			assert_eq!(deadline_study_topic_ids("2026-11-13", &deadline, &topics, &HashSet::new()), ["t_a", "t_b"], "{why}");
		}
	}

	#[test]
	fn a_deadline_covers_the_topics_its_files_only_repeat() {
		let deadline = |files: Json, topics: Json| {
			let progress = derive_progress(&json!({
				"spaceId": "spc_a", "today": "2026-11-13", "chains": [], "topics": topics, "lessons": [],
				"facts": [{ "id": "f_a", "name": "A", "statement": "A.", "provenance": [{ "chatId": "src_1", "messageId": "m1" }, { "chatId": "src_2", "messageId": "m1" }] }],
				"files": [{ "id": "file_1", "name": "Slides.pdf", "kind": "study", "sourceId": "src_1" }, { "id": "file_2", "name": "Review.pdf", "kind": "study", "sourceId": "src_2" }],
				"deadlines": [{ "id": "d1", "kind": "exam", "name": "Final", "date": "2026-11-14", "done": false, "fileIds": files }],
			}));
			(progress["deadlines"][0].clone(), progress["files"][1]["facts"].clone())
		};
		let (review, facts) = deadline(json!(["file_2"]), json!({ "topics": [{ "id": "t_a", "name": "A", "members": ["f_a"] }] }));
		assert_eq!((review["topicIds"].clone(), review["canTakeMock"].clone(), facts), (json!(["t_a"]), json!(true), json!(1)), "the second file to teach the fact");
		let (both, _) = deadline(json!(["file_1", "file_2"]), json!(null));
		assert_eq!((both["topicIds"].clone(), both["fileFacts"].clone()), (json!([]), json!(1)), "one fact, though two of its files teach it");
	}

	#[test]
	fn a_study_answer_counts_for_its_topic_before_its_lesson_has_facts() {
		let input = json!({
			"spaceId": "spc_a", "today": "2026-11-13",
			"facts": [{ "id": "f_a", "name": "Ridge", "statement": "Ridge adds a squared penalty.", "provenance": [] }],
			"chains": [], "topics": { "topics": [{ "id": "tpc_reg", "name": "Regularization", "members": ["f_a"] }] },
			"files": [], "deadlines": [],
			"lessons": [{ "id": "chat_1", "title": "Study: Regularization", "kind": "study", "answers": [
				{ "chatId": "chat_1", "messageId": "m1", "contextMessageIds": [], "toolCallId": "q1", "tool": "quiz", "nodeId": "tpc_reg", "outcome": "wrong", "answeredAt": "2026-11-13T10:00:00.000Z" },
				{ "chatId": "chat_1", "messageId": "m2", "contextMessageIds": [], "toolCallId": "q2", "tool": "quiz", "nodeId": "a plan node", "outcome": "right", "answeredAt": "2026-11-13T10:05:00.000Z" },
			] }],
		});
		let topic = &derive_progress(&input)["topics"][0];
		assert_eq!((topic["answered"].clone(), topic["status"].clone()), (json!(1), json!("weak")), "its plan node is the topic; another node is no topic");

		// Its lesson's facts extracted: one merged into the topic's fact, one new and still in
		// Ungrouped. The answer still counts once, for the topic.
		let mut extracted = input.clone();
		extracted.as_obj_mut().unwrap().insert("facts", json!([
			{ "id": "f_a", "name": "Ridge", "statement": "Ridge adds a squared penalty.", "provenance": [{ "chatId": "src_1", "messageId": "" }, { "chatId": "chat_1", "messageId": "m1" }] },
			{ "id": "f_new", "name": "Lambda", "statement": "Lambda sets the penalty.", "provenance": [{ "chatId": "chat_1", "messageId": "m1" }] },
		]));
		let progress = derive_progress(&extracted);
		assert_eq!((progress["topics"][0]["id"].clone(), progress["topics"][0]["answered"].clone()), (json!("tpc_reg"), json!(1)), "counted once, through its facts");
		let mut only_new = extracted.clone();
		only_new.as_obj_mut().unwrap().insert("facts", json!([input["facts"][0].clone(), extracted["facts"][1].clone()]));
		let progress = derive_progress(&only_new);
		assert_eq!((progress["topics"][0]["answered"].clone(), progress["topics"][1]["answered"].clone()), (json!(1), json!(0)), "its new fact waits in Ungrouped: it counts for its plan node");
	}

	#[test]
	fn path_and_graph_mastery_reconcile_without_double_counting() {
		let input = json!({
			"spaceId": "spc_a", "today": "2026-11-16",
			"facts": [{ "id": "f_http", "name": "HTTP methods", "statement": "GET is safe and idempotent.", "provenance": [{ "chatId": "chat_path", "messageId": "m1" }] }],
			"chains": [],
			"topics": { "topics": [{ "id": "tpc_http", "name": "HTTP", "members": ["f_http"], "material": "concept" }] },
			"path": { "goal": "backend", "topics": [{ "id": "pth_http", "name": "http", "covers": "Methods and status codes.", "material": "concept" }] },
			"files": [], "deadlines": [],
			"lessons": [
				{ "id": "chat_path", "title": "Study: HTTP", "kind": "study", "answers": [
					{ "chatId": "chat_path", "messageId": "m1", "contextMessageIds": [], "toolCallId": "q1", "tool": "quiz", "nodeId": "pth_http", "outcome": "right", "answeredAt": "2026-11-14T10:00:00.000Z" },
					{ "chatId": "chat_path", "messageId": "m2", "contextMessageIds": [], "toolCallId": "q2", "tool": "quiz", "nodeId": "pth_http", "outcome": "wrong", "answeredAt": "2026-11-15T10:00:00.000Z" },
				] },
			],
			"mockAnswers": [
				{ "chatId": "mock_11223344", "toolCallId": "mq1", "tool": "mock", "factIds": ["f_http"], "outcome": "right", "answeredAt": "2026-11-16T10:00:00.000Z" },
			],
		});
		let progress = derive_progress(&input);
		// q1 hit both pth_http and f_http (tpc_http), q2 hit only pth_http (reconciled to tpc_http), mq1 hit f_http (reconciled to pth_http): 3 answers total on both, never double-counted.
		assert_eq!((progress["topics"][0]["answered"].clone(), progress["topics"][0]["right"].clone()), (json!(3), json!(2)));
		assert_eq!((progress["path"]["topics"][0]["answered"].clone(), progress["path"]["topics"][0]["right"].clone()), (json!(3), json!(2)));
		assert_eq!(progress["path"]["topics"][0]["material"], json!("concept"));
	}

	#[test]
	fn a_topic_studied_today_as_path_or_graph_topic_is_not_offered_again_today() {
		let git = |node: &str| json!([{ "chatId": "chat_1", "messageId": "m1", "contextMessageIds": [], "toolCallId": "q1", "tool": "quiz", "nodeId": node, "outcome": "right", "answeredAt": "2026-11-16T12:00:00" }]);
		let studied = |node: &str| {
			derive_progress(&json!({
				"spaceId": "spc_a", "today": "2026-11-16", "chains": [],
				"facts": [{ "id": "f_git", "name": "Commits", "statement": "A commit is a snapshot.", "provenance": [{ "chatId": "src_1", "messageId": "" }] }],
				"topics": { "topics": [{ "id": "tpc_git", "name": "Git", "members": ["f_git"] }] },
				"path": { "goal": "backend", "topics": [{ "id": "pth_git", "name": "git", "covers": "Commits." }, { "id": "pth_http", "name": "HTTP", "covers": "Methods." }] },
				"files": [{ "id": "file_1", "name": "Week 1.pdf", "sourceId": "src_1" }],
				"deadlines": [{ "id": "d1", "kind": "exam", "name": "Final", "date": "2026-11-20", "done": false, "fileIds": ["file_1"] }],
				"lessons": [lesson("chat_1", "study", json!({ "answers": git(node) }))],
				"finishedToday": [node], "studiedToday": [node],
			}))
		};
		for node in ["pth_git", "tpc_git"] {
			let progress = studied(node);
			let covered = &progress["deadlines"][0]["topics"][0];
			assert_eq!((covered["id"].clone(), covered["status"].clone()), (json!("tpc_git"), json!("shaky")), "right once: still on both plans, {node}");
			assert_eq!(covered["finishedToday"], json!(true), "the deadline's plan moves on, {node}");
			assert_eq!(progress["path"]["nextId"], json!("pth_http"), "the path moves on, {node}");
		}
		assert_eq!(studied("another")["path"]["nextId"], json!("pth_git"));
		assert_eq!(studied("another")["deadlines"][0]["topics"][0].get("finishedToday"), None);
	}

	#[test]
	fn a_deadlines_topic_names_the_facts_its_files_teach_when_not_all_are() {
		let fact = |id: &str, source: &str| json!({ "id": id, "name": id, "statement": id, "provenance": [{ "chatId": source, "messageId": "" }] });
		let exam = |id: &str, files: Json| json!({ "id": id, "kind": "exam", "name": id, "date": "2026-11-20", "done": false, "fileIds": files });
		let progress = derive_progress(&json!({
			"spaceId": "spc_a", "today": "2026-11-16", "chains": [], "lessons": [],
			"facts": [fact("f_1", "src_3"), fact("f_2", "src_7"), fact("f_3", "src_3"), fact("f_4", "src_7")],
			"topics": { "topics": [{ "id": "tpc_trees", "name": "Trees", "members": ["f_1", "f_2", "f_3", "f_4"] }] },
			"files": [{ "id": "file_3", "name": "Lecture 3.pdf", "sourceId": "src_3" }, { "id": "file_7", "name": "Lecture 7.pdf", "sourceId": "src_7" }],
			"deadlines": [exam("second", json!(["file_7"])), exam("whole", json!(["file_3", "file_7"]))],
		}));
		let taught = |id: &str| progress["deadlines"].items().iter().find(|d| d["id"].as_str() == Some(id)).unwrap()["topics"][0].get("taughtFacts").cloned();
		assert_eq!(taught("second"), Some(json!(["f_2", "f_4"])));
		assert_eq!(taught("whole"), None, "its files teach every fact of the topic");
	}
}
