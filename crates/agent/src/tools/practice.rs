//! The practice tools: the session runs on `problem` (pose:
//! ends the turn, the commitment rides the call's arguments) and `conclude` (ends the problem;
//! closing words and the next pose follow in the same reply, unless the learner gave it up). An
//! agent cannot pose while a problem is active and cannot conclude with nothing active.

use std::sync::Arc;

use gs_base::clock;
use gs_core::graph::chains::{resolve_target_id, target_ids};
use gs_core::messages::native_messages::active_problem_of;
use gs_core::session::argument_heal::heal_encoded_arguments;
use gs_core::session::problem_testing::{problem_test, problem_test_fields};
use gs_core::session::question_core::{problem_choice_fields, problem_choice_problems};
use gs_core::study::topic_end::{ends_topic, topic_stop};
use gs_engine::turn::tool_execute::{conclude_result, invalid_input_result, problem_result, study_conclude_result};
use gs_core::study::homework::conclude_marks_done;
use gs_json::{Json, json, quote, stringify};
use parking_lot::Mutex;

use super::fn_tool::FnTool;
use super::heal::heal_tool_record;
use super::homework::{ProblemList, post_problems_tool};
use super::jobs::{JobToolContext, pdf_tool, research_tool};
use super::plan::{PlanContext, plan_is_running};
use super::questions::{PlanOrder, node_id_problem};
use super::ports::{ChatPort, FolderFile, ProblemPages};
use super::problem_piece::{NO_STATEMENT, source_field, typed, with_piece};
use gs_core::session::schema::{literals_or_null, object, one_of_literals, string};
use super::side::{LessonSide, file_tools, filter_enabled};
use super::visual::{problem_figure, with_figure, with_figure_field};
use crate::fs_tools::protected::Protected;
use crate::subagents::headless::HeadlessApi;

/// The whole graph's nodes (id and name), read fresh per pose.
pub type GraphNodes = Arc<dyn Fn() -> Vec<Json> + Send + Sync>;

/// The plan's node ids, read fresh per call.
pub(crate) type PlanNodes = Arc<dyn Fn() -> Vec<String> + Send + Sync>;

/// What the practice tools close over.
#[derive(Clone)]
pub struct PracticeToolContext {
	pub chat_id: String,
	pub chat_store: Arc<dyn ChatPort>,
	/// With it, targets are checked against every proposition of the graph, not only the
	/// session's picks. Without it, nothing is checked.
	pub graph_nodes: Option<GraphNodes>,
	pub jobs: Option<JobToolContext>,
	pub side: LessonSide,
	pub pages: Arc<dyn ProblemPages>,
	pub protected: Arc<Protected>,
}

/// The stored record's messages (none when the lesson is gone).
pub(super) fn record_messages(chat_store: &Arc<dyn ChatPort>, chat_id: &str) -> Vec<Json> {
	match chat_store.get_chat(chat_id).and_then(|mut record| record.as_obj_mut()?.remove("messages")) {
		Some(Json::Arr(messages)) => messages,
		_ => Vec::new(),
	}
}

/// Whether a problem is open in the stored record.
pub(crate) fn problem_is_active(chat_store: &Arc<dyn ChatPort>, chat_id: &str) -> bool {
	active_problem_of(&record_messages(chat_store, chat_id)).is_some()
}

/// A topic finished this turn, whether its topic_done is stored yet, and whether topic_done must
/// attach the stop card (false when conclude already wrote its own stop, true after grade_answer).
#[derive(Clone)]
pub(super) struct TopicEnd {
	pub node_id: String,
	pub stored: bool,
	pub needs_stop: bool,
}

/// One turn's gate, shared by problem, conclude, grade_answer and topic_done. It starts from the
/// record, which only updates when the turn ends, so the tools keep their own copy for the rest
/// of the turn.
pub(crate) struct TurnGate {
	problem_active: Mutex<bool>,
	topic_ended: Mutex<Option<TopicEnd>>,
}

impl TurnGate {
	pub fn new(problem_active: bool) -> Arc<TurnGate> {
		Arc::new(TurnGate { problem_active: Mutex::new(problem_active), topic_ended: Mutex::new(None) })
	}

	pub(super) fn topic_ended(&self) -> Option<TopicEnd> {
		self.topic_ended.lock().clone()
	}

	pub(super) fn set_topic_ended(&self, node_id: &str, stored: bool, needs_stop: bool) {
		*self.topic_ended.lock() = Some(TopicEnd { node_id: node_id.to_owned(), stored, needs_stop });
	}
}

fn problem_parameters() -> Json {
	let mut fields = vec![(
		"statement",
		string("The problem as the learner sees it (markdown + LaTeX). Required unless you pass source. Starts with the problem itself, never a title or heading line: godspeed already titles it \"Problem N\". Must be self-contained and solvable from the session's material. When you pass options, the statement never lists them again and never says how many to pick: the rows say \"Select all that apply\" themselves. NEVER announces the target proposition."),
	)];
	fields.extend(problem_choice_fields());
	fields.extend([
		("source", source_field(None)),
		("mode", one_of_literals(&["recall", "discrimination", "composition"], "REQUIRED \u{2014} the demand mode: recall, discrimination, or composition (bare words, no quotes).")),
		(
			"target",
			json!({
				"type": "array",
				"items": { "type": "string" },
				"minItems": 1,
				"description": "The proposition id(s) this problem exercises, from the session context's [id] list \u{2014} include when the material is in the map (the outcome counts toward the learner's readiness for them); OMIT entirely when it is not (a topic session poses untagged problems). Names are normalized to ids at the seam; an unknown proposition is rejected.",
			}),
		),
		(
			"modelSolution",
			string("REQUIRED \u{2014} the full solution, moves in order, committed BEFORE the learner sees the problem. This IS the reveal \u{2014} conclude shows it verbatim; never re-author it."),
		),
	]);
	object(&["mode", "modelSolution"], fields)
}

/// The problem schema of a study session: it also names the plan node the problem is about, and
/// in a lesson with a problem list (`listed`) may name a listed problem by number.
fn study_problem_parameters(listed: bool) -> Json {
	let mut parameters = problem_parameters();
	let node_id = string("REQUIRED \u{2014} the topic this problem is about: a node id from the [Study plan].");
	if let Some(schema) = parameters.as_obj_mut() {
		if let Some(required) = schema.get_mut("required").and_then(Json::as_arr_mut) {
			required.push(Json::from("nodeId"));
		}
		if let Some(properties) = schema.get_mut("properties").and_then(Json::as_obj_mut) {
			properties.insert("nodeId", node_id);
			if listed {
				properties.insert("number", string("A listed problem's number (post_problems). One listed with its page needs no statement or source."));
			}
		}
	}
	parameters
}

/// The listed problem a pose names by number, or the refusal.
fn listed_problem(list: &Arc<dyn ProblemList>, number: &str) -> Result<Json, Json> {
	let listed = list.problems();
	if listed.is_empty() {
		return Err(invalid_input_result("problem", &["no problems are listed yet \u{2014} post them with post_problems first".to_owned()]));
	}
	listed.iter().find(|p| p["number"].as_str() == Some(number)).cloned().ok_or_else(|| {
		let numbers: Vec<&str> = listed.iter().map(|p| p["number"].str_or_empty()).collect();
		invalid_input_result("problem", &[format!("no problem numbered {}; the numbers are {}", quote(number), numbers.join(", "))])
	})
}

/// Names silently become ids, so the record carries the canonical ones (the mastery trace groups on
/// them); an unresolvable string passes through for the pose to reject. One bare word is a list of
/// one. An empty list, a blank word or the word null means "no targets" and is healed away, so the
/// record's form is tagged or absent, never empty.
fn normalize_target(mut args: Json, graph_nodes: Option<&GraphNodes>) -> Json {
	let Some(obj) = args.as_obj_mut() else { return args };
	let target = match obj.get("target") {
		Some(Json::Arr(list)) => Some(list.clone()),
		// The argument check makes a list of one value too, but it runs after this.
		Some(word @ Json::Str(text)) if !matches!(text.trim(), "" | "null") => Some(vec![word.clone()]),
		_ => None,
	};
	match (graph_nodes, target) {
		(None, Some(target)) if target.is_empty() => {
			obj.remove("target");
		}
		(Some(nodes), Some(target)) if !target.is_empty() => {
			obj.insert("target", target_ids(&target, &nodes()));
		}
		(Some(_), _) => {
			obj.remove("target");
		}
		_ => {}
	}
	args
}

/// Why a pose is refused before its source is looked at, if it is: the problem checks, the
/// statement or source (a listed problem's own piece will do), a problem already active, the
/// targets, and last, in Study, the plan order.
fn pose_refusal(args: &Json, gate: &TurnGate, graph_nodes: Option<&GraphNodes>, plan_nodes: Option<&PlanNodes>, order: Option<&PlanOrder>, has_piece: bool) -> Option<Json> {
	if let Some(problem) = plan_nodes.and_then(|nodes| node_id_problem(&nodes(), args["nodeId"].str_or_empty())) {
		return Some(invalid_input_result("problem", &[problem]));
	}
	let choice_problems = problem_choice_problems(args);
	if !choice_problems.is_empty() {
		return Some(invalid_input_result("problem", &choice_problems));
	}
	if typed(&args["statement"]).is_none() && args["source"].is_null() && !has_piece {
		return Some(invalid_input_result("problem", &[NO_STATEMENT.to_owned()]));
	}
	if *gate.problem_active.lock() {
		return Some(invalid_input_result("problem", &["a problem is already active \u{2014} call conclude on it before posing the next one".to_owned()]));
	}
	// Only tagged problems are checked: an absent target poses freely.
	if let (Some(nodes), Some(target)) = (graph_nodes, args["target"].as_arr().filter(|t| !t.is_empty())) {
		let list = nodes();
		let unknown: Vec<Json> = target.iter().filter(|t| t.as_str().is_none_or(|name| resolve_target_id(name, &list).is_none())).cloned().collect();
		if !unknown.is_empty() {
			return Some(invalid_input_result(
				"problem",
				&[format!(
					"target {} is not a known proposition \u{2014} targets must be proposition ids from the session context; if the material is not in the map, omit target entirely",
					stringify(&Json::Arr(unknown))
				)],
			));
		}
	}
	order.and_then(|order| order.refusal(args["nodeId"].str_or_empty())).map(|skip| invalid_input_result("problem", &[skip]))
}

#[derive(Clone)]
struct StudyPlan {
	record: PlanContext,
	nodes: PlanNodes,
	order: Arc<PlanOrder>,
}

/// What a pose may carry beside its words.
#[derive(Clone, Default)]
pub(crate) struct PoseExtras {
	/// What draws its figure, while the teacher may draw.
	pub(crate) figures: Option<Arc<dyn HeadlessApi>>,
	/// In a folder chat: a coding problem may name the learner's file and its test.
	pub(crate) folder_file: Option<FolderFile>,
}

impl PoseExtras {
	/// `parameters` with the fields these extras offer.
	fn fields(&self, mut parameters: Json) -> Json {
		if self.figures.is_some() {
			parameters = with_figure_field(parameters);
		}
		if self.folder_file.is_some()
			&& let Some(properties) = parameters.get_mut("properties").and_then(Json::as_obj_mut)
		{
			for (name, field) in problem_test_fields() {
				properties.insert(name, field);
			}
		}
		parameters
	}

	/// Why a pose's file and test are refused, if they are: outside a folder chat, not given
	/// together, or naming a file the folder does not hold.
	fn test_refusal(&self, args: &Json) -> Option<Json> {
		let problem = match (problem_test(args), &self.folder_file) {
			(Ok(None), _) => return None,
			(Err(problem), Some(_)) => problem,
			(_, None) => "file and test work only in a chat the learner started from their terminal \u{2014} leave them out.".to_owned(),
			(Ok(Some(test)), Some(in_folder)) if in_folder(&test.file) => return None,
			(Ok(Some(test)), Some(_)) => format!("file {} is not a file in the folder \u{2014} write the starter file first, then give its path inside the folder.", quote(&test.file)),
		};
		Some(invalid_input_result("problem", &[problem]))
	}
}

/// The pose, with its extra checks for a study plan (`plan`) and, in a session with a
/// problem list, its listed problems by number. A `source` is looked up before the problem becomes
/// active; the calls run one at a time, so nothing poses in between. A figure among the `extras`
/// is drawn before the problem becomes active.
fn problem_tool(gate: &Arc<TurnGate>, graph_nodes: Option<GraphNodes>, parameters: Json, plan: Option<StudyPlan>, pages: &Arc<dyn ProblemPages>, list: Option<Arc<dyn ProblemList>>, extras: PoseExtras) -> FnTool {
	let description = "Pose one practice problem. Ends the turn \u{2014} the problem stays in view beside the lesson, and the \
		learner's work and questions on it arrive back as their messages. The modelSolution rides this call's \
		arguments and stays hidden from the learner until you conclude (conclude shows it verbatim \u{2014} the \
		reveal needs no new field). Only one problem may be active \u{2014} conclude it before posing the next.";
	let (gate, run_nodes, prepare_nodes, pages) = (gate.clone(), graph_nodes.clone(), graph_nodes, pages.clone());
	let (parameters, plain) = (extras.fields(parameters), extras.fields(problem_parameters()));
	FnTool::immediate_async("problem", description, parameters, move |args| {
		let (gate, run_nodes, plan, pages, list, extras) = (gate.clone(), run_nodes.clone(), plan.clone(), pages.clone(), list.clone(), extras.clone());
		async move {
			if let Some(plan) = &plan
				&& list.is_none()
				&& !plan_is_running(&plan.record)
			{
				return invalid_input_result("problem", &["Start a plan with plan_init before posing a problem.".to_owned()]);
			}
			let listed = match (&list, args["number"].as_str()) {
				(Some(list), Some(number)) => match listed_problem(list, number) {
					Ok(listed) => Some(listed),
					Err(refusal) => return refusal,
				},
				_ => None,
			};
			let piece = listed.as_ref().map(|p| &p["piece"]).filter(|piece| !piece.is_null());
			let (plan_nodes, order) = plan.as_ref().map(|p| (&p.nodes, p.order.as_ref())).unzip();
			if let Some(refusal) = pose_refusal(&args, &gate, run_nodes.as_ref(), plan_nodes, order, piece.is_some()).or_else(|| extras.test_refusal(&args)) {
				return refusal;
			}
			let mut shown = None;
			if let (Some(piece), None, true) = (piece, typed(&args["statement"]), args["source"].is_null()) {
				if let Some(why) = pages.changed(piece).await {
					return invalid_input_result("problem", &[why]);
				}
				shown = listed.as_ref().map(|p| json!({ "piece": piece.clone(), "text": p["text"].clone() }));
			} else if !args["source"].is_null() {
				match pages.find(&args["source"], typed(&args["statement"])).await {
					Ok(found) => shown = Some(found),
					Err(why) => return invalid_input_result("problem", &[why]),
				}
			}
			let figure = match problem_figure(extras.figures.as_deref(), &args, "problem").await {
				Ok(figure) => figure,
				Err(refusal) => return refusal,
			};
			*gate.problem_active.lock() = true;
			let posed = problem_result("the learner's work and questions on it arrive as their messages.", &args);
			let posed = match shown {
				Some(shown) => with_piece(posed, &shown),
				None => posed,
			};
			with_figure(posed, figure)
		}
	})
	.sequential()
	.prepared(move |args| Ok(normalize_target(heal_encoded_arguments(&args, &plain), prepare_nodes.as_ref())))
}

fn conclude_parameters() -> Json {
	object(
		&["outcome", "verdict", "rung", "missClass", "retest"],
		vec![
			(
				"outcome",
				one_of_literals(
					&["solved", "solvedWithHints", "movedOn", "surrendered", "dismissed"],
					"REQUIRED \u{2014} the outcome: solved, solvedWithHints, movedOn (the learner asked for a different problem or part, in their words), or surrendered (the learner said they give up or asked for this problem's solution) \u{2014} bare words, no quotes (dismissed is synthesized, never yours). A question, \"show me\" or \"give me an example\" is neither: the problem stays open.",
				),
			),
			(
				"verdict",
				string("REQUIRED \u{2014} the plain-language verdict: what was credited, where it broke. On a wrong answer: localize the break, do NOT give the correction. A part the learner left blank is not credited."),
			),
			(
				"rung",
				literals_or_null(&["R0", "R1", "R2", "R3", "R4", "R5"], "REQUIRED \u{2014} the hint-ladder rung the problem needed: R0 through R5, or null = no hint was given (bare, no quotes)."),
			),
			(
				"missClass",
				literals_or_null(
					&["cue", "discrimination", "execution", "careless", "structural"],
					"REQUIRED \u{2014} the miss classification: cue, discrimination, execution, careless, or structural \u{2014} or null = no miss (bare, no quotes).",
				),
			),
			("retest", json!({ "type": "boolean", "description": "REQUIRED \u{2014} true marks the problem for a fresh-surface retest before the session ends." })),
		],
	)
}

/// The conclude description around what the agent does after the result.
fn conclude_description(after_result: &str) -> String {
	format!(
		"Conclude the active problem: records the outcome + verdict, reveals the committed solution, and frees \
		the learner's composer. {after_result} When the learner asked for a different problem or part, pose it \
		right after this result. Never conclude while parts you will still \
		ask remain: concluding shows the solution at once, giving their answers away, so ask them first and conclude \
		after the last part. Nothing may conclude unless a problem is active."
	)
}

/// Concludes under the gate; `result` gives the result for the record's messages as they were
/// before this turn.
fn gated_conclude(description: String, gate: &Arc<TurnGate>, record: PlanContext, result: impl Fn(&Json, &[Json]) -> Json + Send + Sync + 'static) -> FnTool {
	let gate = gate.clone();
	FnTool::immediate("conclude", description, conclude_parameters(), move |args| {
		{
			let mut active = gate.problem_active.lock();
			if !*active {
				return invalid_input_result("conclude", &["no active problem to conclude \u{2014} pose one first".to_owned()]);
			}
			*active = false;
		}
		result(&args, &record_messages(&record.chat_store, &record.chat_id))
	})
	.sequential()
}

/// Practice's conclude: the next problem follows in the same reply unless the learner gave this
/// one up.
fn conclude_tool(gate: &Arc<TurnGate>, record: PlanContext) -> FnTool {
	gated_conclude(conclude_description("Follow the tool result."), gate, record, |args, _| conclude_result(&args["outcome"]))
}

/// Study's conclude: one that finishes its problem's topic while a plan runs ends on that topic's
/// stop and tells the agent to call topic_done, which refuses with no plan running; otherwise it is
/// practice's. A listed problem solved is marked done.
fn study_conclude_tool(gate: &Arc<TurnGate>, record: PlanContext, list: Option<Arc<dyn ProblemList>>, in_folder: bool) -> FnTool {
	let description = conclude_description("Follow the tool result: if the topic is finished, write no prose and call topic_done as it instructs.");
	let ended = gate.clone();
	let plan = record.clone();
	gated_conclude(description, gate, record, move |args, messages| {
		let now = clock::now_ms();
		let active = active_problem_of(messages);
		if let (Some(list), Some(number)) = (&list, active.as_ref().and_then(|a| a.input["number"].as_str()))
			&& conclude_marks_done(&args["outcome"])
		{
			list.mark_done(number);
		}
		let stop = ends_topic(args, active.as_ref()).filter(|_| plan_is_running(&plan)).map(|node_id| {
			ended.set_topic_ended(&node_id, false, false);
			topic_stop(messages, &node_id, now)
		});
		study_conclude_result(stop, &args["outcome"], in_folder)
	})
}

/// A study session's problem and conclude, under the turn gate topic_done shares. The problem
/// names its plan node like a quiz does. A lesson on files has its first file's problem list
/// (`list`): post_problems fills it, a pose may name one of it, and conclude marks it done.
pub(crate) fn study_problem_tools(gate: &Arc<TurnGate>, record: PlanContext, graph_nodes: Option<GraphNodes>, plan: (PlanNodes, Arc<PlanOrder>), pages: &Arc<dyn ProblemPages>, list: Option<&Arc<dyn ProblemList>>, extras: PoseExtras) -> Vec<FnTool> {
	let mut tools = Vec::new();
	if let Some(list) = list {
		tools.push(post_problems_tool(list.clone(), pages.clone()));
	}
	let study_plan = StudyPlan { record: record.clone(), nodes: plan.0, order: plan.1 };
	let in_folder = extras.folder_file.is_some();
	tools.push(problem_tool(gate, graph_nodes, study_problem_parameters(list.is_some()), Some(study_plan), pages, list.cloned(), extras));
	tools.push(study_conclude_tool(gate, record, list.cloned(), in_folder));
	tools
}

/// The practice agent's whole registry. Any side tool `enabled` sets to false is dropped;
/// problem and conclude are the session, so they never are.
pub fn practice_tools(ctx: &PracticeToolContext, enabled: Option<&Json>) -> Vec<FnTool> {
	let gate = TurnGate::new(problem_is_active(&ctx.chat_store, &ctx.chat_id));
	let record = PlanContext::new(ctx.chat_id.clone(), ctx.chat_store.clone());
	let extras = PoseExtras { figures: ctx.side.figures(enabled), folder_file: None };
	let mut tools = vec![problem_tool(&gate, ctx.graph_nodes.clone(), problem_parameters(), None, &ctx.pages, None, extras), conclude_tool(&gate, record)];
	tools.extend(practice_side_tools(ctx.jobs.as_ref(), &ctx.side, &ctx.protected, enabled));
	heal_tool_record(tools)
}

/// The rarely needed set practice and homework share: the learner's files, the research and pdf
/// jobs (demo stays teach-only) and the lesson's side tools. The teacher's Settings
/// switches apply to them.
pub(crate) fn practice_side_tools(jobs: Option<&JobToolContext>, side: &LessonSide, protected: &Arc<Protected>, enabled: Option<&Json>) -> Vec<FnTool> {
	let mut tools = file_tools(side, protected);
	if let Some(jobs) = jobs {
		tools.extend([research_tool(jobs), pdf_tool(jobs)]);
	}
	tools.extend(side.tools());
	filter_enabled(tools, enabled)
}

#[cfg(test)]
mod tests {
	use gs_core::contracts::chat::{STUDY_TOPIC_END_ACK_TEXT, conclude_ack_text};
	use gs_engine::turn::abort::Abort;
	use gs_engine::turn::tool::{Tool, ToolContext};

	use super::*;
	use crate::tools::questions::chat_quiz_tool;
	use crate::tools::test_record::{FakePages, learner_at, planned_record, record};

	/// The plan's node ids, and its order check on a record with no plan, which never refuses.
	fn plan() -> (PlanNodes, Arc<PlanOrder>) {
		(Arc::new(|| vec!["reg".to_owned()]), PlanOrder::new(&record(Vec::new())))
	}

	#[tokio::test]
	async fn a_first_call_that_skips_an_earlier_node_is_refused_once_a_node() {
		let tree = json!({ "nodes": [{ "id": "reg" }, { "id": "cv" }, { "id": "bias" }], "edges": [] });
		let asked_reg = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q0", "name": "quiz", "arguments": { "nodeId": "reg" } }] });
		let lesson = planned_record(tree, vec![asked_reg]);
		let order = PlanOrder::new(&lesson);
		let nodes: PlanNodes = Arc::new(|| ["reg", "cv", "bias"].map(str::to_owned).to_vec());
		let quiz = chat_quiz_tool(&lesson, &order);
		let mut tools = study_problem_tools(&TurnGate::new(false), lesson, None, (nodes, order), &no_pages(), None, PoseExtras::default());
		tools.push(quiz);
		let ask = |node: &str| json!({ "type": "check", "nodeId": node, "question": "Q?", "options": [{ "label": "A" }, { "label": "B" }], "explanation": "E.", "correctAnswer": "A" });
		let pose = json!({ "statement": "s", "nodeId": "bias", "mode": "recall", "modelSolution": "m" });
		let refused = run(&tools, "problem", pose).await;
		assert_eq!(refused["isError"], json!(true), "{refused:?}");
		assert!(refused["content"][0]["text"].str_or_empty().ends_with("- nodeId \"bias\": \"cv\" comes first and nothing in this lesson asked it. Ask it first. His answers in this lesson justify skipping it: send the same call again."), "{refused:?}");
		assert_ne!(run(&tools, "quiz", ask("bias")).await["isError"], json!(true), "sent again, by either tool, it goes through");
		assert_ne!(run(&tools, "quiz", ask("reg")).await["isError"], json!(true), "a node already asked never blocks");
	}

	/// A problem on `reg` posed `minutes` ago, worked on every 4 minutes since.
	fn worked(minutes: i64) -> Vec<Json> {
		let posed = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "statement": "s", "nodeId": "reg" } }], "timestamp": clock::now_ms() - minutes * 60_000 });
		let result = json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "details": null, "isError": false, "timestamp": clock::now_ms() - minutes * 60_000 });
		[vec![posed, result], (0..minutes / 4).map(|i| learner_at(minutes - 4 * (i + 1))).collect()].concat()
	}

	async fn conclude(tool: &FnTool, outcome: &str, rung: Json) -> Json {
		let args = json!({ "outcome": outcome, "verdict": "v", "rung": rung, "missClass": null, "retest": false });
		tool.execute(args, ToolContext { tool_call_id: "c1".to_owned(), abort: Abort::new() }).await.unwrap()
	}

	fn no_pages() -> Arc<dyn ProblemPages> {
		FakePages::new(Err("no pages".to_owned()))
	}

	fn study_conclude(minutes: i64) -> (FnTool, Arc<TurnGate>) {
		study_conclude_with(worked(minutes), PoseExtras::default())
	}

	/// The conclude of a lesson planned on `reg` that holds `messages`.
	fn study_conclude_with(messages: Vec<Json>, extras: PoseExtras) -> (FnTool, Arc<TurnGate>) {
		let gate = TurnGate::new(true);
		let tree = json!({ "nodes": [{ "id": "reg" }], "edges": [] });
		let tools = study_problem_tools(&gate, planned_record(tree, messages), None, plan(), &no_pages(), None, extras);
		(tools.into_iter().find(|t| t.name() == "conclude").unwrap(), gate)
	}

	#[tokio::test]
	async fn a_folder_chats_conclude_says_the_terminal_prints_the_solution() {
		let file: FolderFile = Arc::new(|_: &str| true);
		let folder = PoseExtras { figures: None, folder_file: Some(file) };
		let (tool, _) = study_conclude_with(worked(26), folder);
		let out = conclude(&tool, "solvedWithHints", json!("R3")).await;
		assert_eq!(out["content"][0]["text"].as_str(), Some(conclude_ack_text(&json!("solved"), true)));
		let (tool, _) = study_conclude(26);
		assert_eq!(conclude(&tool, "solvedWithHints", json!("R3")).await["content"][0]["text"].as_str(), Some(conclude_ack_text(&json!("solved"), false)), "a window lesson's folds it");
	}

	#[tokio::test]
	async fn a_study_conclude_that_finishes_its_topic_stops_there() {
		let (tool, gate) = study_conclude(12);
		let out = conclude(&tool, "solvedWithHints", json!("R2")).await;
		assert_eq!(out["content"][0]["text"].as_str(), Some(STUDY_TOPIC_END_ACK_TEXT));
		let stop = &out["details"]["stop"];
		assert_eq!((stop["kind"].as_str(), stop["nodeId"].as_str(), stop["activeMinutes"].as_f64()), (Some("topic"), Some("reg"), Some(12.0)));
		assert_eq!(gate.topic_ended().map(|t| (t.node_id, t.stored)), Some(("reg".to_owned(), false)));
	}

	#[tokio::test]
	async fn a_problem_solved_after_its_plan_ended_goes_on_in_words() {
		let ended = json!({ "role": "custom", "customType": "plan-ended", "content": "[Plan ended]", "display": false, "timestamp": clock::now_ms() });
		let (tool, gate) = study_conclude_with([worked(12), vec![ended]].concat(), PoseExtras::default());
		let out = conclude(&tool, "solved", Json::Null).await;
		assert_eq!((out["content"][0]["text"].as_str(), &out["details"]), (Some(conclude_ack_text(&json!("solved"), false)), &Json::Null), "topic_done refuses with no plan running");
		assert!(gate.topic_ended().is_none());
	}

	#[tokio::test]
	async fn a_conclude_goes_on_unless_the_learner_gave_the_problem_up() {
		let (tool, gate) = study_conclude(26);
		let out = conclude(&tool, "solvedWithHints", json!("R3")).await;
		assert_eq!((out["content"][0]["text"].as_str(), &out["details"]), (Some(conclude_ack_text(&json!("solved"), false)), &Json::Null), "a long problem makes no stop");
		assert!(gate.topic_ended().is_none());
		assert!(conclude_ack_text(&json!("solved"), false).contains("go on in this same reply"));

		let PlanContext { chat_id, chat_store, .. } = record(worked(8));
		let protected = Arc::new(Protected::new(&std::env::temp_dir().join("gs-practice-home"), &std::env::temp_dir().join("gs-practice-data")));
		let ctx = PracticeToolContext { chat_id, chat_store, graph_nodes: None, jobs: None, side: LessonSide::default(), pages: no_pages(), protected };
		let practice = practice_tools(&ctx, None).into_iter().find(|t| t.name() == "conclude").unwrap();
		assert_eq!(conclude(&practice, "solved", Json::Null).await, conclude_result(&json!("solved")));
		let given_up = conclude_ack_text(&json!("surrendered"), false);
		assert!(given_up.contains("END YOUR TURN") && !given_up.contains("go on in this same reply"), "the learner reads the solution first");
		assert!(conclude_ack_text(&json!("dismissed"), false).contains("END YOUR TURN"), "a discarded problem waits too");
	}

	/// Practice's problem tool with figures drawn (unless `enabled` switches them off).
	fn drawing_problem(enabled: Option<&Json>) -> FnTool {
		let PlanContext { chat_id, chat_store, .. } = record(vec![]);
		let side = LessonSide { visual: Some(crate::subagents::test_support::FakeHeadless::new(Err("no demo".to_owned()))), ..LessonSide::default() };
		let protected = Arc::new(Protected::new(&std::env::temp_dir().join("gs-practice-home"), &std::env::temp_dir().join("gs-practice-data")));
		let ctx = PracticeToolContext { chat_id, chat_store, graph_nodes: None, jobs: None, side, pages: no_pages(), protected };
		practice_tools(&ctx, enabled).into_iter().find(|t| t.name() == "problem").unwrap()
	}

	#[tokio::test]
	async fn a_problem_s_figure_is_checked_drawn_and_stored_beside_it() {
		let tool = drawing_problem(None);
		let call = |figure: &str| tool.execute(json!({ "statement": "s", "mode": "recall", "modelSolution": "m", "figure": figure }), ToolContext { tool_call_id: "p1".to_owned(), abort: Abort::new() });
		let refused = call(r#"<svg viewBox="0 0 100 100"><path d="M0 0H50" stroke="red"/></svg>"#).await.unwrap();
		assert_eq!(refused["isError"], json!(true), "a figure that breaks a rule refuses the pose, which stays unposed");
		let posed = call(r#"<svg viewBox="0 0 100 100"><path d="M0 0H50" stroke="var(--ink)"/></svg>"#).await.unwrap();
		assert_eq!(posed["terminate"], json!(true), "{posed:?}");
		assert!(posed["details"]["figure"].str_or_empty().starts_with("<svg width="), "{posed:?}");
		assert_eq!(posed["content"][2]["mimeType"], json!("image/png"), "the teacher sees the render");
	}

	#[tokio::test]
	async fn the_figure_field_is_offered_only_while_figures_are_on() {
		let offered = |tool: &FnTool| !tool.parameters()["properties"]["figure"].is_null();
		assert!(offered(&drawing_problem(None)));
		let off = drawing_problem(Some(&json!({ "visual": false })));
		assert!(!offered(&off));
		let sent = off.execute(json!({ "statement": "s", "mode": "recall", "modelSolution": "m", "figure": "<svg viewBox=\"0 0 1 1\"></svg>" }), ToolContext { tool_call_id: "p1".to_owned(), abort: Abort::new() }).await.unwrap();
		assert_eq!(sent["isError"], json!(true), "a figure sent anyway is refused, never dropped unsaid: {sent:?}");
	}

	#[tokio::test]
	async fn a_target_sent_as_one_word_is_a_list_of_one() {
		let nodes: GraphNodes = Arc::new(|| vec![json!({ "id": "n_a", "name": "Alpha" })]);
		let tree = json!({ "nodes": [{ "id": "reg" }], "edges": [] });
		let tools = study_problem_tools(&TurnGate::new(false), planned_record(tree, vec![]), Some(nodes), plan(), &no_pages(), None, PoseExtras::default());
		let tool = tools.iter().find(|t| t.name() == "problem").unwrap();
		let prepared = |target: Json| tool.prepare_arguments(json!({ "statement": "s", "mode": "recall", "modelSolution": "m", "nodeId": "reg", "target": target })).unwrap();
		for word in ["n_a", "Alpha"] {
			assert_eq!(prepared(json!(word))["target"], json!(["n_a"]), "{word}");
		}
		for none in [json!(""), json!(" "), json!("null"), json!("[]"), json!([]), Json::Null] {
			assert!(prepared(none.clone()).get("target").is_none(), "{none:?} names no target");
		}
		let refused = run(&tools, "problem", prepared(json!("unknown"))).await;
		assert!(refused["details"]["problems"][0].str_or_empty().starts_with("target [\"unknown\"] is not a known proposition"), "{refused:?}");
		let posed = run(&tools, "problem", prepared(json!("Alpha"))).await;
		assert_ne!(posed["isError"], json!(true), "{posed:?}");
	}

	/// A study chat's problem tool: in a folder chat whose folder holds the file `held`, or in the window.
	fn coding_problem(held: Option<&'static str>) -> FnTool {
		let tree = json!({ "nodes": [{ "id": "reg" }], "edges": [] });
		let extras = PoseExtras { figures: None, folder_file: held.map(|held| -> FolderFile { Arc::new(move |file| file == held) }) };
		let tools = study_problem_tools(&TurnGate::new(false), planned_record(tree, vec![]), None, plan(), &no_pages(), None, extras);
		tools.into_iter().find(|t| t.name() == "problem").unwrap()
	}

	#[tokio::test]
	async fn a_folder_chat_s_problem_takes_a_file_in_the_folder_with_its_test() {
		let offered = |tool: &FnTool| ["file", "test"].map(|field| !tool.parameters()["properties"][field].is_null());
		assert_eq!(offered(&coding_problem(Some("two_sum.py"))), [true, true]);
		assert_eq!(offered(&coding_problem(None)), [false, false], "a chat in the window has no folder to test in");

		let pose = |held: Option<&'static str>, file: &'static str, test: &'static str| async move {
			let args = json!({ "statement": "s", "mode": "recall", "modelSolution": "m", "nodeId": "reg", "file": file, "test": test });
			coding_problem(held).execute(args, ToolContext { tool_call_id: "p1".to_owned(), abort: Abort::new() }).await.unwrap()
		};
		let posed = pose(Some("two_sum.py"), "two_sum.py", "python3 test_two_sum.py").await;
		assert_eq!((&posed["terminate"], &posed["isError"]), (&json!(true), &Json::Null), "{posed:?}");
		let refused = |out: Json| {
			assert_eq!(out["isError"], json!(true), "a refused pose stays unposed: {out:?}");
			out["details"]["problems"][0].str_or_empty().to_owned()
		};
		assert!(refused(pose(Some("two_sum.py"), "sum.py", "python3 test_two_sum.py").await).starts_with("file \"sum.py\" is not a file in the folder"));
		assert!(refused(pose(Some("two_sum.py"), "two_sum.py", "").await).starts_with("file needs test"));
		assert!(refused(pose(None, "two_sum.py", "python3 test_two_sum.py").await).starts_with("file and test work only in a chat the learner started from their terminal"), "sent anyway, they are refused, never dropped unsaid");
	}

	async fn pose_with(input: Json, pages: Arc<dyn ProblemPages>) -> (Json, Arc<TurnGate>) {
		let gate = TurnGate::new(false);
		let tree = json!({ "nodes": [{ "id": "reg" }], "edges": [] });
		let tools = study_problem_tools(&gate, planned_record(tree, vec![]), None, plan(), &pages, None, PoseExtras::default());
		let tool = tools.into_iter().find(|t| t.name() == "problem").unwrap();
		(tool.execute(input, ToolContext { tool_call_id: "p1".to_owned(), abort: Abort::new() }).await.unwrap(), gate)
	}

	async fn pose(input: Json) -> Json {
		pose_with(input, no_pages()).await.0
	}

	fn from_page() -> Json {
		json!({ "mode": "recall", "modelSolution": "m", "nodeId": "reg", "source": { "fileId": "f_1", "page": 2, "starts": "2. Second" } })
	}

	#[tokio::test]
	async fn a_source_poses_the_piece_and_gives_the_teacher_its_words() {
		let shown = json!({ "piece": { "fileId": "f_1" }, "text": "2. Second problem" });
		let pages = FakePages::new(Ok(shown.clone()));
		let (out, gate) = pose_with(from_page(), pages.clone()).await;
		assert_eq!(out["details"], shown);
		assert_eq!(out["terminate"], Json::Bool(true));
		assert_eq!(out["content"][0]["text"].as_str().unwrap(), "Problem posed \u{2014} the turn ends here; the learner's work and questions on it arrive as their messages.\nThe problem as the file prints it:\n2. Second problem");
		assert!(*gate.problem_active.lock());
		assert_eq!(pages.asked.lock().as_slice(), [(from_page()["source"].clone(), None)]);
		let mut typed = from_page();
		typed.try_set("statement", "Typed words").unwrap();
		let again = FakePages::new(Ok(shown));
		pose_with(typed, again.clone()).await;
		assert_eq!(again.asked.lock()[0].1.as_deref(), Some("Typed words"), "a scan keeps what the teacher typed");
	}

	#[tokio::test]
	async fn a_source_that_is_not_found_refuses_and_poses_nothing() {
		let (out, gate) = pose_with(from_page(), FakePages::new(Err("\"2. Second\" is not on page 2.".to_owned()))).await;
		assert_eq!(out["isError"].as_bool(), Some(true));
		assert!(out["details"]["problems"][0].as_str().unwrap().contains("is not on page 2"));
		assert!(!*gate.problem_active.lock());
	}

	#[tokio::test]
	async fn a_pose_needs_a_statement_or_a_source() {
		let mut bare = from_page();
		bare.as_obj_mut().unwrap().remove("source");
		let out = pose(bare.clone()).await;
		assert_eq!(out["details"]["problems"][0].as_str(), Some("give the statement, or a source to show the page itself"));
		bare.try_set("statement", "  ").unwrap();
		assert_eq!(pose(bare).await["isError"].as_bool(), Some(true), "spaces are no statement");
		let (typed_only, _) = pose_with(json!({ "statement": "s", "mode": "recall", "modelSolution": "m", "nodeId": "reg" }), no_pages()).await;
		assert_eq!(typed_only["details"], Json::Null);
	}

	#[tokio::test]
	async fn a_choice_problem_takes_two_to_eight_labelled_options() {
		let labels = |n: usize| (0..n).map(|i| json!({ "label": format!("choice {i}") })).collect::<Vec<_>>();
		let with = |extra: Json| {
			let mut input = json!({ "statement": "s", "mode": "recall", "modelSolution": "m", "nodeId": "reg" });
			for (key, value) in extra.as_obj().unwrap().iter() {
				input.as_obj_mut().unwrap().insert(key, value.clone());
			}
			input
		};
		let problem_of = |out: &Json| out["details"]["problems"][0].as_str().unwrap_or_default().to_owned();
		let out = pose(with(json!({ "options": labels(1) }))).await;
		assert_eq!(out["isError"].as_bool(), Some(true));
		assert!(problem_of(&out).contains("1 items"), "{}", problem_of(&out));
		assert!(problem_of(&pose(with(json!({ "options": labels(9) }))).await).contains("9 items"));
		assert!(problem_of(&pose(with(json!({ "options": [{ "label": "a" }, { "label": "  " }] }))).await).contains("options[1].label is empty"));
		assert!(problem_of(&pose(with(json!({ "multiSelect": true }))).await).contains("multiSelect needs options"));
		let posed = pose(with(json!({ "options": labels(2), "multiSelect": true }))).await;
		assert_ne!(posed["isError"].as_bool(), Some(true), "two options is enough");
		assert!(posed["content"][0]["text"].str_or_empty().ends_with("and these letters:\nA. choice 0\nB. choice 1"), "the teacher is told what each letter is: {posed:?}");
	}

	/// A lesson on files' list: f_test's problems, 1 cut from its page and 2 typed.
	struct FirstFile(Mutex<Vec<Json>>);

	impl ProblemList for FirstFile {
		fn problems(&self) -> Vec<Json> {
			self.0.lock().clone()
		}
		fn post(&self, problems: &[Json]) -> Option<String> {
			*self.0.lock() = problems.to_vec();
			None
		}
		fn mark_done(&self, number: &str) {
			for p in self.0.lock().iter_mut().filter(|p| p["number"].as_str() == Some(number)) {
				p.try_set("done", true).unwrap();
			}
		}
		fn file_id(&self) -> Option<String> {
			Some("f_test".to_owned())
		}
	}

	fn first_file() -> Arc<FirstFile> {
		Arc::new(FirstFile(Mutex::new(vec![
			json!({ "number": "1", "title": "Limits", "text": "1. Find the limit.", "piece": { "fileId": "f_test" }, "done": false }),
			json!({ "number": "2", "title": "Series", "text": "Sum it.", "done": false }),
		])))
	}

	fn files_tools(list: &Arc<FirstFile>, messages: Vec<Json>, pages: &Arc<FakePages>, active: bool) -> Vec<FnTool> {
		let list: Arc<dyn ProblemList> = list.clone();
		let pages: Arc<dyn ProblemPages> = pages.clone();
		study_problem_tools(&TurnGate::new(active), record(messages), None, plan(), &pages, Some(&list), PoseExtras::default())
	}

	async fn run(tools: &[FnTool], name: &str, args: Json) -> Json {
		tools.iter().find(|t| t.name() == name).unwrap().execute(args, ToolContext { tool_call_id: "t1".to_owned(), abort: Abort::new() }).await.unwrap()
	}

	#[tokio::test]
	async fn a_lesson_on_files_lists_only_its_first_files_problems() {
		let pages = FakePages::new(Ok(json!({ "piece": { "fileId": "f_test" }, "text": "3. Prove it." })));
		let tools = files_tools(&first_file(), vec![], &pages, false);
		let other = json!({ "problems": [{ "number": "3", "title": "Proof", "source": { "fileId": "f_key", "page": 1, "starts": "3. Prove" } }] });
		let out = run(&tools, "post_problems", other).await;
		assert!(out["content"][0]["text"].str_or_empty().contains("problem 3: its source is in f_key, but this lesson lists the problems of f_test only"), "{out:?}");
		assert!(pages.asked.lock().is_empty(), "nothing is looked up");
		let unnamed = json!({ "problems": [{ "number": "3", "title": "Proof", "source": { "page": 1, "starts": "3. Prove" } }] });
		assert_ne!(run(&tools, "post_problems", unnamed).await["isError"].as_bool(), Some(true));
		assert_eq!(pages.asked.lock()[0].0["fileId"].as_str(), Some("f_test"), "a source names the first file");
	}

	#[tokio::test]
	async fn a_listed_problem_is_posed_by_number_and_solved_marks_it_done() {
		let list = first_file();
		let pages = FakePages::new(Err("no pages".to_owned()));
		let tools = files_tools(&list, vec![], &pages, false);
		let by_number = |number: &str| json!({ "number": number, "mode": "recall", "modelSolution": "m", "nodeId": "reg" });
		let out = run(&tools, "problem", by_number("1")).await;
		assert_eq!((out["details"]["piece"]["fileId"].as_str(), out["details"]["text"].as_str()), (Some("f_test"), Some("1. Find the limit.")), "{out:?}");
		let tools = files_tools(&list, vec![], &pages, false);
		assert!(run(&tools, "problem", by_number("9")).await["content"][0]["text"].str_or_empty().contains("no problem numbered \"9\"; the numbers are 1, 2"));
		assert!(run(&tools, "problem", by_number("2")).await["content"][0]["text"].str_or_empty().contains(NO_STATEMENT), "a typed problem needs its statement");

		let posed = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": by_number("1") }], "timestamp": clock::now_ms() });
		let result = json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "details": null, "isError": false, "timestamp": clock::now_ms() });
		let open = || files_tools(&list, vec![posed.clone(), result.clone()], &pages, true);
		conclude(open().iter().find(|t| t.name() == "conclude").unwrap(), "movedOn", Json::Null).await;
		assert_eq!(list.0.lock()[0]["done"], json!(false), "moved on: not done");
		conclude(open().iter().find(|t| t.name() == "conclude").unwrap(), "solved", Json::Null).await;
		assert_eq!(list.0.lock()[0]["done"], json!(true));
	}

	#[tokio::test]
	async fn a_listed_piece_of_a_file_that_changed_is_refused_and_opens_nothing() {
		let pages = FakePages::new(Err("no pages".to_owned()));
		*pages.changed.lock() = Some("the PDF changed".to_owned());
		let tools = files_tools(&first_file(), vec![], &pages, false);
		let pose = || run(&tools, "problem", json!({ "number": "1", "mode": "recall", "modelSolution": "m", "nodeId": "reg" }));
		assert_eq!(pose().await["details"]["problems"][0].as_str(), Some("the PDF changed"));
		*pages.changed.lock() = None;
		assert_ne!(pose().await["isError"].as_bool(), Some(true), "the refused call left no problem open");
	}

	#[test]
	fn the_pose_schema_offers_options_and_multi_select_as_optional() {
		assert!(study_problem_parameters(true)["properties"]["number"].as_obj().is_some() && study_problem_parameters(false)["properties"].get("number").is_none());
		for parameters in [problem_parameters(), study_problem_parameters(false), study_problem_parameters(true)] {
			assert_eq!(parameters["properties"]["source"]["required"], json!(["fileId", "page", "starts"]));
			assert!(!parameters["required"].items().contains(&Json::from("statement")), "a source may stand in for it");
			assert!(parameters["properties"]["options"]["items"]["properties"]["label"].as_obj().is_some());
			assert_eq!(parameters["properties"]["multiSelect"]["type"].as_str(), Some("boolean"));
			let required: Vec<&str> = parameters["required"].as_arr().unwrap().iter().filter_map(Json::as_str).collect();
			assert!(!required.contains(&"options") && !required.contains(&"multiSelect"));
		}
	}

	#[tokio::test]
	async fn problem_refuses_in_plain_chat_and_after_plan_ended_without_a_list() {
		let tree = json!({ "nodes": [{ "id": "reg" }], "edges": [] });
		let ended = json!({ "role": "custom", "customType": "plan-ended", "content": "[Plan ended] The learner ended the plan. Continue as a plain chat unless they ask for a new plan.", "display": false, "timestamp": 1 });
		for ctx in [record(vec![]), planned_record(tree, vec![ended])] {
			let tools = study_problem_tools(&TurnGate::new(false), ctx, None, plan(), &no_pages(), None, PoseExtras::default());
			let out = run(&tools, "problem", json!({ "statement": "s", "mode": "recall", "modelSolution": "m", "nodeId": "reg" })).await;
			assert_eq!(out["isError"], json!(true), "{out:?}");
			assert_eq!(out["details"]["problems"][0].as_str(), Some("Start a plan with plan_init before posing a problem."));
		}
	}
}
