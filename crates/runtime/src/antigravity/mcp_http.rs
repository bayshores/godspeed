//! Per-session loopback Streamable HTTP MCP server for `agy acp`.
//!
//! Binds `127.0.0.1:0` with a per-session 256-bit Bearer token so only the session's `agy acp`
//! subprocess can invoke godspeed's teaching tools. Dropping `McpHttpServer` cancels the listener
//! and every open connection cleanly so no ports or tasks leak.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use gs_base::config::VERSION;
use gs_base::{ids, tasks};
use gs_json::{Json, json, stringify};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

use crate::claude::protocol::TOOL_SERVER;
use crate::event::{Part, ToolCall, ToolReply};
use crate::session::ToolSpec;

const LABEL: &str = "antigravity mcp http";
const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
const DEFAULT_PROTOCOL_VERSION: &str = "2025-03-26";

pub(crate) type ToolCallFuture = Pin<Box<dyn Future<Output = ToolReply> + Send>>;
pub(crate) type ToolCallHandler = Arc<dyn Fn(ToolCall) -> ToolCallFuture + Send + Sync>;

struct ServerState {
	token: String,
	tools: Vec<Json>,
	on_call: ToolCallHandler,
}

/// Running loopback MCP server owned by one `AgySession`.
pub(crate) struct McpHttpServer {
	url: String,
	token: String,
	shutdown: watch::Sender<bool>,
}

impl McpHttpServer {
	pub(crate) async fn start(tools: Vec<ToolSpec>, on_call: ToolCallHandler) -> Result<McpHttpServer, String> {
		let listener = TcpListener::bind(("127.0.0.1", 0))
			.await
			.map_err(|err| format!("cannot bind Antigravity MCP server: {err}"))?;
		let port = listener.local_addr().map_err(|err| format!("cannot read MCP server port: {err}"))?.port();
		let token = ids::hex(&ids::random_bytes(32));
		let url = format!("http://127.0.0.1:{port}/mcp");
		let tools_json = tools
			.into_iter()
			.map(|tool| json!({ "name": tool.name, "description": tool.description, "inputSchema": tool.input_schema }))
			.collect();
		let state = Arc::new(ServerState { token: token.clone(), tools: tools_json, on_call });
		let (shutdown, rx) = watch::channel(false);
		tasks::detach(LABEL, accept_loop(listener, state, rx));
		Ok(McpHttpServer { url, token, shutdown })
	}

	/// `mcpServers` entry passed to `agy acp` `session/new` and `session/resume`.
	pub(crate) fn server_spec(&self) -> Json {
		json!({
			"name": TOOL_SERVER,
			"type": "http",
			"url": self.url,
			"headers": [{ "name": "Authorization", "value": format!("Bearer {}", self.token) }],
		})
	}

	#[cfg(test)]
	pub(crate) fn url(&self) -> &str {
		&self.url
	}

	#[cfg(test)]
	pub(crate) fn token(&self) -> &str {
		&self.token
	}
}

impl Drop for McpHttpServer {
	fn drop(&mut self) {
		let _ = self.shutdown.send(true);
	}
}

async fn accept_loop(listener: TcpListener, state: Arc<ServerState>, mut shutdown: watch::Receiver<bool>) {
	loop {
		tokio::select! {
			biased;
			_ = shutdown.changed() => break,
			accepted = listener.accept() => match accepted {
				Ok((stream, _)) => {
					let state = state.clone();
					let conn_shutdown = shutdown.clone();
					tasks::detach(LABEL, handle_connection(stream, state, conn_shutdown));
				}
				Err(err) => {
					eprintln!("[{LABEL}] accept error: {err}");
					break;
				}
			}
		}
	}
}

struct HttpRequest {
	method: String,
	path: String,
	auth: Option<String>,
	close: bool,
	body: Vec<u8>,
}

async fn handle_connection(stream: TcpStream, state: Arc<ServerState>, mut shutdown: watch::Receiver<bool>) {
	let _ = stream.set_nodelay(true);
	let (read_half, mut write_half) = stream.into_split();
	let mut reader = BufReader::new(read_half);
	loop {
		let req = tokio::select! {
			biased;
			_ = shutdown.changed() => break,
			res = read_request(&mut reader, &mut write_half) => match res {
				Ok(Some(req)) => req,
				Ok(None) | Err(_) => break,
			}
		};
		let close = req.close;
		let response = dispatch(&state, req, &mut shutdown).await;
		if write_response(&mut write_half, response, close).await.is_err() || close {
			break;
		}
	}
}

enum HttpResponse {
	Json(u16, &'static str, Json),
	Empty(u16, &'static str),
}

async fn dispatch(state: &ServerState, req: HttpRequest, shutdown: &mut watch::Receiver<bool>) -> HttpResponse {
	let expected_auth = format!("Bearer {}", state.token);
	let authorized = req.auth.as_deref().is_some_and(|got| constant_time_eq(got.as_bytes(), expected_auth.as_bytes()));
	if !authorized {
		return HttpResponse::Empty(401, "Unauthorized");
	}
	let path = req.path.split('?').next().unwrap_or(&req.path);
	if path != "/mcp" {
		return HttpResponse::Empty(404, "Not Found");
	}
	match req.method.as_str() {
		"DELETE" => HttpResponse::Empty(200, "OK"),
		"GET" => HttpResponse::Empty(405, "Method Not Allowed"),
		"POST" => handle_rpc(state, &req.body, shutdown).await,
		_ => HttpResponse::Empty(405, "Method Not Allowed"),
	}
}

async fn handle_rpc(state: &ServerState, body: &[u8], shutdown: &mut watch::Receiver<bool>) -> HttpResponse {
	let text = match std::str::from_utf8(body) {
		Ok(text) => text,
		Err(_) => {
			return HttpResponse::Json(
				400,
				"Bad Request",
				json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "Invalid UTF-8 body" } }),
			);
		}
	};
	let msg = match gs_json::parse(text) {
		Ok(msg) => msg,
		Err(_) => {
			return HttpResponse::Json(
				400,
				"Bad Request",
				json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "Parse error" } }),
			);
		}
	};
	let Some(id) = msg.get("id").filter(|v| !v.is_null()).cloned() else {
		// Notifications (`notifications/initialized`, `notifications/roots/list_changed`, etc.).
		return HttpResponse::Empty(202, "Accepted");
	};
	let method = msg["method"].str_or_empty();
	let params = &msg["params"];
	match method {
		"initialize" => {
			let protocol = params["protocolVersion"].as_str().filter(|v| !v.is_empty()).unwrap_or(DEFAULT_PROTOCOL_VERSION);
			mcp_rpc_reply(
				id,
				Ok(json!({
					"protocolVersion": protocol,
					"capabilities": { "tools": {} },
					"serverInfo": { "name": TOOL_SERVER, "version": VERSION },
				})),
			)
		}
		"ping" => mcp_rpc_reply(id, Ok(json!({}))),
		"tools/list" => mcp_rpc_reply(id, Ok(json!({ "tools": state.tools }))),
		"tools/call" => {
			let name = params["name"].str_or_empty().to_owned();
			if name.is_empty() {
				return mcp_rpc_reply(id, Err((-32602, "Missing tool name")));
			}
			let args = if params["arguments"].as_obj().is_some() { params["arguments"].clone() } else { json!({}) };
			let call_id = format!("mcp-{}", stringify(&id).trim_matches('"'));
			let call = ToolCall { id: call_id, name, args };
			let reply = tokio::select! {
				biased;
				_ = shutdown.changed() => ToolReply::dropped(),
				reply = (state.on_call)(call) => reply,
			};
			let content: Vec<Json> = reply
				.content
				.into_iter()
				.map(|part| match part {
					Part::Text(text) => json!({ "type": "text", "text": text }),
					Part::Image { mime, base64 } => json!({ "type": "image", "data": base64, "mimeType": mime }),
				})
				.collect();
			mcp_rpc_reply(id, Ok(json!({ "content": content, "isError": reply.is_error })))
		}
		// Covers unknown MCP methods including `agy acp`'s initial `server/discover` probe.
		_ => mcp_rpc_reply(id, Err((-32601, "Method not found"))),
	}
}

fn mcp_rpc_reply(id: Json, outcome: Result<Json, (i64, &str)>) -> HttpResponse {
	let body = match outcome {
		Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
		Err((code, message)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
	};
	HttpResponse::Json(200, "OK", body)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
	if a.len() != b.len() {
		return false;
	}
	let mut diff = 0u8;
	for (x, y) in a.iter().zip(b.iter()) {
		diff |= x ^ y;
	}
	diff == 0
}

async fn read_request<R: AsyncBufReadExt + AsyncReadExt + Unpin, W: AsyncWriteExt + Unpin>(reader: &mut R, writer: &mut W) -> std::io::Result<Option<HttpRequest>> {
	let mut request_line = String::new();
	let n = reader.read_line(&mut request_line).await?;
	if n == 0 {
		return Ok(None);
	}
	let mut parts = request_line.trim_end_matches(['\r', '\n']).split_whitespace();
	let Some(method) = parts.next().map(str::to_owned) else { return Ok(None) };
	let Some(path) = parts.next().map(str::to_owned) else { return Ok(None) };
	let version = parts.next().unwrap_or("HTTP/1.1");

	let mut total_header_bytes = n;
	let mut auth = None;
	let mut content_length: usize = 0;
	let mut chunked = false;
	let mut close = version.eq_ignore_ascii_case("HTTP/1.0");
	let mut expect_continue = false;

	loop {
		let mut line = String::new();
		let read = reader.read_line(&mut line).await?;
		if read == 0 {
			return Ok(None);
		}
		total_header_bytes = total_header_bytes.saturating_add(read);
		if total_header_bytes > MAX_HEADER_BYTES {
			return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "headers too large"));
		}
		let trimmed = line.trim_end_matches(['\r', '\n']);
		if trimmed.is_empty() {
			break;
		}
		if let Some((name, value)) = trimmed.split_once(':') {
			let value = value.trim();
			if name.eq_ignore_ascii_case("authorization") {
				auth = Some(value.to_owned());
			} else if name.eq_ignore_ascii_case("content-length") {
				content_length = value.parse::<usize>().map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid content-length"))?;
			} else if name.eq_ignore_ascii_case("transfer-encoding") && value.to_ascii_lowercase().contains("chunked") {
				chunked = true;
			} else if name.eq_ignore_ascii_case("connection") {
				if value.eq_ignore_ascii_case("close") {
					close = true;
				} else if value.eq_ignore_ascii_case("keep-alive") {
					close = false;
				}
			} else if name.eq_ignore_ascii_case("expect") && value.eq_ignore_ascii_case("100-continue") {
				expect_continue = true;
			}
		}
	}

	if expect_continue {
		writer.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").await?;
		writer.flush().await?;
	}

	let body = if chunked {
		read_chunked_body(reader).await?
	} else {
		if content_length > MAX_BODY_BYTES {
			return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "body too large"));
		}
		let mut buf = vec![0u8; content_length];
		reader.read_exact(&mut buf).await?;
		buf
	};

	Ok(Some(HttpRequest { method, path, auth, close, body }))
}

async fn read_chunked_body<R: AsyncBufReadExt + AsyncReadExt + Unpin>(reader: &mut R) -> std::io::Result<Vec<u8>> {
	let mut body = Vec::new();
	loop {
		let mut size_line = String::new();
		let read = reader.read_line(&mut size_line).await?;
		if read == 0 {
			return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "eof in chunked body"));
		}
		let hex_part = size_line.trim_end_matches(['\r', '\n']).split(';').next().unwrap_or_default().trim();
		let chunk_len = usize::from_str_radix(hex_part, 16).map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid chunk size"))?;
		if chunk_len == 0 {
			// Consume trailer lines up to the empty line.
			loop {
				let mut trailer = String::new();
				let n = reader.read_line(&mut trailer).await?;
				if n == 0 || trailer.trim_end_matches(['\r', '\n']).is_empty() {
					break;
				}
			}
			return Ok(body);
		}
		if body.len().saturating_add(chunk_len) > MAX_BODY_BYTES {
			return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "chunked body too large"));
		}
		let start = body.len();
		body.resize(start + chunk_len, 0);
		reader.read_exact(&mut body[start..]).await?;
		let mut crlf = [0u8; 2];
		reader.read_exact(&mut crlf).await?;
	}
}

async fn write_response<W: AsyncWriteExt + Unpin>(writer: &mut W, response: HttpResponse, close: bool) -> std::io::Result<()> {
	let connection = if close { "close" } else { "keep-alive" };
	match response {
		HttpResponse::Json(code, reason, body) => {
			let payload = stringify(&body);
			let head = format!(
				"HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: {connection}\r\n\r\n",
				payload.len()
			);
			writer.write_all(head.as_bytes()).await?;
			writer.write_all(payload.as_bytes()).await?;
			writer.flush().await
		}
		HttpResponse::Empty(code, reason) => {
			let head = format!("HTTP/1.1 {code} {reason}\r\nContent-Length: 0\r\nConnection: {connection}\r\n\r\n");
			writer.write_all(head.as_bytes()).await?;
			writer.flush().await
		}
	}
}
