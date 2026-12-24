//! Progress (server/progress.ts): reads one space scope's graph, topics, files, deadlines and
//! lessons and hands them to the pure derivation (gs_core study). Nothing is written.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gs_base::hash::sha256_text;
use gs_base::{clock, time};
use gs_core::contracts::chat::ChatKind;
use gs_core::graph::chains::target_ids;
use gs_core::spaces::problem_list::with_problem_lists;
use gs_core::spaces::today_note::local_day;
use gs_core::mocks::mock::{MockState, mock_answers, mock_state};
use gs_core::session::plan::LessonPlanState;
use gs_core::session::practice_outcomes::practice_outcomes_with_skipped;
use gs_core::study::kept::{KeptSentence, kept_comebacks, kept_sentences};
use gs_core::study::progress::{collect_answers, derive_progress, facts_by_message, facts_for_answer, graph_topics_of, with_graph_topics};
use gs_core::study::review::review_items;
use gs_core::study::study::fact_space_order;
use gs_core::study::topic_end::topic_stop_times;
use gs_json::{Json, Obj, json};
use parking_lot::Mutex;

use super::graph::graph_of;
use super::topics::topic_grouping_running;
use crate::App;
use crate::mocks::mocks::space_mocks;
use crate::spaces::{about_file, source_id_for};

/// A lesson's graded answers, practice outcomes, questions from earlier, kept sentences and when
/// they came back, and where its plan stands. Progress is read again after every background
/// update, and parsing every lesson each time grows with the term, so each is kept while its
/// record file is unchanged. Nothing in it is read from the graph, which changes on its own.
struct Readout {
	version: String,
	answers: Vec<Json>,
	/// The answers that wait for their grade: each one's call id and time.
	waiting: Vec<(String, String)>,
	outcomes: Vec<Json>,
	reviews: Vec<Json>,
	kept: Vec<KeptSentence>,
	comebacks: Vec<(String, i64)>,
	/// Set for a lesson with a plan.
	plan: Option<Obj>,
	/// Plan node ids (`tree.nodes[*].id`), cached so `studied_on` / `path_study_for` avoid
	/// re-parsing full lesson JSON files.
	tree_node_ids: Vec<String>,
	/// Each topic stop's node and time.
	topic_stops: Vec<(String, String)>,
}

/// Whether the ISO time `at` is on `day` (the learner's local day).
fn is_on(at: &str, day: &str) -> bool {
	time::parse_date(at).map(local_day).as_deref() == Some(day)
}

impl Readout {
	/// The topics that reached their stop on `day`.
	fn finished_on<'a>(&'a self, day: &'a str) -> impl Iterator<Item = &'a String> {
		self.topic_stops.iter().filter(move |(_, at)| is_on(at, day)).map(|(node, _)| node)
	}

	/// The topics this Study session counts as studied on `day`. Its whole plan counts on the day it
	/// was created, so Study moves on once a lesson starts. On a later day only the topics finished
	/// then count, since the rest of an older plan was not reached.
	fn studied_on<'a>(&'a self, created_at: &str, day: &'a str) -> impl Iterator<Item = &'a String> + use<'a> {
		let plan = if is_on(created_at, day) { self.tree_node_ids.as_slice() } else { &[] };
		plan.iter().chain(self.finished_on(day))
	}
}

#[derive(Default)]
pub(crate) struct Readouts(Mutex<HashMap<String, Arc<Readout>>>);

fn lesson_readout(app: &App, chat_id: &str) -> Option<Arc<Readout>> {
	let version = app.stores.chats.chat_version(chat_id)?;
	if let Some(hit) = app.graph.readouts.0.lock().get(chat_id).filter(|hit| hit.version == version) {
		return Some(hit.clone());
	}
	let record = app.stores.chats.get_chat(chat_id)?;
	let messages = record["messages"].items();
	let has_plan = !record["tree"]["nodes"].items().is_empty() && ChatKind::of(&record) != ChatKind::Practice;
	let (outcomes, skipped) = practice_outcomes_with_skipped(messages);
	if skipped > 0 {
		eprintln!("[progress] skipped {skipped} practice results with no time in {chat_id}");
	}
	let tree_node_ids = record["tree"]["nodes"].items().iter().map(|node| node["id"].str_or_empty().to_owned()).collect();
	let plan = has_plan.then(|| {
		let state = LessonPlanState::derive(&record);
		plan_state(&state)
	});
	let (answers, waiting) = collect_answers(chat_id, messages);
	let readout = Arc::new(Readout {
		version,
		answers,
		waiting,
		outcomes,
		reviews: review_items(chat_id, messages),
		kept: kept_sentences(chat_id, messages),
		comebacks: kept_comebacks(messages),
		plan,
		tree_node_ids,
		topic_stops: topic_stop_times(messages),
	});
	app.graph.readouts.0.lock().insert(chat_id.to_owned(), readout.clone());
	Some(readout)
}

/// The cached plan node ids of a lesson (`tree.nodes[*].id`).
pub(super) fn lesson_tree_node_ids(app: &App, chat_id: &str) -> Vec<String> {
	lesson_readout(app, chat_id).map(|r| r.tree_node_ids.clone()).unwrap_or_default()
}

/// Whether the lesson's plan reached its end ("That was the last topic.").
pub(crate) fn lesson_ended(app: &App, chat_id: &str) -> bool {
	lesson_readout(app, chat_id).and_then(|r| r.plan.as_ref().map(|plan| plan.contains_key("endedAt"))).unwrap_or(false)
}

/// Where a lesson's plan stands: the steps its step bar ticks (`done`, of `total`), the current
/// step's number (`step`, the steps visited while none is current), the stop it waits at until he
/// keeps going (`stop`: `{at, next}`), when it reached its end (`endedAt`), and otherwise the topic
/// it is in the middle of (`inTopic`, the current step's title).
fn plan_state(state: &LessonPlanState) -> Obj {
	let stop = state.stop.as_ref();
	let mut out = Obj::new();
	let current_title = if let Some(bar) = state.step_bar.as_ref() {
		out.insert("done", bar.done as f64);
		out.insert("total", bar.total as f64);
		out.insert("step", bar.step as f64);
		bar.current_title.clone()
	} else {
		out.insert("done", 0.0);
		out.insert("total", 0.0);
		out.insert("step", 0.0);
		None
	};
	let (key, value) = match stop {
		Some(stop) if stop["kind"].as_str() == Some("end") => ("endedAt", Some(stop["at"].clone())),
		Some(stop) if !stop["keptGoing"].truthy() => ("stop", Some(json!({ "at": stop["at"], "next": stop["next"] }))),
		_ => ("inTopic", current_title),
	};
	if let Some(value) = value {
		out.insert(key, value);
	}
	if !state.running {
		out.insert("ended", true);
	}
	out
}

/// What the review schedule reads from a space's lessons: every graded answer, every problem
/// outcome, every question from earlier, every kept sentence and each time one came back.
#[derive(Default)]
pub(crate) struct SpaceReviews {
	pub answers: Vec<Json>,
	pub outcomes: Vec<Json>,
	pub items: Vec<Json>,
	pub kept: Vec<KeptSentence>,
	pub comebacks: Vec<(String, i64)>,
	/// The topic that took the facts of each lost Graph topic, by the lost id (`on_graph_topics`).
	pub regrouped: HashMap<String, String>,
}

impl SpaceReviews {
	/// Moves every answer, outcome and question to the Graph topic the schedule reads it under: from
	/// a path topic to the Graph topic of its name, and from a lost Graph topic to the one that has
	/// its facts now. `progress` is `progress_for` of `scope`.
	pub(crate) fn on_graph_topics(mut self, app: &App, scope: Option<&str>, progress: &Json) -> Result<SpaceReviews, String> {
		// A lesson in no space keeps its own schedule for each topic.
		let regrouped = scope.map_or_else(|| Ok(HashMap::new()), |space_id| regrouped_topics(app, space_id, progress, &self.answers))?;
		let graph_topics = graph_topics_of(&progress["path"]);
		for entry in self.answers.iter_mut().chain(&mut self.outcomes).chain(&mut self.items) {
			if let Some(topic) = entry["nodeId"].as_str().and_then(|node| graph_topics.get(node).copied().or_else(|| regrouped.get(node).map(String::as_str)))
				&& let Some(obj) = entry.as_obj_mut()
			{
				obj.insert("nodeId", topic);
			}
		}
		self.regrouped = regrouped;
		Ok(self)
	}

	/// `ids`, the topics of lesson plans, with the Graph topic each is read under now, as
	/// `on_graph_topics` moves the answers.
	pub(crate) fn with_topics_of(&self, ids: &HashSet<String>, progress: &Json) -> HashSet<String> {
		let regrouped = self.regrouped.iter().map(|(lost, topic)| (lost.as_str(), topic.as_str()));
		with_graph_topics(ids, &graph_topics_of(&progress["path"]).into_iter().chain(regrouped).collect())
	}
}

/// The topic that has the facts of each lost Graph topic now, by the lost id: one a regrouping
/// merged away or gave a new id, or one of the space its lesson moved from. It is the topic with the
/// most facts of the answers given under that id, the first in progress order on a tie. An id whose
/// answers have no facts left is not in it.
fn regrouped_topics(app: &App, space_id: &str, progress: &Json, answers: &[Json]) -> Result<HashMap<String, String>, String> {
	let current: Vec<&str> = progress["topics"].items().iter().filter(|t| !t["ungrouped"].truthy()).filter_map(|t| t["id"].as_str()).collect();
	// Only an id a topic grouping made. The short ids of a plan the teacher wrote (`n1`) mean another
	// topic in each lesson, and those never come back from earlier.
	let lost = |answer: &Json| answer["nodeId"].as_str().filter(|id| id.starts_with("tpc_") && !current.contains(id)).map(str::to_owned);
	// The lookup reads the whole graph again, and most spaces have no lost id.
	if !answers.iter().any(|answer| lost(answer).is_some()) {
		return Ok(HashMap::new());
	}
	let lookup = topic_lookup(app, space_id, progress)?;
	let mut facts: HashMap<String, HashSet<String>> = HashMap::new();
	for answer in answers {
		if let Some(id) = lost(answer) {
			facts.entry(id).or_default().extend(lookup.facts_of(answer));
		}
	}
	let taker = |facts: &HashSet<String>| {
		let taken = |topic: &str| facts.iter().filter(|f| lookup.topic_of.get(*f).is_some_and(|t| t == topic)).count();
		// `max_by_key` keeps the last of equal ones, so the first topic comes last.
		current.iter().rev().map(|topic| (*topic, taken(topic))).max_by_key(|(_, n)| *n).filter(|(_, n)| *n > 0).map(|(topic, _)| topic.to_owned())
	};
	Ok(facts.iter().filter_map(|(id, facts)| Some((id.clone(), taker(facts)?))).collect())
}

pub(crate) fn space_reviews<'a>(app: &App, scope: impl Into<Option<&'a str>>) -> SpaceReviews {
	let scope = scope.into();
	let mut out = SpaceReviews::default();
	let chats = match scope {
		Some(space_id) => app.stores.chats.list_space_chats(space_id),
		None => app.stores.chats.list_chats().into_iter().filter(|c| c["spaceId"].is_null()).collect(),
	};
	for c in &chats {
		let cid = c["id"].str_or_empty();
		let Some(readout) = lesson_readout(app, cid) else { continue };
		out.answers.extend(readout.answers.iter().cloned());
		if scope.is_none() {
			out.outcomes.extend(readout.outcomes.iter().map(|o| {
				let mut o = o.clone();
				if let Some(obj) = o.as_obj_mut() {
					obj.insert("chatId", cid);
				}
				o
			}));
		} else {
			out.outcomes.extend(readout.outcomes.iter().cloned());
		}
		out.items.extend(readout.reviews.iter().cloned());
		out.kept.extend(readout.kept.iter().cloned());
		out.comebacks.extend(readout.comebacks.iter().cloned());
	}
	out
}

/// The space's problems (practice and study) the learner solved only with hints.
pub(crate) fn hinted_problems(app: &App, space_id: &str) -> Vec<Json> {
	app.stores.chats.list_space_chats(space_id)
		.iter()
		.filter_map(|c| lesson_readout(app, c["id"].str_or_empty()))
		.flat_map(|readout| readout.outcomes.clone())
		.filter(|o| o["outcome"].as_str() == Some("solvedWithHints"))
		.map(|o| json!({ "statement": o["statement"], "at": o["at"] }))
		.collect()
}

/// The facts a saved problem names, by id and each once: an older build saved the names the teacher
/// sent.
fn named_facts(named: &Json, nodes: &[Json]) -> Vec<Json> {
	let mut ids = Vec::new();
	for id in target_ids(named.items(), nodes) {
		if !ids.contains(&id) {
			ids.push(id);
		}
	}
	ids
}

/// A lesson's answer with the facts it names by id.
fn by_fact_id(answer: &Json, nodes: &[Json]) -> Json {
	let mut answer = answer.clone();
	if let Some(named) = answer.get_mut("factIds") {
		*named = named_facts(named, nodes).into();
	}
	answer
}

/// Which topic each fact is in, and the facts each answer counts for.
struct TopicLookup {
	/// The space's facts.
	nodes: Vec<Json>,
	index: HashMap<String, Vec<String>>,
	topic_of: HashMap<String, String>,
	/// The grouped topics' ids.
	known: HashSet<String>,
	/// The Graph topic of each path topic's name, by path topic id.
	graph_topics: HashMap<String, String>,
}

impl TopicLookup {
	/// The topics the facts are in, each once.
	fn of_facts(&self, fact_ids: &[String]) -> Vec<String> {
		let mut seen = HashSet::new();
		fact_ids.iter().filter_map(|id| self.topic_of.get(id)).filter(|t| !t.is_empty() && seen.insert(t.as_str())).cloned().collect()
	}

	/// The facts an answer counts for, by id.
	fn facts_of(&self, answer: &Json) -> Vec<String> {
		facts_for_answer(&by_fact_id(answer, &self.nodes), &self.index)
	}

	/// The grouped topics an answer counts for: its facts' topics, else the topic of its plan node
	/// (as the progress derivation counts it).
	pub fn of_answer(&self, answer: &Json) -> Vec<String> {
		let hit: Vec<String> = self.of_facts(&self.facts_of(answer)).into_iter().filter(|t| self.known.contains(t)).collect();
		self.or_node(hit, answer)
	}

	/// `topics`, or when it is empty the plan node of `of`: the node itself when that is a topic, or
	/// the Graph topic of the path topic it is.
	fn or_node(&self, topics: Vec<String>, of: &Json) -> Vec<String> {
		if !topics.is_empty() {
			return topics;
		}
		let topic = of["nodeId"].as_str().map(|node| self.graph_topics.get(node).map_or(node, String::as_str));
		topic.filter(|id| self.known.contains(*id)).map(str::to_owned).into_iter().collect()
	}
}

/// `progress` is `progress_for` of the space.
fn topic_lookup(app: &App, space_id: &str, progress: &Json) -> Result<TopicLookup, String> {
	let nodes = graph_of(app, Some(space_id))?.nodes;
	Ok(TopicLookup {
		index: facts_by_message(&nodes),
		nodes,
		topic_of: progress["facts"].items().iter().filter_map(|f| Some((f["id"].as_str()?.to_owned(), f["topicId"].as_str()?.to_owned()))).collect(),
		known: progress["topics"].items().iter().filter(|t| !t["ungrouped"].truthy()).filter_map(|t| t["id"].as_str().map(str::to_owned)).collect(),
		graph_topics: graph_topics_of(&progress["path"]).into_iter().map(|(path, graph)| (path.to_owned(), graph.to_owned())).collect(),
	})
}

/// A mistake's id: the same each time it is read, short enough to send to the teacher.
fn mistake_id(chat_id: &str, call_id: &str) -> String {
	format!("m{}", &sha256_text(&format!("{chat_id}:{call_id}"))[..6])
}

/// The space's mistakes: answers given wrong and problems solved only with hints, each with an
/// id and the topics its facts are in (for the vault notes).
pub(crate) fn space_mistakes(app: &App, space_id: &str, progress: &Json) -> Result<Vec<Json>, String> {
	let lookup = topic_lookup(app, space_id, progress)?;
	let mut out = Vec::new();
	for c in app.stores.chats.list_space_chats(space_id) {
		let chat_id = c["id"].str_or_empty();
		let Some(readout) = lesson_readout(app, chat_id) else { continue };
		for a in readout.answers.iter().filter(|a| a["outcome"].as_str() == Some("wrong")) {
			let topics = lookup.of_answer(a);
			out.push(json!({ "id": mistake_id(chat_id, a["toolCallId"].str_or_empty()), "text": a["question"], "kind": "wrong", "at": a["answeredAt"], "topicIds": topics }));
		}
		for o in readout.outcomes.iter().filter(|o| o["outcome"].as_str() == Some("solvedWithHints")) {
			let targets: Vec<String> = named_facts(&o["targets"], &lookup.nodes).iter().map(|t| t.str_or_empty().to_owned()).collect();
			out.push(json!({ "id": mistake_id(chat_id, o["problemCallId"].str_or_empty()), "text": o["statement"], "kind": "hint", "at": o["at"], "topicIds": lookup.or_node(lookup.of_facts(&targets), o) }));
		}
	}
	Ok(out)
}

/// What a lesson's answers count for.
#[derive(Default)]
pub(crate) struct AnsweredTopics {
	/// The grouped topics, each with how many answers, the most answered first.
	pub counts: Vec<(String, usize)>,
	/// The keys of the answers that count for nothing yet, since they have no grouped topic or wait
	/// for their grade.
	pub left: Vec<String>,
}

/// One answer of a lesson. A question asked again later keeps its call id, so the time is part of
/// the key.
fn answer_key(call_id: &str, answered_at: &str) -> String {
	format!("{call_id} {answered_at}")
}

/// What the lesson's answers since `since` (an ISO time) count for, together with the older ones
/// whose keys `left` lists.
pub(crate) fn lesson_answered_topics(app: &App, chat_id: &str, since: Option<&str>, left: &Json) -> Result<AnsweredTopics, String> {
	let mut out = AnsweredTopics::default();
	let Some(space_id) = app.stores.chats.get_chat(chat_id).and_then(|c| c["spaceId"].as_str().map(str::to_owned)) else { return Ok(out) };
	let Some(readout) = lesson_readout(app, chat_id) else { return Ok(out) };
	let since = since.and_then(time::parse_date);
	let left: HashSet<&str> = left.items().iter().filter_map(Json::as_str).collect();
	let unsent: Vec<(String, &Json)> = readout.answers.iter().filter_map(|answer| {
		let key = answer_key(answer["toolCallId"].str_or_empty(), answer["answeredAt"].str_or_empty());
		let is_new = since.is_none_or(|s| answer["answeredAt"].as_str().and_then(time::parse_date).is_some_and(|at| at > s));
		(is_new || left.contains(key.as_str())).then_some((key, answer))
	}).collect();
	// A graded answer keeps the time it was given, which may be before a pass that ran meanwhile.
	let waiting = readout.waiting.iter().map(|(call_id, at)| answer_key(call_id, at));
	// The start of the app asks this of every lesson, and the progress below reads the whole space.
	if unsent.is_empty() {
		out.left.extend(waiting);
		return Ok(out);
	}
	let Some(progress) = progress_for(app, space_id.as_str(), None)? else { return Ok(out) };
	let lookup = topic_lookup(app, &space_id, &progress)?;
	for (key, answer) in unsent {
		let topics = lookup.of_answer(answer);
		if topics.is_empty() {
			out.left.push(key);
		}
		for topic in topics {
			match out.counts.iter_mut().find(|(id, _)| *id == topic) {
				Some((_, n)) => *n += 1,
				None => out.counts.push((topic, 1)),
			}
		}
	}
	out.left.extend(waiting);
	out.counts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
	Ok(out)
}

/// The space's files with the source id their facts carry, and the problems listed for each.
pub(super) fn progress_files(record: Option<&Json>) -> Vec<Json> {
	let Some(record) = record else { return Vec::new() };
	let space_id = record["id"].str_or_empty();
	record["files"].items()
		.iter()
		.map(|f| {
			let source_id = f["sourceId"].as_str().map_or_else(|| source_id_for(space_id, f["id"].str_or_empty()), str::to_owned);
			let mut file = Obj::new();
			for key in ["id", "name", "kind"] {
				file.insert(key, f[key].clone());
			}
			file.insert("sourceId", source_id);
			file.insert_present("problems", f.get("problems"));
			Json::Obj(file)
		})
		.collect()
}

/// Each fact's place in the space's order (empty for "No space").
pub(crate) fn space_order_for<'a>(app: &App, scope: impl Into<Option<&'a str>>, progress: &Json) -> HashMap<String, usize> {
	let record = scope.into().and_then(|space_id| app.stores.spaces.get_space(space_id));
	fact_space_order(progress["facts"].items(), &progress_files(record.as_ref()))
}

/// Copies the keys the summary has (an absent key stays absent, as `undefined` does in JSON).
fn picked(from: &Json, keys: &[&str]) -> Obj {
	let mut out = Obj::new();
	for key in keys {
		out.insert_present(key, from.get(key));
	}
	out
}

/// Everything the Overview and the Graph page show for one scope (`today`: the browser's day,
/// else this computer's). None when the space does not exist; Err when its graph cannot be read.
pub fn progress_for<'a>(app: &App, scope: impl Into<Option<&'a str>>, today: Option<&str>) -> Result<Option<Json>, String> {
	let scope = scope.into();
	let record = scope.and_then(|id| app.stores.spaces.get_space(id));
	if scope.is_some() && record.is_none() {
		return Ok(None);
	}
	let graph = graph_of(app, scope)?;
	let chats = app.stores.chats.list_chats();
	let known: HashSet<&str> = chats.iter().map(|c| c["id"].str_or_empty()).collect();
	app.graph.readouts.0.lock().retain(|id, _| known.contains(id.as_str()));
	let today = today.map_or_else(|| local_day(clock::now_ms()), str::to_owned);
	let path = record.as_ref().map_or(Json::Null, |r| r["path"].clone());
	let collect_studied = scope.is_some() && !path.is_null();
	let (mut lessons, mut deadline_sessions, mut homework_sessions) = (Vec::new(), Vec::new(), Vec::new());
	let mut finished_today: Vec<String> = Vec::new();
	let mut studied_today_ids: HashSet<String> = HashSet::new();
	for c in &chats {
		if c["spaceId"].as_str() != scope {
			continue;
		}
		if ChatKind::of(c) == ChatKind::Homework && c["deadlineId"].truthy() {
			homework_sessions.push(json!({ "chatId": c["id"], "deadlineId": c["deadlineId"], "createdAt": c["createdAt"] }));
		}
		let Some(readout) = lesson_readout(app, c["id"].str_or_empty()) else { continue };
		let mut lesson = picked(c, &["id", "title", "kind", "updatedAt", "deadlineId", "fileIds", "pendingQuestion", "pendingProblem"]);
		lesson.insert("answers", readout.answers.iter().map(|a| by_fact_id(a, &graph.nodes)).collect::<Vec<Json>>());
		if let Some(plan) = &readout.plan {
			lesson.insert("plan", plan.clone());
		}
		lessons.push(Json::Obj(lesson));
		if ChatKind::of(c) == ChatKind::Chat {
			finished_today.extend(readout.finished_on(&today).cloned());
			if collect_studied {
				studied_today_ids.extend(readout.studied_on(c["createdAt"].str_or_empty(), &today).cloned());
			}
		}
		// A lesson whose agent has not written its plan yet is the deadline's session too,
		// uncounted. A homework lesson is never one: Study for the deadline would reopen it.
		if c["deadlineId"].truthy() && ChatKind::of(c) != ChatKind::Homework {
			let mut session = Obj::new();
			session.insert("chatId", c["id"].clone());
			session.insert("deadlineId", c["deadlineId"].clone());
			session.insert_present("updatedAt", c.get("updatedAt"));
			session.extend(readout.plan.clone().unwrap_or_default());
			deadline_sessions.push(Json::Obj(session));
		}
	}
	let topics = app.stores.graphs.read_topics(scope)?.unwrap_or(Json::Null);
	let studied_today: Vec<Json> = studied_today_ids.into_iter().map(Json::from).collect();
	let mocks = scope.map_or_else(Vec::new, |id| space_mocks(app, id));
	let input = json!({
		"spaceId": scope,
		"today": today,
		"facts": graph.nodes,
		"chains": graph.chains,
		"topics": topics,
		"files": progress_files(record.as_ref()),
		"deadlines": record.as_ref().map_or_else(|| json!([]), |r| with_problem_lists(r)["deadlines"].as_arr().map_or_else(|| json!([]), |d| Json::Arr(d.clone()))),
		"lessons": lessons,
		"deadlineSessions": deadline_sessions,
		"homeworkSessions": homework_sessions,
		"finishedToday": finished_today,
		"mockAnswers": mocks.iter().flat_map(mock_answers).collect::<Vec<Json>>(),
		"grouping": scope.is_some_and(|id| topic_grouping_running(app, id)),
		"path": path,
		"studiedToday": studied_today,
		"aboutDeadlines": about_deadlines(app, record.as_ref()),
		"openMockDeadlines": open_mock_deadlines(&mocks),
	});
	Ok(Some(derive_progress(&input)))
}

/// The ids of the deadlines whose "What it's like" file reads as text (`about_file`), which a mock
/// can be written from, in the space record already read.
fn about_deadlines(app: &App, record: Option<&Json>) -> Vec<Json> {
	let Some(record) = record else { return Vec::new() };
	record["deadlines"].items().iter().filter(|d| about_file(app, record, d).is_some()).filter_map(|d| d["id"].as_str()).map(Json::from).collect()
}

/// The ids of the deadlines with an unfinished mock, which can be gone on with.
fn open_mock_deadlines(mocks: &[Json]) -> Vec<Json> {
	mocks.iter().filter(|mock| mock_state(mock) != MockState::Graded).filter_map(|mock| mock["deadlineId"].as_str()).map(Json::from).collect()
}

/// The topics the space's Study sessions count as studied on `day` (the learner's local day).
pub(super) fn studied_on(app: &App, space_id: &str, day: &str) -> HashSet<String> {
	let mut ids = HashSet::new();
	for c in app.stores.chats.list_space_chats(space_id) {
		if ChatKind::of(&c) != ChatKind::Chat {
			continue;
		}
		if let Some(readout) = lesson_readout(app, c["id"].str_or_empty()) {
			ids.extend(readout.studied_on(c["createdAt"].str_or_empty(), day).cloned());
		}
	}
	ids
}

#[cfg(test)]
pub(super) mod tests {
	use gs_store::graph::Ledger;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	fn tree() -> Json {
		json!({ "nodes": [{ "id": "reg", "title": "Regularization" }, { "id": "cv", "title": "Cross-validation" }, { "id": "gd", "title": "Gradient descent" }], "edges": [{ "from": "reg", "to": "cv" }] })
	}

	/// The concluding pair that ends `node` on a topic stop now.
	fn ended(call: &str, node: &str) -> Vec<Json> {
		let stop = json!({ "kind": "topic", "nodeId": node, "activeMinutes": 30, "at": time::iso(clock::now_ms()) });
		vec![
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": call, "name": "conclude", "arguments": { "outcome": "solved" } }], "timestamp": clock::now_ms() }),
			json!({ "role": "toolResult", "toolCallId": call, "toolName": "conclude", "details": { "stop": stop }, "isError": false, "timestamp": clock::now_ms() }),
		]
	}

	fn asked(node: &str) -> Json {
		json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": format!("q-{node}"), "name": "quiz", "arguments": { "nodeId": node } }], "timestamp": clock::now_ms() })
	}

	/// The topic_done after `node` ended, storing the opener of the topic after it.
	fn opener_after(node: &str, next: &str) -> Vec<Json> {
		vec![
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "t1", "name": "topic_done", "arguments": { "nodeId": node, "opener": { "lead": "Now split the data.", "quiz": { "question": "?", "type": "predict", "nodeId": next } } } }], "timestamp": clock::now_ms() }),
			json!({ "role": "toolResult", "toolCallId": "t1", "toolName": "topic_done", "details": { "part": "topic_done", "v": 1, "lead": "Now split the data." }, "isError": false, "timestamp": clock::now_ms() }),
		]
	}

	fn kept_going(call: &str) -> Json {
		json!({ "role": "custom", "customType": "keep-going", "content": "", "details": { "stopOf": call, "at": time::iso(clock::now_ms()) }, "timestamp": clock::now_ms() })
	}

	fn midterm(app: &App, space_id: &str, deadline_id: &str) -> Json {
		let progress = progress_for(app, space_id, None).unwrap().unwrap();
		progress["deadlines"].items().iter().find(|d| d["id"].as_str() == Some(deadline_id)).unwrap().clone()
	}

	#[test]
	fn progress_read_under_a_lessons_lock_does_not_wait_for_its_space() {
		use gs_base::locks::LockKey;
		use std::sync::mpsc::channel;
		use std::time::Duration;
		let root = scratch_dir("progress-locks");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Larkspur onsite" })).unwrap()["id"].str_or_empty().to_owned();
		let deadline = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "Onsite", "kind": "interview", "date": "2099-01-15" })).unwrap();
		let mock = gs_core::mocks::mock::new_mock("mock_0000abcd", Some(deadline["id"].str_or_empty()), 1.0, &json!({ "questions": 2 }), "2026-11-11T10:00:00.000Z");
		app.stores.mocks.write_mock(&space_id, &mock).unwrap();
		let chat_id = app.stores.chats.create_chat("Strings", Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		// A review answer holds the lesson and reads progress while a space delete holds the space
		// and waits for the lesson.
		let (done_tx, done_rx) = channel();
		let (lesson_held_tx, lesson_held_rx) = channel();
		let (answering, space, chat) = (app.clone(), space_id.clone(), chat_id.clone());
		std::thread::spawn(move || {
			let _lesson = answering.locks.lock(LockKey::Chat(&chat));
			lesson_held_tx.send(()).unwrap();
			std::thread::sleep(Duration::from_millis(100));
			let _ = done_tx.send(progress_for(&answering, space.as_str(), None).unwrap().is_some());
		});
		lesson_held_rx.recv().unwrap();
		let (deleting, space, chat) = (app.clone(), space_id.clone(), chat_id.clone());
		std::thread::spawn(move || {
			let _space = deleting.locks.lock(LockKey::Space(&space));
			let _lesson = deleting.locks.lock(LockKey::Chat(&chat));
		});
		assert_eq!(done_rx.recv_timeout(Duration::from_secs(10)), Ok(true), "the two would wait for each other for good");
	}

	#[test]
	fn a_deadline_session_is_mid_topic_or_at_its_stop_until_he_keeps_going_and_closes_at_its_end() {
		let root = scratch_dir("progress-stop");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Machine Learning Foundations" })).unwrap()["id"].str_or_empty().to_owned();
		let deadline = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "Midterm", "kind": "exam", "date": "2099-01-15" })).unwrap();
		let deadline_id = deadline["id"].str_or_empty().to_owned();
		let chat_id = app.stores.chats.create_chat("Study for Midterm", Some("study"), Some(&space_id), Some(&deadline_id), &[]).unwrap()["id"].str_or_empty().to_owned();
		app.stores.chats.save_tree(&chat_id, &tree()).unwrap();

		assert_eq!(midterm(&app, &space_id, &deadline_id)["continueStudy"].get("inTopic"), None, "nothing asked yet");
		let fresh = vec![asked("reg")];
		app.stores.chats.save_messages(&chat_id, &fresh).unwrap();
		let d = midterm(&app, &space_id, &deadline_id);
		assert_eq!(d["continueStudy"]["inTopic"], json!("Regularization"), "asked, nothing answered");
		assert_eq!(d["continueStudy"].get("stop"), None);

		let stopped = [fresh, ended("c1", "reg"), opener_after("reg", "cv")].concat();
		app.stores.chats.save_messages(&chat_id, &stopped).unwrap();
		let at = stopped[2]["details"]["stop"]["at"].clone();
		let d = midterm(&app, &space_id, &deadline_id);
		assert_eq!(d["continueStudy"]["stop"], json!({ "at": at, "next": "Cross-validation" }));
		assert_eq!(d["continueStudy"].get("inTopic"), None, "a stop is not mid-topic");
		assert_eq!(d.get("studyEndedToday"), None);

		let going = [stopped.clone(), vec![kept_going("c1")]].concat();
		app.stores.chats.save_messages(&chat_id, &going).unwrap();
		let d = midterm(&app, &space_id, &deadline_id);
		assert_eq!(d["continueStudy"].get("stop"), None, "he kept going");
		assert_eq!(d["continueStudy"]["inTopic"], json!("Cross-validation"), "the opener moved him to the next topic");

		let typed = |words: &str| json!({ "role": "user", "content": words, "timestamp": clock::now_ms() });
		let question = [stopped.clone(), vec![typed("Why does lambda shrink the weights?"), json!({ "role": "assistant", "content": [{ "type": "text", "text": "The penalty grows with them." }], "timestamp": clock::now_ms() })]].concat();
		app.stores.chats.save_messages(&chat_id, &question).unwrap();
		assert_eq!(midterm(&app, &space_id, &deadline_id)["continueStudy"]["stop"]["next"], json!("Cross-validation"), "a question about the finished topic leaves the stop");
		let typed_on = [stopped.clone(), vec![typed("ok, go on"), asked("cv")]].concat();
		app.stores.chats.save_messages(&chat_id, &typed_on).unwrap();
		let d = midterm(&app, &space_id, &deadline_id);
		assert_eq!(d["continueStudy"].get("stop"), None, "the teacher went on with no Keep going");
		assert_eq!(d["continueStudy"]["inTopic"], json!("Cross-validation"));

		let end = [going, ended("c2", "cv"), ended("c3", "gd")].concat();
		app.stores.chats.save_messages(&chat_id, &end).unwrap();
		let d = midterm(&app, &space_id, &deadline_id);
		assert_eq!(d.get("continueStudy"), None, "a session that reached its end is not continued");
		assert_eq!(d["studyEndedToday"], json!(true));
	}
	#[test]
	fn a_deadline_session_with_no_plan_yet_is_continued_uncounted_until_the_agent_writes_one() {
		let root = scratch_dir("progress-agent-plan");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Machine Learning Foundations" })).unwrap()["id"].str_or_empty().to_owned();
		let deadline_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "Midterm", "kind": "exam", "date": "2099-01-15" })).unwrap()["id"].str_or_empty().to_owned();
		let chat_id = app.stores.chats.create_chat("Study for Midterm", Some("study"), Some(&space_id), Some(&deadline_id), &[]).unwrap()["id"].str_or_empty().to_owned();
		assert_eq!(midterm(&app, &space_id, &deadline_id)["continueStudy"], json!({ "chatId": chat_id }), "no plan yet: reopened, nothing to count");
		app.stores.chats.save_tree(&chat_id, &tree()).unwrap();
		assert_eq!(midterm(&app, &space_id, &deadline_id)["continueStudy"], json!({ "chatId": chat_id, "done": 0, "total": 3 }));
	}

	#[test]
	fn a_lesson_with_a_plan_and_no_deadline_gets_its_step_and_is_unfinished_until_its_end() {
		let root = scratch_dir("progress-lesson-plan");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Machine Learning Foundations" })).unwrap()["id"].str_or_empty().to_owned();
		let chat_id = app.stores.chats.create_chat("Regularization", Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		app.stores.chats.save_tree(&chat_id, &tree()).unwrap();
		let row = |app: &App| progress_for(app, space_id.as_str(), None).unwrap().unwrap()["lessons"].items().iter().find(|l| l["chatId"].as_str() == Some(chat_id.as_str())).unwrap().clone();

		let r = row(&app);
		assert_eq!((r["step"].clone(), r["unfinished"].clone(), r.get("deadlineId")), (json!({ "done": 0, "total": 3 }), json!(true), None), "nothing shown yet");
		let stopped = [vec![asked("reg")], ended("c1", "reg"), opener_after("reg", "cv")].concat();
		let going = [stopped, vec![kept_going("c1")]].concat();
		app.stores.chats.save_messages(&chat_id, &going).unwrap();
		let r = row(&app);
		assert_eq!((r["step"].clone(), r["unfinished"].clone()), (json!({ "done": 1, "total": 3 }), json!(true)), "on the second topic, the first one ticked");
		app.stores.chats.save_messages(&chat_id, &[going, ended("c2", "cv"), vec![asked("gd")], ended("c3", "gd")].concat()).unwrap();
		let r = row(&app);
		assert_eq!((r["step"].clone(), r.get("unfinished")), (json!({ "done": 3, "total": 3 }), None), "reached its end, every step ticked");
	}

	#[test]
	fn a_homework_lesson_is_never_the_deadlines_study_session() {
		let root = scratch_dir("progress-homework");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		let deadline_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "HW6", "kind": "homework", "date": "2099-01-15" })).unwrap()["id"].str_or_empty().to_owned();
		let homework = app.stores.chats.create_chat("HW6", Some("homework"), Some(&space_id), Some(&deadline_id), &[]).unwrap()["id"].str_or_empty().to_owned();
		let d = midterm(&app, &space_id, &deadline_id);
		assert_eq!(d.get("continueStudy"), None, "Study would reopen the homework");
		assert_eq!(d["continueHomework"], json!(homework));
		app.stores.chats.save_messages(&homework, &ended("c1", "reg")).unwrap();
		assert_eq!(midterm(&app, &space_id, &deadline_id).get("studyEndedToday"), None, "homework is not studying");

		let study = app.stores.chats.create_chat("Study for HW6", Some("study"), Some(&space_id), Some(&deadline_id), &[]).unwrap()["id"].str_or_empty().to_owned();
		let d = midterm(&app, &space_id, &deadline_id);
		assert_eq!(d["continueStudy"]["chatId"], json!(study));
		assert_eq!(d["continueHomework"], json!(homework));
	}

	#[test]
	fn study_continues_the_deadlines_lesson_worked_in_last() {
		let root = scratch_dir("progress-last-worked");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		let deadline_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "Midterm", "kind": "exam", "date": "2099-01-15" })).unwrap()["id"].str_or_empty().to_owned();
		let lesson = |title: &str| {
			// Each lesson's time is its own clock tick.
			clock::advance(5);
			let id = app.stores.chats.create_chat(title, Some("study"), Some(&space_id), Some(&deadline_id), &[]).unwrap()["id"].str_or_empty().to_owned();
			app.stores.chats.save_tree(&id, &tree()).unwrap();
			id
		};
		let (study, practice) = (lesson("Study for Midterm"), lesson("Practice test"));
		assert_eq!(midterm(&app, &space_id, &deadline_id)["continueStudy"]["chatId"], json!(practice), "the practice test, made and worked in last");
		clock::advance(5);
		app.stores.chats.save_messages(&study, &[]).unwrap();
		assert_eq!(midterm(&app, &space_id, &deadline_id)["continueStudy"]["chatId"], json!(study), "back in the older one");
		let unfinished = |app: &App| progress_for(app, space_id.as_str(), None).unwrap().unwrap()["lessons"].items().iter().filter(|l| l["unfinished"].truthy()).count();
		assert_eq!(unfinished(&app), 2, "both stay to go back to");
	}

	#[test]
	fn a_practice_lesson_with_a_solved_problem_and_no_quiz_is_not_unfinished() {
		let root = scratch_dir("progress-practice-solved");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		let chat_id = app.stores.chats.create_chat("Recurrences", Some("practice"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let row = |app: &App| progress_for(app, space_id.as_str(), None).unwrap().unwrap()["lessons"].items()[0].clone();
		assert_eq!(row(&app)["unfinished"], json!(true), "nothing done yet");
		app.stores.chats.save_messages(&chat_id, &hinted("1", "rec", "n_rec")).unwrap();
		let r = row(&app);
		assert_eq!((r["answered"].clone(), r.get("unfinished")), (json!(1), None), "a problem solved with hints counts as answered");
	}

	/// A space with one lesson, whose problem was saved with the name of the fact `n_rec`. Returns
	/// the ids of the space and the lesson.
	fn problem_saved_by_name(app: &App) -> (String, String) {
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		let chat_id = app.stores.chats.create_chat("Recurrences", Some("practice"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		app.stores.chats.save_messages(&chat_id, &hinted("1", "rec", "recurrence relations")).unwrap();
		(space_id, chat_id)
	}

	fn save_the_fact(app: &App, space_id: &str) {
		let fact = json!({ "id": "n_rec", "name": "Recurrence relations", "statement": "They unroll.", "aliases": [], "createdAt": "t", "provenance": [] });
		app.stores.graphs.append(Some(space_id), Ledger::Nodes, &fact).unwrap();
	}

	/// How many answers count for the space's one fact.
	fn answers_of_the_fact(app: &App, space_id: &str) -> usize {
		progress_for(app, space_id, None).unwrap().unwrap()["facts"][0]["answers"].items().len()
	}

	#[test]
	fn a_problem_saved_with_a_facts_name_counts_for_that_fact() {
		let root = scratch_dir("progress-target-names");
		let app = test_app(&root);
		let (space_id, chat_id) = problem_saved_by_name(&app);
		progress_for(&app, space_id.as_str(), None).unwrap();
		save_the_fact(&app, &space_id);
		assert_eq!(answers_of_the_fact(&app, &space_id), 1, "the lesson was read before its fact was made");

		let topic = json!({ "id": "tpc_rec", "name": "Recurrences", "members": ["n_rec"] });
		app.stores.graphs.append(Some(&space_id), Ledger::Topics, &json!({ "at": "t", "topics": [topic] })).unwrap();
		let progress = progress_for(&app, space_id.as_str(), None).unwrap().unwrap();
		assert_eq!(space_mistakes(&app, &space_id, &progress).unwrap()[0]["topicIds"], json!(["tpc_rec"]));
		assert_eq!(lesson_answered_topics(&app, &chat_id, None, &Json::Null).unwrap().counts, [("tpc_rec".to_owned(), 1)]);

		let named = json!(["recurrence relations", "n_rec", "gone"]);
		assert_eq!(named_facts(&named, &[json!({ "id": "n_rec", "name": "Recurrence relations" })]), [json!("n_rec"), json!("gone")], "a fact named twice counts once");
	}

	#[test]
	fn a_lesson_with_no_new_answer_is_not_counted_against_its_space() {
		let root = scratch_dir("progress-nothing-new");
		let app = test_app(&root);
		let (space_id, chat_id) = problem_saved_by_name(&app);
		save_the_fact(&app, &space_id);
		let topic = json!({ "id": "tpc_rec", "name": "Recurrences", "members": ["n_rec"] });
		app.stores.graphs.append(Some(&space_id), Ledger::Topics, &json!({ "at": "t", "topics": [topic] })).unwrap();
		let hour = 60 * 60_000;
		let (before, after) = (time::iso(clock::now_ms() - hour), time::iso(clock::now_ms() + hour));
		// A folder in the file's place reads as an error on every system.
		let (facts, away) = (app.paths.spaces.join(&space_id).join("graph").join("nodes.jsonl"), root.join("nodes.jsonl"));
		std::fs::rename(&facts, &away).unwrap();
		std::fs::create_dir(&facts).unwrap();
		let answered = |since: &str| lesson_answered_topics(&app, &chat_id, Some(since), &Json::Null);
		let sent = answered(&after).unwrap();
		assert!(sent.counts.is_empty() && sent.left.is_empty(), "everything was sent, so the graph is not read");
		assert!(answered(&before).is_err(), "a new answer needs the graph");

		let given = "2026-11-10T10:00:00.000Z";
		let explained = vec![
			json!({ "role": "assistant", "id": "m-2", "content": [{ "type": "toolCall", "id": "e-1", "name": "explain", "arguments": { "nodeId": "rec", "question": "Why does it unroll?" } }], "timestamp": clock::now_ms() }),
			json!({ "role": "toolResult", "toolCallId": "e-1", "toolName": "explain", "details": { "kind": "explain", "answer": "Each step is the same.", "answeredAt": given }, "isError": false, "timestamp": clock::now_ms() }),
		];
		app.stores.chats.save_messages(&chat_id, &[hinted("1", "rec", "recurrence relations"), explained].concat()).unwrap();
		assert_eq!(answered(&after).unwrap().left, [answer_key("e-1", given)], "an answer waits for its grade");

		std::fs::remove_dir(&facts).unwrap();
		std::fs::rename(&away, &facts).unwrap();
		assert_eq!(answered(&before).unwrap().counts, [("tpc_rec".to_owned(), 1)]);
	}

	#[test]
	fn a_lesson_read_while_its_graph_could_not_be_counts_for_its_facts_once_it_can() {
		let root = scratch_dir("progress-graph-back");
		let app = test_app(&root);
		let (space_id, _) = problem_saved_by_name(&app);
		save_the_fact(&app, &space_id);
		// A folder in the file's place reads as an error on every system.
		let (facts, away) = (app.paths.spaces.join(&space_id).join("graph").join("nodes.jsonl"), root.join("nodes.jsonl"));
		std::fs::rename(&facts, &away).unwrap();
		std::fs::create_dir(&facts).unwrap();
		assert!(progress_for(&app, space_id.as_str(), None).is_err());
		assert_eq!(space_reviews(&app, space_id.as_str()).answers.len(), 1, "the lesson itself reads");

		std::fs::remove_dir(&facts).unwrap();
		std::fs::rename(&away, &facts).unwrap();
		assert_eq!(answers_of_the_fact(&app, &space_id), 1);
	}

	#[test]
	fn a_path_topic_finished_today_in_an_older_lesson_moves_the_path_on() {
		let root = scratch_dir("progress-older-path-lesson");
		let app = test_app(&root);
		let now = clock::now_ms();
		let (today, before) = (local_day(now), now - 2 * 86_400_000);
		let topics = json!([{ "id": "pth_git", "name": "Git", "covers": "Commits." }, { "id": "pth_http", "name": "HTTP", "covers": "Methods." }]);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Backend", "path": { "goal": "backend", "topics": topics } })).unwrap()["id"].str_or_empty().to_owned();
		let plan = json!({ "nodes": [{ "id": "pth_git", "title": "Git" }, { "id": "pth_http", "title": "HTTP" }], "edges": [] });
		let chat_id = app.stores.chats.import_talk_chat("Git", &time::iso(before), &json!({ "spaceId": space_id, "tree": plan })).unwrap()["id"].str_or_empty().to_owned();
		for (problem, stopped_at, next, studied) in [("old", before, "pth_git", None), ("today", now, "pth_http", Some("pth_git"))] {
			app.stores.chats.save_messages(&chat_id, &hinted_at(problem, "pth_git", "n_git", stopped_at)).unwrap();
			let path = progress_for(&app, space_id.as_str(), Some(&today)).unwrap().unwrap()["path"].clone();
			assert_eq!((path["topics"][0]["status"].as_str(), path["nextId"].as_str()), (Some("shaky"), Some(next)));
			// The rest of the older plan was not reached today.
			assert_eq!(studied_on(&app, &space_id, &today), studied.into_iter().map(str::to_owned).collect::<HashSet<String>>());
		}
	}

	#[test]
	fn a_plan_ended_marker_closes_unfinished_status() {
		let root = scratch_dir("progress-plan-ended");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Machine Learning Foundations" })).unwrap()["id"].str_or_empty().to_owned();
		let chat_id = app.stores.chats.create_chat("Regularization", Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		app.stores.chats.save_tree(&chat_id, &tree()).unwrap();
		let row = |app: &App| progress_for(app, space_id.as_str(), None).unwrap().unwrap()["lessons"].items().iter().find(|l| l["chatId"].as_str() == Some(chat_id.as_str())).unwrap().clone();
		assert_eq!(row(&app)["unfinished"], json!(true));
		let ended = json!({ "role": "custom", "customType": "plan-ended", "content": "[Plan ended]", "display": false, "details": {} });
		app.stores.chats.save_messages(&chat_id, &[ended]).unwrap();
		assert_eq!(row(&app).get("unfinished"), None, "ending the plan clears unfinished");
	}

	/// A problem on `node` the learner solved with hints, ending the topic now.
	pub(in crate::graph) fn hinted(n: &str, node: &str, fact: &str) -> Vec<Json> {
		hinted_at(n, node, fact, clock::now_ms())
	}

	pub(in crate::graph) fn hinted_at(n: &str, node: &str, fact: &str, at_ms: i64) -> Vec<Json> {
		let stop = json!({ "kind": "topic", "nodeId": node, "activeMinutes": 2, "at": time::iso(at_ms) });
		vec![
			json!({ "role": "assistant", "id": format!("m-{n}"), "content": [{ "type": "toolCall", "id": format!("p-{n}"), "name": "problem", "arguments": { "nodeId": node, "mode": "composition", "target": [fact], "statement": "Work it out." } }], "timestamp": clock::now_ms() }),
			json!({ "role": "toolResult", "toolCallId": format!("p-{n}"), "toolName": "problem", "isError": false, "timestamp": clock::now_ms() }),
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": format!("c-{n}"), "name": "conclude", "arguments": { "outcome": "solvedWithHints", "verdict": "Solid now." } }], "timestamp": clock::now_ms() }),
			json!({ "role": "toolResult", "toolCallId": format!("c-{n}"), "toolName": "conclude", "details": { "stop": stop }, "isError": false, "timestamp": clock::now_ms() }),
		]
	}
}
