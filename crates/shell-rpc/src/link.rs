//! In-process handle from the services to the desktop app: requests wait by id on oneshot
//! channels and receive typed replies directly without JSON serialization.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use gs_base::clock;
use gs_base::locks::lock;
use tokio::sync::{mpsc, oneshot};

use crate::messages::{DemoOutcome, DemoResult, SvgOutcome, ToServer, ToShell};

/// How long the shell gets to answer a request.
const REQUEST_LIMIT_MS: i64 = 60_000;
const TIMED_OUT: &str = "demo check timed out";

/// Who waits for a request's answer; it takes only the answer of its own kind.
enum Waiter {
	Demo(oneshot::Sender<Result<DemoResult, String>>),
	Svg(oneshot::Sender<Result<String, String>>),
	Notify(oneshot::Sender<Result<bool, String>>),
}

impl Waiter {
	fn kind(&self) -> &'static str {
		match self {
			Waiter::Demo(_) => "demo",
			Waiter::Svg(_) => "svg",
			Waiter::Notify(_) => "notify",
		}
	}
}

/// The services' handle on the desktop app (clones share it).
#[derive(Clone)]
pub struct ShellLink(Arc<Inner>);

struct Inner {
	out: mpsc::UnboundedSender<ToShell>,
	last_id: AtomicU64,
	pending: Mutex<HashMap<u64, Waiter>>,
}

impl ShellLink {
	/// Creates a live in-process `(ShellLink, receiver)` pair carrying typed `ToShell` messages.
	pub fn channel() -> (ShellLink, mpsc::UnboundedReceiver<ToShell>) {
		let (out, rx) = mpsc::unbounded_channel();
		(ShellLink(Arc::new(Inner { out, last_id: AtomicU64::new(0), pending: Mutex::default() })), rx)
	}

	pub fn send(&self, msg: &ToShell) {
		if self.0.out.send(msg.clone()).is_err() {
			eprintln!("cannot send message to the desktop shell: receiver closed");
		}
	}

	/// Runs a demo's HTML in the shell's browser and reports what went wrong in it. An error the
	/// shell reports comes back as the Err text.
	pub async fn demo(&self, html: &str, probe: Option<&str>) -> Result<DemoResult, String> {
		self.request(|id| ToShell::Demo { id, html: html.to_owned(), probe: probe.map(str::to_owned) }, Waiter::Demo).await
	}

	/// The shell's browser snapshot of an SVG as a base64 PNG of exactly `width` × `height` px.
	pub async fn svg(&self, svg: &str, width: u32, height: u32) -> Result<String, String> {
		self.request(|id| ToShell::Svg { id, svg: svg.to_owned(), width, height }, Waiter::Svg).await
	}

	/// Shows a system notification, unless the window has the focus; the answer is whether it
	/// went to the system.
	pub async fn notify(&self, title: &str, body: &str) -> Result<bool, String> {
		self.request(|id| ToShell::Notify { id, title: title.to_owned(), body: body.to_owned() }, Waiter::Notify).await
	}

	/// Sends the message `make` builds with a fresh id and waits for its answer.
	async fn request<T>(&self, make: impl FnOnce(u64) -> ToShell, waiter: fn(oneshot::Sender<Result<T, String>>) -> Waiter) -> Result<T, String> {
		let id = self.0.last_id.fetch_add(1, Ordering::SeqCst) + 1;
		let (tx, rx) = oneshot::channel();
		lock(&self.0.pending).insert(id, waiter(tx));
		// Removes the entry however the wait ends, a dropped request included.
		let _waiting = Waiting { link: self, id };
		self.send(&make(id));
		tokio::select! {
			answer = rx => answer.unwrap_or_else(|_| Err(TIMED_OUT.to_owned())),
			() = clock::sleep(REQUEST_LIMIT_MS) => Err(TIMED_OUT.to_owned()),
		}
	}

	pub fn receive(&self, msg: ToServer) {
		match msg {
			ToServer::DemoDone { id, outcome } => {
				if let Some(Waiter::Demo(tx)) = self.waiter(id, "demo") {
					let _ = tx.send(match outcome {
						DemoOutcome::Result(result) => Ok(result),
						DemoOutcome::Error(err) => Err(err),
					});
				}
			}
			ToServer::SvgDone { id, outcome } => {
				if let Some(Waiter::Svg(tx)) = self.waiter(id, "svg") {
					let _ = tx.send(match outcome {
						SvgOutcome::Png(png) => Ok(png),
						SvgOutcome::Error(err) => Err(err),
					});
				}
			}
			ToServer::NotifyDone { id, shown } => {
				if let Some(Waiter::Notify(tx)) = self.waiter(id, "notify") {
					let _ = tx.send(Ok(shown));
				}
			}
		}
	}

	/// The waiter for an answer of `kind` to request `id`. An answer to a request that already
	/// gave up is dropped, and so is one of the wrong kind: that request then times out.
	fn waiter(&self, id: u64, kind: &str) -> Option<Waiter> {
		let mut pending = lock(&self.0.pending);
		let expected = pending.get(&id)?.kind();
		if expected != kind {
			eprintln!("desktop shell: skipped a {kind} answer to {expected} request {id}");
			return None;
		}
		pending.remove(&id)
	}
}

struct Waiting<'a> {
	link: &'a ShellLink,
	id: u64,
}

impl Drop for Waiting<'_> {
	fn drop(&mut self) {
		lock(&self.link.0.pending).remove(&self.id);
	}
}
