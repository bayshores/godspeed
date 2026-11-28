//! The app's side of MCP Apps (JSON-RPC 2.0) with a plugin's page, as the lesson's frame speaks
//! it: the handshake, then `get_context`. The frame's other host tools (storage, the agent, the
//! space, links) are not here yet and are refused by name.

use gs_json::{Json, json};

const PROTOCOL_VERSION: &str = "2026-01-26";
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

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
	initialized: bool,
	pub(crate) handshake: Handshake,
	/// What the page logged with `notifications/message`, in order.
	pub(crate) logged: Vec<Json>,
}

impl PluginTalk {
	pub(crate) fn new(values: Json, context: Json) -> Self {
		Self { values, context, initialized: false, handshake: Handshake::Waiting, logged: Vec::new() }
	}

	/// The reply to a request, or None for a notice and for anything that is not JSON-RPC.
	pub(crate) fn answer(&mut self, message: &Json) -> Option<Json> {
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
			"notifications/message" => self.logged.push(params.clone()),
			_ => {}
		}
	}

	fn respond(&mut self, method: &str, params: &Json) -> Result<Json, (i64, String)> {
		match method {
			"ping" => Ok(json!({})),
			"ui/initialize" => {
				self.initialized = true;
				Ok(json!({
					"protocolVersion": PROTOCOL_VERSION,
					"hostInfo": { "name": "godspeed", "version": env!("CARGO_PKG_VERSION") },
					"hostCapabilities": {},
					"hostContext": { "theme": "dark", "displayMode": "inline", "availableDisplayModes": ["inline"], "platform": "desktop", "settings": self.values },
				}))
			}
			_ if !self.initialized => Err((INVALID_REQUEST, "Send ui/initialize first.".to_owned())),
			"tools/call" => match params["name"].as_str() {
				Some("get_context") => Ok(json!({ "content": [{ "type": "text", "text": gs_json::stringify(&self.context) }], "structuredContent": self.context })),
				name => Err((INVALID_PARAMS, format!("godspeed has no tool {} in this window yet.", name.unwrap_or_default()))),
			},
			_ => Err((METHOD_NOT_FOUND, format!("godspeed doesn't handle {method}."))),
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn request(id: i64, method: &str, params: Json) -> Json {
		json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
	}

	#[test]
	fn a_tool_call_before_the_handshake_is_refused_and_after_it_answered() {
		let mut talk = PluginTalk::new(json!({ "loud": false }), json!({ "topic": "Bayes" }));
		let early = talk.answer(&request(1, "tools/call", json!({ "name": "get_context" }))).unwrap();
		assert_eq!(early["error"]["code"].as_f64(), Some(-32600.));
		let init = talk.answer(&request(2, "ui/initialize", json!({}))).unwrap();
		assert_eq!(init["result"]["hostContext"]["settings"]["loud"], json!(false));
		assert_eq!(talk.answer(&json!({ "jsonrpc": "2.0", "method": "ui/notifications/initialized" })), None);
		assert_eq!(talk.handshake, Handshake::Ready);
		let context = talk.answer(&request(3, "tools/call", json!({ "name": "get_context" }))).unwrap();
		assert_eq!(context["result"]["structuredContent"]["topic"].as_str(), Some("Bayes"));
	}

	#[test]
	fn other_tools_and_methods_and_foreign_messages_are_refused() {
		let mut talk = PluginTalk::new(json!({}), json!({}));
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
}
