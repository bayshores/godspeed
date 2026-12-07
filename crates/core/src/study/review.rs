//! Questions from earlier: a topic the learner got right comes back later as one question, which
//! godspeed asks by itself while the teacher reads or writes, and grades itself.
//! Scheduling uses FSRS-lite memory stability (`memory.rs`): well-timed right answers grow
//! stability, a miss drops stability so the topic comes back in 1–2 days, and an approaching
//! deadline shortens the interval. Days are local calendar days of the app clock. Skipping changes
//! nothing.

use std::collections::{HashMap, HashSet};

use gs_base::time;
use gs_json::{Json, Obj, json};

use crate::messages::role::{Role, is_custom};
use super::memory::{MemoryOutcome, local_day_of, memory_state, review_interval};
use super::progress::{answer_outcome, days_between};
use super::topic_end::{ended_topics, lesson_stop, shown_openers, sitting_start};
use crate::contracts::chat::{ChatKind, TOPIC_DONE_TOOL};
use crate::messages::lesson_markers::PLAN_ENDED;
use crate::messages::native_messages::{active_problem_of, dangling_question_of, is_cut_reply};
use crate::messages::pending::is_question_tool;
use crate::messages::tool_calls;
use crate::session::plan::plan_running_now;
use crate::session::question_core::normalize_quiz_type;
use crate::spaces::today_note::local_day;

/// At most this many questions from earlier a local day per space.
const PER_DAY: usize = 3;
/// Preferred cooldown in days before repeating the exact same question when another exists.
const SHOWN_DAYS: i64 = 7;
/// Minimum days before falling back to re-asking a topic's sole (or missed) question.
const FALLBACK_RETRY_DAYS: i64 = 1;
/// With the session's deadline this close, only topics it covers come back.
const CLOSE_DEADLINE_DAYS: i64 = 2;
/// The quiz fields a question from earlier keeps: what the card shows and the window grades.
const QUIZ_FIELDS: [&str; 5] = ["question", "options", "correctAnswer", "explanation", "multiSelect"];

/// A topic is due once its rest reaches its scheduled interval.
fn due(rest: i64, gap: i64) -> bool {
	rest >= gap
}

/// How far past its interval a due topic is; the most urgent comes first.
fn urgency(rest: i64, gap: i64) -> f64 {
	rest as f64 / gap.max(1) as f64
}

/// Each topic's counted answers by node id, `(local day, outcome)` oldest first. `answers` are the
/// graded answers of the space's lessons (collect_answers) and `outcomes` their problems
/// (practice_outcomes). A right quiz or review is `Right`; a wrong one or I don't know is `Missed`.
/// A problem solved is `Right`, solved with hints at R0 to R2 is `Hinted`, moved on or given up is
/// `Missed`. Predictions, dismissals and problems that needed more hints never count.
fn counted_answers(answers: &[Json], outcomes: &[Json]) -> HashMap<String, Vec<(String, MemoryOutcome)>> {
	let mut timed: Vec<(i64, String, MemoryOutcome)> = Vec::new();
	let mut push = |node: &Json, at: &Json, outcome: MemoryOutcome| {
		if let (Some(node), Some(ms)) = (node.as_str().filter(|n| !n.is_empty()), at.as_str().and_then(time::parse_date)) {
			timed.push((ms, node.to_owned(), outcome));
		}
	};
	for a in answers.iter().filter(|a| a["tool"].as_str() != Some("problem")) {
		if let Some(outcome) = MemoryOutcome::from_answer(a["outcome"].str_or_empty()) {
			push(&a["nodeId"], &a["answeredAt"], outcome);
		}
	}
	for o in outcomes {
		match (o["outcome"].as_str(), o["rung"].as_str()) {
			(Some("solved"), _) => push(&o["nodeId"], &o["at"], MemoryOutcome::Right),
			(Some("solvedWithHints"), Some("R0" | "R1" | "R2")) => push(&o["nodeId"], &o["at"], MemoryOutcome::Hinted),
			(Some("movedOn" | "surrendered"), _) => push(&o["nodeId"], &o["at"], MemoryOutcome::Missed),
			_ => {}
		}
	}
	timed.sort_by_key(|(ms, _, _)| *ms);
	let mut out: HashMap<String, Vec<(String, MemoryOutcome)>> = HashMap::new();
	for (ms, node, outcome) in timed {
		out.entry(node).or_default().push((local_day(ms), outcome));
	}
	out
}

/// The key of a question from earlier: the lesson and the call it came from.
pub fn item_key(of: &Json) -> String {
	format!("{}:{}", of["chatId"].str_or_empty(), of["toolCallId"].str_or_empty())
}

/// The fields a question from earlier keeps of its quiz.
fn quiz_copy(args: &Json) -> Json {
	let mut quiz = Obj::new();
	for key in QUIZ_FIELDS {
		if let Some(v) = args.get(key) {
			quiz.insert(key, v.clone());
		}
	}
	Json::Obj(quiz)
}

/// The questions from earlier one lesson holds, in record order: every stored topic_done's
/// `review` (standalone by definition, it needs no flag), and every Study check quiz marked
/// `standalone` that he answered right. Each is `{of: {chatId, messageId, toolCallId}, nodeId,
/// quiz}`.
pub fn review_items(chat_id: &str, messages: &[Json]) -> Vec<Json> {
	let mut calls: HashMap<&str, (&Json, &Json)> = HashMap::new();
	let mut out = Vec::new();
	for m in messages {
		match Role::of(m) {
			Some(Role::Assistant) => {
				for block in tool_calls(m) {
					calls.insert(block["id"].str_or_empty(), (&m["id"], &block["arguments"]));
				}
			}
			Some(Role::ToolResult) if !m["isError"].truthy() => {
				let call_id = m["toolCallId"].str_or_empty();
				let Some(&(message_id, args)) = calls.get(call_id) else { continue };
				let (node, quiz) = match m["toolName"].as_str() {
					Some(TOPIC_DONE_TOOL) if args["review"].as_obj().is_some() => (args["review"]["nodeId"].as_str().or(args["nodeId"].as_str()), &args["review"]),
					// A quiz that carries a keep earned his sentence, so it never comes back itself.
					Some("quiz") if args["standalone"] == Json::Bool(true) && normalize_quiz_type(&args["type"]) == Some("check") && args["keep"].is_null() && answer_outcome(&m["details"]) == Some("right") => (args["nodeId"].as_str(), args),
					_ => continue,
				};
				let Some(node) = node.filter(|n| !n.is_empty()) else { continue };
				out.push(json!({ "of": { "chatId": chat_id, "messageId": message_id, "toolCallId": call_id }, "nodeId": node, "quiz": quiz_copy(quiz) }));
			}
			_ => {}
		}
	}
	out
}

/// The topics a Study lesson will still teach: its plan's nodes that did not end on a topic stop.
pub fn teaching_topics(record: &Json) -> HashSet<String> {
	let ended = ended_topics(record["messages"].items());
	record["tree"]["nodes"].items().iter().filter_map(|n| n["id"].as_str()).filter(|id| !ended.contains(*id)).map(str::to_owned).collect()
}

/// What the schedule reads about one space.
pub struct ReviewSpace<'a> {
	/// The learner's local day, `YYYY-MM-DD`.
	pub today: &'a str,
	/// The space's topics in space order: progress topics (`id`, `name`, `ungrouped`).
	pub topics: &'a [Json],
	/// The links between its topics (`from`, `to`).
	pub links: &'a [Json],
	/// Its deadlines: progress deadlines (`id`, `daysUntil`, `done`, `topicIds`).
	pub deadlines: &'a [Json],
	/// Every graded answer of its lessons (collect_answers), questions from earlier included.
	pub answers: &'a [Json],
	/// Every problem outcome of its lessons (practice_outcomes).
	pub outcomes: &'a [Json],
	/// Every question from earlier its lessons hold (review_items).
	pub items: &'a [Json],
}

/// The sitting that asks: the topics its session will still teach (teaching_topics), the
/// session's deadline, and the questions skipped in this sitting (item_key).
pub struct ReviewSitting<'a> {
	pub teaching: &'a HashSet<String>,
	pub deadline_id: Option<&'a str>,
	pub skipped: &'a HashSet<String>,
}

/// A due topic with the question it would ask.
struct Pick<'a> {
	urgency: f64,
	links_in: bool,
	order: usize,
	topic: &'a Json,
	item: &'a Json,
}

/// The questions from earlier to ask now, the next one first: due topics of the space that this
/// session will not teach (only ones its deadline covers when that is 2 days away or less), each
/// with a usable question, the most urgent first; among ties, topics that link into this sitting's
/// topics go last, then space order. At most 3 a local day per space, so the ones answered today count.
/// Each is `{of, nodeId, topic, quiz}`.
pub fn pick_reviews(space: &ReviewSpace, sitting: &ReviewSitting) -> Vec<Json> {
	let today = space.today;
	let from_earlier = |a: &&Json| a["tool"].as_str() == Some("review");
	let asked_today = space.answers.iter().filter(from_earlier).filter(|a| local_day_of(&a["answeredAt"]).as_deref() == Some(today)).count();
	let left = PER_DAY.saturating_sub(asked_today);
	if left == 0 {
		return Vec::new();
	}
	let counted = counted_answers(space.answers, space.outcomes);
	// The days each question was shown: asked in its lesson, or again from earlier.
	let mut shown: HashMap<String, Vec<String>> = HashMap::new();
	for a in space.answers {
		if let Some(day) = local_day_of(&a["answeredAt"]) {
			shown.entry(item_key(a)).or_default().push(day);
		}
	}
	let missed_last = missed_last(space.answers);
	let open = |d: &&Json| !d["done"].truthy();
	let close: Option<HashSet<&str>> = sitting
		.deadline_id
		.and_then(|id| space.deadlines.iter().filter(open).find(|d| d["id"].as_str() == Some(id)))
		.filter(|d| d["daysUntil"].as_i64().is_some_and(|n| (0..=CLOSE_DEADLINE_DAYS).contains(&n)))
		.map(|d| d["topicIds"].items().iter().filter_map(Json::as_str).collect());
	let covering = |id: &str| -> Option<i64> {
		space.deadlines.iter().filter(open).filter(|d| d["topicIds"].items().iter().any(|t| t.as_str() == Some(id))).filter_map(|d| d["daysUntil"].as_i64()).filter(|n| *n >= 1).min()
	};
	let mut picks: Vec<Pick> = Vec::new();
	for (order, topic) in space.topics.iter().enumerate() {
		let Some(id) = topic["id"].as_str() else { continue };
		if topic["ungrouped"].truthy() || sitting.teaching.contains(id) || close.as_ref().is_some_and(|c| !c.contains(id)) {
			continue;
		}
		let Some(state) = counted.get(id).and_then(|answers| memory_state(answers)).filter(|s| s.has_right) else { continue };
		let (rest, gap) = (days_between(&state.last_day, today), review_interval(&state, covering(id)));
		if !due(rest, gap) {
			continue;
		}
		let Some(item) = usable_item(space.items, id, today, &shown, missed_last.get(id), sitting.skipped) else { continue };
		let links_in = space.links.iter().any(|l| l["from"].as_str() == Some(id) && l["to"].as_str().is_some_and(|to| sitting.teaching.contains(to)));
		picks.push(Pick { urgency: urgency(rest, gap), links_in, order, topic, item });
	}
	picks.sort_by(|a, b| b.urgency.total_cmp(&a.urgency).then(a.links_in.cmp(&b.links_in)).then(a.order.cmp(&b.order)));
	picks
		.into_iter()
		.take(left)
		.map(|p| json!({ "of": p.item["of"].clone(), "nodeId": p.item["nodeId"].clone(), "topic": p.topic["name"].clone(), "quiz": p.item["quiz"].clone() }))
		.collect()
}

/// The local day a topic comes back from earlier, by the same FSRS-lite memory state and interval
/// `pick_reviews` uses. `deadline_days` is the nearest open deadline covering it. None until a day
/// was right. `answers` and `outcomes` are as in ReviewSpace.
pub fn next_review_day(answers: &[Json], outcomes: &[Json], topic_id: &str, deadline_days: Option<i64>) -> Option<String> {
	let counted = counted_answers(answers, outcomes);
	let state = memory_state(counted.get(topic_id)?).filter(|s| s.has_right)?;
	let mut parts = state.last_day.split('-').map(|p| p.parse::<i64>().unwrap_or(0));
	let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
	let (y, m, d) = time::civil_from_days(time::days_from_civil(y, m, d) + review_interval(&state, deadline_days));
	Some(format!("{y}-{m:02}-{d:02}"))
}

/// The question each topic missed the last time it came back from earlier, by node id.
fn missed_last(answers: &[Json]) -> HashMap<&str, String> {
	let mut from_earlier: Vec<&Json> = answers.iter().filter(|a| a["tool"].as_str() == Some("review")).collect();
	from_earlier.sort_by_key(|a| a["answeredAt"].as_str().and_then(time::parse_date).unwrap_or(i64::MIN));
	let mut out: HashMap<&str, String> = HashMap::new();
	for a in from_earlier {
		let Some(node) = a["nodeId"].as_str() else { continue };
		if a["outcome"].as_str() == Some("right") {
			out.remove(node);
		} else {
			out.insert(node, item_key(a));
		}
	}
	out
}

/// The topics that can come back as questions from earlier: any topic with at least one stored
/// review item (missing a topic's sole question never disables spaced repetition for that topic).
pub fn reviewable_topics(items: &[Json]) -> HashSet<String> {
	items.iter().filter_map(|item| item["nodeId"].as_str()).map(str::to_owned).collect()
}

/// The topic's question to ask: never one skipped in this sitting. Prefers a question not missed
/// last time and not shown in the last 7 days (longest-ago shown first). When no fresh alternative
/// exists (e.g., the topic's sole question was missed and is now due again after 1–2 days), falls
/// back to any unskipped question shown at least `FALLBACK_RETRY_DAYS` ago.
fn usable_item<'a>(items: &'a [Json], node: &str, today: &str, shown: &HashMap<String, Vec<String>>, missed_last: Option<&String>, skipped: &HashSet<String>) -> Option<&'a Json> {
	let last_shown = |item: &Json| shown.get(&item_key(&item["of"])).and_then(|days| days.iter().max().cloned());
	let candidates: Vec<&Json> = items
		.iter()
		.filter(|item| item["nodeId"].as_str() == Some(node) && !skipped.contains(&item_key(&item["of"])))
		.collect();
	let preferred = candidates
		.iter()
		.copied()
		.filter(|item| {
			let key = item_key(&item["of"]);
			missed_last != Some(&key) && last_shown(item).is_none_or(|day| days_between(&day, today) >= SHOWN_DAYS)
		})
		.min_by_key(|item| last_shown(item));
	preferred.or_else(|| {
		candidates
			.into_iter()
			.filter(|item| last_shown(item).is_none_or(|day| days_between(&day, today) >= FALLBACK_RETRY_DAYS))
			.min_by_key(|item| last_shown(item))
	})
}

/// An assistant message that finished a reply (not cut by error/abort and not an intermediate
/// tool-use step).
fn is_final_reply(m: &Json) -> bool {
	Role::Assistant.is(m) && !is_cut_reply(m) && m["stopReason"].as_str() != Some("toolUse")
}

/// Whether godspeed may ask a question from earlier in this session now. `busy`: a turn is
/// running. Only in a Chat session, with no waiting question or open problem.
///
/// While a plan is running, opens during the sitting's first wait (at the sitting's start, or
/// after the learner's first input on a return, until the teacher's reply lands), with no opener
/// or stop open. In a plain chat with no running plan, opens once idle after the first completed
/// assistant reply if no review has been answered and no plan was ended in this chat.
pub fn review_window_open(record: &Json, now_ms: i64, busy: bool) -> bool {
	let messages = record["messages"].items();
	if ChatKind::of(record) != ChatKind::Chat || dangling_question_of(messages).is_some() || active_problem_of(messages).is_some() {
		return false;
	}
	if plan_running_now(record) {
		if !busy {
			return false;
		}
		if shown_openers(messages).values().any(|o| o.get("answer").is_none()) || lesson_stop(messages, Some(&record["tree"]), None).is_some_and(|s| !s["keptGoing"].truthy()) {
			return false;
		}
		let times: Vec<f64> = messages.iter().filter_map(|m| m["timestamp"].as_f64()).collect();
		let start = sitting_start(&times, now_ms as f64);
		let sitting: Vec<&Json> = messages.iter().filter(|m| m["timestamp"].as_f64().is_some_and(|t| t >= start)).collect();
		return match sitting.iter().position(|m| is_input(m)) {
			Some(first) => !sitting[first + 1..].iter().any(|m| Role::Assistant.is(m)),
			None => true,
		};
	}
	!busy
		&& !messages.iter().any(|m| is_custom(m, "review") || is_custom(m, PLAN_ENDED))
		&& messages.iter().filter(|m| is_final_reply(m)).count() == 1
		&& messages.last().is_some_and(is_final_reply)
}

/// A message that carries his input: his words, an answer, the go-ahead or an opener answer.
fn is_input(m: &Json) -> bool {
	match Role::of(m) {
		Some(Role::User) => true,
		Some(Role::ToolResult) => is_question_tool(m["toolName"].str_or_empty()),
		Some(Role::Custom) => matches!(m["customType"].as_str(), Some("practice-next" | "teach-me" | "opener-answer")),
		_ => false,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Local noon on `day`, so its local day is `day` in every time zone.
	fn noon(day: &str) -> String {
		format!("{day}T12:00:00")
	}

	fn right(days: &[&str]) -> Vec<(String, MemoryOutcome)> {
		days.iter().map(|d| ((*d).to_owned(), MemoryOutcome::Right)).collect()
	}

	fn standing(answers: &[(String, MemoryOutcome)], today: &str, deadline_days: Option<i64>) -> (i64, i64, f64) {
		let state = memory_state(answers).unwrap();
		let (rest, gap) = (days_between(&state.last_day, today), review_interval(&state, deadline_days));
		(rest, gap, urgency(rest, gap))
	}

	#[test]
	fn gradient_descent_is_due_early_because_of_the_midterm() {
		let answers = right(&["2026-10-20", "2026-10-22", "2026-10-27", "2026-11-05"]);
		let (rest, gap_mid, _) = standing(&answers, "2026-11-11", Some(7));
		assert_eq!((rest, gap_mid), (6, 3));
		assert!(due(rest, gap_mid));
		let (_, gap_none, _) = standing(&answers, "2026-11-11", None);
		assert!(!due(rest, gap_none), "without the Midterm it waits for its full FSRS interval ({gap_none}d)");
	}

	#[test]
	fn a_miss_after_months_right_comes_back_within_two_days() {
		let mut answers = right(&["2026-05-01", "2026-05-03", "2026-05-07", "2026-05-15", "2026-05-31", "2026-07-02", "2026-09-04"]);
		let before = memory_state(&answers).unwrap();
		assert!(review_interval(&before, None) >= 30);
		answers.push(("2026-11-10".to_owned(), MemoryOutcome::Missed));
		let after = memory_state(&answers).unwrap();
		let gap = review_interval(&after, None);
		assert!(gap <= 2, "expected 1-2 days after miss, got {gap}");
		assert!(due(days_between("2026-11-10", "2026-11-12"), gap), "back within 2 days, not months later");
	}

	#[test]
	fn the_last_answer_of_a_day_decides_it_and_never_right_is_not_scheduled() {
		let only_wrong = memory_state(&[("2026-11-01".to_owned(), MemoryOutcome::Missed)]).unwrap();
		assert!(!only_wrong.has_right);
		let day = vec![
			("2026-11-01".to_owned(), MemoryOutcome::Right),
			("2026-11-03".to_owned(), MemoryOutcome::Right),
			("2026-11-03".to_owned(), MemoryOutcome::Missed),
		];
		let state = memory_state(&day).unwrap();
		assert!(!state.last_right);
		assert!(review_interval(&state, None) <= 2);
		assert_eq!(review_interval(&memory_state(&right(&["2026-11-01"])).unwrap(), Some(30)), 2, "deadline clamp never raises an interval");
	}

	fn quiz_answer(node: &str, day: &str, outcome: &str) -> Json {
		json!({ "chatId": "old", "toolCallId": format!("q-{node}-{day}"), "tool": "quiz", "nodeId": node, "outcome": outcome, "answeredAt": noon(day) })
	}

	fn from_earlier(item: &Json, day: &str, outcome: &str) -> Json {
		json!({ "chatId": item["of"]["chatId"], "toolCallId": item["of"]["toolCallId"], "tool": "review", "nodeId": item["nodeId"], "outcome": outcome, "answeredAt": noon(day) })
	}

	fn item(node: &str, call: &str) -> Json {
		json!({ "of": { "chatId": "old", "messageId": format!("m-{call}"), "toolCallId": call }, "nodeId": node, "quiz": { "question": format!("{node}?") } })
	}

	fn topic(id: &str, name: &str) -> Json {
		json!({ "id": id, "name": name })
	}

	/// The demo space: Bayes' rule (Lecture 2), Eigenvalues (Lecture 3), Gradient descent (Lecture
	/// 4, on the Midterm), then the Midterm's new topics.
	fn demo_topics() -> Vec<Json> {
		vec![topic("bayes", "Bayes' rule"), topic("eig", "Eigenvalues"), topic("gd", "Gradient descent"), topic("reg", "Regularization"), topic("cv", "Cross-validation"), topic("ms", "Model selection")]
	}

	fn demo_links() -> Vec<Json> {
		vec![json!({ "from": "gd", "to": "reg" }), json!({ "from": "reg", "to": "cv" }), json!({ "from": "cv", "to": "ms" })]
	}

	fn midterm(today: &str) -> Vec<Json> {
		json!([{ "id": "mid", "daysUntil": days_between(today, "2026-11-18"), "done": false, "topicIds": ["gd", "reg", "cv", "ms"] }]).as_arr().unwrap().clone()
	}

	fn past_answers() -> Vec<Json> {
		let mut out: Vec<Json> = ["2026-10-08", "2026-10-10", "2026-10-14", "2026-10-22"].iter().map(|d| quiz_answer("eig", d, "right")).collect();
		out.extend([("2026-10-21", "right"), ("2026-10-23", "right"), ("2026-10-29", "wrong"), ("2026-11-02", "right")].iter().map(|(d, o)| quiz_answer("bayes", d, o)));
		out.extend(["2026-10-20", "2026-10-22", "2026-10-27", "2026-11-05"].iter().map(|d| quiz_answer("gd", d, "right")));
		out
	}

	fn picked_topics(picks: &[Json]) -> Vec<&str> {
		picks.iter().map(|p| p["nodeId"].as_str().unwrap()).collect()
	}

	fn pick(today: &str, answers: &[Json], outcomes: &[Json], items: &[Json], teaching: &[&str]) -> Vec<Json> {
		let (topics, links, deadlines) = (demo_topics(), demo_links(), midterm(today));
		let space = ReviewSpace { today, topics: &topics, links: &links, deadlines: &deadlines, answers, outcomes, items };
		let teaching: HashSet<String> = teaching.iter().map(|t| (*t).to_owned()).collect();
		pick_reviews(&space, &ReviewSitting { teaching: &teaching, deadline_id: Some("mid"), skipped: &HashSet::new() })
	}

	#[test]
	fn wednesday_asks_the_three_old_topics_most_urgent_first() {
		let items = [item("eig", "e1"), item("bayes", "b1"), item("gd", "g1")];
		let picks = pick("2026-11-11", &past_answers(), &[], &items, &["reg", "cv", "ms"]);
		assert_eq!(picks.len(), 3);
		assert_eq!(picked_topics(&picks)[0], "bayes");
		assert_eq!(picks[0], json!({ "of": items[1]["of"], "nodeId": "bayes", "topic": "Bayes' rule", "quiz": { "question": "bayes?" } }));
	}

	#[test]
	fn saturday_prefers_unmissed_and_fresh_questions_but_falls_back_when_sole_question_missed() {
		// Wednesday: Eigenvalues right, Bayes' rule missed, Gradient descent right; Regularization learned.
		let items = [item("eig", "e1"), item("bayes", "b1"), item("bayes", "b2"), item("gd", "g1"), item("gd", "g2"), item("reg", "r1")];
		let mut answers = past_answers();
		answers.extend([from_earlier(&items[0], "2026-11-11", "right"), from_earlier(&items[1], "2026-11-11", "wrong"), from_earlier(&items[3], "2026-11-11", "right")]);
		answers.push(quiz_answer("reg", "2026-11-11", "right"));
		let outcomes = [json!({ "nodeId": "reg", "outcome": "solvedWithHints", "rung": "R1", "at": noon("2026-11-11") })];
		let picks = pick("2026-11-14", &answers, &outcomes, &items, &["cv", "ms"]);
		assert_eq!(picks.len(), 3);
		let bayes_pick = picks.iter().find(|p| p["nodeId"] == json!("bayes")).unwrap();
		assert_eq!(bayes_pick["of"]["toolCallId"], json!("b2"), "prefers fresh question when another exists");
		let gd_pick = picks.iter().find(|p| p["nodeId"] == json!("gd")).unwrap();
		assert_eq!(gd_pick["of"]["toolCallId"], json!("g2"), "prefers question not shown in the last 7 days");
		// When a topic's ONLY question was missed on Nov 11, it still comes back on Nov 13 (no permanent ban).
		let sole_items = [item("bayes", "b1")];
		let sole_picks = pick("2026-11-13", &answers, &[], &sole_items, &[]);
		assert_eq!(picked_topics(&sole_picks), ["bayes"], "sole missed question returns after 2 days");
		assert_eq!(sole_picks[0]["of"]["toolCallId"], json!("b1"));
	}

	#[test]
	fn three_a_day_count_the_ones_answered_today() {
		let items = [item("eig", "e1"), item("bayes", "b1"), item("gd", "g1")];
		let mut answers = past_answers();
		answers.push(from_earlier(&items[1], "2026-11-11", "right"));
		assert_eq!(picked_topics(&pick("2026-11-11", &answers, &[], &items, &[])), ["gd", "eig"]);
		answers.push(from_earlier(&items[2], "2026-11-11", "right"));
		answers.push(json!({ "chatId": "x", "toolCallId": "y", "tool": "review", "nodeId": "zzz", "outcome": "wrong", "answeredAt": noon("2026-11-11") }));
		assert!(pick("2026-11-11", &answers, &[], &items, &[]).is_empty());
	}

	#[test]
	fn the_session_skips_what_it_teaches_and_a_close_deadline_keeps_its_own_topics() {
		let items = [item("eig", "e1"), item("bayes", "b1"), item("gd", "g1")];
		assert_eq!(picked_topics(&pick("2026-11-11", &past_answers(), &[], &items, &["gd"])), ["bayes", "eig"]);
		assert_eq!(picked_topics(&pick("2026-11-16", &past_answers(), &[], &items, &[])), ["gd"], "the Midterm is 2 days away");
		let (topics, links, deadlines) = (demo_topics(), demo_links(), midterm("2026-11-16"));
		let answers = past_answers();
		let space = ReviewSpace { today: "2026-11-16", topics: &topics, links: &links, deadlines: &deadlines, answers: &answers, outcomes: &[], items: &items };
		let skipped: HashSet<String> = [item_key(&items[2]["of"])].into();
		let none = HashSet::new();
		assert!(pick_reviews(&space, &ReviewSitting { teaching: &none, deadline_id: Some("mid"), skipped: &skipped }).is_empty(), "a skipped question waits");
		assert_eq!(pick_reviews(&space, &ReviewSitting { teaching: &none, deadline_id: None, skipped: &none }).len(), 3, "not a Midterm session");
	}

	#[test]
	fn a_topic_needs_a_question_a_right_day_and_a_group() {
		let mut topics = demo_topics();
		topics[0].as_obj_mut().unwrap().insert("ungrouped", true);
		let items = [item("eig", "e1"), item("bayes", "b1")];
		let deadlines = midterm("2026-11-11");
		let answers = [past_answers(), vec![quiz_answer("cv", "2026-11-01", "wrong")]].concat();
		let none = HashSet::new();
		let space = ReviewSpace { today: "2026-11-11", topics: &topics, links: &[], deadlines: &deadlines, answers: &answers, outcomes: &[], items: &items };
		let picks = pick_reviews(&space, &ReviewSitting { teaching: &none, deadline_id: None, skipped: &none });
		assert_eq!(picked_topics(&picks), ["eig"], "Bayes' rule is ungrouped, Gradient descent has no question, Cross-validation was never right");
	}

	#[test]
	fn forty_due_topics_leave_13_unasked_before_a_test_9_days_away() {
		let topics: Vec<Json> = (0..40).map(|i| topic(&format!("t{i}"), &format!("T{i}"))).collect();
		let items: Vec<Json> = (0..40).map(|i| item(&format!("t{i}"), &format!("c{i}"))).collect();
		let long_ago = ["2026-01-01", "2026-01-03", "2026-01-07", "2026-01-15", "2026-01-31", "2026-03-04", "2026-05-07"];
		let mut answers: Vec<Json> = (0..40).flat_map(|i| long_ago.iter().map(move |d| quiz_answer(&format!("t{i}"), d, "right"))).collect();
		let mut asked: HashSet<String> = HashSet::new();
		for day in 0..9 {
			let today = time::iso((time::days_from_civil(2026, 11, 2) + day) * 86_400_000)[..10].to_owned();
			let deadlines = json!([{ "id": "test", "daysUntil": days_between(&today, "2026-11-11"), "done": false, "topicIds": topics.iter().map(|t| t["id"].clone()).collect::<Vec<_>>() }]);
			let none = HashSet::new();
			let space = ReviewSpace { today: &today, topics: &topics, links: &[], deadlines: deadlines.as_arr().unwrap(), answers: &answers, outcomes: &[], items: &items };
			let picks = pick_reviews(&space, &ReviewSitting { teaching: &none, deadline_id: None, skipped: &none });
			assert_eq!(picks.len(), 3, "{today}");
			for p in picks {
				let it = json!({ "of": p["of"], "nodeId": p["nodeId"] });
				answers.push(from_earlier(&it, &today, "right"));
				asked.insert(p["nodeId"].as_str().unwrap().to_owned());
			}
		}
		assert_eq!(40 - asked.len(), 13);
	}

	fn assistant(id: &str, call: &str, name: &str, args: Json) -> Json {
		json!({ "role": "assistant", "id": id, "content": [{ "type": "toolCall", "id": call, "name": name, "arguments": args }], "timestamp": 1 })
	}

	fn result(call: &str, name: &str, details: Json, is_error: bool) -> Json {
		json!({ "role": "toolResult", "toolCallId": call, "toolName": name, "details": details, "isError": is_error, "timestamp": 2 })
	}

	#[test]
	fn every_topic_with_a_stored_item_stays_reviewable() {
		let items = [item("bayes", "b1"), item("gd", "g1"), item("gd", "g2")];
		assert_eq!(reviewable_topics(&items), ["bayes".to_owned(), "gd".to_owned()].into());
	}

	#[test]
	fn items_are_stored_reviews_and_standalone_checks_answered_right() {
		let check = |standalone: bool| json!({ "type": "check", "nodeId": "reg", "question": "Q?", "options": [{ "label": "A" }], "correctAnswer": "A", "explanation": "E", "standalone": standalone, "details": "d" });
		let right = json!({ "kind": "quiz", "correct": true });
		let review = json!({ "type": "check", "nodeId": "reg", "question": "R?", "options": [{ "label": "B" }], "correctAnswer": "B", "explanation": "F", "multiSelect": false });
		let messages = [
			assistant("m1", "q1", "quiz", check(true)),
			result("q1", "quiz", right.clone(), false),
			assistant("m2", "q2", "quiz", check(false)),
			result("q2", "quiz", right.clone(), false),
			assistant("m3", "q3", "quiz", check(true)),
			result("q3", "quiz", json!({ "kind": "quiz", "correct": false }), false),
			assistant("m4", "q4", "quiz", json!({ "type": "predict", "nodeId": "reg", "standalone": true })),
			result("q4", "quiz", right, false),
			assistant("m5", "t1", "topic_done", json!({ "nodeId": "reg", "review": review })),
			result("t1", "topic_done", json!({ "part": "topic_done", "v": 1 }), false),
			assistant("m6", "t2", "topic_done", json!({ "nodeId": "cv", "review": review })),
			result("t2", "topic_done", json!({}), true),
			assistant("m7", "q7", "quiz", json!({ "type": "check", "nodeId": "reg", "question": "K?", "standalone": true, "keep": { "text": "Lambda prices large weights." } })),
			result("q7", "quiz", json!({ "kind": "quiz", "correct": true }), false),
		];
		let got = review_items("c", &messages);
		assert_eq!(got.len(), 2, "only a right standalone check with no keep and a stored review");
		assert_eq!(got[0], json!({ "of": { "chatId": "c", "messageId": "m1", "toolCallId": "q1" }, "nodeId": "reg", "quiz": { "question": "Q?", "options": [{ "label": "A" }], "correctAnswer": "A", "explanation": "E" } }));
		assert_eq!(got[1]["of"], json!({ "chatId": "c", "messageId": "m5", "toolCallId": "t1" }));
		assert_eq!(got[1]["quiz"]["multiSelect"], json!(false));
	}

	#[test]
	fn problems_count_by_rung_and_predictions_never() {
		let answers = [
			json!({ "tool": "quiz", "nodeId": "a", "outcome": "dontKnow", "answeredAt": noon("2026-11-02") }),
			json!({ "tool": "problem", "nodeId": "a", "outcome": "right", "answeredAt": noon("2026-11-03") }),
			json!({ "tool": "quiz", "nodeId": "a", "outcome": "right", "answeredAt": noon("2026-11-01") }),
		];
		let outcome = |o: &str, rung: Json, day: &str| json!({ "nodeId": "a", "outcome": o, "rung": rung, "at": noon(day) });
		let outcomes = [outcome("solvedWithHints", json!("R3"), "2026-11-04"), outcome("solvedWithHints", json!("R2"), "2026-11-05"), outcome("movedOn", Json::Null, "2026-11-06"), outcome("dismissed", Json::Null, "2026-11-07")];
		let counted = counted_answers(&answers, &outcomes);
		let days: Vec<(&str, MemoryOutcome)> = counted["a"].iter().map(|(d, r)| (d.as_str(), *r)).collect();
		assert_eq!(days, [("2026-11-01", MemoryOutcome::Right), ("2026-11-02", MemoryOutcome::Missed), ("2026-11-05", MemoryOutcome::Hinted), ("2026-11-06", MemoryOutcome::Missed)]);
	}

	fn tree() -> Json {
		json!({ "nodes": [{ "id": "reg", "title": "Regularization" }, { "id": "cv", "title": "Cross-validation" }], "edges": [] })
	}

	const NOW: i64 = 1_795_035_600_000;
	const MINUTE: i64 = 60_000;

	fn record(messages: Vec<Json>) -> Json {
		json!({ "kind": "study", "tree": tree(), "messages": messages })
	}

	fn at(m: Json, minutes_ago: i64) -> Json {
		let mut m = m;
		m.as_obj_mut().unwrap().insert("timestamp", NOW - minutes_ago * MINUTE);
		m
	}

	fn user(words: &str) -> Json {
		json!({ "role": "user", "content": words })
	}

	fn says(words: &str) -> Json {
		json!({ "role": "assistant", "content": [{ "type": "text", "text": words }] })
	}

	#[test]
	fn the_window_opens_in_a_sittings_first_wait() {
		let start = record(vec![at(user("Study for Midterm"), 1)]);
		assert!(review_window_open(&start, NOW, true), "the first reply is on its way");
		assert!(!review_window_open(&start, NOW, false), "the teacher is idle and teaching");
		let replied = record(vec![at(user("Study for Midterm"), 3), at(says("Here is Regularization."), 1)]);
		assert!(!review_window_open(&replied, NOW, true), "the reply landed");
		let returned = record(vec![at(user("Study for Midterm"), 3 * 24 * 60), at(says("Here is Regularization."), 3 * 24 * 60), at(user("Back again."), 1)]);
		assert!(review_window_open(&returned, NOW, true), "his first input on a return");
		let later = record(vec![at(user("Study for Midterm"), 3 * 24 * 60), at(says("Here."), 3 * 24 * 60), at(user("Back."), 5), at(says("Welcome."), 4), at(user("Next?"), 1)]);
		assert!(!review_window_open(&later, NOW, true), "not his second input of the sitting");
		let teach = json!({ "kind": "teach", "messages": [at(user("hi"), 1)] });
		assert!(!review_window_open(&teach, NOW, true), "Study lessons only");
	}

	#[test]
	fn the_window_stays_shut_while_something_is_open() {
		let asked = record(vec![at(user("Study"), 3), at(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "nodeId": "reg" } }] }), 1)]);
		assert!(!review_window_open(&asked, NOW, true), "a question waits");
		let stop = json!({ "kind": "topic", "nodeId": "reg", "activeMinutes": 30, "at": time::iso(NOW - 2 * MINUTE) });
		let stopped = vec![
			at(user("Study"), 40),
			at(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "solved" } }] }), 2),
			at(json!({ "role": "toolResult", "toolCallId": "c1", "toolName": "conclude", "details": { "stop": stop }, "isError": false }), 2),
		];
		assert!(!review_window_open(&record(stopped.clone()), NOW, true), "the stop card is up");
		let mut kept = stopped;
		kept.push(at(json!({ "role": "custom", "customType": "keep-going", "content": "", "details": { "stopOf": "c1", "at": time::iso(NOW - MINUTE) } }), 1));
		kept.push(at(json!({ "role": "custom", "customType": "practice-next", "content": "[NEXT PROBLEM]" }), 1));
		assert!(review_window_open(&record(kept), NOW, true), "he kept going and the go-ahead is his first input since the stop's sitting");
		let topics = teaching_topics(&record(vec![at(json!({ "role": "toolResult", "toolCallId": "c1", "toolName": "conclude", "details": { "stop": stop }, "isError": false }), 2)]));
		assert_eq!(topics, ["cv".to_owned()].into(), "Regularization ended");
	}

	#[test]
	fn the_next_review_day_follows_fsrs_stability_and_a_close_deadline() {
		let eig_day = next_review_day(&past_answers(), &[], "eig", None).unwrap();
		assert!(days_between("2026-10-22", &eig_day) >= 5, "spaced rights grow interval: {eig_day}");
		// An open deadline 6 days away clamps interval to at most 2 days (`max(2, (6 + 2) / 3)`).
		assert_eq!(next_review_day(&past_answers(), &[], "eig", Some(6)).as_deref(), Some("2026-10-24"));
		// A topic with no right answer yet, or no answers at all, has no day.
		assert_eq!(next_review_day(&[quiz_answer("reg", "2026-11-01", "wrong")], &[], "reg", None), None);
		assert_eq!(next_review_day(&[], &[], "reg", None), None);
	}

	#[test]
	fn plain_chat_opens_review_only_when_idle_after_first_whole_reply() {
		let plain = |messages: Vec<Json>| json!({ "kind": "study", "messages": messages });
		let aborted = json!({ "role": "assistant", "content": [], "stopReason": "aborted" });
		let errored = json!({ "role": "assistant", "content": [], "stopReason": "error" });
		let reviewed = json!({ "role": "custom", "customType": "review", "content": "", "details": {} });

		assert!(!review_window_open(&plain(vec![at(user("What is Bayes?"), 1)]), NOW, true), "plain chat never opens while turn 1 runs");
		assert!(!review_window_open(&plain(vec![at(user("What is Bayes?"), 1)]), NOW, false), "no reply yet");

		let one_reply = plain(vec![at(user("What is Bayes?"), 2), at(says("Bayes updates priors."), 1)]);
		assert!(review_window_open(&one_reply, NOW, false), "idle right after the first reply");
		assert!(!review_window_open(&one_reply, NOW, true), "busy on a follow-up turn");

		let legacy_talk = json!({ "kind": "talk", "messages": [at(user("Hi"), 2), at(says("Hello."), 1)] });
		assert!(review_window_open(&legacy_talk, NOW, false), "legacy talk chat uses the plain-chat rule");

		let recovered = plain(vec![at(user("What is Bayes?"), 3), at(aborted.clone(), 2), at(says("Bayes updates priors."), 1)]);
		assert!(review_window_open(&recovered, NOW, false), "a cut retry before the first whole reply does not count");
		assert!(!review_window_open(&plain(vec![at(user("What is Bayes?"), 2), at(aborted, 1)]), NOW, false), "only a cut reply");

		let cut_second = plain(vec![at(user("Q1"), 4), at(says("A1"), 3), at(user("Q2"), 2), at(errored, 1)]);
		assert!(!review_window_open(&cut_second, NOW, false), "trailing cut reply keeps the window shut");

		let two_replies = plain(vec![at(user("Q1"), 4), at(says("A1"), 3), at(user("Q2"), 2), at(says("A2"), 1)]);
		assert!(!review_window_open(&two_replies, NOW, false), "past the first reply");

		let already_reviewed = plain(vec![at(user("Q1"), 3), at(reviewed, 2), at(says("A1"), 1)]);
		assert!(!review_window_open(&already_reviewed, NOW, false), "already reviewed in this chat");

		let with_quiz = plain(vec![at(user("Q1"), 2), at(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": {} }] }), 1)]);
		assert!(!review_window_open(&with_quiz, NOW, false), "dangling question blocks review");

		// Turn 1 calling a tool before its final reply still opens plain-chat review.
		let tool_call = json!({
			"role": "assistant",
			"stopReason": "toolUse",
			"content": [{ "type": "toolCall", "id": "r1", "name": "read_space", "arguments": {} }],
		});
		let tool_res = json!({ "role": "toolResult", "toolCallId": "r1", "toolName": "read_space", "isError": false });
		let final_reply = json!({ "role": "assistant", "stopReason": "stop", "content": [{ "type": "text", "text": "Your midterm is Monday." }] });
		let after_tool = plain(vec![at(user("When is the midterm?"), 3), at(tool_call.clone(), 2), at(tool_res, 2), at(final_reply.clone(), 1)]);
		assert!(review_window_open(&after_tool, NOW, false), "toolUse steps do not consume the first-reply slot");
		assert!(!review_window_open(&plain(vec![at(user("Hi"), 2), at(tool_call, 1)]), NOW, false), "trailing toolUse is not a finished reply");

		// Ending a plan never opens plain-chat Turn-1 review.
		let after_plan_ended = json!({
			"kind": "study",
			"tree": tree(),
			"messages": [
				at(user("Teach me"), 4),
				at(crate::messages::lesson_markers::new_plan_ended_marker(), 2),
				at(final_reply, 1),
			],
		});
		assert!(!review_window_open(&after_plan_ended, NOW, false), "plan-ended blocks plain-chat Turn-1 review");
	}
}
