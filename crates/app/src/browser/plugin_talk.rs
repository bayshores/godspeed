//! The app's side of MCP Apps (JSON-RPC 2.0) with a plugin's page: the handshake, `get_context`,
//! `storage_get`, `storage_set`, `read_space`, `ask_agent`, and `ui/open-link`.

use gs_json::{Json, json};

const PROTOCOL_VERSION: &str = "2026-01-26";
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const HOST_REFUSED: i64 = -32000;
/// Maximum `notifications/message` log entries kept per plugin session.
const MAX_LOGGED: usize = 256;

/// A host-backed MCP tool or link call that `PluginSession` runs against `gs_services` or GPUI.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HostCall {
	StorageGet { id: Json, key: String },
	StorageSet { id: Json, key: String, value: Json },
	ReadSpace { id: Json, space_id: String },
	AskAgent { id: Json, prompt: String, schema: Json, progress_token: Option<Json> },
	OpenLink { id: Json, url: String },
}

/// JSON-RPC success reply wrapping an MCP tool result `{ content, structuredContent }`.
pub(crate) fn tool_ok_reply(id: &Json, value: Json) -> Json {
	json!({
		"jsonrpc": "2.0",
		"id": id,
		"result": { "content": [{ "type": "text", "text": gs_json::stringify(&value) }], "structuredContent": value },
	})
}

/// JSON-RPC tool error reply (`isError: true`).
pub(crate) fn tool_err_reply(id: &Json, message: &str) -> Json {
	json!({
		"jsonrpc": "2.0",
		"id": id,
		"result": { "content": [{ "type": "text", "text": message }], "isError": true },
	})
}

/// JSON-RPC protocol error reply.
pub(crate) fn rpc_err_reply(id: &Json, code: i64, message: &str) -> Json {
	json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// JSON-RPC empty success reply (for `ui/open-link`).
pub(crate) fn rpc_ok_empty(id: &Json) -> Json {
	json!({ "jsonrpc": "2.0", "id": id, "result": {} })
}

/// Where the handshake stands.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Handshake {
	Waiting,
	Ready,
	Failed(String),
}

/// One page's side of the talk.
pub(crate) struct PluginTalk {
	/// The plugin's own setting values, by key, handed over at the handshake.
	values: Json,
	/// What `get_context` gives.
	context: Json,
	/// Active app look theme (`"dark"` or `"light"`), handed over in `hostContext.theme`.
	theme: &'static str,
	/// The app's colors, fonts and corners (`plugin_look::styles`), handed over in `hostContext.styles`.
	styles: Json,
	/// Serialized `context` last sent to the plugin at initialize or host-context-changed.
	sent_context: Option<String>,
	initialized: bool,
	pub(crate) handshake: Handshake,
	/// What the page logged with `notifications/message`, in order.
	pub(crate) logged: Vec<Json>,
}

impl PluginTalk {
	pub(crate) fn new(values: Json, context: Json, theme: &'static str, styles: Json) -> Self {
		Self { values, context, theme, styles, sent_context: None, initialized: false, handshake: Handshake::Waiting, logged: Vec::new() }
	}

	/// Updates `get_context` data and returns a `ui/notifications/host-context-changed` notice
	/// when the handshake is ready and the serialized context actually changed.
	pub(crate) fn set_context(&mut self, context: Json) -> Option<Json> {
		let next = gs_json::stringify(&context);
		self.context = context;
		if self.handshake != Handshake::Ready || self.sent_context.as_deref() == Some(next.as_str()) {
			return None;
		}
		self.sent_context = Some(next);
		Some(json!({ "jsonrpc": "2.0", "method": "ui/notifications/host-context-changed", "params": {} }))
	}

	/// Checks whether `message` is a host-backed tool call (`storage_get`, `storage_set`,
	/// `read_space`, `ask_agent`) or `ui/open-link` when initialized, returning `Ok(Some(call))` to
	/// run asynchronously or `Err(reply)` when parameters or manifest permissions fail immediately.
	pub(crate) fn take_host_call(&self, message: &Json, uses: &[String]) -> Result<Option<HostCall>, Json> {
		if matches!(self.handshake, Handshake::Failed(_)) || !self.initialized || message["jsonrpc"].as_str() != Some("2.0") {
			return Ok(None);
		}
		let Some(id) = message.get("id").cloned() else { return Ok(None) };
		let method = message["method"].str_or_empty();
		let params = &message["params"];
		if method == "ui/open-link" {
			let Some(url) = params["url"].as_str() else {
				return Err(rpc_err_reply(&id, INVALID_PARAMS, "url must be text."));
			};
			if !is_allowed_link(url) {
				return Err(rpc_err_reply(&id, INVALID_PARAMS, "godspeed opens http and https links only."));
			}
			return Ok(Some(HostCall::OpenLink { id, url: url.to_owned() }));
		}
		if method != "tools/call" {
			return Ok(None);
		}
		if let Some(raw_args) = params.get("arguments")
			&& !raw_args.is_null()
			&& raw_args.as_obj().is_none()
		{
			return Err(rpc_err_reply(&id, INVALID_PARAMS, "arguments must be an object."));
		}
		let args = &params["arguments"];
		match params["name"].as_str() {
			Some("storage_get") => {
				let Some(key) = args["key"].as_str() else {
					return Err(rpc_err_reply(&id, INVALID_PARAMS, "key must be text."));
				};
				Ok(Some(HostCall::StorageGet { id, key: key.to_owned() }))
			}
			Some("storage_set") => {
				let Some(key) = args["key"].as_str() else {
					return Err(rpc_err_reply(&id, INVALID_PARAMS, "key must be text."));
				};
				let Some(value) = args.get("value").cloned() else {
					return Err(rpc_err_reply(&id, INVALID_PARAMS, "Send { key, value }."));
				};
				Ok(Some(HostCall::StorageSet { id, key: key.to_owned(), value }))
			}
			Some("read_space") => {
				if !uses.iter().any(|u| u == "space") {
					return Err(rpc_err_reply(&id, INVALID_PARAMS, "read_space needs \"space\" in the manifest's uses."));
				}
				let Some(space_id) = self.context["space"]["id"].as_str().filter(|s| !s.is_empty()) else {
					return Err(tool_err_reply(&id, "No space is open."));
				};
				Ok(Some(HostCall::ReadSpace { id, space_id: space_id.to_owned() }))
			}
			Some("ask_agent") => {
				if !uses.iter().any(|u| u == "agent") {
					return Err(rpc_err_reply(&id, INVALID_PARAMS, "ask_agent needs \"agent\" in the manifest's uses."));
				}
				let Some(prompt) = args["prompt"].as_str() else {
					return Err(rpc_err_reply(&id, INVALID_PARAMS, "prompt must be text."));
				};
				let schema = args.get("schema").cloned().unwrap_or_else(|| json!({}));
				let progress_token = params.get("_meta").and_then(|m| m.get("progressToken")).filter(|t| t.as_str().is_some() || t.as_f64().is_some_and(f64::is_finite)).cloned();
				Ok(Some(HostCall::AskAgent { id, prompt: prompt.to_owned(), schema, progress_token }))
			}
			_ => Ok(None),
		}
	}

	pub(crate) fn host_refused(id: &Json, message: &str) -> Json {
		rpc_err_reply(id, HOST_REFUSED, message)
	}

	/// Whether `message` begins the handshake of a page that has already finished one, as a page that
	/// loaded again does.
	pub(crate) fn greets_again(&self, message: &Json) -> bool {
		self.handshake == Handshake::Ready && message["method"].as_str() == Some("ui/initialize")
	}

	/// The reply to a request, or None for a notice and for anything that is not JSON-RPC.
	pub(crate) fn answer(&mut self, message: &Json) -> Option<Json> {
		if matches!(self.handshake, Handshake::Failed(_)) {
			return None;
		}
		let method = message["method"].as_str().filter(|_| message["jsonrpc"].as_str() == Some("2.0"))?;
		let params = &message["params"];
		let Some(id) = message.get("id") else {
			self.notice(method, params);
			return None;
		};
		Some(match self.respond(method, params) {
			Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
			Err((code, why)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": why } }),
		})
	}

	fn notice(&mut self, method: &str, params: &Json) {
		match method {
			"ui/notifications/initialized" if self.initialized => self.handshake = Handshake::Ready,
			"notifications/message" if self.logged.len() < MAX_LOGGED => self.logged.push(params.clone()),
			_ => {}
		}
	}

	fn respond(&mut self, method: &str, params: &Json) -> Result<Json, (i64, String)> {
		match method {
			"ping" => Ok(json!({})),
			"ui/initialize" => {
				self.initialized = true;
				self.sent_context = Some(gs_json::stringify(&self.context));
				Ok(json!({
					"protocolVersion": PROTOCOL_VERSION,
					"hostInfo": { "name": "godspeed", "version": gs_base::config::VERSION },
					"hostCapabilities": { "openLinks": {}, "serverTools": {} },
					"hostContext": { "theme": self.theme, "styles": self.styles, "displayMode": "inline", "availableDisplayModes": ["inline"], "platform": "desktop", "settings": self.values },
				}))
			}
			_ if !self.initialized => Err((INVALID_REQUEST, "Send ui/initialize first.".to_owned())),
			"tools/call" => match params["name"].as_str() {
				Some("get_context") => Ok(json!({ "content": [{ "type": "text", "text": gs_json::stringify(&self.context) }], "structuredContent": self.context })),
				name => Err((INVALID_PARAMS, format!("godspeed has no tool {}.", name.unwrap_or_default()))),
			},
			_ => Err((METHOD_NOT_FOUND, format!("godspeed doesn't handle {method}."))),
		}
	}
}

fn is_allowed_link(url: &str) -> bool {
	reqwest::Url::parse(url).is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https") && parsed.has_host())
}

#[cfg(test)]
mod tests {
	use super::*;

	fn request(id: i64, method: &str, params: Json) -> Json {
		json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
	}

	#[test]
	fn a_tool_call_before_the_handshake_is_refused_and_after_it_answered() {
		let mut talk = PluginTalk::new(json!({ "loud": false }), json!({ "topic": "Bayes" }), "dark", json!({ "variables": { "--font-sans": "Geist" } }));
		let early = talk.answer(&request(1, "tools/call", json!({ "name": "get_context" }))).unwrap();
		assert_eq!(early["error"]["code"].as_f64(), Some(-32600.));
		let init = talk.answer(&request(2, "ui/initialize", json!({}))).unwrap();
		assert_eq!(init["result"]["hostContext"]["theme"].as_str(), Some("dark"));
		assert_eq!(init["result"]["hostContext"]["settings"]["loud"], json!(false));
		assert_eq!(init["result"]["hostContext"]["styles"]["variables"]["--font-sans"].as_str(), Some("Geist"));
		assert_eq!(talk.answer(&json!({ "jsonrpc": "2.0", "method": "ui/notifications/initialized" })), None);
		assert_eq!(talk.handshake, Handshake::Ready);
		let context = talk.answer(&request(3, "tools/call", json!({ "name": "get_context" }))).unwrap();
		assert_eq!(context["result"]["structuredContent"]["topic"].as_str(), Some("Bayes"));
	}

	#[test]
	fn initialize_reports_light_theme_when_app_is_in_light_mode() {
		let mut talk = PluginTalk::new(json!({}), json!({}), "light", json!({}));
		let init = talk.answer(&request(1, "ui/initialize", json!({}))).unwrap();
		assert_eq!(init["result"]["hostContext"]["theme"].as_str(), Some("light"));
	}

	#[test]
	fn only_a_page_that_finished_its_handshake_greets_again() {
		let mut talk = PluginTalk::new(json!({}), json!({}), "dark", json!({}));
		let greeting = request(1, "ui/initialize", json!({}));
		assert!(!talk.greets_again(&greeting), "a first greeting was taken for a second load");
		talk.answer(&greeting);
		talk.answer(&json!({ "jsonrpc": "2.0", "method": "ui/notifications/initialized" }));
		assert!(talk.greets_again(&greeting), "a page that loaded again keeps the calls of its last load");
		assert!(!talk.greets_again(&request(2, "tools/call", json!({ "name": "get_context" }))));
	}

	#[test]
	fn other_tools_and_methods_and_foreign_messages_are_refused() {
		let mut talk = PluginTalk::new(json!({}), json!({}), "dark", json!({}));
		talk.answer(&request(1, "ui/initialize", json!({})));
		let storage = talk.answer(&request(2, "tools/call", json!({ "name": "storage_get" }))).unwrap();
		assert_eq!(storage["error"]["code"].as_f64(), Some(-32602.));
		let unknown = talk.answer(&request(3, "set_zoom", json!({}))).unwrap();
		assert_eq!(unknown["error"]["code"].as_f64(), Some(-32601.));
		// What the probe sends the way Tauri's bridge takes it is not JSON-RPC, and gets no answer.
		assert_eq!(talk.answer(&json!({ "cmd": "set_zoom", "payload": { "factor": 1.7 } })), None);
		talk.answer(&json!({ "jsonrpc": "2.0", "method": "notifications/message", "params": { "logger": "probe" } }));
		assert_eq!(talk.logged.len(), 1);
	}

	#[test]
	fn context_refresh_and_host_call_permissions_enforce_manifest_uses() {
		let mut talk = PluginTalk::new(json!({}), json!({ "space": { "id": "spc_1", "name": "Prob" }, "topic": "Bayes" }), "dark", json!({}));
		talk.answer(&request(1, "ui/initialize", json!({})));
		talk.answer(&json!({ "jsonrpc": "2.0", "method": "ui/notifications/initialized" }));
		assert_eq!(talk.set_context(json!({ "space": { "id": "spc_1", "name": "Prob" }, "topic": "Bayes" })), None);
		let notice = talk.set_context(json!({ "space": { "id": "spc_1", "name": "Prob" }, "topic": "Base rates" }));
		assert_eq!(notice.as_ref().and_then(|n| n["method"].as_str()), Some("ui/notifications/host-context-changed"));

		let read_space_req = request(2, "tools/call", json!({ "name": "read_space", "arguments": {} }));
		assert!(talk.take_host_call(&read_space_req, &[]).is_err(), "read_space must require uses: [\"space\"]");
		assert_eq!(
			talk.take_host_call(&read_space_req, &["space".to_owned()]),
			Ok(Some(HostCall::ReadSpace { id: json!(2), space_id: "spc_1".to_owned() }))
		);

		let bad_link = request(3, "ui/open-link", json!({ "url": "javascript:alert(1)" }));
		assert!(talk.take_host_call(&bad_link, &[]).is_err(), "non-http(s) links must be refused");
		let malformed = request(31, "ui/open-link", json!({ "url": "https://" }));
		assert!(talk.take_host_call(&malformed, &[]).is_err(), "hostless URL must be refused");
		let good_link = request(4, "ui/open-link", json!({ "url": "https://example.com" }));
		assert_eq!(
			talk.take_host_call(&good_link, &[]),
			Ok(Some(HostCall::OpenLink { id: json!(4), url: "https://example.com".to_owned() }))
		);

		// Once failed (e.g. after navigation), both host calls and ordinary requests are stopped.
		talk.handshake = Handshake::Failed("left page".to_owned());
		assert_eq!(talk.take_host_call(&read_space_req, &["space".to_owned()]), Ok(None));
		assert_eq!(talk.answer(&request(5, "tools/call", json!({ "name": "get_context" }))), None);
	}

	#[test]
	fn logged_messages_are_capped_at_max_logged() {
		let mut talk = PluginTalk::new(json!({}), json!({}), "dark", json!({}));
		for i in 0..300 {
			talk.answer(&json!({ "jsonrpc": "2.0", "method": "notifications/message", "params": { "seq": i } }));
		}
		assert_eq!(talk.logged.len(), MAX_LOGGED);
	}
}
