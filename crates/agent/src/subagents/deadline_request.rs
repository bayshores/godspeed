//! A deadline request as one background run of the learner's agent: it reads the space's files
//! and changes the deadline (and the files it writes) with the space tools. Its last line is for
//! the learner when nothing changed.

use std::sync::Arc;

use gs_engine::turn::abort::Abort;
use gs_engine::turn::job_session::RunError;
use gs_engine::turn::tool::Tool;

use super::job_agent::{JobAgent, Priority};
use super::pi_run::{SubagentRunOptions, run_subagent};

const INSTRUCTIONS: &str = "You do one task for a learner in godspeed, a learning app, on their spaces and deadlines. These instructions are short to save tokens. Write to the learner in full, plain sentences. Learner doesn't see this conversation; what you change shows on the deadline's page.

- Work from the space's own files first: practice exam or review sheet, schedule, announcements. File ids from read_space with files: true; find what's inside with search_space_files and read_passage.
- Never make up dates, times or facts. Files don't settle a deadline change: leave that deadline as it is.
- End with one short line for the learner: what you changed, or why the files don't settle it.";

/// Model calls allowed.
const MAX_TURNS: usize = 16;

pub struct DeadlineRequest {
	/// "Deadline: CSE 21 Midterm": names the job in the log.
	pub label: String,
	pub prompt: String,
	pub tools: Vec<Arc<dyn Tool>>,
	/// Stops the run early, once its deadline or space is gone. The app offers no Stop for a request.
	pub abort: Abort,
}

/// Runs the request to the end: its last text. A run stopped at its limit has only the remark it
/// made on the way, and its work is not finished, so it counts as failed.
pub async fn run_deadline_request(agent: &dyn JobAgent, request: DeadlineRequest) -> Result<String, RunError> {
	let mut run = SubagentRunOptions::new(request.label, INSTRUCTIONS, request.prompt, MAX_TURNS);
	run.priority = Priority::Waited;
	run.abort_signal = Some(request.abort);
	let finished = run_subagent(agent, request.tools, run).await?;
	if finished.capped {
		return Err(RunError::Failed(format!("it stopped after {MAX_TURNS} steps")));
	}
	Ok(finished.text)
}
