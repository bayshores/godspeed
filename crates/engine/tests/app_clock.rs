//! Limits that only end on the app clock: a stuck tool's 30 s timeout and grace, a job whose
//! agent went quiet, and the time an agent that hangs has after Stop. One test, because the clock
//! is shared by the whole binary.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use gs_base::clock;
use gs_engine::turn::abort::Abort;
use gs_engine::turn::events::AgentEvent;
use gs_engine::turn::job_session::{Finished, OneOff, RunError, run_once};
use gs_engine::turn::messages::agent_model;
use gs_engine::turn::session_turn::{Opened, SessionTurn, SessionTurnSpec};
use gs_engine::turn::tool_host::ToolHost;
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_runtime::{Part, SessionSpec, Usage};
use gs_engine::turn::tool::ToolContext;
use gs_engine::turn::tool_execute::server_execute;
use gs_json::{Json, json};

fn ctx(abort: &Abort) -> ToolContext {
	ToolContext { tool_call_id: "call_1".to_owned(), abort: abort.clone() }
}

/// Lets spawned tasks reach their next timer before the clock jumps.
async fn settle() {
	clock::sleep(5).await;
}

/// Waits until godspeed has sent the Codex stand-in a `method` request, then lets godspeed wait.
async fn until_sent(agent: &FakeAgent, method: &str) {
	for _ in 0..1_000 {
		if agent.sent().iter().any(|m| m["method"].as_str() == Some(method)) {
			return settle().await;
		}
		settle().await;
	}
	panic!("Codex was never sent {method}");
}

/// What `running` gives, within the time a test may take.
async fn ended<T>(running: tokio::task::JoinHandle<T>) -> T {
	clock::within(2_000, running).await.expect("the limit ends it").unwrap()
}

/// A job on Codex, and a word once the agent's first model call is counted.
fn codex_job(agent: &FakeAgent, abort: &Abort) -> (tokio::task::JoinHandle<Result<Finished, RunError>>, Arc<tokio::sync::Notify>) {
	let counted = Arc::new(tokio::sync::Notify::new());
	let on_usage = counted.clone();
	let mut job = OneOff::new("You read a PDF.".to_owned(), vec![Part::Text("Read it.".to_owned())], ToolHost::new(Vec::new(), HashSet::new()), 5, abort.clone());
	job.on_usage = Some(Arc::new(move |_| on_usage.notify_one()));
	let runtime = agent.codex_runtime();
	(gs_base::tasks::spawn("test", async move { run_once(&runtime, Path::new("/jobs/1"), job).await }), counted)
}

/// Codex hangs without exiting, so it never answers the stop. The job gives its place back all the
/// same: when it is stopped, when the agent says nothing for too long, and when it is stopped while
/// its input is still being sent.
async fn a_job_on_a_hung_codex_ends() {
	let silent = Err(RunError::Failed("the agent said nothing for 10 minutes".to_owned()));
	for (stopped, result) in [(true, Err(RunError::Aborted)), (false, silent)] {
		let agent = FakeAgent::new(vec![vec![FakeStep::Usage(Usage::default()), FakeStep::Silence]]);
		agent.ignore_stop();
		let abort = Abort::new();
		let (job, counted) = codex_job(&agent, &abort);
		clock::within(2_000, counted.notified()).await.expect("the job's turn runs");
		settle().await;
		if stopped {
			abort.abort();
		} else {
			clock::advance(10 * 60_000);
		}
		until_sent(&agent, "turn/interrupt").await;
		assert!(!job.is_finished(), "a healthy Codex has time to take the stop");
		clock::advance(5_000);
		assert_eq!(ended(job).await, result);
	}

	let agent = FakeAgent::default();
	agent.ignore_sends();
	let abort = Abort::new();
	let (job, _) = codex_job(&agent, &abort);
	until_sent(&agent, "turn/start").await;
	abort.abort();
	settle().await;
	clock::advance(5_000);
	assert_eq!(ended(job).await, Err(RunError::Aborted));
}

/// A lesson turn whose Codex hangs ends 5 seconds after Stop, in the middle of a reply and while
/// its input is still being sent. The words so far are kept, and the session is not gone on with.
async fn a_stopped_lesson_turn_on_a_hung_codex_ends() {
	for mid_reply in [true, false] {
		let agent = FakeAgent::new(vec![vec![FakeStep::Text("Sets hold things.".to_owned()), FakeStep::Silence]]);
		agent.ignore_stop();
		if !mid_reply {
			agent.ignore_sends();
		}
		let runtime = Arc::new(agent.codex_runtime());
		let turn = SessionTurn::new(SessionTurnSpec {
			open: Box::new(move |_| {
				let runtime = runtime.clone();
				Box::pin(async move {
					let session = Arc::new(runtime.open(spec()).await?);
					Ok(Opened { session, input: vec![Part::Text("Teach me sets".to_owned())], knew: false })
				})
			}),
			host: ToolHost::new(Vec::new(), HashSet::new()),
			check_text: Box::new(|text: &str, _| text.to_owned()),
			model: agent_model(),
			used_tool_call_ids: Vec::new(),
			refuse_asks: None,
			allow_asks: None,
			approve: None,
		});
		let wrote = Arc::new(tokio::sync::Notify::new());
		let on_text = wrote.clone();
		turn.subscribe(Arc::new(move |event| {
			if matches!(event, AgentEvent::TextEnd) {
				on_text.notify_one();
			}
		}));
		let running = gs_base::tasks::spawn("test", {
			let turn = turn.clone();
			async move { turn.run().await }
		});
		until_sent(&agent, "turn/start").await;
		if mid_reply {
			clock::within(2_000, wrote.notified()).await.expect("the reply begins");
		}
		turn.abort();
		settle().await;
		clock::advance(4_000);
		settle().await;
		assert!(!running.is_finished(), "a healthy agent has time to stop its own command");
		clock::advance(1_000);
		assert_eq!(ended(running).await, Ok(()), "a stop is not a failure");
		assert!(turn.left_unfinished(), "the agent's own end may still come on the session");
		let messages = turn.messages();
		assert_eq!(messages.last().and_then(|m| m["stopReason"].as_str()), Some("aborted"));
		if mid_reply {
			assert_eq!(messages[0]["content"][0]["text"].as_str(), Some("Sets hold things."));
		}
	}
}

fn spec() -> SessionSpec {
	SessionSpec {
		cwd: std::env::temp_dir(),
		read_dirs: Vec::new(),
		model: None,
		effort: None,
		instructions: String::new(),
		tools: Vec::new(),
		resume: None,
		persist: false,
		builtin_tools: None,
		use_own_tools: false,
		web_search: true,
	}
}

#[tokio::test]
async fn the_app_clock_ends_stuck_tools_and_stale_claims() {
	// A tool that ignores its abort is dropped after the timeout plus the grace.
	let stuck = gs_base::tasks::spawn("test", server_execute("slow", ctx(&Abort::new()), |_| std::future::pending()));
	settle().await;
	clock::advance(30_000);
	settle().await;
	clock::advance(250);
	assert_eq!(stuck.await.unwrap(), Err("Tool \"slow\" timed out after 30s — the result was discarded".to_owned()));

	// One that stops on its abort keeps the partial result it returns within the grace.
	let partial = gs_base::tasks::spawn("test", server_execute("read", ctx(&Abort::new()), |c| async move {
		c.abort.aborted().await;
		Ok(Json::from("partial"))
	}));
	settle().await;
	clock::advance(30_000);
	assert_eq!(partial.await.unwrap(), Ok(json!({ "content": [{ "type": "text", "text": "partial" }], "details": "partial" })));

	// The learner's Stop names itself instead of the timeout.
	let run = Abort::new();
	let stopped = gs_base::tasks::spawn("test", server_execute("slow", ctx(&run), |_| std::future::pending()));
	settle().await;
	run.abort();
	settle().await;
	clock::advance(250);
	assert_eq!(stopped.await.unwrap(), Err("Operation aborted".to_owned()));

	// A job whose agent says nothing for 10 minutes fails, and its agent is stopped.
	let quiet = FakeAgent::new(vec![vec![FakeStep::Text("Reading.".to_owned()), FakeStep::Silence]]);
	let runtime = quiet.runtime();
	let host = ToolHost::new(Vec::new(), HashSet::new());
	let job = OneOff::new("You read a PDF.".to_owned(), vec![Part::Text("Read it.".to_owned())], host, 5, Abort::new());
	let silent = gs_base::tasks::spawn("test", async move { run_once(&runtime, Path::new("/jobs/1"), job).await });
	while !quiet.sent().iter().any(|m| m["type"].as_str() == Some("send")) {
		settle().await;
	}
	settle().await;
	clock::advance(9 * 60_000);
	settle().await;
	assert!(!silent.is_finished(), "still waiting after 9 minutes");
	clock::advance(60_000);
	assert_eq!(silent.await.unwrap(), Err(RunError::Failed("the agent said nothing for 10 minutes".to_owned())));
	assert!(quiet.sent().iter().any(|m| m["type"].as_str() == Some("interrupt")));

	a_job_on_a_hung_codex_ends().await;
	a_stopped_lesson_turn_on_a_hung_codex_ends().await;
}
