//! In-process handle from the services to the desktop app: each request carries its own typed
//! oneshot reply sender so replies pair at compile time and dropped jobs fail immediately.

use gs_base::clock;
use tokio::sync::{mpsc, oneshot};

use crate::messages::{DemoResult, ToShell};

/// How long the shell gets to answer a request.
const REQUEST_LIMIT_MS: i64 = 60_000;
const DEMO_TIMED_OUT: &str = "demo check timed out";
const SVG_TIMED_OUT: &str = "svg render timed out";
const NOTIFY_TIMED_OUT: &str = "notification timed out";
const CHANNEL_CLOSED: &str = "desktop shell closed without answering";

/// The services' handle on the desktop app (clones share it).
#[derive(Clone)]
pub struct ShellLink {
	out: mpsc::UnboundedSender<ToShell>,
}

impl ShellLink {
	/// Creates a live in-process `(ShellLink, receiver)` pair carrying typed `ToShell` messages.
	pub fn channel() -> (ShellLink, mpsc::UnboundedReceiver<ToShell>) {
		let (out, rx) = mpsc::unbounded_channel();
		(ShellLink { out }, rx)
	}

	pub fn send(&self, msg: ToShell) {
		if self.out.send(msg).is_err() {
			eprintln!("cannot send message to the desktop shell: receiver closed");
		}
	}

	/// Runs a demo's HTML in the shell's browser and reports what went wrong in it. An error the
	/// shell reports comes back as the Err text.
	pub async fn demo(&self, html: &str, probe: Option<&str>) -> Result<DemoResult, String> {
		let (reply, rx) = oneshot::channel();
		let msg = ToShell::Demo { html: html.to_owned(), probe: probe.map(str::to_owned), reply };
		self.wait(msg, rx, DEMO_TIMED_OUT).await?
	}

	/// The shell's browser snapshot of an SVG as a base64 PNG of exactly `width` × `height` px.
	pub async fn svg(&self, svg: &str, width: u32, height: u32) -> Result<String, String> {
		let (reply, rx) = oneshot::channel();
		let msg = ToShell::Svg { svg: svg.to_owned(), width, height, reply };
		self.wait(msg, rx, SVG_TIMED_OUT).await?
	}

	/// Shows a system notification, unless the window has the focus; the answer is whether it
	/// went to the system.
	pub async fn notify(&self, title: &str, body: &str) -> Result<bool, String> {
		let (reply, rx) = oneshot::channel();
		let msg = ToShell::Notify { title: title.to_owned(), body: body.to_owned(), reply };
		self.wait(msg, rx, NOTIFY_TIMED_OUT).await
	}

	/// Sends `msg` to the shell and waits for `rx` up to `REQUEST_LIMIT_MS`.
	/// Returns immediately if the shell receiver or reply channel drops without answering.
	async fn wait<T>(&self, msg: ToShell, rx: oneshot::Receiver<T>, timed_out: &str) -> Result<T, String> {
		if self.out.send(msg).is_err() {
			eprintln!("cannot send message to the desktop shell: receiver closed");
			return Err(CHANNEL_CLOSED.to_owned());
		}
		match clock::within(REQUEST_LIMIT_MS, rx).await {
			Some(Ok(answer)) => Ok(answer),
			Some(Err(_)) => Err(CHANNEL_CLOSED.to_owned()),
			None => Err(timed_out.to_owned()),
		}
	}
}
