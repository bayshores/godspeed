//! The question tools: client-answered, so each call only checks the
//! authoring rules and returns the "question posed" placeholder that ends the turn.

use std::collections::HashSet;
use std::sync::Arc;

use gs_core::session::argument_heal::heal_encoded_arguments;
use gs_core::session::code_question::{plan_write_code_input_schema, write_code_input_problems, write_code_input_schema};
use gs_core::session::plan_step_bar::skipped_node;
use gs_core::session::question_core::{
	ask_input_schema, ask_option_problems, explain_input_base, explain_input_object, explain_input_problems, normalize_quiz_type, parse_options_if_string, probe_quiz_input_schema, quiz_input_object, quiz_input_problems,
	study_quiz_input_object, without_broken_keep,
};
use gs_engine::turn::tool_execute::{invalid_input_result, question_result};
use gs_json::{Json, json, stringify_pretty};
use parking_lot::Mutex;

use super::fn_tool::FnTool;
use super::heal::heal_tool_record;
use super::plan::{PlanContext, plan_is_running};

/// Models sometimes send `options` as a JSON-encoded string; this runs before validation so a
/// double-encoded call lands instead of costing a retry. Anything unparseable passes through.
fn prepare_question_arguments(mut args: Json) -> Result<Json, String> {
	let parsed = args["options"].as_str().and_then(|_| parse_options_if_string(Some(&args["options"]))).filter(|p| p.as_arr().is_some());
	if let (Some(parsed), Some(obj)) = (parsed, args.as_obj_mut()) {
		obj.insert("options", parsed);
	}
	Ok(args)
}

/// The tool's answer for the authoring problems found: an error result to retry on, or the
/// placeholder that ends the turn.
fn verdict(name: &str, problems: &[String]) -> Json {
	if problems.is_empty() { question_result() } else { invalid_input_result(name, problems) }
}

pub(crate) fn ask_user_question_tool() -> FnTool {
	let description = "Ask the learner one ungraded question and wait for their reply. Use when requirements, preferences, or decisions are ambiguous. ONE question per turn: call once, then end your turn.";
	FnTool::immediate("ask_user_question", description, ask_input_schema(), |args| {
		let options = args["options"].as_arr().cloned().unwrap_or_default();
		verdict("ask_user_question", &ask_option_problems(&options))
	})
	.sequential()
	.prepared(prepare_question_arguments)
	// The schema check rejects such a call before it runs; called bare, it fails with this message.
	.with_run(|run| {
		Arc::new(move |args, ctx| {
			let run = run.clone();
			Box::pin(async move {
				if !matches!(args["options"], Json::Null | Json::Arr(_)) {
					return Err("options.forEach is not a function".to_owned());
				}
				run(args, ctx).await
			})
		})
	})
}

/// The example call every quiz description ends with: its escaping is the exemplar the models
/// copy, and the same body serves every variant.
fn quiz_example_body() -> Vec<(&'static str, Json)> {
	vec![
		("question", json!("A signal is $y=\\sin(2x)$ and $\\frac{dx}{dt}=3$. What is $\\frac{dy}{dt}$?")),
		(
			"options",
			json!([
				{ "label": "$6\\cos(2x)$", "value": "a" },
				{ "label": "$2\\cos(2x)$", "value": "b" },
				{ "label": "$3\\cos(2x)$", "value": "c" },
			]),
		),
		("explanation", json!("The phase changes twice as fast as $x$; multiply by the sine's slope:\n$$\n\\frac{dy}{dt}=\\cos(2x)\\cdot2\\cdot3=6\\cos(2x)\n$$")),
		("correctAnswer", json!("a")),
	]
}

/// The quiz mechanics every variant shares; `with_node` is the teach variant, which also names
/// the question's role and the plan node.
fn quiz_description(name: &str, with_node: bool) -> String {
	let mut text = "Ask one GRADED multiple-choice question with a known correct answer, instantly graded. Options-only (single or multi-select) plus automatic 'I don't know' and optional learner thinking. ".to_owned();
	if with_node {
		text.push_str("Declare `type` and `nodeId` (validated against the plan map; when no node fits directly, use the nearest node). ");
	}
	text.push_str(&format!("ONE question per turn: call {name} once, then end your turn."));
	// The teach example leads with the required pair models drop most; the probe one carries none.
	let mut example = gs_json::Obj::new();
	if with_node {
		example.insert("type", "check");
		example.insert("nodeId", "chain-rule");
	}
	for (key, value) in quiz_example_body() {
		example.insert(key, value);
	}
	text.push_str("\nExample (escape LaTeX backslashes as \\\\ and newlines as \\n):\n```json\n");
	text.push_str(&stringify_pretty(&Json::Obj(example), "  "));
	text.push_str("\n```");
	if with_node {
		text.push_str(" Copy an exact nodeId from the plan map ([Study plan] or plan_init).");
	}
	text
}

/// The Chat quiz description: requires type and nodeId while a plan runs, omits nodeId in a plain chat.
fn chat_quiz_description() -> String {
	let mut example = gs_json::Obj::new();
	example.insert("type", "check");
	example.insert("nodeId", "chain-rule");
	for (key, value) in quiz_example_body() {
		example.insert(key, value);
	}
	format!(
		"Ask one GRADED multiple-choice question with a known correct answer, instantly graded. Options-only (single or multi-select) plus automatic 'I don't know' and optional learner thinking. \
		While a plan runs, declare `type` and `nodeId` (validated against the plan map; when no node fits directly, use the nearest node); in a plain chat with no plan, omit `nodeId`. \
		ONE question per turn: call quiz once, then end your turn.\n\
		Example (escape LaTeX backslashes as \\\\ and newlines as \\n):\n```json\n{}\n``` \
		While a plan runs, copy an exact nodeId from the plan map ([Study plan] or plan_init); in a plain chat with no plan, omit `nodeId`.",
		stringify_pretty(&Json::Obj(example), "  ")
	)
}

const PLAN_REQUIRED_FOR_OPEN_QUESTION: &str = "Start a plan with plan_init to ask a written or code question; in a plain chat use quiz.";

const NODE_ID_RULE: &str = "Set `nodeId` (required) to a node id from this session's plan map. ";

/// The explain mechanics (free-recall quizzing): the commitment rule is the grading contract.
fn explain_description(name: &str, with_node: bool) -> String {
	let node = if with_node { NODE_ID_RULE } else { "" };
	format!(
		"Ask the learner to EXPLAIN in their own words (graded free-recall check, no options). Commit the full `correctAnswer` (reasoning included) before they see it; nothing of it shows on submit, and once they have a verdict the card they open names it. On return, call `grade_answer` strictly against your commitment before giving feedback. {node}ONE question per turn: call {name} once, then end your turn."
	)
}

/// The prober's multiple-choice tool, named `probe` so a probe-phase call shape never carries
/// into teaching.
pub(crate) fn probe_quiz_tool() -> FnTool {
	FnTool::immediate("probe", quiz_description("probe", false), probe_quiz_input_schema(), |args| verdict("probe", &quiz_input_problems(&args))).sequential().prepared(prepare_question_arguments)
}

/// The prober's free-recall tool, named `recall` for the same reason.
pub(crate) fn probe_explain_tool() -> FnTool {
	FnTool::immediate("recall", explain_description("recall", false), explain_input_base(), |args| verdict("recall", &explain_input_problems(&args))).sequential().prepared(prepare_question_arguments)
}

pub(crate) fn write_code_tool() -> FnTool {
	let description = "Ask the learner to WRITE CODE in an editor starting with `starter` (plus 'I don't know' and optional thinking). Returns {\"kind\":\"code\",\"code\":...,\"language\":...}; on return, call `grade_answer` before writing feedback. ONE question per turn: call once, then end your turn.";
	FnTool::immediate("write_code", description, write_code_input_schema(), |args| verdict("write_code", &write_code_input_problems(&args))).sequential()
}

/// The plan's node ids, read from the live chat record so mid-turn rewrites count.
pub(crate) fn plan_node_ids(ctx: &PlanContext) -> Vec<String> {
	let Some(record) = ctx.chat_store.get_chat(&ctx.chat_id) else { return Vec::new() };
	record["tree"]["nodes"].items().iter().filter_map(|n| n["id"].as_str().map(str::to_owned)).collect()
}

/// The refusal for a nodeId that is in none of the plan's `known` ids.
pub(crate) fn node_id_problem(known: &[String], node_id: &str) -> Option<String> {
	if known.iter().any(|id| id == node_id) {
		return None;
	}
	let hint = if known.is_empty() {
		"No plan map exists yet \u{2014} call plan_init before posing quizzes.".to_owned()
	} else {
		let more = if known.len() > 5 { ", \u{2026}" } else { "" };
		format!("Copy one of the plan's node ids exactly ({}{more}).", known.iter().take(5).cloned().collect::<Vec<_>>().join(", "))
	};
	Some(format!("nodeId \"{node_id}\" matches no node in this session's plan map. {hint}"))
}

/// A Study turn's plan-order check, shared by its question and its problem: the first tagged call
/// on a node that skips an earlier node nothing in the lesson asked is refused, once a node, so a
/// skip his answers justify goes through when sent again.
pub(crate) struct PlanOrder {
	record: PlanContext,
	warned: Mutex<HashSet<String>>,
}

impl PlanOrder {
	pub fn new(record: &PlanContext) -> Arc<PlanOrder> {
		Arc::new(PlanOrder { record: record.clone(), warned: Mutex::default() })
	}

	/// The refusal for a call tagged `node_id`, or none.
	pub(super) fn refusal(&self, node_id: &str) -> Option<String> {
		let chat = self.record.chat_store.get_chat(&self.record.chat_id)?;
		let earlier = skipped_node(&chat["tree"], chat["messages"].items(), node_id)?;
		self.warned.lock().insert(node_id.to_owned()).then(|| {
			format!("nodeId \"{node_id}\": \"{earlier}\" comes first and nothing in this lesson asked it. Ask it first. His answers in this lesson justify skipping it: send the same call again.")
		})
	}
}

/// The refusal for a missing or invalid `type` while a plan is running.
fn quiz_type_problem(raw: &Json) -> Option<String> {
	if normalize_quiz_type(raw).is_some() {
		return None;
	}
	match raw.as_str().map(str::trim).filter(|s| !s.is_empty()) {
		Some(bad) => Some(format!("type \"{bad}\" is not valid while a plan is running: pass \"predict\" or \"check\".")),
		None => Some("type is required while a plan is running: pass \"predict\" or \"check\".".to_owned()),
	}
}

/// A question's authoring problems with its `type` and `with_node_checks`.
fn with_plan_checks(mut problems: Vec<String>, known: &[String], args: &Json, order: Option<&PlanOrder>) -> Vec<String> {
	problems.extend(quiz_type_problem(&args["type"]));
	with_node_checks(problems, known, args, order)
}

/// A question's problems so far with its plan-node check, then in Chat, once nothing else is
/// wrong, its plan-order check.
fn with_node_checks(mut problems: Vec<String>, known: &[String], args: &Json, order: Option<&PlanOrder>) -> Vec<String> {
	problems.extend(node_id_problem(known, args["nodeId"].str_or_empty()));
	if let Some(order) = order.filter(|_| problems.is_empty()) {
		problems.extend(order.refusal(args["nodeId"].str_or_empty()));
	}
	problems
}

/// The teach quiz: the shared authoring rules plus the plan-node check.
pub(crate) fn teach_quiz_tool(ctx: &PlanContext) -> FnTool {
	let ctx = ctx.clone();
	FnTool::immediate("quiz", quiz_description("quiz", true), quiz_input_object(), move |args| verdict("quiz", &with_plan_checks(quiz_input_problems(&args), &plan_node_ids(&ctx), &args, None)))
		.sequential()
		.prepared(prepare_question_arguments)
}

/// The Chat quiz: when a plan runs, checks `type`, `nodeId`, and plan order (plus `standalone`
/// and `keep`); in a plain chat with no plan, checks only the core quiz authoring rules.
pub(crate) fn chat_quiz_tool(ctx: &PlanContext, order: &Arc<PlanOrder>) -> FnTool {
	let (ctx, order) = (ctx.clone(), order.clone());
	FnTool::immediate("quiz", chat_quiz_description(), study_quiz_input_object(), move |args| {
		let problems = quiz_input_problems(&args);
		let problems = if plan_is_running(&ctx) { with_plan_checks(problems, &plan_node_ids(&ctx), &args, Some(order.as_ref())) } else { problems };
		verdict("quiz", &problems)
	})
	.sequential()
	.prepared(prepare_study_quiz)
}

/// The Chat quiz's preparation: a keep that breaks its own rules leaves the prepared copy, so the
/// quiz is never refused for it; then `options` sent as a string, then any field sent JSON-encoded.
fn prepare_study_quiz(args: Json) -> Result<Json, String> {
	Ok(heal_encoded_arguments(&prepare_question_arguments(without_broken_keep(args))?, &study_quiz_input_object()))
}

/// The teach free-recall tool, with the same plan-node check.
pub(crate) fn teach_explain_tool(ctx: &PlanContext) -> FnTool {
	let ctx = ctx.clone();
	FnTool::immediate("explain", explain_description("explain", true), explain_input_object(), move |args| {
		verdict("explain", &with_plan_checks(explain_input_problems(&args), &plan_node_ids(&ctx), &args, None))
	})
	.sequential()
	.prepared(prepare_question_arguments)
}

/// The Chat free-recall tool: requires a running plan, then runs the authoring, plan-node and
/// plan-order checks.
pub(crate) fn chat_explain_tool(ctx: &PlanContext, order: &Arc<PlanOrder>) -> FnTool {
	let (ctx, order) = (ctx.clone(), order.clone());
	let description = format!("{} Requires a running plan; in a plain chat use quiz.", explain_description("explain", true));
	FnTool::immediate("explain", description, explain_input_object(), move |args| {
		if !plan_is_running(&ctx) {
			return invalid_input_result("explain", &[PLAN_REQUIRED_FOR_OPEN_QUESTION.to_owned()]);
		}
		verdict("explain", &with_plan_checks(explain_input_problems(&args), &plan_node_ids(&ctx), &args, Some(order.as_ref())))
	})
	.sequential()
	.prepared(prepare_question_arguments)
}

/// The Chat code-writing tool: requires a running plan, then runs the authoring, plan-node and
/// plan-order checks. A code question has no `type`.
pub(crate) fn chat_write_code_tool(ctx: &PlanContext, order: &Arc<PlanOrder>) -> FnTool {
	let (ctx, order) = (ctx.clone(), order.clone());
	let description = format!("Ask the learner to WRITE CODE in an editor starting with `starter` (plus 'I don't know' and optional thinking). Returns {{\"kind\":\"code\",\"code\":...,\"language\":...}}; on return, call `grade_answer` before writing feedback. Requires a running plan; in a plain chat use quiz. {NODE_ID_RULE}ONE question per turn: call once, then end your turn.");
	FnTool::immediate("write_code", description, plan_write_code_input_schema(), move |args| {
		if !plan_is_running(&ctx) {
			return invalid_input_result("write_code", &[PLAN_REQUIRED_FOR_OPEN_QUESTION.to_owned()]);
		}
		verdict("write_code", &with_node_checks(write_code_input_problems(&args), &plan_node_ids(&ctx), &args, Some(order.as_ref())))
	})
	.sequential()
}

/// The teach questions without a record to read: quiz with no node check, plus ask.
pub fn bare_question_tools() -> Vec<FnTool> {
	let quiz = FnTool::immediate("quiz", "Ask the learner a graded question.", quiz_input_object(), |args| verdict("quiz", &quiz_input_problems(&args))).sequential();
	heal_tool_record(vec![quiz, ask_user_question_tool()])
}

#[cfg(test)]
mod tests {
	use gs_engine::turn::abort::Abort;
	use gs_engine::turn::tool::{Tool, ToolContext};

	use super::*;
	use crate::tools::plan::plan_init_tool;
	use crate::tools::test_record::{planned_record, record};

	async fn run(tool: &FnTool, args: Json) -> Json {
		let prepared = tool.prepare_arguments(args).unwrap();
		tool.execute(prepared, ToolContext { tool_call_id: "q1".to_owned(), abort: Abort::new() }).await.unwrap()
	}

	fn bare_quiz_args() -> Json {
		json!({
			"question": "What is $2+2$?",
			"options": [{ "label": "$4$", "value": "a" }, { "label": "$5$", "value": "b" }],
			"explanation": "Add two and two.",
			"correctAnswer": "a",
		})
	}

	fn explain_args(node_id: &str) -> Json {
		json!({ "type": "check", "nodeId": node_id, "question": "Why?", "correctAnswer": "Because." })
	}

	fn code_args(node_id: &str) -> Json {
		json!({ "nodeId": node_id, "question": "Write f", "starter": "def f():", "language": "python" })
	}

	#[tokio::test]
	async fn plain_chat_allows_node_free_quiz_and_refuses_open_questions() {
		let ctx = record(Vec::new());
		let order = PlanOrder::new(&ctx);
		let quiz = chat_quiz_tool(&ctx, &order);
		let explain = chat_explain_tool(&ctx, &order);
		let code = chat_write_code_tool(&ctx, &order);

		let ok = run(&quiz, bare_quiz_args()).await;
		assert_eq!(ok["terminate"], json!(true), "{ok:?}");
		assert_ne!(ok["isError"], json!(true));

		let refused_explain = run(&explain, explain_args("alpha")).await;
		assert_eq!(refused_explain["isError"], json!(true));
		assert_eq!(refused_explain["details"]["problems"][0].as_str(), Some(PLAN_REQUIRED_FOR_OPEN_QUESTION));

		let refused_code = run(&code, code_args("alpha")).await;
		assert_eq!(refused_code["isError"], json!(true));
		assert_eq!(refused_code["details"]["problems"][0].as_str(), Some(PLAN_REQUIRED_FOR_OPEN_QUESTION));
	}

	#[tokio::test]
	async fn same_turn_plan_init_activates_plan_checks_and_open_questions_after_plan_ended() {
		let old_tree = json!({ "nodes": [{ "id": "old" }], "edges": [] });
		let ended = json!({ "role": "custom", "customType": "plan-ended", "content": "[Plan ended] The learner ended the plan. Continue as a plain chat unless they ask for a new plan.", "display": false, "timestamp": 1 });
		let ctx = planned_record(old_tree, vec![ended]);
		let order = PlanOrder::new(&ctx);
		let init = plan_init_tool(&ctx);
		let quiz = chat_quiz_tool(&ctx, &order);
		let explain = chat_explain_tool(&ctx, &order);
		let code = chat_write_code_tool(&ctx, &order);

		assert!(!plan_is_running(&ctx));
		assert_eq!(run(&quiz, bare_quiz_args()).await["terminate"], json!(true));
		assert_eq!(run(&explain, explain_args("old")).await["isError"], json!(true));
		assert_eq!(run(&code, code_args("old")).await["isError"], json!(true));

		let wrote = run(&init, json!({ "mermaid": "graph TD\n  fresh[Fresh]" })).await;
		assert_eq!(wrote["details"]["ok"], json!(true), "{wrote:?}");
		assert!(plan_is_running(&ctx));

		let missing_node = run(&quiz, bare_quiz_args()).await;
		assert_eq!(missing_node["isError"], json!(true), "plan now requires a valid nodeId");
		let mut with_node = bare_quiz_args();
		with_node.as_obj_mut().unwrap().insert("type", "check");
		with_node.as_obj_mut().unwrap().insert("nodeId", "fresh");
		assert_eq!(run(&quiz, with_node).await["terminate"], json!(true));
		assert_eq!(run(&explain, explain_args("fresh")).await["terminate"], json!(true));
		assert_eq!(run(&code, code_args("fresh")).await["terminate"], json!(true));
	}

	#[tokio::test]
	async fn a_code_question_names_its_plan_node_and_keeps_the_plan_order() {
		let tree = json!({ "nodes": [{ "id": "alpha" }, { "id": "beta" }], "edges": [] });
		let ctx = planned_record(tree, Vec::new());
		let code = chat_write_code_tool(&ctx, &PlanOrder::new(&ctx));
		assert_eq!(code.parameters()["required"], json!(["nodeId", "question"]));

		for unknown in ["", "gamma"] {
			let refused = run(&code, code_args(unknown)).await;
			assert_eq!(refused["isError"], json!(true), "{refused:?}");
			assert!(refused["details"]["problems"][0].str_or_empty().contains("matches no node"), "{refused:?}");
		}
		let skipping = run(&code, code_args("beta")).await;
		assert!(skipping["details"]["problems"][0].str_or_empty().contains("comes first"), "{skipping:?}");
		assert_eq!(run(&code, code_args("beta")).await["terminate"], json!(true), "a skip sent again goes through");
		assert_eq!(run(&code, code_args("alpha")).await["terminate"], json!(true));
	}

	#[tokio::test]
	async fn planned_quiz_requires_valid_type_while_plain_chat_allows_omitting_it() {
		let plain = record(Vec::new());
		let plain_quiz = chat_quiz_tool(&plain, &PlanOrder::new(&plain));
		let ok = run(&plain_quiz, bare_quiz_args()).await;
		assert_eq!(ok["terminate"], json!(true), "plain chat allows omitting type and nodeId: {ok:?}");

		let tree = json!({ "nodes": [{ "id": "alpha" }], "edges": [] });
		let planned = planned_record(tree, Vec::new());
		let planned_quiz = chat_quiz_tool(&planned, &PlanOrder::new(&planned));

		let mut missing_type = bare_quiz_args();
		missing_type.as_obj_mut().unwrap().insert("nodeId", "alpha");
		let refused_missing = run(&planned_quiz, missing_type).await;
		assert_eq!(refused_missing["isError"], json!(true), "{refused_missing:?}");
		assert!(refused_missing["details"]["problems"][0].str_or_empty().contains("type is required"), "{refused_missing:?}");

		let mut invalid_type = bare_quiz_args();
		invalid_type.as_obj_mut().unwrap().insert("nodeId", "alpha");
		invalid_type.as_obj_mut().unwrap().insert("type", "warm-up");
		let refused_invalid = run(&planned_quiz, invalid_type).await;
		assert_eq!(refused_invalid["isError"], json!(true), "{refused_invalid:?}");
		assert!(refused_invalid["details"]["problems"][0].str_or_empty().contains("not valid"), "{refused_invalid:?}");

		for valid in ["check", "predict"] {
			let mut good = bare_quiz_args();
			good.as_obj_mut().unwrap().insert("nodeId", "alpha");
			good.as_obj_mut().unwrap().insert("type", valid);
			let posed = run(&planned_quiz, good).await;
			assert_eq!(posed["terminate"], json!(true), "{valid}: {posed:?}");
			assert_ne!(posed["isError"], json!(true));
		}
	}
}
