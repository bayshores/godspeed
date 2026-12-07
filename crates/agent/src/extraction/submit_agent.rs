//! The single-submit agent seam (submit-agent.ts): one schema-checked submit call is the whole
//! deliverable, run as a background job only so the model can retry a refused call. The value is
//! captured where the host runs a schema-valid call; `fill`, `validate` and `notice` apply there.
//! The final valid submit ends the job's turn; a turn that ends without one gets one reminder.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::future::BoxFuture;
use gs_core::session::argument_heal::heal_encoded_arguments;
use gs_engine::turn::job_session::RunError;
use gs_engine::turn::tool::{Tool, ToolContext};
use gs_engine::turn::tool_execute::{invalid_input_result, to_tool_result};
use gs_json::Json;
use gs_runtime::Part;
use parking_lot::Mutex;

use crate::subagents::job_agent::JobAgent;
use crate::subagents::pi_run::{SubagentRunOptions, run_subagent};

/// Defaults for omitted optional fields, applied to the schema-valid input.
type Fill = Box<dyn Fn(Json) -> Json + Send + Sync>;
/// A pipeline law the schema cannot state: `Some(problem)` goes back to the model as an error
/// result and it tries again within its model calls. May read files.
type Validate = Box<dyn Fn(&Json) -> BoxFuture<'static, Option<String>> + Send + Sync>;
/// Asked once, of the first submit that passes `validate`: `Some(text)` goes back to the model as
/// a plain result, not an error, and its next valid submit is final. The model call this adds does
/// not count against `max_calls`.
pub(crate) type Notice = Box<dyn Fn(&Json) -> BoxFuture<'static, Option<String>> + Send + Sync>;

pub(crate) struct SubmitAgentOptions {
	pub tool_name: String,
	pub tool_description: String,
	/// The submit tool's JSON Schema, as TypeBox emits it.
	pub parameters: Json,
	pub fill: Option<Fill>,
	pub validate: Option<Validate>,
	pub notice: Option<Notice>,
	/// The error when the model never makes a valid submit.
	pub never_submitted: String,
	/// Tools to look things up before submitting.
	pub lookups: Vec<Arc<dyn Tool>>,
	/// The run's prompt, label, priority, folder and the rest; its `max_calls` default (4) only
	/// leaves room for retries.
	pub run: SubagentRunOptions,
}

impl SubmitAgentOptions {
	pub fn new(tool_name: &str, tool_description: &str, parameters: Json, system_prompt: String, prompt: Json, never_submitted: &str) -> SubmitAgentOptions {
		SubmitAgentOptions {
			tool_name: tool_name.to_owned(),
			tool_description: tool_description.to_owned(),
			parameters,
			fill: None,
			validate: None,
			notice: None,
			never_submitted: never_submitted.to_owned(),
			lookups: Vec::new(),
			run: SubagentRunOptions::new(tool_name.to_owned(), &system_prompt, prompt, 4),
		}
	}
}

struct SubmitTool {
	name: String,
	description: String,
	parameters: Json,
	fill: Option<Fill>,
	validate: Option<Validate>,
	notice: Option<Notice>,
	/// Whether `notice` was asked.
	noticed: Arc<AtomicBool>,
	submitted: Arc<Mutex<Option<Json>>>,
}

impl Tool for SubmitTool {
	fn name(&self) -> &str {
		&self.name
	}
	fn description(&self) -> &str {
		&self.description
	}
	fn parameters(&self) -> &Json {
		&self.parameters
	}
	fn prepare_arguments(&self, args: Json) -> Result<Json, String> {
		Ok(heal_encoded_arguments(&args, &self.parameters))
	}
	fn execute(&self, args: Json, _ctx: ToolContext) -> BoxFuture<'_, Result<Json, String>> {
		Box::pin(async move {
			let value = match &self.fill {
				Some(fill) => fill(args),
				None => args,
			};
			let problem = match &self.validate {
				Some(validate) => validate(&value).await,
				None => None,
			};
			if let Some(problem) = problem {
				return Ok(invalid_input_result(&self.name, &[problem]));
			}
			if let Some(notice) = self.notice.as_ref().filter(|_| !self.noticed.swap(true, Ordering::SeqCst))
				&& let Some(text) = notice(&value).await
			{
				return Ok(to_tool_result(&Json::from(text)));
			}
			let mut result = to_tool_result(&value);
			result.try_set("terminate", true)?;
			*self.submitted.lock() = Some(value);
			Ok(result)
		})
	}
}

/// What the agent reads when its turn ended without the submit.
fn reminder(tool_name: &str) -> String {
	format!("You have not called {tool_name} yet. Call it now; it is the only way your work reaches godspeed.")
}

/// What the agent reads when it hit its call limit before submitting.
fn limit_reminder(tool_name: &str) -> String {
	format!("You reached the step limit without calling {tool_name}. Stop other work and call {tool_name} now with your best result.")
}

/// Runs the agent until it makes one valid submit, and returns the (filled) value.
pub(crate) async fn run_submit_agent(agent: &dyn JobAgent, opts: SubmitAgentOptions) -> Result<Json, RunError> {
	let submitted = Arc::new(Mutex::new(None));
	let noticed = Arc::new(AtomicBool::new(false));
	let notice_call = usize::from(opts.notice.is_some());
	let normal_reminder = reminder(&opts.tool_name);
	let capped_reminder = limit_reminder(&opts.tool_name);
	let submit = SubmitTool { name: opts.tool_name, description: opts.tool_description, parameters: opts.parameters, fill: opts.fill, validate: opts.validate, notice: opts.notice, noticed, submitted: submitted.clone() };
	let mut tools = opts.lookups;
	tools.push(Arc::new(submit));

	let mut run = opts.run;
	run.max_calls += notice_call;
	run.follow_up = Some(Box::new({
		let submitted = submitted.clone();
		move |_: &str, capped: bool| {
			let text = if capped { capped_reminder } else { normal_reminder };
			submitted.lock().is_none().then(|| vec![Part::Text(text)])
		}
	}));
	run_subagent(agent, tools, run).await?;
	let value = submitted.lock().take();
	value.ok_or(RunError::Failed(opts.never_submitted))
}

#[cfg(test)]
mod tests {
	use gs_json::json;
	use gs_runtime::Usage;
	use gs_runtime::fake::FakeStep;

	use super::*;
	use crate::subagents::test_support::{says, stand_in, tool};

	const USED: Usage = Usage { input: 50, cached: 10, written: 0, output: 5 };

	fn options(max_calls: usize) -> SubmitAgentOptions {
		let mut opts = SubmitAgentOptions::new(
			"send_answer",
			"Send the answer.",
			json!({ "type": "object", "required": ["answer"], "properties": { "answer": { "type": "string" } } }),
			"Answer the prompt.".to_owned(),
			Json::from("Go."),
			"never answered",
		);
		opts.run.max_calls = max_calls;
		opts
	}

	#[tokio::test]
	async fn hitting_the_call_limit_sends_one_final_reminder_to_submit() {
		let (agent, fake) = stand_in(vec![
			vec![
				FakeStep::Usage(USED),
				FakeStep::OwnTool { name: "Bash".to_owned(), input: json!({ "command": "pdflatex sheet.tex" }) },
				FakeStep::Usage(USED),
				FakeStep::OwnTool { name: "Bash".to_owned(), input: json!({ "command": "pdfinfo sheet.pdf" }) },
				FakeStep::Usage(USED),
				says("still working"),
			],
			vec![FakeStep::Usage(USED), tool("send_answer", json!({ "answer": "ready" }))],
		]);
		let value = run_submit_agent(agent.as_ref(), options(2)).await.unwrap();
		assert_eq!(value, json!({ "answer": "ready" }));
		let sends: Vec<String> = fake.sent().iter().filter(|m| m["type"].as_str() == Some("send")).map(|m| m["content"][0]["text"].str_or_empty().to_owned()).collect();
		assert_eq!(sends.len(), 2);
		assert!(sends[1].contains("reached the step limit") && sends[1].contains("send_answer"));
	}

	#[tokio::test]
	async fn finishing_at_the_call_limit_still_has_room_for_the_reminder_turn() {
		let (agent, fake) = stand_in(vec![
			vec![FakeStep::Usage(USED), says("I forgot to submit.")],
			vec![FakeStep::Usage(USED), tool("send_answer", json!({ "answer": "submitted" }))],
		]);
		let value = run_submit_agent(agent.as_ref(), options(1)).await.unwrap();
		assert_eq!(value, json!({ "answer": "submitted" }));
		let sends: Vec<String> = fake.sent().iter().filter(|m| m["type"].as_str() == Some("send")).map(|m| m["content"][0]["text"].str_or_empty().to_owned()).collect();
		assert_eq!(sends[1], reminder("send_answer"));
	}

	#[tokio::test]
	async fn ignoring_the_limit_reminder_fails_cleanly() {
		let (agent, _) = stand_in(vec![
			vec![FakeStep::Usage(USED), FakeStep::Usage(USED), says("working")],
			vec![FakeStep::Usage(USED), says("still no submit")],
		]);
		assert_eq!(run_submit_agent(agent.as_ref(), options(1)).await, Err(RunError::Failed("never answered".to_owned())));
	}
}
