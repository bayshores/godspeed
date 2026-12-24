//! topic_done, Study's call after a finished topic: it stores the topic's review question and the
//! next topic's opener (its lead and first prediction), shown at once, and ends the turn. The
//! opener is required while a topic of the plan is still open, so the lesson never waits on a
//! press between topics. Every field is checked before validation, so a refused call lists all its problems at
//! once and never gets its arguments echoed back.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use gs_base::{clock, text};
use gs_core::contracts::chat::{TOPIC_DONE_NO_OPENER_TEXT, TOPIC_DONE_STORED_TEXT, TOPIC_DONE_TOOL};
use gs_core::messages::citations::{CheckedMarks, write_out_shown_marks};
use gs_core::messages::quote_find::QuoteMiss;
use gs_core::session::argument_heal::heal_encoded_arguments;
use gs_core::session::question_core::{quiz_input_object, quiz_input_problems};
use gs_core::session::schema::{described, object, string};
use gs_core::study::topic_end::{finished_topics, topic_done_stored, topic_left_after, topic_stop};
use gs_engine::turn::messages::text_block;
use gs_engine::turn::tool::{ExecutionMode, Tool, ToolContext};
use gs_engine::turn::tool_execute::invalid_input_result;
use gs_engine::turn::validate::argument_problems;
use gs_json::{Json, Obj, json, stringify};

use super::fn_tool::FnTool;
use super::plan::{PlanContext, plan_is_running};
use super::questions::node_id_problem;
use super::practice::{PlanNodes, TurnGate};

/// Checks the source marks in a text: the text with its marks in stored form, each mark that
/// points at no passage (taken out of the text) and each quote that does not hold.
pub type CheckMarks = Arc<dyn Fn(&str) -> CheckedMarks + Send + Sync>;

const LEAD_MAX: usize = 700;

/// The refusal when no topic awaits its topic_done.
const NOTHING_FINISHED: &str = "No topic is finished since the last topic_done: `conclude` on a problem, a right `quiz`, or a `grade_answer` with outcome `right` tagged with its node ends one. Don't pose a question only to close it: go on with the plan.";

/// The refusal of a topic_done with no opener while a topic is still open.
const OPENER_NEEDED: &str = "opener: required while a topic of the plan is still open. Give the next topic's lead and its first prediction; it shows at once.";

const DESCRIPTION_START: &str = "Call after a conclude, right quiz, or right grade_answer that finishes a topic.";

fn description() -> String {
	let example = stringify(&example());
	format!("{DESCRIPTION_START} Ends your turn. review and opener.quiz take the same fields as quiz; godspeed checks them now.\nExample arguments:\n```json\n{example}\n```")
}

/// Written in the quiz example's form, so its escaping is the one models already copy.
fn example() -> Json {
	let options = |labels: [&str; 4]| -> Json { Json::Arr(labels.iter().zip(["A", "B", "C", "D"]).map(|(label, value)| json!({ "label": *label, "value": value })).collect()) };
	json!({
		"nodeId": "n3",
		"review": {
			"type": "check",
			"nodeId": "n3",
			"question": "For which $\\lambda$ is $X^\\top X + \\lambda I$ always invertible?",
			"options": options(["Every $\\lambda > 0$.", "Only $\\lambda \\ge 1$.", "Only when $X^\\top X$ is invertible.", "No $\\lambda$."]),
			"explanation": "$v^\\top(X^\\top X+\\lambda I)v = \\|Xv\\|^2 + \\lambda\\|v\\|^2 > 0$ for $v \\ne 0$.",
			"correctAnswer": "A",
		},
		"opener": {
			"lead": "Here $\\lambda$ is picked on one split of the 60 points, then on another.[[f_1a2b3c4d5e6f:3]]",
			"quiz": {
				"type": "predict",
				"nodeId": "n4",
				"question": "Pick the $\\lambda$ with the lowest validation error on Split 1, then again on Split 2. What happens to the best $\\lambda$?",
				"options": options(["It can move a lot.", "It stays the same, since the data are the same.", "It always gets larger.", "It always gets smaller."]),
				"explanation": "Each split picks its own $\\lambda$.",
				"correctAnswer": "A",
			},
		},
	})
}

/// A nested quiz as the agent sees it: an object whose fields the description names ("the same
/// fields as quiz"), so the quiz schema is not sent twice more.
fn shown_quiz(description: &str) -> Json {
	json!({ "type": "object", "additionalProperties": true, "description": description })
}

/// A nested quiz as prepare checks it: the quiz's own schema with either type, since the tool's
/// own lines say which type each place takes.
fn checked_quiz(description: &str) -> Json {
	let mut quiz = quiz_input_object();
	if let Some(fields) = quiz.as_obj_mut().and_then(|q| q.get_mut("properties")).and_then(Json::as_obj_mut) {
		fields.insert("type", json!({ "type": "string" }));
	}
	described(quiz, description)
}

/// The schema the agent sees, or with `checked` the one prepare checks against (the full nested
/// quizzes, and a lead with no cap, since the cap has its own line).
fn parameters(checked: bool) -> Json {
	let quiz = if checked { checked_quiz } else { shown_quiz };
	let lead = if checked { json!({ "type": "string" }) } else { json!({ "type": "string", "maxLength": LEAD_MAX, "description": "Its first words; source marks go here." }) };
	let opener = object(&["lead", "quiz"], vec![("lead", lead), ("quiz", quiz("Its first prediction."))]);
	object(
		&["nodeId"],
		vec![
			("nodeId", string("the topic just finished (concluded, or ended by a right quiz or grade_answer)")),
			("review", quiz("One standalone check on this topic, stored and asked weeks later, never shown now.")),
			("opener", described(opener, "The next topic's start, shown at once, before you reply. Required unless this was the plan's last open topic.")),
		],
	)
}

/// The shipped quiz lines under a path: `review.correctAnswer ...`, or `review: Two options ...`
/// for a line that does not start with a field.
fn at_path(path: &str, lines: Vec<String>) -> impl Iterator<Item = String> {
	lines.into_iter().map(move |line| if line.starts_with(|c: char| c.is_ascii_lowercase()) { format!("{path}.{line}") } else { format!("{path}: {line}") })
}

/// Prepares a nested quiz as the registry prepares a quiz of its own, in place.
fn heal_at(parent: &mut Json, key: &str, schema: &Json) {
	if let Some(obj) = parent.as_obj_mut()
		&& let Some(value) = obj.get(key).filter(|v| v.as_obj().is_some())
	{
		let mut healed = heal_encoded_arguments(value, schema);
		write_out_shown_marks(&mut healed);
		obj.insert(key, healed);
	}
}

/// A nested quiz's problems under its `path`: the quiz's authoring rules, then its nodeId when it
/// is in no plan node (a missing one the schema check reports).
fn nested_quiz_problems(path: &str, quiz: &Json, known: &[String]) -> Vec<String> {
	let node = quiz["nodeId"].as_str().and_then(|id| node_id_problem(known, id)).into_iter().collect();
	at_path(path, quiz_input_problems(quiz)).chain(at_path(path, node)).collect()
}

struct TopicDone {
	description: String,
	parameters: Json,
	check_schema: Json,
	record: PlanContext,
	gate: Arc<TurnGate>,
	check_marks: CheckMarks,
	/// The plan's node ids, for the nested quizzes' nodeId.
	plan_nodes: PlanNodes,
}

impl TopicDone {
	/// The nested quizzes' heal (the registry heals the top level), then every field check; all
	/// problems in one refusal.
	fn prepare(&self, mut args: Json) -> Result<Json, String> {
		let quiz = quiz_input_object();
		heal_at(&mut args, "review", &quiz);
		if let Some(opener) = args.as_obj_mut().and_then(|a| a.get_mut("opener")) {
			heal_at(opener, "quiz", &quiz);
		}
		let known = (self.plan_nodes)();
		let mut problems = argument_problems(&self.check_schema, &args);
		let review = &args["review"];
		if review.as_obj().is_some() {
			if review["type"].as_str() != Some("check") {
				problems.push("review: must be type \"check\".".to_owned());
			}
			problems.extend(nested_quiz_problems("review", review, &known));
		}
		let opener = &args["opener"];
		if let Some(lead) = opener["lead"].as_str() {
			let length = text::len16(lead);
			if length > LEAD_MAX {
				problems.push(format!("opener.lead: {length} characters, at most {LEAD_MAX}."));
			}
		}
		let quiz = &opener["quiz"];
		if quiz.as_obj().is_some() {
			if quiz["type"].as_str() != Some("predict") {
				problems.push("opener.quiz: must be type \"predict\".".to_owned());
			}
			if let Some(node_id) = quiz["nodeId"].as_str().filter(|n| Some(*n) == args["nodeId"].as_str()) {
				problems.push(format!("opener.quiz.nodeId: \"{node_id}\" is the topic you just finished; use the next topic's node."));
			}
			problems.extend(nested_quiz_problems("opener.quiz", quiz, &known));
		}
		if problems.is_empty() { Ok(args) } else { Err(problems.join("\n")) }
	}

	/// The turn gate and the lead's marks, then the stored result that ends the turn.
	fn run(&self, args: &Json) -> Result<Json, String> {
		if !plan_is_running(&self.record) {
			return Ok(invalid_input_result(TOPIC_DONE_TOOL, &["No plan is running in this chat. Start a plan with plan_init before calling topic_done.".to_owned()]));
		}
		let record = self.record.chat_store.get_chat(&self.record.chat_id).unwrap_or(Json::Null);
		let messages = record["messages"].items();
		let node_id = args["nodeId"].str_or_empty();
		// Every finished topic whose topic_done is not stored, the newest last: the record's, then
		// the one this turn's conclude finished (the record holds this turn only once it ends).
		let mut waiting: Vec<(String, bool)> = finished_topics(messages).into_iter().filter(|(done, _)| !topic_done_stored(messages, done)).collect();
		if let Some(turn) = self.gate.topic_ended() {
			waiting.retain(|(done, _)| *done != turn.node_id);
			if !turn.stored {
				waiting.push((turn.node_id, turn.needs_stop));
			}
		}
		let mut problems = Vec::new();
		let finished = waiting.iter().find(|(done, _)| done == node_id).cloned();
		match waiting.last() {
			None => problems.push(NOTHING_FINISHED.to_owned()),
			Some((done, _)) if finished.is_none() => problems.push(format!("nodeId: \"{node_id}\" is not the topic you just finished (\"{done}\").")),
			Some(_) => {}
		}
		if args["opener"].as_obj().is_none() && record.get("tree").is_some_and(|tree| topic_left_after(messages, tree, node_id)) {
			problems.push(OPENER_NEEDED.to_owned());
		}
		let lead = args["opener"]["lead"].as_str().map(|lead| {
			let checked = (self.check_marks)(lead);
			problems.extend(checked.removed.iter().map(|mark| format!("opener.lead: removed source mark {mark}; it does not point at a passage.")));
			problems.extend(checked.dropped.iter().map(|d| match d.miss {
				QuoteMiss::Absent => format!("opener.lead: quote \"{}\" is not in {}. Copy the words exactly.", d.quote, d.mark),
				miss => format!("opener.lead: quote \"{}\" from {}: {}", d.quote, d.mark, miss.reason()),
			}));
			checked.text
		});
		let Some((done, needs_stop)) = finished.filter(|_| problems.is_empty()) else { return Err(problems.join("\n")) };
		self.gate.set_topic_ended(&done, true, false);
		let mut details = Obj::new();
		details.insert("part", TOPIC_DONE_TOOL);
		details.insert("v", 1);
		if let Some(lead) = lead {
			details.insert("lead", lead);
		}
		// A topic a conclude finished has its stop on that conclude; a quiz or grade_answer needs
		// its stop written here.
		if needs_stop {
			details.insert("stop", topic_stop(messages, &done, clock::now_ms()));
		}
		let text = if args["opener"].as_obj().is_some() { TOPIC_DONE_STORED_TEXT } else { TOPIC_DONE_NO_OPENER_TEXT };
		Ok(json!({ "content": [text_block(text)], "details": Json::Obj(details), "terminate": true }))
	}
}

impl Tool for TopicDone {
	fn name(&self) -> &str {
		TOPIC_DONE_TOOL
	}

	fn description(&self) -> &str {
		&self.description
	}

	fn parameters(&self) -> &Json {
		&self.parameters
	}

	fn execution_mode(&self) -> ExecutionMode {
		ExecutionMode::Sequential
	}

	fn prepare_arguments(&self, args: Json) -> Result<Json, String> {
		self.prepare(args)
	}

	fn execute(&self, args: Json, _ctx: ToolContext) -> BoxFuture<'_, Result<Json, String>> {
		Box::pin(async move { self.run(&args) })
	}
}

/// The tool for one Study turn, under the gate the study problem, conclude and grade_answer share.
pub(crate) fn topic_done_tool(record: PlanContext, gate: &Arc<TurnGate>, check_marks: CheckMarks, plan_nodes: PlanNodes) -> FnTool {
	let (parameters, check_schema) = (parameters(false), parameters(true));
	FnTool::from_tool(Arc::new(TopicDone { description: description(), parameters, check_schema, record, gate: gate.clone(), check_marks, plan_nodes }))
}

#[cfg(test)]
mod tests {
	use gs_engine::turn::abort::Abort;
	use gs_engine::turn::tool_host::ToolHost;
	use gs_base::re::Re;
	use gs_core::messages::citations::DroppedQuote;

	use super::*;
	use crate::tools::test_record::{planned_record, record};

	/// Keeps every mark but `[[f_bad:9]]`, which points at nothing. On f_1:3, "degree 12" is found
	/// once, "p + 1" twice and nothing else at all.
	fn check_marks() -> CheckMarks {
		Arc::new(|text: &str| {
			if text.contains("[[f_bad:9]]") {
				return CheckedMarks { text: text.replace("[[f_bad:9]]", ""), removed: vec!["f_bad:9".to_owned()], dropped: Vec::new() };
			}
			let mut dropped = Vec::new();
			let text = Re::new(r#"\[\[f_1:3(?: "([^"]+)")?\]\]"#, "g").replace_with(text, |caps| match caps.get(1) {
				Some(quote) if quote == "degree 12" => "[[f_1/p. 3/Notes.pdf|degree 12]]".to_owned(),
				Some(quote) => {
					let miss = if quote == "p + 1" { QuoteMiss::Twice } else { QuoteMiss::Absent };
					dropped.push(DroppedQuote { mark: "f_1:3".to_owned(), quote, miss });
					"[[f_1/p. 3/Notes.pdf]]".to_owned()
				}
				None => "[[f_1/p. 3/Notes.pdf]]".to_owned(),
			});
			CheckedMarks { text, removed: Vec::new(), dropped }
		})
	}

	/// The plan holds n3, n4 and n5 (the example's n3 and n4 too).
	fn plan_nodes() -> PlanNodes {
		Arc::new(|| ["n3", "n4", "n5"].map(str::to_owned).to_vec())
	}

	fn plan_tree() -> Json {
		json!({ "nodes": [{ "id": "n3" }, { "id": "n4" }, { "id": "n5" }], "edges": [] })
	}

	fn tool_on(messages: Vec<Json>) -> (FnTool, Arc<TurnGate>) {
		let gate = TurnGate::new(false);
		(topic_done_tool(planned_record(plan_tree(), messages), &gate, check_marks(), plan_nodes()), gate)
	}

	async fn call(tool: &FnTool, args: Json) -> Result<Json, String> {
		let prepared = tool.prepare_arguments(args)?;
		tool.execute(prepared, ToolContext { tool_call_id: "t1".to_owned(), abort: Abort::new() }).await
	}

	fn quiz(kind: &str, node_id: &str) -> Json {
		json!({ "type": kind, "nodeId": node_id, "question": "Q?", "options": [{ "label": "A" }, { "label": "B" }, { "label": "C" }, { "label": "D" }], "explanation": "Because.", "correctAnswer": "A" })
	}

	fn sent() -> Json {
		json!({ "nodeId": "n3", "review": quiz("check", "n3"), "opener": { "lead": "Now split the data [[f_1:3]].", "quiz": quiz("predict", "n4") } })
	}

	fn with(mut args: Json, path: &[&str], value: Json) -> Json {
		let (last, parents) = path.split_last().unwrap();
		let mut at = &mut args;
		for key in parents {
			at = at.as_obj_mut().unwrap().get_mut(key).unwrap();
		}
		at.as_obj_mut().unwrap().insert(*last, value);
		args
	}

	/// n3's problem, then a right check quiz on n3.
	fn quiz_ended() -> Vec<Json> {
		vec![
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": quiz("check", "n3") }], "timestamp": 1_000 }),
			json!({ "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "details": { "kind": "quiz", "correct": true }, "isError": false, "timestamp": 2_000 }),
		]
	}

	fn concluded_now(gate: &TurnGate) {
		gate.set_topic_ended("n3", false, false);
	}

	#[tokio::test]
	async fn the_described_example_passes_every_check() {
		let (tool, gate) = tool_on(Vec::new());
		concluded_now(&gate);
		assert!(tool.description().ends_with(&format!("```json\n{}\n```", stringify(&example()))));
		let stored = call(&tool, example()).await.unwrap();
		assert_eq!(stored["terminate"], json!(true));
	}

	#[tokio::test]
	async fn every_field_problem_comes_back_at_once_without_the_call() {
		let (tool, gate) = tool_on(Vec::new());
		concluded_now(&gate);
		let args = with(with(with(with(sent(), &["review", "type"], json!("predict")), &["review", "correctAnswer"], json!("b")), &["opener", "lead"], Json::from("x".repeat(812))), &["opener", "quiz"], quiz("check", "n3"));
		let refused = call(&tool, args).await.unwrap_err();
		assert_eq!(
			refused.lines().collect::<Vec<_>>(),
			[
				"review: must be type \"check\".",
				"review.correctAnswer \"b\" does not match any option value. Valid values: \"A\", \"B\", \"C\", \"D\". Copy the exact value (or label) of the intended option \u{2014} never a paraphrase or slug.",
				"opener.lead: 812 characters, at most 700.",
				"opener.quiz: must be type \"predict\".",
				"opener.quiz.nodeId: \"n3\" is the topic you just finished; use the next topic's node.",
			]
		);
		assert!(!refused.contains("Received arguments"));
	}

	#[tokio::test]
	async fn nested_quiz_problems_name_their_path() {
		let (tool, gate) = tool_on(Vec::new());
		concluded_now(&gate);
		let mut opener_quiz = quiz("predict", "n4");
		opener_quiz.as_obj_mut().unwrap().remove("question");
		let args = with(with(sent(), &["opener", "quiz"], opener_quiz), &["review", "options"], json!([{ "label": "A" }, { "label": "A" }]));
		assert_eq!(
			call(&tool, args).await.unwrap_err().lines().collect::<Vec<_>>(),
			["opener.quiz.question: must have required properties question", "review: Two options resolve to the same value \"A\" \u{2014} options must be distinct."]
		);
		let encoded = with(sent(), &["opener", "quiz", "options"], Json::from(stringify(&quiz("predict", "n4")["options"])));
		assert!(call(&tool, encoded).await.is_ok(), "a nested JSON-encoded list is healed");
	}

	#[tokio::test]
	async fn a_nested_quiz_names_a_plan_node_as_quiz_does() {
		let (tool, gate) = tool_on(Vec::new());
		concluded_now(&gate);
		let args = with(with(sent(), &["review", "nodeId"], json!("n9")), &["opener", "quiz", "nodeId"], json!("cross-val"));
		assert_eq!(
			call(&tool, args).await.unwrap_err().lines().collect::<Vec<_>>(),
			[
				"review.nodeId \"n9\" matches no node in this session's plan map. Copy one of the plan's node ids exactly (n3, n4, n5).",
				"opener.quiz.nodeId \"cross-val\" matches no node in this session's plan map. Copy one of the plan's node ids exactly (n3, n4, n5).",
			]
		);
	}

	#[test]
	fn a_nested_quiz_shows_no_source_mark() {
		let (tool, _) = tool_on(Vec::new());
		let marked = json!("Because. [[f_1a2b3c4d5e6f:7]]");
		let args = with(with(sent(), &["review", "explanation"], marked.clone()), &["opener", "quiz", "explanation"], marked);
		let prepared = tool.prepare_arguments(args).unwrap();
		assert_eq!(prepared["review"]["explanation"], json!("Because."));
		assert_eq!(prepared["opener"]["quiz"]["explanation"], json!("Because."));
	}

	#[tokio::test]
	async fn a_quote_in_the_lead_that_does_not_hold_refuses_the_call() {
		let (tool, gate) = tool_on(Vec::new());
		concluded_now(&gate);
		let lead = |text: &str| with(sent(), &["opener", "lead"], Json::from(text));
		assert_eq!(
			call(&tool, lead(r#"Here [[f_1:3 "a different 12"]] and [[f_1:3 "p + 1"]]."#)).await.unwrap_err().lines().collect::<Vec<_>>(),
			["opener.lead: quote \"a different 12\" is not in f_1:3. Copy the words exactly.", "opener.lead: quote \"p + 1\" from f_1:3: found twice in that passage; quote a few more words."]
		);
		let done = call(&tool, lead(r#"Here [[f_1:3 "degree 12"]]."#)).await.unwrap();
		assert_eq!(done["details"]["lead"], json!("Here [[f_1/p. 3/Notes.pdf|degree 12]]."));
	}

	#[tokio::test]
	async fn the_gate_wants_the_topic_just_finished_once() {
		let (tool, _) = tool_on(Vec::new());
		assert_eq!(call(&tool, sent()).await.unwrap_err(), NOTHING_FINISHED);

		let (tool, gate) = tool_on(Vec::new());
		concluded_now(&gate);
		let bad_mark = with(with(sent(), &["nodeId"], json!("n4")), &["opener", "quiz", "nodeId"], json!("n5"));
		let bad_mark = with(bad_mark, &["opener", "lead"], json!("See [[f_bad:9]]."));
		assert_eq!(
			call(&tool, bad_mark).await.unwrap_err().lines().collect::<Vec<_>>(),
			["nodeId: \"n4\" is not the topic you just finished (\"n3\").", "opener.lead: removed source mark f_bad:9; it does not point at a passage."]
		);
		assert!(call(&tool, sent()).await.is_ok(), "this turn's conclude finished n3");
		assert_eq!(call(&tool, sent()).await.unwrap_err(), NOTHING_FINISHED);

		let stored = [quiz_ended(), vec![
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "t0", "name": "topic_done", "arguments": { "nodeId": "n3" } }], "timestamp": 3_000 }),
			json!({ "role": "toolResult", "toolCallId": "t0", "toolName": "topic_done", "details": { "part": "topic_done", "v": 1 }, "isError": false, "timestamp": 3_000 }),
		]].concat();
		let (tool, _) = tool_on(stored);
		assert_eq!(call(&tool, sent()).await.unwrap_err(), NOTHING_FINISHED);
		let next = with(with(sent(), &["nodeId"], json!("n4")), &["opener", "quiz", "nodeId"], json!("n5"));
		assert_eq!(call(&tool, next).await.unwrap_err(), NOTHING_FINISHED, "a stored topic is not named as the one just finished");
	}

	#[tokio::test]
	async fn an_earlier_finished_topic_left_without_its_topic_done_still_takes_one() {
		let n4_quiz = quiz("check", "n4");
		let record = [quiz_ended(), vec![
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q2", "name": "quiz", "arguments": n4_quiz }], "timestamp": 3_000 }),
			json!({ "role": "toolResult", "toolCallId": "q2", "toolName": "quiz", "details": { "kind": "quiz", "correct": true }, "isError": false, "timestamp": 4_000 }),
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "t0", "name": "topic_done", "arguments": { "nodeId": "n4" } }], "timestamp": 5_000 }),
			json!({ "role": "toolResult", "toolCallId": "t0", "toolName": "topic_done", "details": { "part": "topic_done", "v": 1 }, "isError": false, "timestamp": 5_000 }),
		]].concat();
		let (tool, _) = tool_on(record.clone());
		let later = with(with(sent(), &["nodeId"], json!("n5")), &["opener", "quiz", "nodeId"], json!("n4"));
		assert_eq!(call(&tool, later).await.unwrap_err(), "nodeId: \"n5\" is not the topic you just finished (\"n3\").", "n5 never finished");
		let done = call(&tool, sent()).await.unwrap();
		assert_eq!(done["details"]["stop"]["nodeId"], json!("n3"), "n3 finished by a quiz before n4 did, and its stop comes now");

		let (tool, gate) = tool_on(record);
		gate.set_topic_ended("n5", false, false);
		assert!(call(&tool, sent()).await.is_ok(), "this turn's conclude on n5 leaves n3 waiting too");
	}

	#[tokio::test]
	async fn a_stored_topic_ends_the_turn_and_a_quiz_ended_one_carries_its_stop() {
		let (tool, gate) = tool_on(Vec::new());
		concluded_now(&gate);
		let done = call(&tool, sent()).await.unwrap();
		assert_eq!(done, json!({ "content": [{ "type": "text", "text": TOPIC_DONE_STORED_TEXT }], "details": { "part": "topic_done", "v": 1, "lead": "Now split the data [[f_1/p. 3/Notes.pdf]]." }, "terminate": true }));

		let (tool, _) = tool_on(quiz_ended());
		let done = call(&tool, sent()).await.unwrap();
		let stop = &done["details"]["stop"];
		assert_eq!((stop["kind"].as_str(), stop["nodeId"].as_str(), stop["activeMinutes"].as_f64()), (Some("topic"), Some("n3"), Some(0.0)));
		assert_eq!(done["terminate"], Json::Bool(true));
	}

	#[tokio::test]
	async fn the_opener_is_required_until_the_plans_last_open_topic() {
		let last = json!({ "nodeId": "n3", "review": quiz("check", "n3") });
		let titled = json!({ "nodes": [{ "id": "n3", "title": "Fit" }, { "id": "n4", "title": "Split" }, { "id": "n5", "title": "Pick" }], "edges": [] });
		let gate = TurnGate::new(false);
		let tool = topic_done_tool(planned_record(titled, Vec::new()), &gate, check_marks(), plan_nodes());
		concluded_now(&gate);
		assert_eq!(call(&tool, last.clone()).await, Err(OPENER_NEEDED.to_owned()), "n4 and n5 are still open");
		let gate = TurnGate::new(false);
		let only = topic_done_tool(planned_record(json!({ "nodes": [{ "id": "n3" }], "edges": [] }), Vec::new()), &gate, check_marks(), plan_nodes());
		concluded_now(&gate);
		assert_eq!(call(&only, last).await.unwrap()["content"], json!([{ "type": "text", "text": TOPIC_DONE_NO_OPENER_TEXT }]));
	}

	#[test]
	fn the_nested_quizzes_are_shown_by_name_and_not_spelled_out() {
		let (tool, _) = tool_on(Vec::new());
		let shown = tool.parameters()["properties"].clone();
		assert_eq!(shown["review"], json!({ "type": "object", "additionalProperties": true, "description": "One standalone check on this topic, stored and asked weeks later, never shown now." }));
		assert_eq!(shown["opener"]["properties"]["quiz"], json!({ "type": "object", "additionalProperties": true, "description": "Its first prediction." }));
		assert_eq!(shown["opener"]["properties"]["lead"], json!({ "type": "string", "maxLength": 700, "description": "Its first words; source marks go here." }));
	}

	#[tokio::test]
	async fn grade_answer_and_topic_done_in_the_same_turn_writes_stop() {
		let messages = vec![
			json!({ "role": "assistant", "id": "m1", "content": [{ "type": "toolCall", "id": "e1", "name": "explain", "arguments": { "type": "check", "nodeId": "n3", "question": "Why?", "correctAnswer": "Because." } }], "timestamp": 1_000 }),
			json!({ "role": "toolResult", "toolCallId": "e1", "toolName": "explain", "details": { "kind": "explain", "answer": "Because.", "confidence": 80, "answeredAt": "2026-11-11T12:00:00Z" }, "isError": false, "timestamp": 2_000 }),
		];
		let plan = planned_record(plan_tree(), messages);
		let gate = TurnGate::new(false);
		let grade = crate::tools::grade::grade_answer_tool(&plan, Some(gate.clone())).into_arc();
		let done_tool = topic_done_tool(plan, &gate, check_marks(), plan_nodes());
		let graded = grade.execute(json!({ "outcome": "right", "note": "Accurate." }), ToolContext { tool_call_id: "g1".into(), abort: Abort::new() }).await.unwrap();
		assert!(!graded["isError"].truthy());
		let done = call(&done_tool, sent()).await.unwrap();
		assert_eq!(done["details"]["stop"]["kind"], json!("topic"));
		assert_eq!(done["details"]["stop"]["nodeId"], json!("n3"));
		assert_eq!(done["terminate"], Json::Bool(true));
	}

	#[tokio::test]
	async fn a_right_code_answer_ends_its_topic() {
		let messages = vec![
			json!({ "role": "assistant", "id": "m1", "content": [{ "type": "toolCall", "id": "w1", "name": "write_code", "arguments": { "nodeId": "n3", "question": "Write f." } }], "timestamp": 1_000 }),
			json!({ "role": "toolResult", "toolCallId": "w1", "toolName": "write_code", "details": { "kind": "code", "code": "int f;", "language": "c", "answeredAt": "2026-11-11T12:00:00Z" }, "isError": false, "timestamp": 2_000 }),
		];
		let plan = planned_record(plan_tree(), messages);
		let gate = TurnGate::new(false);
		let grade = crate::tools::grade::grade_answer_tool(&plan, Some(gate.clone())).into_arc();
		let done_tool = topic_done_tool(plan, &gate, check_marks(), plan_nodes());
		let graded = grade.execute(json!({ "outcome": "right", "note": "It compiles and returns the sum." }), ToolContext { tool_call_id: "g1".into(), abort: Abort::new() }).await.unwrap();
		assert_eq!(graded["details"]["nodeId"], json!("n3"));
		let done = call(&done_tool, sent()).await.unwrap();
		assert_eq!(done["details"]["stop"]["nodeId"], json!("n3"));
	}

	#[tokio::test]
	async fn options_sent_as_text_are_taken_and_end_the_turn() {
		let (tool, gate) = tool_on(Vec::new());
		concluded_now(&gate);
		let sent_args = with(sent(), &["review", "options"], Json::from(stringify(&quiz("check", "n3")["options"])));
		let host = ToolHost::new(vec![tool.into_arc()], Default::default());
		let call = json!({ "type": "toolCall", "id": "t1", "name": "topic_done", "arguments": sent_args });
		let reply = host.call(&call, &Abort::new()).await;
		assert_eq!((reply.is_error, reply.result["content"][0]["text"].as_str()), (false, Some(TOPIC_DONE_STORED_TEXT)));
		assert!(reply.ends_turn, "its result ends the turn");
	}

	#[tokio::test]
	async fn plain_chat_and_ended_plan_refuse_topic_done_without_ending_turn() {
		let ended = json!({ "role": "custom", "customType": "plan-ended", "content": "[Plan ended] The learner ended the plan. Continue as a plain chat unless they ask for a new plan.", "display": false, "timestamp": 1 });
		for ctx in [record(Vec::new()), planned_record(plan_tree(), vec![ended])] {
			let gate = TurnGate::new(false);
			concluded_now(&gate);
			let tool = topic_done_tool(ctx, &gate, check_marks(), plan_nodes());
			let stops = std::collections::HashSet::from([TOPIC_DONE_TOOL.to_owned()]);
			let host = ToolHost::new(vec![tool.into_arc()], stops);
			let req = json!({ "type": "toolCall", "id": "t1", "name": "topic_done", "arguments": { "nodeId": "n3" } });
			let reply = host.call(&req, &Abort::new()).await;
			assert!(reply.is_error, "refused cleanly when no plan runs: {reply:?}");
			assert!(!reply.ends_turn, "refused topic_done must never end the turn");
		}
	}
}
