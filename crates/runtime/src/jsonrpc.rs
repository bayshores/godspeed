//! JSON-RPC over lines: `codex app-server` omits `"jsonrpc"`, while `agy acp` speaks standard
//! JSON-RPC 2.0 (`"jsonrpc": "2.0"`). Handles ids for our requests and the answers waiting on
//! them, and the requests and notifications the agent sends.

use std::collections::VecDeque;

use gs_json::{Json, Obj, json, stringify};
use parking_lot::Mutex;
use tokio::sync::mpsc;

use crate::pending::{Ask, Pending};

/// Shared handshake method name for JSON-RPC agents (`codex app-server` and `agy acp`).
pub(crate) const INITIALIZE: &str = "initialize";

/// Bounded ring of cancelled open-session RPC ids so late replies can still be closed cleanly.
#[derive(Default)]
pub(crate) struct CancelledOpens(Mutex<VecDeque<u64>>);

const CANCELLED_OPENS_MAX: usize = 64;

impl CancelledOpens {
	pub(crate) fn note(&self, id: u64) {
		let mut cancelled = self.0.lock();
		if cancelled.len() >= CANCELLED_OPENS_MAX {
			cancelled.pop_front();
		}
		cancelled.push_back(id);
	}

	pub(crate) fn take(&self, id: u64) -> bool {
		let mut cancelled = self.0.lock();
		if let Some(at) = cancelled.iter().position(|seen| *seen == id) {
			cancelled.remove(at);
			true
		} else {
			false
		}
	}

	pub(crate) fn clear(&self) {
		self.0.lock().clear();
	}
}

/// What the agent sent that is not an answer to us.
#[derive(Debug, PartialEq)]
pub(crate) enum Incoming {
	Request { id: Json, method: String, params: Json },
	Notification { method: String, params: Json },
}

/// Waiter for one in-flight JSON-RPC request; dropping it cancels the pending entry.
pub(crate) type RpcAsk = Ask<u64, Result<Json, String>>;

/// Result of routing one incoming JSON-RPC line.
pub(crate) enum Taken {
	Incoming(Incoming),
	/// An answer whose request id was not waiting (for example, cancelled before reply).
	Unmatched { id: u64, result: Result<Json, String> },
	Handled,
}

/// Method not found: a request this side does not handle.
pub(crate) const UNKNOWN_METHOD: i64 = -32601;

/// Why every request fails once the connection has ended.
const CLOSED: &str = "the agent's connection closed";

pub(crate) struct Rpc {
	out: mpsc::UnboundedSender<String>,
	/// The agent's result or error, by request id.
	pending: Pending<u64, Result<Json, String>>,
	/// True for JSON-RPC 2.0 peers (`agy acp`) that require `"jsonrpc": "2.0"` on every frame.
	v2: bool,
}

impl Rpc {
	/// `out` takes each line to write, without a `"jsonrpc"` field (`codex app-server`).
	pub fn new(out: mpsc::UnboundedSender<String>) -> Rpc {
		Rpc { out, pending: Pending::new(), v2: false }
	}

	/// `out` takes each JSON-RPC 2.0 line to write (`agy acp`).
	pub fn new_v2(out: mpsc::UnboundedSender<String>) -> Rpc {
		Rpc { out, pending: Pending::new(), v2: true }
	}

	/// Sends a request and returns its id and a waiter that drops its pending entry if cancelled.
	pub fn send_request(&self, method: &str, params: Json) -> Result<(u64, RpcAsk), String> {
		let id = self.pending.next_id();
		let answer = self.pending.ask(id).map_err(|why| format!("{method}: {why}"))?;
		let mut obj = Obj::new();
		if self.v2 {
			obj.insert("jsonrpc", "2.0");
		}
		obj.insert("id", id);
		obj.insert("method", method);
		obj.insert("params", params);
		self.write(&Json::Obj(obj));
		Ok((id, answer))
	}

	/// Sends a request and waits for its result, or the error the agent answered.
	pub async fn request(&self, method: &str, params: Json) -> Result<Json, String> {
		let (_, mut answer) = self.send_request(method, params)?;
		finish_request(method, &mut answer).await
	}

	pub fn notify(&self, method: &str) {
		let mut obj = Obj::new();
		if self.v2 {
			obj.insert("jsonrpc", "2.0");
		}
		obj.insert("method", method);
		self.write(&Json::Obj(obj));
	}

	pub fn notify_with_params(&self, method: &str, params: Json) {
		let mut obj = Obj::new();
		if self.v2 {
			obj.insert("jsonrpc", "2.0");
		}
		obj.insert("method", method);
		obj.insert("params", params);
		self.write(&Json::Obj(obj));
	}

	pub fn respond(&self, id: Json, result: Json) {
		let mut obj = Obj::new();
		if self.v2 {
			obj.insert("jsonrpc", "2.0");
		}
		obj.insert("id", id);
		obj.insert("result", result);
		self.write(&Json::Obj(obj));
	}

	pub fn respond_error(&self, id: Json, code: i64, message: &str) {
		let mut obj = Obj::new();
		if self.v2 {
			obj.insert("jsonrpc", "2.0");
		}
		obj.insert("id", id);
		obj.insert("error", json!({ "code": code, "message": message }));
		self.write(&Json::Obj(obj));
	}

	/// Reads one line from the agent: an answer settles its request and gives `Handled` or
	/// `Unmatched` if nobody was waiting for that numeric id.
	pub fn take_line(&self, line: &str) -> Taken {
		let mut message = match gs_json::parse(line) {
			Ok(message) => message,
			Err(err) => {
				eprintln!("[jsonrpc] a line that is not JSON ({err}): {}", line.chars().take(200).collect::<String>());
				return Taken::Handled;
			}
		};
		let method = message["method"].as_str().map(str::to_owned);
		let id = message.get("id").cloned();
		// Moved out, not copied: a notification's can be long, such as a command's whole output.
		let params = message.get_mut("params").map(std::mem::take).unwrap_or_default();
		match (method, id) {
			(Some(method), Some(id)) => Taken::Incoming(Incoming::Request { id, method, params }),
			(Some(method), None) => Taken::Incoming(Incoming::Notification { method, params }),
			(None, Some(id)) => {
				let result = if message["error"].is_null() { Ok(message.get_mut("result").map(std::mem::take).unwrap_or_default()) } else { Err(error_text(&message["error"])) };
				let request = id.as_i64().and_then(|id| u64::try_from(id).ok());
				match request {
					Some(request) => match self.pending.take_waiter(&request) {
						Some(tx) => match tx.send(Ok(result)) {
							Ok(()) => Taken::Handled,
							Err(Ok(result)) => Taken::Unmatched { id: request, result },
							Err(Err(_)) => Taken::Handled,
						},
						None => Taken::Unmatched { id: request, result },
					},
					None => {
						eprintln!("[jsonrpc] an answer to no request: {}", stringify(&id));
						Taken::Handled
					}
				}
			}
			(None, None) => {
				eprintln!("[jsonrpc] a message with neither method nor id: {}", line.chars().take(200).collect::<String>());
				Taken::Handled
			}
		}
	}

	/// Reads one line from the agent: an answer settles its request and gives None.
	#[cfg(test)]
	pub fn take(&self, line: &str) -> Option<Incoming> {
		match self.take_line(line) {
			Taken::Incoming(incoming) => Some(incoming),
			Taken::Unmatched { id, .. } => {
				eprintln!("[jsonrpc] an answer to no request: {id}");
				None
			}
			Taken::Handled => None,
		}
	}

	/// The connection ended: every request still waiting fails, and later ones fail at once.
	pub fn close(&self) {
		self.pending.close(CLOSED);
	}

	#[cfg(test)]
	pub fn pending_len(&self) -> usize {
		self.pending.len()
	}

	fn write(&self, message: &Json) {
		// The writer is gone only once the connection has ended, which the reader reports.
		let _ = self.out.send(stringify(message));
	}
}

/// Awaits an in-flight RPC waiter, formatting connection errors with `method`.
pub(crate) async fn finish_request(method: &str, answer: &mut RpcAsk) -> Result<Json, String> {
	let answered = answer.await.unwrap_or_else(|_| Err(CLOSED.to_owned()));
	answered.unwrap_or_else(|why| Err(format!("{method}: {why}")))
}

fn error_text(error: &Json) -> String {
	let message = error["message"].as_str().map_or_else(|| stringify(error), str::to_owned);
	match error["code"].as_i64() {
		Some(code) => format!("{message} ({code})"),
		None => message,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn rpc() -> (std::sync::Arc<Rpc>, mpsc::UnboundedReceiver<String>) {
		let (tx, rx) = mpsc::unbounded_channel();
		(std::sync::Arc::new(Rpc::new(tx)), rx)
	}

	#[tokio::test]
	async fn a_request_gets_its_own_answer_by_id() {
		let (rpc, mut out) = rpc();
		let first = tokio::join!(rpc.request("a", json!({})), async {
			let sent = gs_json::parse(&out.recv().await.unwrap()).unwrap();
			assert_eq!(sent, json!({ "id": 1, "method": "a", "params": {} }));
			assert_eq!(rpc.take(r#"{"id":7,"result":"stray"}"#), None);
			assert_eq!(rpc.take(r#"{"id":1,"result":{"ok":true}}"#), None);
		});
		assert_eq!(first.0, Ok(json!({ "ok": true })));
		let second = tokio::join!(rpc.request("b", Json::Null), async {
			out.recv().await.unwrap();
			rpc.take(r#"{"id":2,"error":{"code":-32600,"message":"bad"}}"#);
		});
		assert_eq!(second.0, Err("bad (-32600)".to_owned()));
	}

	#[test]
	fn requests_and_notifications_from_the_agent_are_told_apart() {
		let (rpc, _out) = rpc();
		assert_eq!(rpc.take(r#"{"id":"x","method":"item/tool/call","params":{"tool":"quiz"}}"#), Some(Incoming::Request { id: json!("x"), method: "item/tool/call".into(), params: json!({ "tool": "quiz" }) }));
		assert_eq!(rpc.take(r#"{"method":"turn/started","params":{}}"#), Some(Incoming::Notification { method: "turn/started".into(), params: json!({}) }));
		assert_eq!(rpc.take("not json"), None);
	}

	#[tokio::test]
	async fn a_closed_connection_fails_waiting_and_later_requests() {
		let (rpc, mut out) = rpc();
		let waiting = tokio::join!(rpc.request("a", Json::Null), async {
			out.recv().await.unwrap();
			rpc.close();
		});
		assert_eq!(waiting.0, Err("a: the agent's connection closed".to_owned()));
		assert_eq!(rpc.request("b", Json::Null).await, Err("b: the agent's connection closed".to_owned()));
	}

	#[test]
	fn answers_and_notes_are_written_as_lines() {
		let (rpc, mut out) = rpc();
		rpc.respond(json!(3), json!({ "decision": "accept" }));
		rpc.respond_error(json!("r"), UNKNOWN_METHOD, "not handled");
		rpc.notify("initialized");
		assert_eq!(out.try_recv().unwrap(), r#"{"id":3,"result":{"decision":"accept"}}"#);
		assert_eq!(out.try_recv().unwrap(), r#"{"id":"r","error":{"code":-32601,"message":"not handled"}}"#);
		assert_eq!(out.try_recv().unwrap(), r#"{"method":"initialized"}"#);

		let (tx2, mut out2) = mpsc::unbounded_channel();
		let v2 = Rpc::new_v2(tx2);
		v2.notify_with_params("session/cancel", json!({ "sessionId": "s1" }));
		v2.respond(json!("req-1"), json!({ "ok": true }));
		assert_eq!(out2.try_recv().unwrap(), r#"{"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"s1"}}"#);
		assert_eq!(out2.try_recv().unwrap(), r#"{"jsonrpc":"2.0","id":"req-1","result":{"ok":true}}"#);
	}

	#[tokio::test]
	async fn cancelling_a_request_removes_its_pending_waiter() {
		let (rpc, mut out) = rpc();
		let mut req = Box::pin(rpc.request("slow", json!({})));
		tokio::select! {
			biased;
			_ = &mut req => panic!("request should still be pending"),
			sent = out.recv() => {
				assert!(sent.is_some());
			}
		}
		assert_eq!(rpc.pending_len(), 1);
		drop(req);
		assert_eq!(rpc.pending_len(), 0);
	}
}
