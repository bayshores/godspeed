//! Everything `codex app-server` names: its methods and the shapes of what goes each way, from
//! its generated types (`codex app-server generate-ts --experimental`, v2). Client tools are an
//! experimental part of that protocol, so what may change is kept in this one file.

use gs_core::session::tool_activity::TOOL_REFUSED;
use gs_json::{Json, Obj, json, stringify};

use crate::event::{Ask, OWN_TOOL_OUTPUT_MAX, Part, ToolCall, ToolReply, Usage, Verdict, cap_utf8, token_count};
use crate::models::Model;
use crate::session::SessionSpec;

pub(crate) use crate::jsonrpc::INITIALIZE;
pub(crate) const INITIALIZED: &str = "initialized";
pub(crate) const ACCOUNT_READ: &str = "account/read";
pub(crate) const LOGIN_START: &str = "account/login/start";
pub(crate) const LOGIN_CANCEL: &str = "account/login/cancel";
pub(crate) const MODEL_LIST: &str = "model/list";
pub(crate) const THREAD_START: &str = "thread/start";
pub(crate) const THREAD_RESUME: &str = "thread/resume";
pub(crate) const THREAD_UNSUBSCRIBE: &str = "thread/unsubscribe";
pub(crate) const TURN_START: &str = "turn/start";
pub(crate) const TURN_STEER: &str = "turn/steer";
pub(crate) const TURN_INTERRUPT: &str = "turn/interrupt";

/// Codex's usual Auto: commands run without asking and may write only in the session's folder
/// (the thread's cwd), and Codex asks the learner before it needs more than that.
const SANDBOX: &str = "workspace-write";
const APPROVAL_POLICY: &str = "on-request";

/// The namespace godspeed's tools are in. Codex hides tools without one from its newer models
/// behind a script tool, which gives a tool's picture to the model as text.
const TOOL_NAMESPACE: &str = "godspeed";

/// Client tools (`dynamicTools`) are behind the experimental flag.
pub(crate) fn initialize(version: &str) -> Json {
	json!({
		"clientInfo": { "name": "godspeed", "title": "godspeed", "version": version },
		"capabilities": { "experimentalApi": true, "requestAttestation": false },
	})
}

/// Thread config overrides for Codex: isolated threads (background jobs, user setting off, or
/// `GODSPEED_ISOLATE_AGENT`) disable apps, sub-agents, skills, and folder AGENTS.md. Interactive
/// sessions with `use_own_tools` enabled load the learner's apps, skills (`~/.agents/skills`),
/// sub-agents, and project instructions. Either offers godspeed's tools to the model directly.
/// `web_search: "disabled"` takes Codex's own web search away in either; left out, Codex uses its
/// default.
fn thread_config(spec: &SessionSpec) -> Json {
	let mut config = if spec.use_own_tools && !crate::session::isolated_agent_env() {
		json!({
			"features.apps": true,
			"skills.include_instructions": true,
		})
	} else {
		json!({
			"features.apps": false,
			"agents.enabled": false,
			"skills.include_instructions": false,
			"project_doc_max_bytes": 0,
		})
	};
	if let Some(obj) = config.as_obj_mut() {
		obj.insert("features.code_mode.direct_only_tool_namespaces", json!([TOOL_NAMESPACE]));
		if !spec.web_search {
			obj.insert("web_search", "disabled");
		}
	}
	config
}

pub(crate) fn account_read() -> Json {
	json!({ "refreshToken": false })
}

/// A ChatGPT sign-in into godspeed's own Codex folder; Codex answers with a page to open.
pub(crate) fn login_start() -> Json {
	json!({ "type": "chatgpt" })
}

/// The sign-in's id and the page to open, from `account/login/start`'s answer.
pub(crate) fn login_started(result: &Json) -> Option<(String, String)> {
	Some((result["loginId"].as_str()?.to_owned(), result["authUrl"].as_str()?.to_owned()))
}

pub(crate) fn login_cancel(login: &str) -> Json {
	json!({ "loginId": login })
}

/// godspeed's tools in their namespace. Codex refuses a namespace that holds no tool.
fn tools(spec: &SessionSpec) -> Json {
	if spec.tools.is_empty() {
		return json!([]);
	}
	let tools: Json = spec.tools.iter().map(|tool| json!({ "type": "function", "name": tool.name, "description": tool.description, "inputSchema": tool.input_schema })).collect();
	json!([{ "type": "namespace", "name": TOOL_NAMESPACE, "description": "The tools of godspeed, the app this session runs in.", "tools": tools }])
}

/// The settings a thread starts and resumes with. The tools are kept with a thread, so a resume
/// cannot name them.
fn settings(spec: &SessionSpec) -> Obj {
	let mut settings = Obj::new();
	settings.insert("cwd", spec.cwd.to_string_lossy().into_owned());
	settings.insert("model", spec.model.clone());
	settings.insert("sandbox", SANDBOX);
	settings.insert("approvalPolicy", APPROVAL_POLICY);
	settings.insert("developerInstructions", spec.instructions.clone());
	settings.insert("config", thread_config(spec));
	settings
}

pub(crate) fn thread_start(spec: &SessionSpec) -> Json {
	let mut params = settings(spec);
	params.insert("dynamicTools", tools(spec));
	params.insert("ephemeral", !spec.persist);
	Json::Obj(params)
}

pub(crate) fn thread_resume(thread: &str, spec: &SessionSpec) -> Json {
	let mut params = Obj::new();
	params.insert("threadId", thread);
	params.extend(settings(spec));
	// Only new turns matter; the history stays with Codex.
	params.insert("excludeTurns", true);
	Json::Obj(params)
}

/// The thread id in a `thread/start` or `thread/resume` result.
pub(crate) fn thread_id(result: &Json) -> Option<String> {
	result["thread"]["id"].as_str().map(str::to_owned)
}

pub(crate) fn thread_unsubscribe(thread: &str) -> Json {
	json!({ "threadId": thread })
}

fn input(parts: &[Part]) -> Json {
	parts
		.iter()
		.map(|part| match part {
			Part::Text(text) => json!({ "type": "text", "text": text, "text_elements": [] }),
			Part::Image { mime, base64 } => json!({ "type": "image", "url": format!("data:{mime};base64,{base64}") }),
		})
		.collect()
}

/// A model or effort picked since the last turn goes with the next one, and stays for the turns
/// after.
pub(crate) fn turn_start(thread: &str, parts: &[Part], model: Option<&str>, effort: Option<&str>) -> Json {
	let mut params = json!({ "threadId": thread, "input": input(parts) });
	if let Some(obj) = params.as_obj_mut() {
		if let Some(model) = model {
			obj.insert("model", model);
		}
		if let Some(effort) = effort {
			obj.insert("effort", effort);
		}
	}
	params
}

/// The turn id in a `turn/start` result.
pub(crate) fn turn_id(result: &Json) -> Option<String> {
	result["turn"]["id"].as_str().map(str::to_owned)
}

pub(crate) fn turn_steer(thread: &str, turn: &str, parts: &[Part]) -> Json {
	json!({ "threadId": thread, "input": input(parts), "expectedTurnId": turn })
}

pub(crate) fn turn_interrupt(thread: &str, turn: &str) -> Json {
	json!({ "threadId": thread, "turnId": turn })
}

/// The answer to `item/tool/call`.
pub(crate) fn tool_result(reply: &ToolReply) -> Json {
	let items: Json = reply
		.content
		.iter()
		.map(|part| match part {
			Part::Text(text) => json!({ "type": "inputText", "text": text }),
			Part::Image { mime, base64 } => json!({ "type": "inputImage", "imageUrl": format!("data:{mime};base64,{base64}") }),
		})
		.collect();
	json!({ "contentItems": items, "success": !reply.is_error })
}

/// Who is signed in to godspeed's Codex folder.
#[derive(Debug, PartialEq)]
pub(crate) enum Account {
	None,
	/// A ChatGPT account, with its plan type.
	Plan(Option<String>),
	/// An API key or a cloud platform, which bill by use.
	ByUse,
}

/// Who is signed in, from an `account/read` result.
pub(crate) fn account(result: &Json) -> Account {
	let account = &result["account"];
	match account["type"].as_str() {
		None => Account::None,
		Some("chatgpt") => Account::Plan(account["planType"].as_str().map(str::to_owned)),
		Some(_) => Account::ByUse,
	}
}

/// One page of the models the picker lists, after `cursor`.
pub(crate) fn model_list(cursor: Option<&str>) -> Json {
	json!({ "cursor": cursor })
}

/// A page of `model/list`: each model's id (the name a thread starts with), its name, whether it
/// is Codex's default, and its effort levels with the one it runs at by default; and the cursor of
/// the next page.
pub(crate) fn models(result: &Json) -> (Vec<Model>, Option<String>) {
	let models = result["data"]
		.items()
		.iter()
		.filter(|model| !model["hidden"].truthy())
		.map(|model| Model {
			id: text(&model["model"]),
			name: text(&model["displayName"]),
			default: model["isDefault"].truthy(),
			efforts: model["supportedReasoningEfforts"].items().iter().filter_map(|effort| effort["reasoningEffort"].as_str().map(str::to_owned)).collect(),
			default_effort: model["defaultReasoningEffort"].as_str().map(str::to_owned),
		})
		.collect();
	(models, result["nextCursor"].as_str().map(str::to_owned))
}

/// Whether a turn's error says Codex's sign-in was refused.
fn signed_out(error: &Json) -> bool {
	let info = &error["codexErrorInfo"];
	info.as_str() == Some("unauthorized") || info.as_obj().is_some_and(|info| info.values().any(|detail| detail["httpStatusCode"].as_f64() == Some(401.0)))
}

/// One item of a turn, as godspeed tells them apart.
#[derive(Debug, PartialEq)]
pub(crate) enum Item {
	/// A reply, whole once the item completes.
	Message { text: String },
	/// A call of one of godspeed's tools.
	ToolCall { id: String, tool: String },
	/// One of Codex's own tools; the item itself is passed on.
	Own { id: String, kind: String, item: Json },
	/// Codex compacted the thread's context window.
	Compaction,
	/// The learner's own message, reasoning, plans and the like.
	Other,
}

/// Codex's own tools, by item type (including sub-agent calls).
const OWN_ITEMS: [&str; 7] = ["commandExecution", "fileChange", "mcpToolCall", "webSearch", "imageView", "collabAgentToolCall", "subAgentActivity"];

/// Extracts bounded normalized output and error status from a completed Codex own-tool item.
pub(crate) fn own_tool_result(kind: &str, item: &Json) -> (Option<Json>, bool) {
	let status = item["status"].as_str().unwrap_or("");
	let status_error = matches!(status, "failed" | "declined" | "error");
	match kind {
		// A command the learner refused has no output of its own. Codex also calls some it turned down
		// itself declined, and gives its reason as the output.
		"commandExecution" if status == "declined" && matches!(item["aggregatedOutput"].str_or_empty().trim(), "" | "exec command rejected by user") => (Some(Json::Str(TOOL_REFUSED.to_owned())), true),
		"commandExecution" => {
			let exit_code = item["exitCode"].as_i64();
			let is_error = status_error || exit_code.is_some_and(|code| code != 0);
			let raw = item["aggregatedOutput"].as_str().or_else(|| item["output"].as_str()).unwrap_or("");
			let capped = cap_utf8(raw, OWN_TOOL_OUTPUT_MAX);
			let mut out = Obj::new();
			if !capped.is_empty() {
				out.insert("output", capped);
			}
			if let Some(code) = exit_code {
				out.insert("exitCode", code);
			}
			let output = (!out.is_empty()).then_some(Json::Obj(out));
			(output, is_error)
		}
		"fileChange" => {
			let changes: Vec<Json> = item["changes"]
				.items()
				.iter()
				.filter_map(|change| {
					let path = change["path"].as_str().filter(|p| !p.is_empty())?;
					let kind = change["kind"].as_str().unwrap_or("modified");
					Some(json!({ "path": path, "kind": kind }))
				})
				.collect();
			let output = (!changes.is_empty()).then(|| json!({ "changes": changes }));
			(output, status_error)
		}
		"mcpToolCall" => {
			let err = &item["error"];
			let is_error = status_error || !err.is_null();
			let raw = if !err.is_null() {
				err["message"].as_str().map(str::to_owned).unwrap_or_else(|| gs_json::stringify(err))
			} else if let Some(res) = item.get("result").filter(|v| !v.is_null()) {
				match res {
					Json::Str(s) => s.clone(),
					other => gs_json::stringify(other),
				}
			} else {
				String::new()
			};
			let output = (!raw.is_empty()).then(|| Json::Str(cap_utf8(&raw, OWN_TOOL_OUTPUT_MAX)));
			(output, is_error)
		}
		_ => {
			let err = item["error"]["message"].as_str().or_else(|| item["error"].as_str());
			let is_error = status_error || err.is_some();
			let raw = err
				.or_else(|| item["output"].as_str())
				.or_else(|| item["result"].as_str())
				.or_else(|| item["summary"].as_str())
				.unwrap_or("");
			let output = (!raw.is_empty()).then(|| Json::Str(cap_utf8(raw, OWN_TOOL_OUTPUT_MAX)));
			(output, is_error)
		}
	}
}

fn item(item: &Json) -> Item {
	let id = item["id"].str_or_empty().to_owned();
	match item["type"].as_str() {
		Some("agentMessage") => Item::Message { text: item["text"].str_or_empty().to_owned() },
		Some("dynamicToolCall") => Item::ToolCall { id, tool: item["tool"].str_or_empty().to_owned() },
		Some("contextCompaction") => Item::Compaction,
		// Codex writes one for each thing that happens to a helper; only its start is a step.
		Some("subAgentActivity") if item["kind"].as_str() != Some("started") => Item::Other,
		Some(kind) if OWN_ITEMS.contains(&kind) => Item::Own { id, kind: kind.to_owned(), item: item.clone() },
		_ => Item::Other,
	}
}

/// The threads of the helpers an item names: the one started, written to or stopped, and those a
/// call of Codex's older helper tools reached.
fn helper_threads(item: &Json) -> Vec<String> {
	let ids = item["receiverThreadIds"].items().iter().chain([&item["agentThreadId"]]);
	ids.filter_map(Json::as_str).filter(|id| !id.is_empty()).map(str::to_owned).collect()
}

#[derive(Debug, PartialEq)]
pub(crate) enum TurnStatus {
	Completed,
	Interrupted,
	Failed,
}

/// A notification from app-server, read once here.
#[derive(Debug, PartialEq)]
pub(crate) enum Note {
	TurnStarted { thread: String, turn: String },
	/// `item`: the id of the message the words belong to.
	TextDelta { thread: String, item: String, text: String },
	/// `helpers`: the threads of the helpers it names.
	Item { thread: String, turn: String, item: Item, done: bool, helpers: Vec<String> },
	Usage { thread: String, usage: Usage },
	Compacted { thread: String },
	/// `signed_out`: the error says Codex's sign-in was refused.
	TurnCompleted { thread: String, status: TurnStatus, error: Option<String>, signed_out: bool },
	Error { thread: String, message: String, will_retry: bool, signed_out: bool },
	/// A sign-in ended: done, cancelled or failed (the text says why).
	LoginEnded { login: String, result: Result<(), String> },
	/// A question Codex asked, by its request's id as JSON text, waits for no answer any more: it
	/// was answered, or its turn is over.
	Settled { request: String },
	/// Notifications godspeed has no use for.
	Other,
}

fn text(value: &Json) -> String {
	value.str_or_empty().to_owned()
}

pub(crate) fn note(method: &str, params: &Json) -> Note {
	let thread = text(&params["threadId"]);
	match method {
		"turn/started" => Note::TurnStarted { thread, turn: text(&params["turn"]["id"]) },
		"item/agentMessage/delta" => Note::TextDelta { thread, item: text(&params["itemId"]), text: text(&params["delta"]) },
		"item/started" | "item/completed" => Note::Item { thread, turn: text(&params["turnId"]), item: item(&params["item"]), done: method == "item/completed", helpers: helper_threads(&params["item"]) },
		"thread/tokenUsage/updated" => {
			let last = &params["tokenUsage"]["last"];
			Note::Usage {
				thread,
				usage: Usage {
					input: token_count(&last["inputTokens"]),
					cached: token_count(&last["cachedInputTokens"]),
					written: token_count(&last["cacheWriteInputTokens"]),
					output: token_count(&last["outputTokens"]),
				},
			}
		}
		"thread/compacted" => Note::Compacted { thread },
		"turn/completed" => {
			let turn = &params["turn"];
			let status = match turn["status"].as_str() {
				Some("completed") => TurnStatus::Completed,
				Some("interrupted") => TurnStatus::Interrupted,
				_ => TurnStatus::Failed,
			};
			let error = turn["error"]["message"].as_str().map(str::to_owned).or_else(|| (status == TurnStatus::Failed).then(|| format!("the turn ended as {}", turn["status"].as_str().unwrap_or("unknown"))));
			Note::TurnCompleted { thread, status, error, signed_out: signed_out(&turn["error"]) }
		}
		"error" => Note::Error { thread, message: text(&params["error"]["message"]), will_retry: params["willRetry"].truthy(), signed_out: signed_out(&params["error"]) },
		"account/login/completed" => {
			let result = if params["success"].truthy() { Ok(()) } else { Err(params["error"].as_str().unwrap_or("the sign-in did not finish").to_owned()) };
			Note::LoginEnded { login: text(&params["loginId"]), result }
		}
		"serverRequest/resolved" => Note::Settled { request: stringify(&params["requestId"]) },
		_ => Note::Other,
	}
}

/// How an approval's answer is written: each request has its own shape.
#[derive(Debug, PartialEq)]
pub(crate) enum AnswerForm {
	/// `{decision}`, for commands and file changes.
	Decision,
	/// The asked-for permissions, granted for this turn, or none.
	Permissions(Json),
	/// One answer per question id.
	Answers(Vec<String>),
	Elicitation,
}

/// A request app-server sends godspeed.
#[derive(Debug, PartialEq)]
pub(crate) enum ServerRequest {
	ToolCall { thread: String, call: ToolCall },
	Approval { thread: String, ask: Ask, form: AnswerForm },
	/// Requests godspeed does not answer (login token refresh, attestation, the old v1 approvals).
	Unknown,
}

fn reason(params: &Json) -> Option<String> {
	params["reason"].as_str().map(str::to_owned)
}

pub(crate) fn server_request(method: &str, params: &Json) -> ServerRequest {
	let thread = text(&params["threadId"]);
	let approval = |ask: Ask, form: AnswerForm| ServerRequest::Approval { thread: thread.clone(), ask, form };
	match method {
		"item/tool/call" => ServerRequest::ToolCall { thread: thread.clone(), call: ToolCall { id: text(&params["callId"]), name: text(&params["tool"]), args: params["arguments"].clone() } },
		"item/commandExecution/requestApproval" => approval(Ask::Command { command: text(&params["command"]), cwd: text(&params["cwd"]), reason: reason(params) }, AnswerForm::Decision),
		"item/fileChange/requestApproval" => approval(Ask::FileChange { reason: reason(params) }, AnswerForm::Decision),
		"item/permissions/requestApproval" => approval(Ask::Permissions { reason: reason(params), permissions: params["permissions"].clone() }, AnswerForm::Permissions(params["permissions"].clone())),
		"item/tool/requestUserInput" => {
			let ids = params["questions"].items().iter().map(|question| text(&question["id"])).collect();
			approval(Ask::Question { questions: params["questions"].clone() }, AnswerForm::Answers(ids))
		}
		"mcpServer/elicitation/request" => {
			let message = params["message"].as_str().or_else(|| params["description"].as_str()).unwrap_or_default().to_owned();
			approval(Ask::Elicitation { server: text(&params["serverName"]), message }, AnswerForm::Elicitation)
		}
		_ => ServerRequest::Unknown,
	}
}

pub(crate) fn approval_answer(form: &AnswerForm, verdict: &Verdict) -> Json {
	let allow = verdict.allow;
	match form {
		AnswerForm::Decision => json!({ "decision": if allow { "accept" } else { "decline" } }),
		AnswerForm::Permissions(asked) => json!({ "permissions": if allow { asked.clone() } else { json!({}) }, "scope": "turn" }),
		AnswerForm::Answers(ids) => {
			let answer = verdict.message.clone().unwrap_or_default();
			let answers: Obj = if allow { ids.iter().map(|id| (id.clone(), json!({ "answers": [answer] }))).collect() } else { Obj::new() };
			json!({ "answers": Json::Obj(answers) })
		}
		AnswerForm::Elicitation => json!({ "action": if allow { "accept" } else { "decline" }, "content": null, "_meta": null }),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_jobs_thread_started_or_resumed_reads_no_agents_md_from_its_folder() {
		// A job reads no AGENTS.md from the folders around it.
		let job = SessionSpec { persist: false, ..crate::test_peer::spec(None) };
		let started = thread_start(&job);
		assert_eq!((started["config"]["project_doc_max_bytes"].as_i64(), started["ephemeral"].as_bool()), (Some(0), Some(true)));
		assert_eq!(thread_resume("thr_1", &job)["config"]["project_doc_max_bytes"].as_i64(), Some(0));
	}

	#[test]
	fn own_tools_thread_enables_codex_apps_and_skills_while_isolated_disables_them() {
		let own = SessionSpec { use_own_tools: true, ..crate::test_peer::spec(None) };
		let started = thread_start(&own);
		assert_eq!(started["config"]["features.apps"], json!(true));
		assert_eq!(started["config"]["skills.include_instructions"], json!(true));
		assert!(started["config"].get("agents.enabled").is_none());
		assert!(started["config"].get("project_doc_max_bytes").is_none());
		let resumed = thread_resume("thr_1", &own);
		assert_eq!(resumed["config"]["skills.include_instructions"], json!(true));

		let isolated = SessionSpec { use_own_tools: false, ..crate::test_peer::spec(None) };
		assert_eq!(thread_start(&isolated)["config"]["skills.include_instructions"], json!(false));
		assert_eq!(thread_start(&isolated)["config"]["features.apps"], json!(false));
	}

	#[test]
	fn a_thread_with_web_search_off_starts_and_resumes_without_it() {
		for use_own_tools in [true, false] {
			let on = SessionSpec { use_own_tools, ..crate::test_peer::spec(None) };
			assert!(thread_start(&on)["config"].get("web_search").is_none(), "on, Codex uses its default");
			let off = SessionSpec { web_search: false, ..on };
			assert_eq!(thread_start(&off)["config"]["web_search"], json!("disabled"));
			assert_eq!(thread_resume("thr_1", &off)["config"]["web_search"], json!("disabled"));
		}
	}

	#[test]
	fn a_thread_gets_its_tools_in_a_namespace_that_codex_offers_directly() {
		for use_own_tools in [true, false] {
			let spec = SessionSpec { use_own_tools, ..crate::test_peer::spec(None) };
			let started = thread_start(&spec);
			let groups = started["dynamicTools"].items();
			assert_eq!(groups.len(), 1);
			let group = &groups[0];
			assert_eq!((group["type"].as_str(), group["name"].as_str()), (Some("namespace"), Some("godspeed")));
			assert!(!group["description"].str_or_empty().is_empty(), "Codex requires a description");
			assert_eq!(group["tools"].items().iter().map(|tool| (tool["type"].str_or_empty(), tool["name"].str_or_empty())).collect::<Vec<_>>(), [("function", "quiz")]);
			for params in [&started, &thread_resume("thr_1", &spec)] {
				assert_eq!(params["config"]["features.code_mode.direct_only_tool_namespaces"], json!(["godspeed"]));
			}
		}
	}

	#[test]
	fn a_thread_without_tools_sends_no_namespace() {
		let spec = SessionSpec { tools: Vec::new(), ..crate::test_peer::spec(None) };
		assert_eq!(thread_start(&spec)["dynamicTools"], json!([]), "Codex refuses an empty namespace");
	}

	#[test]
	fn a_tool_call_keeps_its_plain_name_with_and_without_the_namespace() {
		// A thread started without the namespace goes on without it.
		for namespace in [json!("godspeed"), Json::Null] {
			let params = json!({ "threadId": "thr_1", "turnId": "turn_1", "callId": "call_1", "namespace": namespace, "tool": "quiz", "arguments": {} });
			let ServerRequest::ToolCall { call, .. } = server_request("item/tool/call", &params) else { panic!("not a tool call") };
			assert_eq!(call, ToolCall { id: "call_1".into(), name: "quiz".into(), args: json!({}) });
			let completed = item(&json!({ "type": "dynamicToolCall", "id": "call_1", "namespace": namespace, "tool": "quiz", "arguments": {}, "status": "completed" }));
			assert!(matches!(completed, Item::ToolCall { id, tool } if id == "call_1" && tool == "quiz"));
		}
	}

	#[test]
	fn a_sign_in_is_read_from_its_answer_and_its_end() {
		let started = json!({ "type": "chatgpt", "loginId": "l1", "authUrl": "https://auth.openai.com/oauth/authorize?state=s" });
		assert_eq!(login_started(&started), Some(("l1".into(), "https://auth.openai.com/oauth/authorize?state=s".into())));
		assert_eq!(login_started(&json!({ "type": "apiKey" })), None);
		let ended = |params: Json| match note("account/login/completed", &params) {
			Note::LoginEnded { login, result } => (login, result),
			other => panic!("not a sign-in: {other:?}"),
		};
		assert_eq!(ended(json!({ "loginId": "l1", "success": true, "error": null })), ("l1".into(), Ok(())));
		assert_eq!(ended(json!({ "loginId": "l1", "success": false, "error": "Login server error: Login was not completed" })), ("l1".into(), Err("Login server error: Login was not completed".into())));
	}

	#[test]
	fn an_approval_is_answered_in_its_own_shape() {
		let allow = Verdict { allow: true, message: Some("x = 2".into()) };
		let deny = Verdict { allow: false, message: None };
		assert_eq!(approval_answer(&AnswerForm::Decision, &allow), json!({ "decision": "accept" }));
		assert_eq!(approval_answer(&AnswerForm::Decision, &deny), json!({ "decision": "decline" }));
		let asked = json!({ "network": { "enabled": true }, "fileSystem": null });
		assert_eq!(approval_answer(&AnswerForm::Permissions(asked.clone()), &allow), json!({ "permissions": asked, "scope": "turn" }));
		assert_eq!(approval_answer(&AnswerForm::Permissions(asked), &deny), json!({ "permissions": {}, "scope": "turn" }));
		assert_eq!(approval_answer(&AnswerForm::Answers(vec!["q1".into()]), &allow), json!({ "answers": { "q1": { "answers": ["x = 2"] } } }));
		assert_eq!(approval_answer(&AnswerForm::Answers(vec!["q1".into()]), &deny), json!({ "answers": {} }));
		assert_eq!(approval_answer(&AnswerForm::Elicitation, &deny), json!({ "action": "decline", "content": null, "_meta": null }));
	}

	#[test]
	fn the_plan_is_read_from_the_account() {
		assert_eq!(account(&json!({ "account": { "type": "chatgpt", "email": null, "planType": "plus", "workspaceName": null }, "userId": null, "requiresOpenaiAuth": true, "workspaceRouting": null })), Account::Plan(Some("plus".into())));
		assert_eq!(account(&json!({ "account": { "type": "apiKey" } })), Account::ByUse);
		assert_eq!(account(&json!({ "account": { "type": "amazonBedrock", "usesCodexManagedCredentials": false } })), Account::ByUse);
		assert_eq!(account(&json!({ "account": null, "userId": null, "requiresOpenaiAuth": true, "workspaceRouting": null })), Account::None);
	}

	#[test]
	fn the_model_list_keeps_the_shown_models_with_codexs_default_and_their_efforts() {
		let page = json!({
			"data": [
				{
					"id": "gpt-6.1-sol", "model": "gpt-6.1-sol", "displayName": "GPT-6.1-Sol", "description": "Latest workhorse model for coding and everyday work.", "hidden": false, "isDefault": true,
					"supportedReasoningEfforts": [
						{ "reasoningEffort": "low", "description": "Fast responses with lighter reasoning" },
						{ "reasoningEffort": "medium", "description": "Balances speed and reasoning depth" },
						{ "reasoningEffort": "high", "description": "Greater reasoning depth for complex problems" },
						{ "reasoningEffort": "xhigh", "description": "Extra high reasoning depth for complex problems" },
					],
					"defaultReasoningEffort": "medium",
				},
				{ "id": "gpt-6-luna", "model": "gpt-6-luna", "displayName": "GPT-6-Luna", "description": "Fast and affordable model for easier tasks.", "hidden": false, "isDefault": false },
				{ "id": "internal", "model": "internal", "displayName": "Internal", "description": "", "hidden": true, "isDefault": false },
			],
			"nextCursor": "c2",
		});
		let sol = Model { id: "gpt-6.1-sol".into(), name: "GPT-6.1-Sol".into(), default: true, efforts: vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()], default_effort: Some("medium".into()) };
		let luna = Model { id: "gpt-6-luna".into(), name: "GPT-6-Luna".into(), default: false, efforts: Vec::new(), default_effort: None };
		assert_eq!(models(&page), (vec![sol, luna], Some("c2".into())));
		assert_eq!(model_list(None), json!({ "cursor": null }));
	}

	#[test]
	fn a_refused_sign_in_is_told_from_other_errors() {
		let completed = |error: Json| match note("turn/completed", &json!({ "threadId": "t", "turn": { "id": "u", "status": "failed", "error": error } })) {
			Note::TurnCompleted { signed_out, .. } => signed_out,
			other => panic!("not a turn's end: {other:?}"),
		};
		assert!(completed(json!({ "message": "401 Unauthorized", "codexErrorInfo": "unauthorized", "additionalDetails": null })));
		assert!(completed(json!({ "message": "stream failed", "codexErrorInfo": { "responseStreamConnectionFailed": { "httpStatusCode": 401 } } })));
		assert!(!completed(json!({ "message": "busy", "codexErrorInfo": "serverOverloaded" })));
		assert!(!completed(json!({ "message": "stream failed", "codexErrorInfo": { "responseStreamConnectionFailed": { "httpStatusCode": 502 } } })));
		assert!(!completed(Json::Null));
		let error = note("error", &json!({ "threadId": "t", "turnId": "u", "willRetry": false, "error": { "message": "401", "codexErrorInfo": "unauthorized" } }));
		assert!(matches!(error, Note::Error { signed_out: true, .. }));
	}

	#[test]
	fn token_usage_note_reads_cache_write_input_tokens() {
		let parsed = note(
			"thread/tokenUsage/updated",
			&json!({
				"threadId": "thr_1",
				"tokenUsage": { "last": { "inputTokens": 40_000, "cachedInputTokens": 25_000, "cacheWriteInputTokens": 14_500, "outputTokens": 120 } }
			}),
		);
		assert_eq!(parsed, Note::Usage { thread: "thr_1".into(), usage: Usage { input: 40_000, cached: 25_000, written: 14_500, output: 120 } });
	}

	#[test]
	fn context_compaction_item_and_deprecated_thread_compacted_both_parse() {
		let started = note("item/started", &json!({ "threadId": "t", "turnId": "u", "item": { "type": "contextCompaction", "id": "cmp_1" } }));
		assert_eq!(started, Note::Item { thread: "t".into(), turn: "u".into(), item: Item::Compaction, done: false, helpers: Vec::new() });
		let completed = note("item/completed", &json!({ "threadId": "t", "turnId": "u", "item": { "type": "contextCompaction", "id": "cmp_1" } }));
		assert_eq!(completed, Note::Item { thread: "t".into(), turn: "u".into(), item: Item::Compaction, done: true, helpers: Vec::new() });
		assert_eq!(note("thread/compacted", &json!({ "threadId": "t" })), Note::Compacted { thread: "t".into() });
	}

	#[test]
	fn an_item_names_the_helpers_it_reaches_and_only_a_helpers_start_is_a_step() {
		let read = |item: Json| match note("item/started", &json!({ "threadId": "t", "turnId": "u", "item": item })) {
			Note::Item { item, helpers, .. } => (matches!(item, Item::Own { .. }), helpers),
			other => panic!("not an item: {other:?}"),
		};
		let activity = |kind: &str| json!({ "type": "subAgentActivity", "id": "a", "kind": kind, "agentThreadId": "h1", "agentPath": "/root/h1" });
		assert_eq!(read(activity("started")), (true, vec!["h1".to_owned()]));
		assert_eq!(read(activity("interacted")), (false, vec!["h1".to_owned()]));
		assert_eq!(read(json!({ "type": "collabAgentToolCall", "id": "c", "tool": "wait", "receiverThreadIds": ["h1", "h2"] })), (true, vec!["h1".to_owned(), "h2".to_owned()]));
		assert_eq!(read(json!({ "type": "webSearch", "id": "w", "query": "pi" })), (true, Vec::new()));
	}

	#[test]
	fn own_tool_result_extracts_codex_command_file_and_mcp_outputs() {
		let (out, err) = own_tool_result("commandExecution", &json!({ "status": "completed", "exitCode": 0, "aggregatedOutput": "ok\n" }));
		assert_eq!((out, err), (Some(json!({ "output": "ok\n", "exitCode": 0 })), false));

		let (out, err) = own_tool_result("commandExecution", &json!({ "status": "completed", "exitCode": 2, "aggregatedOutput": "bad flag" }));
		assert_eq!((out, err), (Some(json!({ "output": "bad flag", "exitCode": 2 })), true));

		let (out, err) = own_tool_result("commandExecution", &json!({ "status": "declined", "exitCode": null, "aggregatedOutput": null }));
		assert_eq!((out, err), (Some(json!(TOOL_REFUSED)), true));
		let (out, err) = own_tool_result("commandExecution", &json!({ "status": "declined", "exitCode": -1, "aggregatedOutput": "exec command rejected by user" }));
		assert_eq!((out, err), (Some(json!(TOOL_REFUSED)), true));
		let (out, err) = own_tool_result("commandExecution", &json!({ "status": "declined", "exitCode": -1, "aggregatedOutput": "setting up the sandbox failed" }));
		assert_eq!((out, err), (Some(json!({ "output": "setting up the sandbox failed", "exitCode": -1 })), true));

		let (out, err) = own_tool_result("fileChange", &json!({ "status": "completed", "changes": [{ "path": "notes.md", "kind": "update" }] }));
		assert_eq!((out, err), (Some(json!({ "changes": [{ "path": "notes.md", "kind": "update" }] })), false));

		let (out, err) = own_tool_result("mcpToolCall", &json!({ "status": "failed", "error": { "message": "timeout" } }));
		assert_eq!((out, err), (Some(Json::Str("timeout".into())), true));
	}
}
