//! Hidden Wry probe runner for `Mode::Shown` `ShellLink` requests (`ToShell::Demo` and
//! `ToShell::Svg`), sharing the scripts, limits, and result parsing in `gs_shell_rpc::demo`.
//! Each run gets an incognito hidden window of its own, served from a dedicated custom protocol,
//! with navigation, new windows, downloads, and loopback requests blocked, and closes its webview
//! before removing the window on every exit path.

use std::borrow::Cow;
use std::cell::Cell;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::{Either, select};
use gpui_kit::prelude::*;
use gpui_kit::{App, AsyncApp, Context, Entity, Window, div};
#[cfg(not(target_os = "linux"))]
use gpui_kit::{Bounds, WindowBounds, WindowOptions, point, px, size};
use gs_json::Json;
use gs_shell_rpc::DemoResult;
use gs_shell_rpc::demo::{ANSWER_LIMIT, DEMO_SIZE, LOAD_LIMIT, LOAD_TIMED_OUT, NO_ANSWER, NO_SNAPSHOT, READ, RECORDER, SETTLE, result as demo_result, svg_page};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
#[cfg(not(target_os = "linux"))]
use wry::{Rect, WebView};
#[cfg(not(target_os = "linux"))]
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::http::{Response, StatusCode, header};
use wry::{BackgroundThrottlingPolicy, NewWindowResponse, PageLoadEvent, WebViewBuilder};

#[cfg(target_os = "linux")]
use super::gtk_host::GtkHost;
use super::Host;

const SCHEME: &str = "gsdemo";

/// Blocks loopback `fetch` and `XMLHttpRequest` calls from untrusted demo code before `RECORDER`
/// wraps them so blocked loopback attempts fail immediately and are recorded as failed requests.
const LOOPBACK_GUARD: &str = r#"(() => {
  const isLoopback = (raw) => {
    try {
      const u = new URL(String(raw), location.href);
      const h = u.hostname.toLowerCase();
      if (h === "gsdemo.localhost") return false;
      return h === "localhost" || h === "localhost." || h.endsWith(".localhost") || h.endsWith(".localhost.") || h.startsWith("127.") || h === "0.0.0.0" || h.startsWith("[::") || h.startsWith("::");
    } catch { return false; }
  };
  const f = window.fetch;
  window.fetch = function (input, init) {
    const u = typeof input === "string" ? input : (input && input.url) || String(input);
    if (isLoopback(u)) return Promise.reject(new TypeError("Blocked loopback request"));
    return f.call(this, input, init);
  };
  const XO = XMLHttpRequest.prototype.open, XS = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function (m, u, ...r) { this.__gsBlocked = isLoopback(u); return XO.call(this, m, u, ...r); };
  XMLHttpRequest.prototype.send = function (...a) {
    if (this.__gsBlocked) {
      setTimeout(() => this.dispatchEvent(new ProgressEvent("error")), 0);
      return;
    }
    return XS.apply(this, a);
  };
})();"#;

fn origin() -> String {
	if cfg!(windows) { format!("http://{SCHEME}.localhost") } else { format!("{SCHEME}://localhost") }
}

fn entry_url() -> String {
	format!("{}/", origin())
}

/// Runs a teacher-built HTML demo in a hidden incognito Wry window, waits for load + settle,
/// evaluates optional `probe`, and reports recorded errors and probe output.
pub(crate) async fn run_demo(html: String, probe: Option<String>, cx: &mut AsyncApp) -> Result<DemoResult, String> {
	let (loaded_tx, mut loaded_rx) = unbounded_channel::<()>();
	let (ipc_tx, mut ipc_rx) = unbounded_channel::<Json>();
	let token = gs_base::ids::uuid();
	let init_script = format!("{LOOPBACK_GUARD}\n{RECORDER}");
	let dims = (DEMO_SIZE.0 as f32, DEMO_SIZE.1 as f32);
	let view = cx.update(|cx| ProbeWindow::open(Arc::from(html), Some(init_script), dims, loaded_tx, ipc_tx, cx))?;

	let mut errors = Vec::new();
	let loaded = wait_with_timeout(cx, LOAD_LIMIT, loaded_rx.recv()).await.is_some();
	let active_probe = if loaded {
		cx.background_executor().timer(SETTLE).await;
		probe.as_deref()
	} else {
		errors.push(LOAD_TIMED_OUT.to_owned());
		None
	};

	let script = read_demo_script(active_probe, &token);
	let eval_res = view.update(cx, |this, _| this.run(&script));
	let answer = match eval_res {
		Ok(()) => wait_for_demo_answer(cx, &mut ipc_rx, &token, &mut errors).await,
		Err(err) => {
			errors.push(format!("the page could not be read: {err}"));
			None
		}
	};
	ProbeWindow::close(&view, cx);
	Ok(demo_result(answer.as_deref(), errors))
}

/// Renders an SVG fallback in a hidden incognito Wry window and returns a base64-encoded PNG of
/// `width` × `height` px.
pub(crate) async fn render_svg(svg: String, width: u32, height: u32, cx: &mut AsyncApp) -> Result<String, String> {
	let (w, h) = (width.max(1), height.max(1));
	let (loaded_tx, mut loaded_rx) = unbounded_channel::<()>();
	let (ipc_tx, mut ipc_rx) = unbounded_channel::<Json>();
	let token = gs_base::ids::uuid();
	let page = svg_page(&svg);
	let view = cx.update(|cx| ProbeWindow::open(Arc::from(page), None, (w as f32, h as f32), loaded_tx, ipc_tx, cx))?;

	let result = async {
		if wait_with_timeout(cx, LOAD_LIMIT, loaded_rx.recv()).await.is_none() {
			return Err(LOAD_TIMED_OUT.to_owned());
		}
		let script = svg_snapshot_script(w, h, &token);
		view.update(cx, |this, _| this.run(&script))?;
		wait_for_svg_png(cx, &mut ipc_rx, &token).await
	}
	.await;
	ProbeWindow::close(&view, cx);
	result
}

async fn wait_for_demo_answer(cx: &AsyncApp, ipc_rx: &mut UnboundedReceiver<Json>, token: &str, errors: &mut Vec<String>) -> Option<String> {
	let answer_fut = async {
		while let Some(msg) = ipc_rx.recv().await {
			if msg["kind"].as_str() != Some("demo_answer") || msg["token"].as_str() != Some(token) {
				continue;
			}
			if let Some(answer) = msg["answer"].as_str() {
				return Some(Ok(answer.to_owned()));
			}
			let err = msg["error"].as_str().unwrap_or("unknown probe read error").to_owned();
			return Some(Err(err));
		}
		None
	};
	match wait_with_timeout(cx, ANSWER_LIMIT, answer_fut).await {
		Some(Ok(answer)) => Some(answer),
		Some(Err(err)) => {
			errors.push(format!("the page could not be read: {err}"));
			None
		}
		None => {
			errors.push(NO_ANSWER.to_owned());
			None
		}
	}
}

async fn wait_for_svg_png(cx: &AsyncApp, ipc_rx: &mut UnboundedReceiver<Json>, token: &str) -> Result<String, String> {
	let svg_fut = async {
		while let Some(msg) = ipc_rx.recv().await {
			if msg["token"].as_str() != Some(token) {
				continue;
			}
			match msg["kind"].as_str() {
				Some("svg_png") => return Some(Ok(msg["png"].str_or_empty().to_owned())),
				Some("svg_error") => return Some(Err(msg["error"].as_str().unwrap_or("SVG snapshot failed").to_owned())),
				_ => {}
			}
		}
		None
	};
	let png_b64 = match wait_with_timeout(cx, ANSWER_LIMIT, svg_fut).await {
		Some(Ok(png)) => png,
		Some(Err(err)) => return Err(err),
		None => return Err(NO_SNAPSHOT.to_owned()),
	};
	let bytes = gs_base::base64::decode(&png_b64);
	if bytes.len() < 8 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
		return Err("the SVG snapshot did not produce a valid PNG".to_owned());
	}
	Ok(png_b64)
}

async fn wait_with_timeout<T>(cx: &AsyncApp, limit: Duration, fut: impl Future<Output = Option<T>>) -> Option<T> {
	let fut = std::pin::pin!(fut);
	let timer = std::pin::pin!(cx.background_executor().timer(limit));
	match select(fut, timer).await {
		Either::Left((value, _)) => value,
		Either::Right(((), _)) => None,
	}
}

fn read_demo_script(probe: Option<&str>, token: &str) -> String {
	let probe_json = probe.map_or_else(|| "null".to_owned(), gs_json::quote);
	let token_json = gs_json::quote(token);
	format!(
		"(async () => {{ const probeSource = {probe_json};\n{READ}\n}})().then((answer) => {{ window.ipc.postMessage(JSON.stringify({{ kind: \"demo_answer\", token: {token_json}, answer }})); }}).catch((err) => {{ window.ipc.postMessage(JSON.stringify({{ kind: \"demo_answer\", token: {token_json}, error: String((err && err.message) || err) }})); }});"
	)
}

fn svg_snapshot_script(width: u32, height: u32, token: &str) -> String {
	let token_json = gs_json::quote(token);
	format!(
		r##"(() => {{
  const token = {token_json};
  const width = {width};
  const height = {height};
  const reply = (msg) => window.ipc.postMessage(JSON.stringify(Object.assign({{ token }}, msg)));
  try {{
    const svg = document.querySelector("svg");
    if (!svg) return reply({{ kind: "svg_error", error: "no <svg> element found" }});
    if (!svg.getAttribute("xmlns")) svg.setAttribute("xmlns", "http://www.w3.org/2000/svg");
    if (!svg.getAttribute("width")) svg.setAttribute("width", String(width));
    if (!svg.getAttribute("height")) svg.setAttribute("height", String(height));
    const xml = new XMLSerializer().serializeToString(svg);
    const img = new Image();
    img.onload = () => {{
      try {{
        const canvas = document.createElement("canvas");
        canvas.width = width;
        canvas.height = height;
        const ctx = canvas.getContext("2d");
        if (!ctx) return reply({{ kind: "svg_error", error: "canvas 2d context unavailable" }});
        ctx.fillStyle = "#ffffff";
        ctx.fillRect(0, 0, width, height);
        ctx.drawImage(img, 0, 0, width, height);
        const url = canvas.toDataURL("image/png");
        const prefix = "data:image/png;base64,";
        if (!url.startsWith(prefix)) return reply({{ kind: "svg_error", error: "unexpected canvas PNG encoding" }});
        reply({{ kind: "svg_png", png: url.slice(prefix.length) }});
      }} catch (err) {{
        reply({{ kind: "svg_error", error: String((err && err.message) || err) }});
      }}
    }};
    img.onerror = () => reply({{ kind: "svg_error", error: "the browser could not decode the SVG" }});
    img.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(xml);
  }} catch (err) {{
    reply({{ kind: "svg_error", error: String((err && err.message) || err) }});
  }}
}})();"##
	)
}

struct ProbeWindow {
	/// Dropped before the window closes so the child webview never outlives its window. On Linux
	/// the GTK window holds it.
	#[cfg(not(target_os = "linux"))]
	view: Option<WebView>,
	window: Host,
}

impl ProbeWindow {
	#[cfg(target_os = "linux")]
	fn open(
		html: Arc<str>,
		init_script: Option<String>,
		dims: (f32, f32),
		loaded: UnboundedSender<()>,
		ipc: UnboundedSender<Json>,
		cx: &mut App,
	) -> Result<Entity<Self>, String> {
		use wry::WebViewBuilderExtUnix as _;
		let window = GtkHost::open("Probe", dims, false, || {}, |window| builder(html, init_script, loaded, ipc).build_gtk(window), cx)
			.map_err(|err| format!("cannot open headless probe webview: {err}"))?;
		Ok(cx.new(|_| Self { window }))
	}

	#[cfg(not(target_os = "linux"))]
	fn open(
		html: Arc<str>,
		init_script: Option<String>,
		dims: (f32, f32),
		loaded: UnboundedSender<()>,
		ipc: UnboundedSender<Json>,
		cx: &mut App,
	) -> Result<Entity<Self>, String> {
		let bounds = WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size(px(dims.0), px(dims.1))));
		let options = WindowOptions { window_bounds: Some(bounds), show: false, focus: false, ..Default::default() };
		let mut built = Err(String::new());
		let mut entity = None;
		let handle = cx
			.open_window(options, |window, cx| {
				let this = cx.new(|_| {
					let res = builder(html, init_script, loaded, ipc).with_bounds(Rect { position: LogicalPosition::new(0., 0.).into(), size: LogicalSize::new(f64::from(dims.0), f64::from(dims.1)).into() }).build_as_child(window);
					built = res.as_ref().map(|_| ()).map_err(ToString::to_string);
					Self { view: res.ok(), window: window.window_handle() }
				});
				entity = Some(this.clone());
				this
			})
			.map_err(|err| format!("cannot open headless probe window: {err}"))?;
		match (built, entity) {
			(Ok(()), Some(entity)) => Ok(entity),
			(built, _) => {
				let _ = handle.update(cx, |_, window, _| window.remove_window());
				Err(format!("cannot open headless probe webview: {}", built.err().unwrap_or_default()))
			}
		}
	}

	fn run(&self, script: &str) -> Result<(), String> {
		#[cfg(not(target_os = "linux"))]
		let view = self.view.as_ref();
		#[cfg(target_os = "linux")]
		let view = self.window.view();
		let Some(view) = view else {
			return Err("headless probe webview already closed".to_owned());
		};
		view.evaluate_script(script).map_err(|err| err.to_string())
	}

	/// Drops the web view, then removes its window.
	fn close(entity: &Entity<Self>, cx: &mut AsyncApp) {
		#[cfg(target_os = "linux")]
		entity.update(cx, |this, _| this.window.close());
		#[cfg(not(target_os = "linux"))]
		if let Some(window) = entity.update(cx, |this, _| this.view.take().map(|_| this.window)) {
			let _ = window.update(cx, |_, window, _| window.remove_window());
		}
	}
}

impl Render for ProbeWindow {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		div().size_full()
	}
}

/// The probe's web view, serving `html` as its one page and telling `loaded` and `ipc` what it does.
fn builder(html: Arc<str>, init_script: Option<String>, loaded: UnboundedSender<()>, ipc: UnboundedSender<Json>) -> WebViewBuilder<'static> {
	let entry = entry_url();
	let origin_prefix = entry.clone();
	let nav_entry = entry.clone();
	let load_entry = entry.clone();
	let opened = Cell::new(false);
	let mut builder = WebViewBuilder::new()
		.with_url(&entry)
		.with_asynchronous_custom_protocol(SCHEME.to_owned(), move |_, request, responder| {
			let mut missing = Response::new(Cow::Borrowed(&[][..]));
			*missing.status_mut() = StatusCode::NOT_FOUND;
			if request.uri().path() == "/" {
				let response = Response::builder()
					.header(header::CONTENT_TYPE, "text/html; charset=utf-8")
					.body(Cow::Owned(html.as_bytes().to_vec()))
					.unwrap_or(missing);
				responder.respond(response);
			} else {
				responder.respond(missing);
			}
		})
		.with_ipc_handler(move |request| {
			if !request.uri().to_string().starts_with(&origin_prefix) {
				return;
			}
			if let Ok(message) = gs_json::parse(request.body()) {
				let _ = ipc.send(message);
			}
		})
		.with_navigation_handler(move |url| (url == nav_entry && !opened.replace(true)) || url == "about:blank")
		.with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
		.with_download_started_handler(|_, _| false)
		.with_on_page_load_handler(move |event, url| {
			if matches!(event, PageLoadEvent::Finished) && url == load_entry {
				let _ = loaded.send(());
			}
		})
		.with_incognito(true)
		.with_background_throttling(BackgroundThrottlingPolicy::Disabled);
	if let Some(script) = init_script {
		builder = builder.with_initialization_script_for_main_only(script, true);
	}
	builder
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn probe_scripts_embed_tokens_and_shared_constants_cleanly() {
		let script = read_demo_script(Some("1 + 1"), "tok-123");
		assert!(script.contains("\"1 + 1\""));
		assert!(script.contains("\"tok-123\""));
		assert!(script.contains("__gsDemoReport"));

		let none_script = read_demo_script(None, "tok-456");
		assert!(none_script.contains("const probeSource = null;"));

		let svg_script = svg_snapshot_script(320, 240, "tok-svg");
		assert!(svg_script.contains("const width = 320;"));
		assert!(svg_script.contains("const height = 240;"));
		assert!(svg_script.contains("\"tok-svg\""));
	}
}
