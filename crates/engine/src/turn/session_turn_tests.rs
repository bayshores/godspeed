use std::collections::HashSet;

use gs_runtime::ToolCall;
use tokio::sync::Semaphore;

use super::super::messages::{agent_model, text_block};
use super::super::tool::{ExecutionMode, Tool, ToolContext};
use super::*;

/// A tool that says when each call starts and ends. `look` waits for the test's go-ahead and
/// runs beside other calls; `quiz` runs alone.
struct Logged {
	name: &'static str,
	schema: Json,
	log: Arc<Mutex<Vec<String>>>,
	go: Arc<Semaphore>,
}

impl Tool for Logged {
	fn name(&self) -> &str {
		self.name
	}
	fn description(&self) -> &str {
		""
	}
	fn parameters(&self) -> &Json {
		&self.schema
	}
	fn execution_mode(&self) -> ExecutionMode {
		if self.name == "quiz" { ExecutionMode::Sequential } else { ExecutionMode::Parallel }
	}
	fn execute(&self, _args: Json, ctx: ToolContext) -> BoxFuture<'_, Result<Json, String>> {
		Box::pin(async move {
			self.log.lock().push(format!("start {}", ctx.tool_call_id));
			if self.name == "look" {
				self.go.acquire().await.expect("open").forget();
			}
			self.log.lock().push(format!("end {}", ctx.tool_call_id));
			Ok(json!({ "content": [text_block("ok")] }))
		})
	}
}

#[tokio::test]
async fn a_call_of_a_tool_that_runs_alone_never_runs_beside_another_call() {
	let (log, go) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Semaphore::new(0)));
	let tool = |name| -> Arc<dyn Tool> { Arc::new(Logged { name, schema: json!({ "type": "object", "properties": {} }), log: log.clone(), go: go.clone() }) };
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("not opened".to_owned()) })),
		host: ToolHost::new(vec![tool("look"), tool("quiz")], HashSet::new()),
		check_text: Box::new(str::to_owned),
		model: agent_model(),
		folds_steers: false,
		refuse_asks: None,
	});
	let (ran_tx, mut ran_rx) = mpsc::unbounded_channel::<Ran>();
	let mut calls = CallQueue::new();
	// The agent's side of each answer stays open to the test's end.
	let mut answers = Vec::new();
	for (id, name) in [("c1", "look"), ("c2", "look"), ("c3", "quiz"), ("c4", "look")] {
		let (reply, answer) = oneshot::channel();
		answers.push(answer);
		turn.take(SessionEvent::ToolCall { call: ToolCall { id: id.to_owned(), name: name.to_owned(), args: json!({}) }, reply }, &mut calls);
	}
	turn.start_calls(&mut calls, &ran_tx);
	assert_eq!(calls.running(), 2, "the two looks run side by side; the quiz waits for them");

	go.add_permits(2);
	for _ in 0..2 {
		let ran = ran_rx.recv().await.unwrap();
		calls.done();
		turn.ran(ran);
		turn.start_calls(&mut calls, &ran_tx);
	}
	assert_eq!(calls.running(), 1, "the quiz alone; the look after it waits");
	let ran = ran_rx.recv().await.unwrap();
	assert_eq!(ran.block["id"].as_str(), Some("c3"));
	calls.done();
	turn.ran(ran);
	turn.start_calls(&mut calls, &ran_tx);
	go.add_permits(1);
	assert_eq!(ran_rx.recv().await.unwrap().block["id"].as_str(), Some("c4"));

	let log = log.lock().clone();
	let at = |line: &str| log.iter().position(|l| l == line).unwrap_or_else(|| panic!("{line} in {log:?}"));
	assert!(at("start c3") > at("end c1") && at("start c3") > at("end c2"), "{log:?}");
	assert_eq!(&log[4..], ["start c3", "end c3", "start c4", "end c4"]);
}

#[tokio::test]
async fn stop_while_codex_turn_is_starting_still_interrupts_it() {
	let agent = gs_runtime::fake::FakeAgent::new(vec![vec![gs_runtime::fake::FakeStep::Silence]]);
	let runtime = agent.codex_runtime();
	let session = Arc::new(
		runtime
			.open(gs_runtime::SessionSpec {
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
			})
			.await
			.unwrap(),
	);
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
		host: ToolHost::new(Vec::new(), HashSet::new()),
		check_text: Box::new(str::to_owned),
		model: agent_model(),
		folds_steers: true,
		refuse_asks: None,
	});
	// Stop arrived before the session had a live turn id to interrupt.
	turn.abort();
	let end = gs_base::clock::within(3_000, turn.native_turn(&session, &[Part::Text("hi".to_owned())]))
		.await
		.expect("the turn must be interrupted once send finishes, not hang on Silence");
	assert_eq!(end, End::Interrupted);
}

#[tokio::test]
async fn a_job_turn_refuses_every_ask_kind_immediately_and_steers_codex() {
	let reason = "The learner did not start this turn; say in your reply what you want to run.";
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
		host: ToolHost::new(Vec::new(), HashSet::new()),
		check_text: Box::new(str::to_owned),
		model: agent_model(),
		folds_steers: false,
		refuse_asks: Some(reason.to_owned()),
	});
	let desk_events = Arc::new(Mutex::new(Vec::new()));
	let seen = desk_events.clone();
	turn.on_desk(Arc::new(move |event| seen.lock().push(event.clone())));

	let mut calls = CallQueue::new();
	let asks = [
		Ask::Tool { name: "Bash".into(), input: json!({ "command": "ls" }) },
		Ask::Command { command: "ls".into(), cwd: "/work".into(), reason: None },
		Ask::FileChange { reason: Some("edit".into()) },
		Ask::Permissions { reason: None, permissions: json!({}) },
		Ask::Question { questions: json!([{ "id": "q1", "question": "Proceed?" }]) },
		Ask::Elicitation { server: "github".into(), message: "token?".into() },
	];
	for ask in asks {
		let (reply, answer) = oneshot::channel();
		turn.take(SessionEvent::Approval { ask, reply }, &mut calls);
		assert_eq!(answer.await.unwrap(), Verdict { allow: false, message: Some(reason.to_owned()) });
	}
	assert!(desk_events.lock().is_empty(), "a job turn never posts an approval card on the desk");

	// On Codex (`folds_steers: true`), refusing a job-turn ask also steers the reason into the turn.
	let agent = gs_runtime::fake::FakeAgent::new(vec![vec![
		gs_runtime::fake::FakeStep::Approval { tool: "Bash".into(), input: json!({ "command": "ls" }) },
		gs_runtime::fake::FakeStep::Text("Would you like me to run ls?".into()),
	]]);
	let runtime = Arc::new(agent.codex_runtime());
	let codex_turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(move |_| {
			let runtime = runtime.clone();
			Box::pin(async move {
				let spec = gs_runtime::SessionSpec {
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
				};
				Ok(Opened { session: Arc::new(runtime.open(spec).await?), input: vec![Part::Text("brief".into())], knew: false })
			})
		}),
		host: ToolHost::new(Vec::new(), HashSet::new()),
		check_text: Box::new(str::to_owned),
		model: agent_model(),
		folds_steers: true,
		refuse_asks: Some(reason.to_owned()),
	});
	codex_turn.run().await.unwrap();
	// Give the detached steer task a moment to write over the in-memory pipe.
	gs_base::clock::sleep(50).await;
	let steers: Vec<Json> = agent.sent().into_iter().filter(|m| m["method"].as_str() == Some("turn/steer")).collect();
	assert!(steers.iter().any(|m| gs_json::stringify(m).contains(reason)), "Codex received the refusal reason as a steer: {steers:?}");
}

#[tokio::test]
async fn a_learner_turn_waits_for_approval_instead_of_refusing() {
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
		host: ToolHost::new(Vec::new(), HashSet::new()),
		check_text: Box::new(str::to_owned),
		model: agent_model(),
		folds_steers: false,
		refuse_asks: None,
	});
	let approval_ids = Arc::new(Mutex::new(Vec::new()));
	let seen = approval_ids.clone();
	turn.on_desk(Arc::new(move |event| {
		if let DeskEvent::Approval { id, .. } = event {
			seen.lock().push(id.clone());
		}
	}));
	let mut calls = CallQueue::new();
	let (reply, mut answer) = oneshot::channel();
	turn.take(SessionEvent::Approval { ask: Ask::Tool { name: "Bash".into(), input: json!({ "command": "ls" }) }, reply }, &mut calls);
	assert!(answer.try_recv().is_err(), "learner turn waits for an explicit verdict");
	let id = approval_ids.lock().first().cloned().expect("desk received the approval card");
	assert!(turn.answer_approval(&id, Verdict { allow: true, message: None }));
	assert_eq!(answer.await.unwrap(), Verdict { allow: true, message: None });
}

#[tokio::test]
async fn a_failed_fresh_retry_clears_the_dead_resumed_session_and_received_flag() {
	let agent = gs_runtime::fake::FakeAgent::new(vec![vec![gs_runtime::fake::FakeStep::Fail("No conversation found".into())]]);
	let runtime = Arc::new(agent.runtime());
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(move |opening| {
			let runtime = runtime.clone();
			Box::pin(async move {
				if opening == Opening::New {
					return Err("rate limit exceeded".to_owned());
				}
				let spec = gs_runtime::SessionSpec {
					cwd: std::env::temp_dir(),
					read_dirs: Vec::new(),
					model: None,
					effort: None,
					instructions: String::new(),
					tools: Vec::new(),
					resume: Some("sess-dead".into()),
					persist: true,
					builtin_tools: None,
					use_own_tools: false,
				};
				Ok(Opened { session: Arc::new(runtime.open(spec).await?), input: vec![Part::Text("hi".into())], knew: true })
			})
		}),
		host: ToolHost::new(Vec::new(), HashSet::new()),
		check_text: Box::new(str::to_owned),
		model: agent_model(),
		folds_steers: false,
		refuse_asks: None,
	});
	turn.run().await.unwrap();
	assert_eq!(turn.native_id(), None, "dead resumed session must not linger after a failed fresh retry");
	assert!(!turn.received_input(), "received flag resets when discarding the dead resumed session");
	assert_eq!(turn.end_error().as_deref(), Some("rate limit exceeded"));
}
