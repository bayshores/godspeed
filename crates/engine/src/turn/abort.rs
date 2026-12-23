//! `AbortController` + `AbortSignal` in one cloneable handle. A child aborts with its parent but
//! not the other way round, like the tool guard's controller that forwards the run's abort. Beside
//! it, how an agent is told to stop and how long it may take.

use std::sync::{Arc, Weak};

use gs_base::clock;
use gs_runtime::Session;
use parking_lot::Mutex;
use tokio::sync::watch;

/// How long an agent may take to answer a stop, or to end the turn it was stopped in. Long enough
/// for a healthy one to stop its own command first. A lesson turn and a job each count it once,
/// from Stop, and it stays well below the time the learner's next message waits for a stopped turn
/// (`STOPPED_END_MS` in gs-services), or that message is refused.
const STOP_GRACE_MS: i64 = 5_000;

/// Tells the agent to stop the session's running turn. A program that hangs never answers, so the
/// wait for the answer has a limit.
pub(super) async fn interrupt(label: &str, session: &Session) {
	match clock::within(STOP_GRACE_MS, session.interrupt()).await {
		Some(Ok(())) => {}
		Some(Err(err)) => eprintln!("[{label}] the agent could not be stopped: {err}"),
		None => eprintln!("[{label}] the agent did not answer the stop within {STOP_GRACE_MS} ms"),
	}
}

#[derive(Clone)]
pub struct Abort(Arc<Inner>);

struct Inner {
	fired: watch::Sender<bool>,
	children: Mutex<Vec<Weak<Inner>>>,
}

impl Default for Abort {
	fn default() -> Abort {
		Abort::new()
	}
}

impl Abort {
	pub fn new() -> Abort {
		Abort(Arc::new(Inner { fired: watch::channel(false).0, children: Mutex::new(Vec::new()) }))
	}

	/// Aborts this handle and every child (a second call does nothing).
	pub fn abort(&self) {
		fire(&self.0);
	}

	pub fn is_aborted(&self) -> bool {
		*self.0.fired.borrow()
	}

	/// Ends once aborted (at once if it already is).
	pub async fn aborted(&self) {
		let mut rx = self.0.fired.subscribe();
		let _ = rx.wait_for(|fired| *fired).await;
	}

	/// Ends once the time a stopped agent may take has passed since the abort.
	pub(super) async fn grace_over(&self) {
		self.aborted().await;
		clock::sleep(STOP_GRACE_MS).await;
	}

	/// A handle that aborts when this one does; aborting it leaves this one alone.
	pub fn child(&self) -> Abort {
		let child = Abort::new();
		let mut children = self.0.children.lock();
		children.retain(|c| c.strong_count() > 0);
		children.push(Arc::downgrade(&child.0));
		drop(children);
		if self.is_aborted() {
			child.abort();
		}
		child
	}
}

fn fire(inner: &Inner) {
	if inner.fired.send_replace(true) {
		return;
	}
	let children = std::mem::take(&mut *inner.children.lock());
	for child in children.iter().filter_map(Weak::upgrade) {
		fire(&child);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[tokio::test]
	async fn children_follow_their_parent_only() {
		let parent = Abort::new();
		let child = parent.child();
		let grandchild = child.child();
		grandchild.abort();
		assert!(!child.is_aborted() && !parent.is_aborted());
		let waiter = gs_base::tasks::spawn("test", {
			let child = child.clone();
			async move { child.aborted().await }
		});
		parent.abort();
		waiter.await.unwrap();
		assert!(child.is_aborted());
		assert!(parent.child().is_aborted(), "a child of an aborted handle starts aborted");
	}
}
