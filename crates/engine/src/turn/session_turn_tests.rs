use std::collections::HashSet;

use gs_core::messages::native_messages::dangling_question_of;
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
		check_text: Box::new(|text: &str, _| text.to_owned()),
		model: agent_model(),
		used_tool_call_ids: Vec::new(),
		refuse_asks: None,
		allow_asks: None,
		approve: None,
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
	turn.start_calls_with(&mut calls, &ran_tx, &turn.abort);
	assert_eq!(calls.running(), 2, "the two looks run side by side; the quiz waits for them");

	go.add_permits(2);
	for _ in 0..2 {
		let ran = ran_rx.recv().await.unwrap();
		calls.done();
		turn.ran(ran);
		turn.start_calls_with(&mut calls, &ran_tx, &turn.abort);
	}
	assert_eq!(calls.running(), 1, "the quiz alone; the look after it waits");
	let ran = ran_rx.recv().await.unwrap();
	assert_eq!(ran.block["id"].as_str(), Some("c3"));
	calls.done();
	turn.ran(ran);
	turn.start_calls_with(&mut calls, &ran_tx, &turn.abort);
	go.add_permits(1);
	assert_eq!(ran_rx.recv().await.unwrap().block["id"].as_str(), Some("c4"));

	let log = log.lock().clone();
	let at = |line: &str| log.iter().position(|l| l == line).unwrap_or_else(|| panic!("{line} in {log:?}"));
	assert!(at("start c3") > at("end c1") && at("start c3") > at("end c2"), "{log:?}");
	assert_eq!(&log[4..], ["start c3", "end c3", "start c4", "end c4"]);
}

fn called(id: &str, name: &str) -> SessionEvent {
	let (reply, _) = oneshot::channel();
	SessionEvent::ToolCall { call: ToolCall { id: id.to_owned(), name: name.to_owned(), args: json!({}) }, reply }
}

/// A turn in which `before` comes, a tool that ends the turn gives its result, `late` comes, and
/// the agent ends as `end` says. Gives the turn's messages without the result of the call `asked`,
/// as the chat saves an open question, and the ids of the calls that ran.
async fn late_in_the_reply(asked: &str, before: Vec<SessionEvent>, late: Vec<SessionEvent>, end: End) -> (Vec<Json>, Vec<String>) {
	let (log, go) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Semaphore::new(8)));
	let tool = |name| -> Arc<dyn Tool> { Arc::new(Logged { name, schema: json!({ "type": "object", "properties": {} }), log: log.clone(), go: go.clone() }) };
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("not opened".to_owned()) })),
		host: ToolHost::new(vec![tool("look"), tool("quiz"), tool("problem")], HashSet::from(["quiz".to_owned(), "problem".to_owned()])),
		check_text: Box::new(|text: &str, _| text.to_owned()),
		model: agent_model(),
		used_tool_call_ids: Vec::new(),
		refuse_asks: None,
		allow_asks: None,
		approve: None,
	});
	let (ran_tx, mut ran_rx) = mpsc::unbounded_channel::<Ran>();
	let mut calls = CallQueue::new();
	for events in [before, late] {
		for event in events {
			turn.take(event, &mut calls);
		}
		turn.start_calls_with(&mut calls, &ran_tx, &turn.abort);
		while calls.running() > 0 {
			let ran = clock::within(5_000, ran_rx.recv()).await.expect("the call ends").expect("the turn holds the sender");
			calls.done();
			turn.ran(ran);
			turn.start_calls_with(&mut calls, &ran_tx, &turn.abort);
		}
	}
	turn.finish(&end);
	let saved = turn.messages().into_iter().filter(|m| m["toolCallId"].as_str() != Some(asked)).collect();
	let ran = log.lock().iter().filter_map(|line| line.strip_prefix("start ").map(str::to_owned)).collect();
	(saved, ran)
}

#[tokio::test]
async fn nothing_the_agent_begins_after_a_question_hides_it() {
	let one = |id: &str, name: &str| ToolCall { id: id.to_owned(), name: name.to_owned(), args: json!({}) };
	let words = |text: &str| [SessionEvent::TextDelta(text.to_owned()), SessionEvent::TextDone(text.to_owned())];
	for end in [End::Completed, End::Interrupted, End::Failed("the agent stopped".to_owned())] {
		for (case, late) in [
			("a call", vec![called("c2", "look")]),
			("a second question", vec![SessionEvent::Calls(vec![one("q2", "quiz")]), called("q2", "quiz")]),
			("words", words("Take your time.").into()),
			("words written twice", [SessionEvent::TextDelta("Take".to_owned()), SessionEvent::TextRestart].into_iter().chain(words("Take your time.")).collect()),
		] {
			let asking = vec![SessionEvent::TextDone("Two plus two?".to_owned()), called("q1", "quiz")];
			let (saved, ran) = late_in_the_reply("q1", asking, late, end.clone()).await;
			assert_eq!(dangling_question_of(&saved).map(|open| open.tool_call_id), Some("q1".to_owned()), "after {case} and {end:?} the question still waits: {saved:?}");
			assert_eq!((saved.len(), ran), (1, vec!["q1".to_owned()]), "{case} is neither saved nor run ({end:?})");
		}
	}
}

#[tokio::test]
async fn a_stop_after_a_question_still_ends_the_agents_own_tool_as_stopped() {
	let command = SessionEvent::OwnTool { id: "b1".to_owned(), name: "Bash".to_owned(), input: json!({ "command": "sleep 60" }), done: false, output: None, is_error: false };
	let (saved, _) = late_in_the_reply("q1", vec![command, called("q1", "quiz")], Vec::new(), End::Interrupted).await;
	assert_eq!(dangling_question_of(&saved).map(|open| open.tool_call_id), Some("q1".to_owned()), "{saved:?}");
	let row = saved.iter().find(|m| m["details"]["tool"].as_str() == Some("Bash")).expect("the command's row is kept");
	assert_eq!((row["details"]["output"].as_str(), &row["details"]["isError"]), (Some(TOOL_STOPPED), &json!(true)));
}

#[tokio::test]
async fn what_began_before_a_questions_result_is_finished_beside_it() {
	let written = SessionEvent::TextDelta("Take your ".to_owned());
	let (saved, _) = late_in_the_reply("q1", vec![called("q1", "quiz"), written], vec![SessionEvent::TextDelta("time.".to_owned()), SessionEvent::TextDone("Take your time.".to_owned())], End::Completed).await;
	assert_eq!(saved.len(), 1, "{saved:?}");
	assert_eq!(saved[0]["content"][1]["text"].as_str(), Some("Take your time."), "the open paragraph is whole");

	let one = |id: &str, name: &str| ToolCall { id: id.to_owned(), name: name.to_owned(), args: json!({}) };
	let announced = SessionEvent::Calls(vec![one("q1", "quiz"), one("c2", "look")]);
	let (saved, ran) = late_in_the_reply("q1", vec![announced, called("q1", "quiz")], vec![called("c2", "look")], End::Completed).await;
	assert_eq!(ran, ["q1", "c2"], "a call announced beside the question runs");
	assert_eq!(dangling_question_of(&saved).map(|open| open.tool_call_id), Some("q1".to_owned()));
}

#[tokio::test]
async fn a_reply_goes_on_after_a_problem_ended_the_turn() {
	let on = || vec![SessionEvent::TextDone("Good luck.".to_owned()), called("c2", "look")];
	let (saved, ran) = late_in_the_reply("", vec![called("p1", "problem")], on(), End::Completed).await;
	assert_eq!(ran, ["p1", "c2"]);
	assert_eq!(saved[2]["content"][0]["text"].as_str(), Some("Good luck."), "{saved:?}");
	let (saved, _) = late_in_the_reply("", vec![called("p1", "problem")], on(), End::Interrupted).await;
	assert_eq!(saved.last().and_then(|m| m["stopReason"].as_str()), Some("aborted"), "a stop after a problem is told: {saved:?}");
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
				web_search: true,
			})
			.await
			.unwrap(),
	);
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
		host: ToolHost::new(Vec::new(), HashSet::new()),
		check_text: Box::new(|text: &str, _| text.to_owned()),
		model: agent_model(),
		used_tool_call_ids: Vec::new(),
		refuse_asks: None,
		allow_asks: None,
		approve: None,
	});
	// Stop arrived before the session had a live turn id to interrupt.
	turn.abort();
	let end = gs_base::clock::within(3_000, turn.native_turn(&session, &[Part::Text("hi".to_owned())]))
		.await
		.expect("the turn must be interrupted once send finishes, not hang on Silence");
	assert_eq!(end, End::Interrupted);
	assert!(!turn.left_unfinished(), "the agent said its turn was over, so the session can go on");
}

#[tokio::test]
async fn an_ask_the_turns_rule_allows_is_answered_at_once_and_any_other_waits_for_the_learner() {
	let asked = Arc::new(Mutex::new(Vec::<(Ask, oneshot::Sender<Verdict>)>::new()));
	let seen = asked.clone();
	let approve: Approve = Arc::new(move |ask| {
		let (tx, rx) = oneshot::channel();
		seen.lock().push((ask, tx));
		Box::pin(async move { rx.await.unwrap_or(Verdict { allow: false, message: None }) })
	});
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
		host: ToolHost::new(Vec::new(), HashSet::new()),
		check_text: Box::new(|text: &str, _| text.to_owned()),
		model: agent_model(),
		used_tool_call_ids: Vec::new(),
		refuse_asks: None,
		allow_asks: Some(Arc::new(|ask| matches!(ask, Ask::Tool { name, .. } if name == "Write"))),
		approve: Some(approve),
	});
	let mut calls = CallQueue::new();

	let (reply, answer) = oneshot::channel();
	turn.take(SessionEvent::Approval { ask: Ask::Tool { name: "Write".into(), input: json!({ "file_path": "/code/a.c" }) }, reply }, &mut calls);
	assert_eq!(answer.await.unwrap(), Verdict { allow: true, message: None });
	assert!(asked.lock().is_empty(), "an allowed ask never calls the approval handler");

	let (reply, mut answer) = oneshot::channel();
	turn.take(SessionEvent::Approval { ask: Ask::Tool { name: "Bash".into(), input: json!({ "command": "ls" }) }, reply }, &mut calls);
	assert!(answer.try_recv().is_err(), "any other ask waits for the learner");
	assert_eq!(asked.lock().len(), 1, "and registers with the approval handler");
}

#[tokio::test]
async fn a_job_turn_refuses_every_ask_kind_immediately_and_steers_codex() {
	let reason = "The learner did not start this turn; say in your reply what you want to run.";
	let asked = Arc::new(Mutex::new(0usize));
	let count = asked.clone();
	let approve: Approve = Arc::new(move |_| {
		*count.lock() += 1;
		Box::pin(async { Verdict { allow: true, message: None } })
	});
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
		host: ToolHost::new(Vec::new(), HashSet::new()),
		check_text: Box::new(|text: &str, _| text.to_owned()),
		model: agent_model(),
		used_tool_call_ids: Vec::new(),
		refuse_asks: Some(reason.to_owned()),
		allow_asks: None,
		approve: Some(approve),
	});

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
	assert_eq!(*asked.lock(), 0, "a job turn never forwards an approval to the learner");

	// On Codex, refusing a job-turn ask also steers the reason into the turn.
	let agent = gs_runtime::fake::FakeAgent::new(vec![vec![
		gs_runtime::fake::FakeStep::Approval { tool: "Bash".into(), input: json!({ "command": "ls" }) },
		gs_runtime::fake::FakeStep::Text("Would you like me to run ls?".into()),
	]]);
	let runtime = Arc::new(agent.codex_runtime());
	let codex_turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(move |_| {
			let runtime = runtime.clone();
			Box::pin(async move {
				Ok(Opened { session: Arc::new(runtime.open(test_spec()).await?), input: vec![Part::Text("brief".into())], knew: false })
			})
		}),
		host: ToolHost::new(Vec::new(), HashSet::new()),
		check_text: Box::new(|text: &str, _| text.to_owned()),
		model: agent_model(),
		used_tool_call_ids: Vec::new(),
		refuse_asks: Some(reason.to_owned()),
		allow_asks: None,
		approve: None,
	});
	codex_turn.run().await.unwrap();
	// Give the detached steer task a moment to write over the in-memory pipe.
	gs_base::clock::sleep(50).await;
	let steers: Vec<Json> = agent.sent().into_iter().filter(|m| m["method"].as_str() == Some("turn/steer")).collect();
	assert!(steers.iter().any(|m| gs_json::stringify(m).contains(reason)), "Codex received the refusal reason as a steer: {steers:?}");
}

/// The agent's refused command may come back after Stop and before the turn's end, and a turn
/// started by a background job asks nobody: neither is saved as the learner's refusal.
#[tokio::test]
async fn a_command_refused_by_stop_or_by_a_job_turn_is_not_saved_as_the_learners_refusal() {
	let saved = |refuse_asks: Option<&str>, stop: bool| {
		let turn = SessionTurn::new(SessionTurnSpec {
			open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
			host: ToolHost::new(Vec::new(), HashSet::new()),
			check_text: Box::new(|text: &str, _| text.to_owned()),
			model: agent_model(),
			used_tool_call_ids: Vec::new(),
			refuse_asks: refuse_asks.map(str::to_owned),
			allow_asks: None,
			approve: None,
		});
		let mut calls = CallQueue::new();
		let mut own = |done, output| {
			let event = SessionEvent::OwnTool { id: "b1".into(), name: "Bash".into(), input: json!({ "command": "ls" }), done, output, is_error: done };
			turn.take(event, &mut calls);
		};
		own(false, None);
		if stop {
			turn.abort();
		}
		own(true, Some(json!(TOOL_REFUSED)));
		let messages = turn.messages();
		let marker = messages.iter().find(|m| m["customType"].as_str() == Some("own-tool")).unwrap_or_else(|| panic!("no own-tool marker: {messages:?}"));
		assert_eq!(marker["details"]["isError"], json!(true));
		marker["details"]["output"].str_or_empty().to_owned()
	};
	assert_eq!(saved(None, false), TOOL_REFUSED);
	assert_eq!(saved(None, true), TOOL_STOPPED);
	assert_eq!(saved(Some("Nobody was asked."), false), "Nobody was asked.");
}

#[tokio::test]
async fn a_learner_turn_waits_for_approval_instead_of_refusing() {
	let pending = Arc::new(Mutex::new(None::<oneshot::Sender<Verdict>>));
	let slot = pending.clone();
	let approve: Approve = Arc::new(move |_| {
		let (tx, rx) = oneshot::channel();
		*slot.lock() = Some(tx);
		Box::pin(async move { rx.await.unwrap_or(Verdict { allow: false, message: None }) })
	});
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
		host: ToolHost::new(Vec::new(), HashSet::new()),
		check_text: Box::new(|text: &str, _| text.to_owned()),
		model: agent_model(),
		used_tool_call_ids: Vec::new(),
		refuse_asks: None,
		allow_asks: None,
		approve: Some(approve),
	});
	let mut calls = CallQueue::new();
	let (reply, mut answer) = oneshot::channel();
	turn.take(SessionEvent::Approval { ask: Ask::Tool { name: "Bash".into(), input: json!({ "command": "ls" }) }, reply }, &mut calls);
	assert!(answer.try_recv().is_err(), "learner turn waits for an explicit verdict");
	let responder = pending.lock().take().expect("approval handler received the ask");
	responder.send(Verdict { allow: true, message: None }).unwrap();
	assert_eq!(answer.await.unwrap(), Verdict { allow: true, message: None });

	// The agent took its question back: the card goes, and the turn goes on.
	let (reply, answer) = oneshot::channel();
	turn.take(SessionEvent::Approval { ask: Ask::Tool { name: "Bash".into(), input: json!({ "command": "ls" }) }, reply }, &mut calls);
	let mut card = pending.lock().take().expect("the question is shown");
	drop(answer);
	gs_base::clock::within(4_000, card.closed()).await.expect("the question is still shown");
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
				let spec = gs_runtime::SessionSpec { resume: Some("sess-dead".into()), persist: true, ..test_spec() };
				Ok(Opened { session: Arc::new(runtime.open(spec).await?), input: vec![Part::Text("hi".into())], knew: true })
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
	turn.run().await.unwrap();
	assert_eq!(turn.native_id(), None, "dead resumed session must not linger after a failed fresh retry");
	assert!(!turn.received_input(), "received flag resets when discarding the dead resumed session");
	assert_eq!(turn.end_error().as_deref(), Some("rate limit exceeded"));
}

fn test_spec() -> gs_runtime::SessionSpec {
	gs_runtime::SessionSpec {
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

#[test]
fn lost_session_error_classifier_matches_only_unresumable_sessions() {
	for lost in [
		"No conversation found for id",
		"Conversation not found",
		"Session not found",
		"THREAD NOT FOUND",
		"Could not resume session",
		"Failed to resume thread",
		"Invalid session id",
		"Session expired",
		"Claude Code stopped; open the session again",
		"the Claude helper stopped: broken pipe",
		"Claude Code stopped",
		"Codex stopped: exit 1",
		"the agent stopped",
	] {
		assert!(is_lost_session_error(lost), "expected lost-session match for {lost:?}");
	}
	for transient in [
		"529 overloaded",
		"Rate limit exceeded",
		"Not logged in · Please run /login",
		"The agent took too long to start responding.",
		"usage limit reached",
	] {
		assert!(!is_lost_session_error(transient), "must not wipe warm session on {transient:?}");
	}
}

#[tokio::test]
async fn transient_failure_does_not_retry_on_new_session_while_lost_session_does() {
	// Transient error on a resumed session must NOT open a fresh session.
	let agent = gs_runtime::fake::FakeAgent::new(vec![vec![gs_runtime::fake::FakeStep::Fail("529 overloaded".to_owned())], vec![gs_runtime::fake::FakeStep::Text("should not run".to_owned())]]);
	let runtime = Arc::new(agent.runtime());
	let openings = Arc::new(Mutex::new(Vec::new()));
	let seen = openings.clone();
	let rt = runtime.clone();
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(move |opening| {
			seen.lock().push(opening);
			let rt = rt.clone();
			Box::pin(async move {
				let session = Arc::new(rt.open(test_spec()).await?);
				Ok(Opened { session, input: vec![Part::Text("hi".to_owned())], knew: opening == Opening::GoOn })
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
	turn.run().await.unwrap();
	assert_eq!(*openings.lock(), [Opening::GoOn]);
	assert_eq!(turn.messages().last().and_then(|m| m["errorMessage"].as_str()), Some("529 overloaded"));

	// Lost session error on a resumed session retries once on Opening::New and recovers.
	let agent = gs_runtime::fake::FakeAgent::new(vec![
		vec![gs_runtime::fake::FakeStep::Fail("Thread not found".to_owned())],
		vec![gs_runtime::fake::FakeStep::Text("recovered".to_owned())],
	]);
	let runtime = Arc::new(agent.runtime());
	let openings = Arc::new(Mutex::new(Vec::new()));
	let seen = openings.clone();
	let rt = runtime.clone();
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(move |opening| {
			seen.lock().push(opening);
			let rt = rt.clone();
			Box::pin(async move {
				let session = Arc::new(rt.open(test_spec()).await?);
				Ok(Opened { session, input: vec![Part::Text("hi".to_owned())], knew: opening == Opening::GoOn })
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
	turn.run().await.unwrap();
	assert_eq!(*openings.lock(), [Opening::GoOn, Opening::New]);
	assert_eq!(turn.messages()[0]["content"][0]["text"].as_str(), Some("recovered"));
}

/// A turn that goes on with a lesson on `runtime`, and which sessions it asks for.
fn turn_that_goes_on(runtime: gs_runtime::Runtime) -> (Arc<SessionTurn>, Arc<Mutex<Vec<Opening>>>) {
	let runtime = Arc::new(runtime);
	let openings = Arc::new(Mutex::new(Vec::new()));
	let seen = openings.clone();
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(move |opening| {
			seen.lock().push(opening);
			let runtime = runtime.clone();
			Box::pin(async move {
				let session = Arc::new(runtime.open(test_spec()).await?);
				Ok(Opened { session, input: vec![Part::Text("hi".to_owned())], knew: opening == Opening::GoOn })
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
	(turn, openings)
}

#[tokio::test]
async fn a_turn_whose_agent_died_after_words_or_a_command_is_not_run_again() {
	let words = gs_runtime::fake::FakeStep::Text("First half.".to_owned());
	let command = gs_runtime::fake::FakeStep::OwnTool { name: "Bash".to_owned(), input: json!({ "command": "ls" }) };
	for (step, text) in [(words, Some("First half.")), (command, None)] {
		let agent = gs_runtime::fake::FakeAgent::new(vec![
			vec![step, gs_runtime::fake::FakeStep::Fail("Codex stopped: exit 1".to_owned())],
			vec![gs_runtime::fake::FakeStep::Text("Second reply.".to_owned())],
		]);
		let (turn, openings) = turn_that_goes_on(agent.runtime());
		turn.run().await.unwrap();
		assert_eq!(*openings.lock(), [Opening::GoOn], "after {text:?}");
		let messages = turn.messages();
		let replies: Vec<&Json> = messages.iter().filter(|m| m["role"].as_str() == Some("assistant")).collect();
		assert_eq!(replies.len(), 1, "{messages:?}");
		assert_eq!((replies[0]["content"][0]["text"].as_str(), replies[0]["errorMessage"].as_str()), (text, Some("Codex stopped: exit 1")));
	}
}

#[tokio::test]
async fn the_lines_a_lost_session_took_open_the_new_one_in_the_order_they_were_sent() {
	let agent = gs_runtime::fake::FakeAgent::new(vec![
		// A piece with no words in it is not a reply.
		vec![gs_runtime::fake::FakeStep::Text(String::new()), gs_runtime::fake::FakeStep::Fail("Codex stopped: exit 1".to_owned())],
		vec![gs_runtime::fake::FakeStep::Text("Both answered.".to_owned())],
	]);
	let (turn, openings) = turn_that_goes_on(agent.codex_runtime());
	let line = |at: i64, words: &str| json!({ "id": format!("steer_{at}"), "role": "user", "content": words, "timestamp": at });
	// Codex took the first two lines; the third did not reach it.
	turn.builder.lock().steer(line(1, "And arrays?"));
	turn.builder.lock().steer(line(2, "And structs?"));
	turn.state.lock().held.push(line(3, "And unions?"));
	turn.run().await.unwrap();
	assert_eq!(*openings.lock(), [Opening::GoOn, Opening::New]);
	let messages = turn.messages();
	let shown: Vec<&str> = messages.iter().filter_map(|m| m["id"].as_str().or(m["content"][0]["text"].as_str())).filter(|text| !text.is_empty()).collect();
	assert_eq!(shown, ["steer_1", "steer_2", "steer_3", "Both answered."], "each line stands once, above the reply");
	let sent: Vec<Vec<String>> = agent
		.sent()
		.iter()
		.filter(|m| m["method"].as_str() == Some("turn/start"))
		.map(|m| m["params"]["input"].items().iter().map(|part| part["text"].str_or_empty().to_owned()).collect())
		.collect();
	assert_eq!(sent, [vec!["hi"], vec!["hi", "And arrays?", "And structs?", "And unions?"]]);
}

struct WaitForAbort {
	started: Arc<tokio::sync::Notify>,
	saw_abort: Arc<std::sync::atomic::AtomicBool>,
	schema: Json,
}

impl Tool for WaitForAbort {
	fn name(&self) -> &str {
		"slow"
	}
	fn description(&self) -> &str {
		""
	}
	fn parameters(&self) -> &Json {
		&self.schema
	}
	fn execute(&self, _args: Json, ctx: ToolContext) -> BoxFuture<'_, Result<Json, String>> {
		Box::pin(async move {
			self.started.notify_one();
			ctx.abort.aborted().await;
			self.saw_abort.store(true, std::sync::atomic::Ordering::SeqCst);
			Err("Operation aborted".to_owned())
		})
	}
}

#[tokio::test]
async fn abnormal_exit_aborts_running_tool_calls_so_drain_does_not_hang() {
	let started = Arc::new(tokio::sync::Notify::new());
	let saw_abort = Arc::new(std::sync::atomic::AtomicBool::new(false));
	let tool: Arc<dyn Tool> = Arc::new(WaitForAbort { started: started.clone(), saw_abort: saw_abort.clone(), schema: json!({ "type": "object", "properties": {} }) });
	let agent = gs_runtime::fake::FakeAgent::new(vec![vec![gs_runtime::fake::FakeStep::Tool { name: "slow".to_owned(), args: json!({}) }]]);
	let runtime = agent.runtime();
	let session = Arc::new(runtime.open(test_spec()).await.unwrap());
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
		host: ToolHost::new(vec![tool], HashSet::new()),
		check_text: Box::new(|text: &str, _| text.to_owned()),
		model: agent_model(),
		used_tool_call_ids: Vec::new(),
		refuse_asks: None,
		allow_asks: None,
		approve: None,
	});
	// Interrupt the session directly (simulating agent crash / abnormal exit without `turn.abort()`).
	let killer = session.clone();
	let wait_start = started.clone();
	tasks::spawn("test-abnormal-end", async move {
		wait_start.notified().await;
		killer.interrupt().await.unwrap();
	});
	let end = clock::within(2_000, turn.native_turn(&session, &[Part::Text("go".to_owned())]))
		.await
		.expect("drain must abort running tool calls instead of hanging forever");
	assert!(!matches!(end, End::Completed), "expected abnormal end, got {end:?}");
	assert!(saw_abort.load(std::sync::atomic::Ordering::SeqCst), "running tool must receive abort signal");
}

#[tokio::test]
async fn startup_timeout_ends_hung_turn_before_first_event_and_does_not_fire_after_turn_started() {
	// Zero events arriving (simulating a hung stdio MCP server before system/init).
	let agent = gs_runtime::fake::FakeAgent::new(Vec::new());
	let runtime = agent.runtime();
	let session = Arc::new(runtime.open(test_spec()).await.unwrap());
	let turn = SessionTurn::with_first_event_timeout(
		SessionTurnSpec {
			open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
			host: ToolHost::new(Vec::new(), HashSet::new()),
			check_text: Box::new(|text: &str, _| text.to_owned()),
			model: agent_model(),
			used_tool_call_ids: Vec::new(),
			refuse_asks: None,
			allow_asks: None,
			approve: None,
		},
		60,
	);
	let end = clock::within(1_000, turn.drain(&session, pin!(turn.abort.grace_over()))).await.expect("startup timeout must fire cleanly");
	assert_eq!(end, End::Failed("The agent took too long to start responding.".to_owned()));

	// Once TurnStarted arrives, the startup timeout does not abort a silent/thinking turn.
	let agent = gs_runtime::fake::FakeAgent::new(vec![vec![gs_runtime::fake::FakeStep::Silence]]);
	let runtime = agent.runtime();
	let session = Arc::new(runtime.open(test_spec()).await.unwrap());
	let turn = SessionTurn::with_first_event_timeout(
		SessionTurnSpec {
			open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
			host: ToolHost::new(Vec::new(), HashSet::new()),
			check_text: Box::new(|text: &str, _| text.to_owned()),
			model: agent_model(),
			used_tool_call_ids: Vec::new(),
			refuse_asks: None,
			allow_asks: None,
			approve: None,
		},
		50,
	);
	let running = tasks::spawn("test-after-start", {
		let (turn, session) = (turn.clone(), session.clone());
		async move { turn.native_turn(&session, &[Part::Text("think".to_owned())]).await }
	});
	clock::sleep(120).await;
	assert!(!running.is_finished(), "startup timeout must not fire once TurnStarted arrived");
	session.interrupt().await.unwrap();
	let end = clock::within(1_000, running).await.expect("interrupt must end turn").unwrap();
	assert_eq!(end, End::Interrupted);
}

#[tokio::test]
async fn codex_steer_holds_before_send_and_falls_back_to_held_when_rpc_fails() {
	let agent = gs_runtime::fake::FakeAgent::new(vec![vec![gs_runtime::fake::FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "ls" }) }, gs_runtime::fake::FakeStep::Text("done".to_owned())]]);
	let runtime = agent.codex_runtime();
	let session = Arc::new(runtime.open(test_spec()).await.unwrap());
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
		host: ToolHost::new(Vec::new(), HashSet::new()),
		check_text: Box::new(|text: &str, _| text.to_owned()),
		model: agent_model(),
		used_tool_call_ids: Vec::new(),
		refuse_asks: None,
		allow_asks: None,
		approve: None,
	});
	turn.state.lock().session = Some(session.clone());

	// Before send() succeeds, native is false so steers stay in held (never dropped into builder).
	let early = json!({ "id": "steer_early", "role": "user", "content": "before start" });
	turn.steer(early.clone());
	assert_eq!(turn.state.lock().held, std::slice::from_ref(&early));
	assert!(turn.messages().is_empty());

	// If native is true while Codex has no live turn id, session.steer fails: builder must NOT
	// record the steer and it must fall back into state.held for retry/settlement.
	turn.state.lock().native = true;
	let failed = json!({ "id": "steer_failed", "role": "user", "content": "missed window" });
	turn.steer(failed.clone());
	turn.wait_for_steers().await;
	assert_eq!(turn.state.lock().held, [early, failed]);
	let mut events = Vec::new();
	turn.builder.lock().finish(&End::Completed, &mut |e| events.push(e));
	assert!(
		!turn.messages().iter().any(|m| m["id"].as_str() == Some("steer_failed")),
		"a failed Codex steer must never be recorded as delivered in the transcript"
	);
}

/// After a clean end no native turn follows that could answer a line. After a question or a Stop the
/// line is kept on purpose: the chat saves it for the next turn.
#[tokio::test]
async fn a_reply_that_ended_cleanly_turns_a_line_away_and_one_ended_by_a_question_or_stop_keeps_it() {
	for (how, kept) in [("clean", false), ("question", true), ("stop", true)] {
		let step = if how == "question" { gs_runtime::fake::FakeStep::Tool { name: "look".to_owned(), args: json!({}) } } else { gs_runtime::fake::FakeStep::Text("done".to_owned()) };
		let runtime = Arc::new(gs_runtime::fake::FakeAgent::new(vec![vec![step]]).runtime());
		let tool: Arc<dyn Tool> = Arc::new(Logged { name: "look", schema: json!({ "type": "object", "properties": {} }), log: Arc::default(), go: Arc::new(Semaphore::new(1)) });
		let turn = SessionTurn::new(SessionTurnSpec {
			open: Box::new(move |_| {
				let runtime = runtime.clone();
				Box::pin(async move {
					let session = Arc::new(runtime.open(test_spec()).await?);
					Ok(Opened { session, input: vec![Part::Text("hi".to_owned())], knew: false })
				})
			}),
			host: ToolHost::new(vec![tool], HashSet::from(["look".to_owned()])),
			check_text: Box::new(|text: &str, _| text.to_owned()),
			model: agent_model(),
			used_tool_call_ids: Vec::new(),
			refuse_asks: None,
			allow_asks: None,
			approve: None,
		});
		if how == "stop" {
			turn.abort();
		}
		assert_eq!(clock::within(2_000, turn.run()).await.expect("the turn must end"), Ok(()));
		let late = json!({ "id": "steer_late", "role": "user", "content": "what does stride mean?" });
		assert_eq!(turn.steer(late), kept, "{how}");
		assert_eq!(turn.state.lock().held.len(), usize::from(kept), "{how}");
	}
}

#[tokio::test]
async fn closed_session_channel_retries_on_new_session() {
	let agent = gs_runtime::fake::FakeAgent::new(vec![
		vec![gs_runtime::fake::FakeStep::Text("never delivered".to_owned())],
		vec![gs_runtime::fake::FakeStep::Text("recovered after eof".to_owned())],
	]);
	let runtime = Arc::new(agent.runtime());
	let openings = Arc::new(Mutex::new(Vec::new()));
	let seen = openings.clone();
	let rt = runtime.clone();
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(move |opening| {
			seen.lock().push(opening);
			let rt = rt.clone();
			Box::pin(async move {
				let session = Arc::new(rt.open(test_spec()).await?);
				if opening == Opening::GoOn {
					// Closing the receiver makes `session.next()` return None ("the agent stopped").
					session.close_events().await;
				}
				Ok(Opened { session, input: vec![Part::Text("hi".to_owned())], knew: opening == Opening::GoOn })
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
	turn.run().await.unwrap();
	assert_eq!(*openings.lock(), [Opening::GoOn, Opening::New]);
	assert_eq!(turn.messages()[0]["content"][0]["text"].as_str(), Some("recovered after eof"));
}

#[tokio::test]
async fn stop_during_hung_startup_unwinds_promptly_instead_of_waiting_for_startup_timeout() {
	// Zero events arrive (simulating a hung stdio MCP server before system/init) with the full 60s timeout.
	let agent = gs_runtime::fake::FakeAgent::new(Vec::new());
	let runtime = agent.runtime();
	let session = Arc::new(runtime.open(test_spec()).await.unwrap());
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
		host: ToolHost::new(Vec::new(), HashSet::new()),
		check_text: Box::new(|text: &str, _| text.to_owned()),
		model: agent_model(),
		used_tool_call_ids: Vec::new(),
		refuse_asks: None,
		allow_asks: None,
		approve: None,
	});
	let stopper = turn.clone();
	tasks::spawn("test-stop-startup", async move {
		clock::sleep(30).await;
		stopper.abort();
	});
	let end = clock::within(3_000, turn.drain(&session, pin!(turn.abort.grace_over())))
		.await
		.expect("Stop must unwind a hung startup within the post-abort grace instead of waiting 60s");
	assert_eq!(end, End::Interrupted);
	assert!(turn.left_unfinished(), "the agent's own end may still come on the session");
}

#[tokio::test]
async fn stop_ends_the_turn_while_its_session_still_opens() {
	// The lesson's own session is slow to open, or the new one that replaces a lost session is.
	for slow in [Opening::GoOn, Opening::New] {
		let runtime = Arc::new(gs_runtime::fake::FakeAgent::new(Vec::new()).runtime());
		let waiting = Arc::new(tokio::sync::Notify::new());
		let on_wait = waiting.clone();
		let turn = SessionTurn::new(SessionTurnSpec {
			open: Box::new(move |opening| {
				let (runtime, on_wait) = (runtime.clone(), on_wait.clone());
				Box::pin(async move {
					if opening == slow {
						on_wait.notify_one();
						return std::future::pending().await;
					}
					let session = Arc::new(runtime.open(test_spec()).await?);
					session.close_events().await;
					Ok(Opened { session, input: vec![Part::Text("hi".to_owned())], knew: true })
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
		let running = tasks::spawn("test-stop-open", {
			let turn = turn.clone();
			async move { turn.run().await }
		});
		clock::within(2_000, waiting.notified()).await.expect("the turn must ask for its session");
		turn.abort();
		let result = clock::within(2_000, running).await.expect("Stop must end a turn whose session is still opening").unwrap();
		assert_eq!(result, Ok(()), "{slow:?}: a stop is not a failure");
		assert!(!turn.is_running());
		assert_eq!((turn.end_error(), turn.native_id()), (None, None), "{slow:?}");
		assert_eq!(turn.messages().last().and_then(|m| m["stopReason"].as_str()), Some("aborted"), "{slow:?}");
	}
}

#[tokio::test]
async fn stop_unblocks_hung_codex_steer_promptly() {
	let agent = gs_runtime::fake::FakeAgent::new(vec![vec![
		gs_runtime::fake::FakeStep::Text("thinking".to_owned()),
		gs_runtime::fake::FakeStep::Silence,
	]]);
	let steer_seen = agent.hang_steers();
	let runtime = Arc::new(agent.codex_runtime());
	let rt = runtime.clone();
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(move |_| {
			let rt = rt.clone();
			Box::pin(async move {
				let session = Arc::new(rt.open(test_spec()).await?);
				Ok(Opened { session, input: vec![Part::Text("hi".to_owned())], knew: false })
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
	let streaming = Arc::new(tokio::sync::Notify::new());
	let on_stream = streaming.clone();
	turn.subscribe(Arc::new(move |event| {
		if matches!(event, AgentEvent::MessageUpdate(_)) {
			on_stream.notify_one();
		}
	}));
	let running = tasks::spawn("test-hung-steer", {
		let turn = turn.clone();
		async move { turn.run().await }
	});
	clock::within(2_000, streaming.notified()).await.expect("turn must start streaming");
	turn.steer(json!({ "id": "steer_hung", "role": "user", "content": "wait up" }));
	clock::within(2_000, steer_seen.notified()).await.expect("turn/steer RPC must be in flight");
	turn.steer(json!({ "id": "steer_later", "role": "user", "content": "one more" }));
	turn.abort();
	let result = clock::within(2_000, running)
		.await
		.expect("Stop must unblock an in-flight hung Codex steer instead of waiting 10s")
		.unwrap();
	assert!(result.is_ok());
	assert!(
		!turn.messages().iter().any(|m| m["id"].as_str() == Some("steer_hung")),
		"an aborted hung steer must not be recorded as delivered in the transcript"
	);
	assert_eq!(turn.messages().last().and_then(|m| m["stopReason"].as_str()), Some("aborted"));
	let held: Vec<Json> = turn.state.lock().held.iter().map(|line| line["id"].clone()).collect();
	assert_eq!(held, [json!("steer_hung"), json!("steer_later")], "both lines are left, in the order they were sent");
}

/// The first line is sent while the session opens, the second once the reply waits on a question.
#[tokio::test]
async fn codex_hears_a_line_sent_while_the_session_opened_before_a_later_one() {
	for refused in [false, true] {
		let agent = gs_runtime::fake::FakeAgent::new(vec![vec![
			gs_runtime::fake::FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "ls" }) },
			gs_runtime::fake::FakeStep::Text("done".to_owned()),
		]]);
		if refused {
			agent.refuse_next_steer();
		}
		let runtime = Arc::new(agent.codex_runtime());
		let (asked, go) = (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
		let (on_ask, on_go) = (asked.clone(), go.clone());
		let approve: Approve = Arc::new(move |_| {
			on_ask.notify_one();
			let on_go = on_go.clone();
			Box::pin(async move {
				on_go.notified().await;
				Verdict { allow: true, message: None }
			})
		});
		let turn = SessionTurn::new(SessionTurnSpec {
			open: Box::new(move |_| {
				let runtime = runtime.clone();
				Box::pin(async move {
					let session = Arc::new(runtime.open(test_spec()).await?);
					Ok(Opened { session, input: vec![Part::Text("hi".to_owned())], knew: false })
				})
			}),
			host: ToolHost::new(Vec::new(), HashSet::new()),
			check_text: Box::new(|text: &str, _| text.to_owned()),
			model: agent_model(),
			used_tool_call_ids: Vec::new(),
			refuse_asks: None,
			allow_asks: None,
			approve: Some(approve),
		});
		turn.steer(json!({ "id": "steer_1", "role": "user", "content": "use 3 examples" }));
		let running = tasks::spawn("test-early-steer", {
			let turn = turn.clone();
			async move { turn.run().await }
		});
		clock::within(2_000, asked.notified()).await.expect("the agent must ask");
		clock::within(2_000, turn.wait_for_steers()).await.expect("the first line must be handed over");
		turn.steer(json!({ "id": "steer_2", "role": "user", "content": "no, use 4" }));
		clock::within(2_000, turn.wait_for_steers()).await.expect("the second line must be handed over");
		go.notify_one();
		assert_eq!(clock::within(2_000, running).await.expect("the turn must end").unwrap(), Ok(()));

		let inputs = |method: &str| -> Vec<Vec<String>> {
			let sent = agent.sent().into_iter().filter(|m| m["method"].as_str() == Some(method));
			sent.map(|m| m["params"]["input"].items().iter().map(|part| part["text"].str_or_empty().to_owned()).collect()).collect()
		};
		let second = if refused { vec!["use 3 examples", "no, use 4"] } else { vec!["no, use 4"] };
		assert_eq!(inputs("turn/steer"), [vec!["use 3 examples"], second], "refused: {refused}");
		assert_eq!(inputs("turn/start"), [vec!["hi"]], "refused: {refused}");
		let messages = turn.messages();
		let shown: Vec<&str> = messages.iter().filter_map(|m| m["id"].as_str().filter(|id| id.starts_with("steer_")).or(m["content"][0]["text"].as_str())).collect();
		assert_eq!(shown, ["steer_1", "steer_2", "done"], "refused: {refused}");
	}
}

/// A line after a question reads as the learner moving on from it.
#[tokio::test]
async fn a_line_codex_took_as_a_question_ended_the_turn_is_left_out_of_the_record() {
	for asks in [true, false] {
		let agent = gs_runtime::fake::FakeAgent::new(vec![vec![
			gs_runtime::fake::FakeStep::Text("Here is one.".to_owned()),
			gs_runtime::fake::FakeStep::Tool { name: "look".to_owned(), args: json!({}) },
		]]);
		let runtime = Arc::new(agent.codex_runtime());
		let go = Arc::new(Semaphore::new(0));
		let tool: Arc<dyn Tool> = Arc::new(Logged { name: "look", schema: json!({ "type": "object", "properties": {} }), log: Arc::default(), go: go.clone() });
		let turn = SessionTurn::new(SessionTurnSpec {
			open: Box::new(move |_| {
				let runtime = runtime.clone();
				Box::pin(async move {
					let session = Arc::new(runtime.open(test_spec()).await?);
					Ok(Opened { session, input: vec![Part::Text("hi".to_owned())], knew: false })
				})
			}),
			host: ToolHost::new(vec![tool], if asks { HashSet::from(["look".to_owned()]) } else { HashSet::new() }),
			check_text: Box::new(|text: &str, _| text.to_owned()),
			model: agent_model(),
			used_tool_call_ids: Vec::new(),
			refuse_asks: None,
			allow_asks: None,
			approve: None,
		});
		let called = Arc::new(tokio::sync::Notify::new());
		let on_call = called.clone();
		turn.subscribe(Arc::new(move |event| {
			if matches!(event, AgentEvent::ToolExecutionStart { .. }) {
				on_call.notify_one();
			}
		}));
		let running = tasks::spawn("test-steer-question", {
			let turn = turn.clone();
			async move { turn.run().await }
		});
		clock::within(2_000, called.notified()).await.expect("the agent must call the tool");
		turn.steer(json!({ "id": "steer_1", "role": "user", "content": "what does stride mean?" }));
		clock::within(2_000, turn.wait_for_steers()).await.expect("the agent must take the line");
		go.add_permits(1);
		assert_eq!(clock::within(2_000, running).await.expect("the turn must end").unwrap(), Ok(()));
		let ids: Vec<Json> = turn.messages().iter().map(|m| m["id"].clone()).collect();
		assert_eq!(ids.last() == Some(&json!("steer_1")), !asks, "asks: {asks}, {ids:?}");
		assert_eq!(ids.iter().filter(|id| id.as_str() == Some("steer_1")).count(), usize::from(!asks), "asks: {asks}, {ids:?}");
	}
}

#[tokio::test]
async fn duplicate_tool_call_ids_in_one_turn_share_the_same_uniquified_id_across_host_events_and_transcript() {
	let (log, go) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Semaphore::new(4)));
	let tool: Arc<dyn Tool> = Arc::new(Logged { name: "look", schema: json!({ "type": "object", "properties": {} }), log: log.clone(), go });
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
		host: ToolHost::new(vec![tool], HashSet::new()),
		check_text: Box::new(|text: &str, _| text.to_owned()),
		model: agent_model(),
		used_tool_call_ids: vec!["call_0".to_owned()],
		refuse_asks: None,
		allow_asks: None,
		approve: None,
	});
	let events = Arc::new(Mutex::new(Vec::new()));
	let seen_events = events.clone();
	turn.subscribe(Arc::new(move |event| seen_events.lock().push(event.clone())));

	let (ran_tx, mut ran_rx) = mpsc::unbounded_channel::<Ran>();
	let mut calls = CallQueue::new();
	let mut answers = Vec::new();

	// Step 1: Claude-style pre-announced Calls containing two calls with the same raw id "call_0"
	// (which also collides with history's "call_0").
	let call_a = ToolCall { id: "call_0".to_owned(), name: "look".to_owned(), args: json!({ "n": 1 }) };
	let call_b = ToolCall { id: "call_0".to_owned(), name: "look".to_owned(), args: json!({ "n": 2 }) };
	turn.take(SessionEvent::Calls(vec![call_a.clone(), call_b.clone()]), &mut calls);
	for call in [call_a, call_b] {
		let (reply, answer) = oneshot::channel();
		answers.push(answer);
		turn.take(SessionEvent::ToolCall { call, reply }, &mut calls);
	}
	turn.start_calls_with(&mut calls, &ran_tx, &turn.abort);
	for _ in 0..2 {
		let ran = ran_rx.recv().await.unwrap();
		calls.done();
		turn.ran(ran);
	}

	// Step 2: Direct ToolCall (Codex-style) reusing the same raw id "call_0" again.
	let (reply, answer) = oneshot::channel();
	answers.push(answer);
	turn.take(SessionEvent::ToolCall { call: ToolCall { id: "call_0".to_owned(), name: "look".to_owned(), args: json!({ "n": 3 }) }, reply }, &mut calls);
	turn.start_calls_with(&mut calls, &ran_tx, &turn.abort);
	let ran = ran_rx.recv().await.unwrap();
	calls.done();
	turn.ran(ran);

	turn.build(|b, emit| b.finish(&End::Completed, emit));

	let expected = ["call_0~2", "call_0~3", "call_0~4"];

	// ToolHost (`ToolContext.tool_call_id`) received the exact uniquified IDs.
	let host_starts: Vec<String> = log.lock().iter().filter_map(|line| line.strip_prefix("start ").map(str::to_owned)).collect();
	let mut host_sorted = host_starts.clone();
	host_sorted.sort();
	assert_eq!(host_sorted, expected, "ToolHost ToolContext.tool_call_id must match uniquified IDs: {host_starts:?}");

	// Stream events (`ToolExecutionStart`, `ToolExecutionEnd`, and `toolResult` messages) match.
	let captured = events.lock().clone();
	let exec_starts: Vec<String> = captured
		.iter()
		.filter_map(|e| match e {
			AgentEvent::ToolExecutionStart { tool_call_id, .. } => Some(tool_call_id.clone()),
			_ => None,
		})
		.collect();
	assert_eq!(exec_starts, expected);
	let exec_ends = captured.iter().filter(|e| matches!(e, AgentEvent::ToolExecutionEnd { tool_name, is_error: false, .. } if tool_name == "look")).count();
	assert_eq!(exec_ends, expected.len());
	let mut result_starts: Vec<String> = captured
		.iter()
		.filter_map(|e| match e {
			AgentEvent::MessageStart(m) if m["role"].as_str() == Some("toolResult") => m["toolCallId"].as_str().map(str::to_owned),
			_ => None,
		})
		.collect();
	result_starts.sort();
	assert_eq!(result_starts, expected);
	let mut result_ends: Vec<String> = captured
		.iter()
		.filter_map(|e| match e {
			AgentEvent::MessageEnd(m) if m["role"].as_str() == Some("toolResult") => m["toolCallId"].as_str().map(str::to_owned),
			_ => None,
		})
		.collect();
	result_ends.sort();
	assert_eq!(result_ends, expected);

	// Saved transcript assistant `toolCall` blocks and `toolResult` messages match.
	let messages = turn.messages();
	let call_ids: Vec<&str> = messages
		.iter()
		.filter(|m| m["role"].as_str() == Some("assistant"))
		.flat_map(|m| m["content"].items().iter().filter(|b| b["type"].as_str() == Some("toolCall")).filter_map(|b| b["id"].as_str()))
		.collect();
	assert_eq!(call_ids, expected);
	let mut result_ids: Vec<&str> = messages
		.iter()
		.filter(|m| m["role"].as_str() == Some("toolResult"))
		.filter_map(|m| m["toolCallId"].as_str())
		.collect();
	result_ids.sort();
	assert_eq!(result_ids, expected);
}

#[test]
fn a_call_is_saved_with_the_arguments_its_tool_reads() {
	// A schema that takes a string turns the number a teacher sends into text.
	let schema = json!({ "type": "object", "properties": { "number": { "type": "string" }, "keep": { "type": "string" } }, "required": ["number"] });
	let tool: Arc<dyn Tool> = Arc::new(Logged { name: "look", schema, log: Arc::new(Mutex::new(Vec::new())), go: Arc::new(Semaphore::new(0)) });
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
		host: ToolHost::new(vec![tool], HashSet::new()),
		check_text: Box::new(|text: &str, _| text.to_owned()),
		model: agent_model(),
		used_tool_call_ids: Vec::new(),
		refuse_asks: None,
		allow_asks: None,
		approve: None,
	});
	let started = Arc::new(Mutex::new(Vec::new()));
	let seen = started.clone();
	turn.subscribe(Arc::new(move |event| {
		if let AgentEvent::ToolExecutionStart { args, .. } = event {
			seen.lock().push(args.clone());
		}
	}));
	let call = |id: &str, args: Json| ToolCall { id: id.to_owned(), name: "look".to_owned(), args };
	let sent = [call("c1", json!({ "number": 1 })), call("c2", json!({ "number": 2, "keep": 3 })), call("c3", json!({ "other": 1 }))];
	let mut calls = CallQueue::new();
	// The first is announced with its step before it runs, as Claude sends it; the others are not.
	turn.take(SessionEvent::Calls(vec![sent[0].clone()]), &mut calls);
	for call in sent {
		let (reply, _answer) = oneshot::channel();
		turn.take(SessionEvent::ToolCall { call, reply }, &mut calls);
	}
	turn.build(|b, emit| b.finish(&End::Completed, emit));
	let expected = [json!({ "number": "1" }), json!({ "number": "2", "keep": 3 }), json!({ "other": 1 })];
	let saved: Vec<Json> = turn.messages().iter().flat_map(|m| m["content"].items().iter().map(|block| block["arguments"].clone())).collect();
	assert_eq!(saved, expected, "read as the tool reads them, `keep` as sent, and refused arguments as sent");
	assert_eq!(*started.lock(), expected);
}

/// A message's words as they stream.
fn deltas(pieces: &[&str]) -> Vec<SessionEvent> {
	pieces.iter().map(|piece| SessionEvent::TextDelta((*piece).to_owned())).collect()
}

/// What the views are shown of a turn that takes `events` and then ends as `end`, one text per
/// update, and the texts checked as finished. The check here writes the mark `[[a]]` as "(A)" and
/// takes `[[b]]` out.
fn checked_as_it_comes(events: Vec<SessionEvent>, end: &End) -> (Vec<String>, Vec<String>) {
	let finished = Arc::new(Mutex::new(Vec::new()));
	let told = finished.clone();
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
		host: ToolHost::new(Vec::new(), HashSet::new()),
		check_text: Box::new(move |text: &str, done: bool| {
			if done {
				told.lock().push(text.to_owned());
			}
			text.replace("[[a]]", "(A)").replace("[[b]]", "")
		}),
		model: agent_model(),
		used_tool_call_ids: Vec::new(),
		refuse_asks: None,
		allow_asks: None,
		approve: None,
	});
	let shown = Arc::new(Mutex::new(Vec::new()));
	let seen = shown.clone();
	turn.subscribe(Arc::new(move |event: &AgentEvent| {
		if let AgentEvent::MessageStart(message) | AgentEvent::MessageUpdate(message) | AgentEvent::MessageEnd(message) = event {
			seen.lock().push(message["content"].items().iter().map(|block| block["text"].str_or_empty()).collect::<String>());
		}
	}));
	let mut calls = CallQueue::new();
	for event in events {
		turn.take(event, &mut calls);
	}
	turn.finish(end);
	let (shown, finished) = (shown.lock().clone(), finished.lock().clone());
	(shown, finished)
}

#[test]
fn a_mark_is_checked_as_it_closes_so_the_words_shown_only_grow() {
	let raw = "Sets [[a]] hold [[b]]no order, `if [[ -f x`.";
	let mut events = deltas(&["Sets [[", "a]", "] hold", " [[b]", "]no order", ", `if [[ -f x`."]);
	events.push(SessionEvent::TextDone(raw.to_owned()));
	let whole = "Sets (A) hold no order, `if [[ -f x`.";
	let (shown, finished) = checked_as_it_comes(events, &End::Completed);
	assert_eq!(finished, [raw], "the finished text is checked once, as the agent wrote it");
	assert_eq!(shown.last().map(String::as_str), Some(whole));
	for text in &shown {
		// A mark still being written is what a view leaves out; the rest is never taken back.
		let words = text.rfind("[[").filter(|&at| !text[at..].contains('x')).map_or(text.as_str(), |at| &text[..at]);
		assert!(whole.starts_with(words), "{text:?} was shown and then changed");
	}
}

#[test]
fn a_message_the_turn_was_stopped_in_has_its_words_checked_as_finished_once() {
	let (shown, finished) = checked_as_it_comes(deltas(&["Sets [[b]]", "hold"]), &End::Interrupted);
	assert_eq!(finished, ["Sets [[b]]hold"]);
	assert_eq!(shown.last().map(String::as_str), Some("Sets hold"));
}

/// The events of a message cut off after `cut` and written again as `again`.
fn restarted(cut: &str, again: &[&str]) -> Vec<SessionEvent> {
	let mut events = deltas(&[cut]);
	events.push(SessionEvent::TextRestart);
	events.extend(deltas(again));
	events
}

#[test]
fn a_message_written_again_after_a_cut_replaces_its_cut_half() {
	let (shown, finished) = checked_as_it_comes(restarted("See [[a]] th", &["S", "ee [[a", "]] now"]), &End::Interrupted);
	assert_eq!(shown, ["See (A) th", "S", "See [[a", "See (A) now", "See (A) now", "See (A) now"], "the cut half stays until the new words come, and none of it after");
	assert_eq!(finished, ["See [[a]] now"], "a stopped turn keeps the new words alone");

	let (shown, _) = checked_as_it_comes(restarted("The answer is th", &["T"]), &End::Failed("the connection was lost".to_owned()));
	assert_eq!(shown.last().map(String::as_str), Some("T"));

	let mut whole = restarted("The answer is th", &["The answer"]);
	whole.push(SessionEvent::TextDone("The answer is three.".to_owned()));
	let (shown, _) = checked_as_it_comes(whole, &End::Completed);
	assert_eq!(shown.last().map(String::as_str), Some("The answer is three."));
}

#[test]
fn a_message_written_again_leaves_what_came_before_it_as_it_is() {
	let mut second = vec![SessionEvent::TextDone("One.".to_owned())];
	second.extend(restarted("Tw", &["Two"]));
	let (shown, _) = checked_as_it_comes(second, &End::Interrupted);
	assert_eq!(shown.last().map(String::as_str), Some("One.Two"), "the whole message before it stays");

	// A command settled the cut words as a message of their own, so there are none to void.
	let mut after_command = deltas(&["Let me lo"]);
	after_command.push(SessionEvent::OwnTool { id: "r1".to_owned(), name: "commandExecution".to_owned(), input: json!({}), done: false, output: None, is_error: false });
	after_command.push(SessionEvent::TextRestart);
	after_command.extend(deltas(&["Now"]));
	let (shown, _) = checked_as_it_comes(after_command, &End::Interrupted);
	assert_eq!(shown, ["Let me lo", "Let me lo", "Now", "Now", "Now"]);
}

/// Claude Code drops a whole reply when a call in it cannot be read. The model writes again, and its
/// new words have begun when the dropped ones are named.
#[test]
fn a_reply_the_agent_takes_back_leaves_the_message_with_its_call_that_never_ran() {
	let quiz = || SessionEvent::Calls(vec![ToolCall { id: "c1".to_owned(), name: "look".to_owned(), args: json!({}) }]);
	let done = |text: &str| SessionEvent::TextDone(text.to_owned());
	let taken = |texts: &[&str], calls: &[&str]| SessionEvent::TakenBack { texts: texts.iter().map(|&text| text.to_owned()).collect(), calls: calls.iter().map(|&id| id.to_owned()).collect() };

	let mut events = vec![done("Kept."), done("See [[a]]."), quiz()];
	events.extend(deltas(&["See [[a]]."]));
	events.extend([taken(&["See [[a]]."], &["c1"]), done("See [[a]].")]);
	let (shown, finished) = checked_as_it_comes(events, &End::Completed);
	assert_eq!(shown.last().map(String::as_str), Some("Kept.See (A)."), "the same words stand once, from the new reply");
	assert_eq!(finished.len(), 3, "a text is checked once");

	// Named before the new words come, and not found in the message: nothing else goes.
	let (shown, _) = checked_as_it_comes(vec![done("Lists."), taken(&["Lists."], &[]), taken(&["Lists.", "Other."], &["c9"]), done("Groups.")], &End::Completed);
	assert_eq!(shown.last().map(String::as_str), Some("Groups."));

	// What stands above a row stays.
	let row = SessionEvent::OwnTool { id: "r1".to_owned(), name: "commandExecution".to_owned(), input: json!({}), done: false, output: None, is_error: false };
	let (shown, _) = checked_as_it_comes(vec![done("Let me look."), row, taken(&["Let me look."], &[]), done("Groups.")], &End::Completed);
	assert!(shown.contains(&"Let me look.".to_owned()) && shown.last().map(String::as_str) == Some("Groups."), "{shown:?}");
}

/// Claude Code had told the first half of a cut text as a whole one when Claude went on with it.
#[test]
fn a_text_that_goes_on_after_a_cut_stays_one_text() {
	let (half, whole) = ("See [[a]] h".to_owned(), "See [[a]] here.".to_owned());
	let mut events = vec![SessionEvent::TextDone("Kept.".to_owned()), SessionEvent::TextDone(half.clone())];
	events.push(SessionEvent::TakenBack { texts: vec![half.clone()], calls: Vec::new() });
	events.extend(deltas(&[half.as_str(), "ere."]));
	events.push(SessionEvent::TextDone(whole));
	let (shown, _) = checked_as_it_comes(events, &End::Completed);
	assert_eq!(shown.last().map(String::as_str), Some("Kept.See (A) here."));
	assert!(shown.iter().skip_while(|text| *text != "Kept.See (A) h").all(|text| text.starts_with("Kept.See (A) h")), "the half never leaves the page: {shown:?}");
}

/// Codex lost its connection in a message, and the message it wrote in its place only called a
/// tool. The next one voids the cut words, and stands below the result it was written after.
#[test]
fn a_message_written_after_a_result_stands_below_it_when_it_voids_the_cut_one() {
	let turn = SessionTurn::new(SessionTurnSpec {
		open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
		host: ToolHost::new(Vec::new(), HashSet::new()),
		check_text: Box::new(|text: &str, _| text.to_owned()),
		model: agent_model(),
		used_tool_call_ids: Vec::new(),
		refuse_asks: None,
		allow_asks: None,
		approve: None,
	});
	let mut calls = CallQueue::new();
	let (reply, _answer) = oneshot::channel();
	turn.take(SessionEvent::TextDelta("The answer is th".to_owned()), &mut calls);
	turn.take(SessionEvent::ToolCall { call: ToolCall { id: "c1".to_owned(), name: "look".to_owned(), args: json!({}) }, reply }, &mut calls);
	turn.build(|b, emit| b.tool_result(json!({ "role": "toolResult", "toolCallId": "c1" }), emit));
	for event in [SessionEvent::TextRestart, SessionEvent::TextDelta("Three.".to_owned()), SessionEvent::TextDone("Three.".to_owned())] {
		turn.take(event, &mut calls);
	}
	turn.finish(&End::Completed);
	let messages = turn.messages();
	let roles: Vec<&str> = messages.iter().map(|m| m["role"].str_or_empty()).collect();
	assert_eq!(roles, ["assistant", "toolResult", "assistant"], "{messages:?}");
	assert_eq!(messages[0]["content"].items().len(), 1, "only the call is left: {messages:?}");
	assert_eq!(messages[2]["content"], json!([{ "type": "text", "text": "Three." }]));
}
