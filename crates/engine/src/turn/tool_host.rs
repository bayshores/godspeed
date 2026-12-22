//! Running one godspeed tool call: find the tool, prepare and validate its arguments, run it. A
//! lesson's agent session calls its tools through a `ToolHost`, which also says whether a call
//! ends the turn and whether it runs alone.

use std::collections::HashSet;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Instant;

use futures_util::FutureExt;
use gs_base::num;
use gs_json::{Json, json};
use gs_runtime::{ToolReply, ToolSpec};

use super::abort::Abort;
use super::messages::{error_tool_result, parts_of, text_block};
use super::tool::{ExecutionMode, Tool, ToolContext};
use super::tool_execute::cap_tool_parts;
use super::validate::validate_tool_arguments;

struct Finalized {
	result: Json,
	is_error: bool,
	duration_ms: Option<f64>,
}

enum Prepared {
	/// Refused before running: unknown tool, bad arguments, or aborted.
	Immediate(Finalized),
	Ready(Arc<dyn Tool>, Json),
}

fn text(v: &Json) -> String {
	v.as_str().unwrap_or("undefined").to_owned()
}

fn refused(message: &str) -> Finalized {
	Finalized { result: error_tool_result(message), is_error: true, duration_ms: None }
}

/// The tool named `name`, and `args` prepared and validated for it; Err is what the agent reads.
fn settle(tools: &[Arc<dyn Tool>], name: &str, args: &Json) -> Result<(Arc<dyn Tool>, Json), String> {
	let tool = tools.iter().find(|t| t.name() == name).ok_or_else(|| format!("Tool {name} not found"))?;
	let prepared = tool.prepare_arguments(args.clone())?;
	let validated = validate_tool_arguments(name, tool.parameters(), &prepared)?;
	Ok((tool.clone(), validated))
}

/// Finds the tool, prepares and validates its arguments.
fn prepare(tools: &[Arc<dyn Tool>], call: &Json, abort: &Abort) -> Prepared {
	match settle(tools, &text(&call["name"]), &call["arguments"]) {
		Err(message) => Prepared::Immediate(refused(&message)),
		Ok(_) if abort.is_aborted() => Prepared::Immediate(refused("Operation aborted")),
		Ok((tool, args)) => Prepared::Ready(tool, args),
	}
}

/// Runs a prepared call: a failed call (or a panic in the tool) becomes an error result.
async fn run(tool: &dyn Tool, call: &Json, args: Json, abort: &Abort) -> Finalized {
	let started = Instant::now();
	let ctx = ToolContext { tool_call_id: text(&call["id"]), abort: abort.clone() };
	let outcome = AssertUnwindSafe(tool.execute(args, ctx)).catch_unwind().await;
	let duration_ms = Some(num::math_round(started.elapsed().as_secs_f64() * 1000.0));
	let (result, is_error) = match outcome {
		Ok(Ok(result)) => {
			let is_error = result["isError"] == Json::Bool(true);
			(result, is_error)
		}
		Ok(Err(message)) => (error_tool_result(&message), true),
		Err(panic) => {
			let message = panic.downcast_ref::<&str>().map(|s| (*s).to_owned()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_else(|| "The tool failed.".to_owned());
			(error_tool_result(&message), true)
		}
	};
	Finalized { result, is_error, duration_ms }
}

/// One call's outcome: the tool's result record (`{content, details?, isError?, terminate?}`),
/// and whether the turn ends with it.
#[derive(Clone, Debug, PartialEq)]
pub struct HostReply {
	pub result: Json,
	pub is_error: bool,
	pub ends_turn: bool,
	/// Set for a call that ran.
	pub duration_ms: Option<f64>,
}

impl HostReply {
	/// The reply as the agent gets it, bounded by the single central output limit.
	pub fn agent_reply(&self) -> ToolReply {
		ToolReply { content: cap_tool_parts(parts_of(self.result["content"].items())), is_error: self.is_error, ends_turn: self.ends_turn }
	}
}

/// A lesson turn's tools, and the rules for its calls.
pub struct ToolHost {
	tools: Vec<Arc<dyn Tool>>,
	/// A clean result of one of these ends the turn: the learner answers it next.
	stops: HashSet<String>,
	/// Tools kept in the list but not allowed this turn, with what the agent reads instead.
	refused: Vec<(String, String)>,
}

impl ToolHost {
	pub fn new(tools: Vec<Arc<dyn Tool>>, stops: HashSet<String>) -> ToolHost {
		ToolHost { tools, stops, refused: Vec::new() }
	}

	/// These tools stay in the list, so the session's tools do not change, but their calls are
	/// refused with `reason` once their arguments pass.
	pub fn refuse(mut self, names: impl IntoIterator<Item = String>, reason: &str) -> ToolHost {
		self.refused.extend(names.into_iter().map(|name| (name, reason.to_owned())));
		self
	}

	/// Whether the tool's calls run alone, with no other call of the turn beside them.
	pub fn runs_alone(&self, name: &str) -> bool {
		self.tools.iter().any(|t| t.name() == name && t.execution_mode() == ExecutionMode::Sequential)
	}

	pub fn tool_names(&self) -> impl Iterator<Item = &str> {
		self.tools.iter().map(|t| t.name())
	}

	/// The tools as the agent session is given them.
	pub fn specs(&self) -> Vec<ToolSpec> {
		self.tools.iter().map(|t| ToolSpec { name: t.name().to_owned(), description: t.description().to_owned(), input_schema: t.parameters().clone() }).collect()
	}

	/// A call's arguments as the tool reads them, which is how the lesson keeps them: every reader
	/// of the saved call then reads what the tool ran with. Arguments the tool refuses stay as sent.
	pub fn settled_arguments(&self, name: &str, args: &Json) -> Json {
		let Ok((_, mut settled)) = settle(&self.tools, name, args) else { return args.clone() };
		// The teacher's note about a broken `keep` is written from what it sent, so that field stays.
		if let (Some(keep), Some(fields)) = (args.get("keep"), settled.as_obj_mut()) {
			fields.insert("keep", keep.clone());
		}
		settled
	}

	/// Runs `call` (a `toolCall` block). A question for the learner ends the turn
	/// when it resolved cleanly; one that failed its checks does not, so the agent can try again.
	pub async fn call(&self, call: &Json, abort: &Abort) -> HostReply {
		let refusal = self.refused.iter().find(|(name, _)| Some(name.as_str()) == call["name"].as_str()).map(|(_, reason)| reason);
		let finalized = match (prepare(&self.tools, call, abort), refusal) {
			(Prepared::Immediate(finalized), _) => finalized,
			(Prepared::Ready(_, _), Some(reason)) => Finalized { result: json!({ "content": [text_block(reason)], "isError": true }), is_error: true, duration_ms: None },
			(Prepared::Ready(tool, args), None) => run(tool.as_ref(), call, args, abort).await,
		};
		let stops = call["name"].as_str().is_some_and(|name| self.stops.contains(name)) || finalized.result["terminate"] == Json::Bool(true);
		HostReply { ends_turn: stops && !finalized.is_error, result: finalized.result, is_error: finalized.is_error, duration_ms: finalized.duration_ms }
	}
}

#[cfg(test)]
mod tests {
	use futures_util::future::BoxFuture;

	use super::*;

	struct Ask(Json);

	impl Tool for Ask {
		fn name(&self) -> &str {
			"quiz"
		}
		fn description(&self) -> &str {
			"Asks the learner."
		}
		fn parameters(&self) -> &Json {
			&self.0
		}
		fn execute(&self, args: Json, _ctx: ToolContext) -> BoxFuture<'_, Result<Json, String>> {
			Box::pin(async move {
				if args["question"].str_or_empty().is_empty() { Ok(json!({ "content": [text_block("question: empty.")], "isError": true })) } else { Ok(json!({ "content": [text_block("Shown.")] })) }
			})
		}
	}

	fn host() -> ToolHost {
		let schema = json!({ "type": "object", "properties": { "question": { "type": "string" } }, "required": ["question"] });
		ToolHost::new(vec![Arc::new(Ask(schema))], HashSet::from(["quiz".to_owned()]))
	}

	async fn call(host: &ToolHost, args: Json) -> HostReply {
		let call = json!({ "type": "toolCall", "id": "c1", "name": "quiz", "arguments": args });
		host.call(&call, &Abort::new()).await
	}

	#[tokio::test]
	async fn a_clean_question_ends_the_turn_and_one_that_failed_its_checks_does_not() {
		let host = host();
		let asked = call(&host, json!({ "question": "2 + 2?" })).await;
		assert!(asked.ends_turn && !asked.is_error);
		let failed = call(&host, json!({ "question": "" })).await;
		assert!(!failed.ends_turn && failed.is_error);
		let invalid = call(&host, json!({})).await;
		assert!(!invalid.ends_turn && invalid.is_error, "arguments that fail the schema never run");
	}

	#[tokio::test]
	async fn a_tool_not_allowed_this_turn_is_refused_with_its_reason() {
		let host = host().refuse(["quiz".to_owned()], "A question is already waiting.");
		let refused = call(&host, json!({ "question": "2 + 2?" })).await;
		assert_eq!(refused.result, json!({ "content": [{ "type": "text", "text": "A question is already waiting." }], "isError": true }));
		assert!(!refused.ends_turn);
		assert_eq!(host.specs().len(), 1, "the tool stays in the list");
	}
}
