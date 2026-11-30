//! One pool of 3 permits for every background job's agent session.
//!
//! Jobs a learner waits on go before godspeed's own, first come, first served within each, and
//! abort-aware: a queued caller that aborts marks its ticket dead, and the permit handoff skips
//! it. A handed-off permit keeps `active` as it is (the releaser left it for the next holder);
//! only a fresh take counts up. Counting both would slowly deadlock the pool at 3 with an empty
//! queue.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;

use gs_engine::turn::abort::Abort;
use parking_lot::Mutex;
use tokio::sync::oneshot;

use super::job_agent::Priority;

/// Background model concurrency for the whole server.
const PERMIT_COUNT: usize = 3;

/// The server's one permit pool.
#[derive(Default)]
pub struct BgLlmSlots(Mutex<Slots>);

#[derive(Default)]
struct Slots {
	active: usize,
	/// Tickets of jobs a learner waits on; they get the next permit.
	waited: VecDeque<Ticket>,
	/// Tickets of godspeed's own jobs.
	own: VecDeque<Ticket>,
	next_ticket: u64,
}

impl Slots {
	fn queue(&mut self, priority: Priority) -> &mut VecDeque<Ticket> {
		match priority {
			Priority::Waited => &mut self.waited,
			Priority::Own => &mut self.own,
		}
	}

	fn next(&mut self) -> Option<Ticket> {
		self.waited.pop_front().or_else(|| self.own.pop_front())
	}
}

struct Ticket {
	id: u64,
	resolve: oneshot::Sender<()>,
	dead: bool,
}

/// The caller aborted while it waited in the queue (TS: an `AbortError`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedAbort;

impl fmt::Display for QueuedAbort {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str("background LLM job aborted while queued for a permit")
	}
}

/// Acquires one permit from the pool. `signal` kills a queued ticket: it marks itself dead and
/// answers `QueuedAbort`; the handoff skips it.
pub async fn acquire_bg_llm_slot(slots: &Arc<BgLlmSlots>, priority: Priority, signal: Option<&Abort>) -> Result<BgLlmPermit, QueuedAbort> {
	let (id, mut granted) = {
		let mut s = slots.0.lock();
		if s.active < PERMIT_COUNT {
			s.active += 1;
			return Ok(BgLlmPermit(slots.clone()));
		}
		let (resolve, granted) = oneshot::channel();
		s.next_ticket += 1;
		let id = s.next_ticket;
		s.queue(priority).push_back(Ticket { id, resolve, dead: false });
		(id, granted)
	};
	let waiting = Waiting { slots, id };
	let aborted = async {
		match signal {
			Some(signal) => signal.aborted().await,
			None => std::future::pending().await,
		}
	};
	tokio::select! {
		biased;
		got = &mut granted => {
			drop(waiting);
			got.map(|()| BgLlmPermit(slots.clone())).map_err(|_| QueuedAbort)
		}
		() = aborted => {
			// Dead first, then a permit that arrived before that is still ours to use or pass on.
			drop(waiting);
			match granted.try_recv() {
				Ok(()) => Ok(BgLlmPermit(slots.clone())),
				Err(_) => Err(QueuedAbort),
			}
		}
	}
}

/// Gives the permit back when dropped (including when its future is dropped or paused on approval).
pub struct BgLlmPermit(Arc<BgLlmSlots>);

impl Drop for BgLlmPermit {
	fn drop(&mut self) {
		let mut s = self.0.0.lock();
		// Handoff: a waiting ticket inherits the permit (active stays); dead tickets are skipped,
		// and so is one whose caller stopped waiting.
		while let Some(next) = s.next() {
			if !next.dead && next.resolve.send(()).is_ok() {
				return;
			}
		}
		s.active -= 1;
	}
}

/// Marks a still-queued ticket dead when its wait ends without the permit.
struct Waiting<'a> {
	slots: &'a BgLlmSlots,
	id: u64,
}

impl Drop for Waiting<'_> {
	fn drop(&mut self) {
		let mut s = self.slots.0.lock();
		let Slots { waited, own, .. } = &mut *s;
		if let Some(ticket) = waited.iter_mut().chain(own.iter_mut()).find(|t| t.id == self.id) {
			ticket.dead = true;
		}
	}
}

#[cfg(test)]
mod tests {
	use std::future::Future;
	use std::sync::atomic::{AtomicUsize, Ordering};

	use tokio::sync::Notify;

	use super::*;

	async fn with_bg_llm_slot<T, F, Fut>(slots: &Arc<BgLlmSlots>, priority: Priority, signal: Option<&Abort>, critical: F) -> Result<T, QueuedAbort>
	where
		F: FnOnce() -> Fut,
		Fut: Future<Output = T>,
	{
		let _permit = acquire_bg_llm_slot(slots, priority, signal).await?;
		Ok(critical().await)
	}

	fn active(slots: &BgLlmSlots) -> usize {
		slots.0.lock().active
	}

	fn queued(slots: &BgLlmSlots) -> usize {
		let s = slots.0.lock();
		s.waited.len() + s.own.len()
	}

	/// Holds a permit until `release` is notified, counting how many run at once.
	async fn hold(slots: Arc<BgLlmSlots>, release: Arc<Notify>, running: Arc<AtomicUsize>, signal: Option<Abort>) -> Result<usize, QueuedAbort> {
		with_bg_llm_slot(&slots, Priority::Own, signal.as_ref(), || async {
			let now = running.fetch_add(1, Ordering::SeqCst) + 1;
			release.notified().await;
			running.fetch_sub(1, Ordering::SeqCst);
			now
		})
		.await
	}

	async fn settle() {
		for _ in 0..20 {
			tokio::task::yield_now().await;
		}
	}

	#[tokio::test]
	async fn three_run_and_the_fourth_waits_for_a_handoff() {
		let slots = Arc::new(BgLlmSlots::default());
		let release = Arc::new(Notify::new());
		let running = Arc::new(AtomicUsize::new(0));
		let tasks: Vec<_> = (0..4).map(|_| gs_base::tasks::spawn("test", hold(slots.clone(), release.clone(), running.clone(), None))).collect();
		settle().await;
		assert_eq!(running.load(Ordering::SeqCst), 3);
		assert_eq!(queued(&slots), 1);
		release.notify_one();
		settle().await;
		assert_eq!(running.load(Ordering::SeqCst), 3, "the waiter inherited the permit");
		assert_eq!(active(&slots), 3, "a handed-off permit does not count up");
		for _ in 0..3 {
			release.notify_one();
			settle().await;
		}
		for task in tasks {
			assert!(task.await.unwrap().unwrap() <= 3);
		}
		assert_eq!(active(&slots), 0);
	}

	#[tokio::test]
	async fn a_job_a_learner_waits_on_goes_before_godspeed_s_own() {
		let slots = Arc::new(BgLlmSlots::default());
		let release = Arc::new(Notify::new());
		let running = Arc::new(AtomicUsize::new(0));
		let holders: Vec<_> = (0..3).map(|_| gs_base::tasks::spawn("test", hold(slots.clone(), release.clone(), running.clone(), None))).collect();
		settle().await;
		let order = Arc::new(Mutex::new(Vec::new()));
		let queue = |name: &'static str, priority| {
			let (slots, order) = (slots.clone(), order.clone());
			gs_base::tasks::spawn("test", async move { with_bg_llm_slot(&slots, priority, None, || async move { order.lock().push(name) }).await })
		};
		let own = [queue("own 1", Priority::Own), queue("own 2", Priority::Own)];
		settle().await;
		let waited = queue("lesson's PDF", Priority::Waited);
		settle().await;
		for _ in 0..3 {
			release.notify_one();
			settle().await;
		}
		for task in holders {
			assert!(task.await.unwrap().is_ok());
		}
		for task in own.into_iter().chain([waited]) {
			assert!(task.await.unwrap().is_ok());
		}
		assert_eq!(*order.lock(), ["lesson's PDF", "own 1", "own 2"]);
		assert_eq!(active(&slots), 0);
	}

	#[tokio::test]
	async fn an_aborted_waiter_is_skipped() {
		let slots = Arc::new(BgLlmSlots::default());
		let release = Arc::new(Notify::new());
		let running = Arc::new(AtomicUsize::new(0));
		let holders: Vec<_> = (0..3).map(|_| gs_base::tasks::spawn("test", hold(slots.clone(), release.clone(), running.clone(), None))).collect();
		settle().await;
		let abort = Abort::new();
		let doomed = gs_base::tasks::spawn("test", hold(slots.clone(), release.clone(), running.clone(), Some(abort.clone())));
		let next = gs_base::tasks::spawn("test", hold(slots.clone(), release.clone(), running.clone(), None));
		settle().await;
		abort.abort();
		assert_eq!(doomed.await.unwrap(), Err(QueuedAbort));
		assert_eq!(QueuedAbort.to_string(), "background LLM job aborted while queued for a permit");
		release.notify_one();
		settle().await;
		assert_eq!(running.load(Ordering::SeqCst), 3, "the live waiter got the permit");
		for _ in 0..3 {
			release.notify_one();
			settle().await;
		}
		for task in holders {
			task.await.unwrap().unwrap();
		}
		next.await.unwrap().unwrap();
		assert_eq!(active(&slots), 0);
		assert_eq!(queued(&slots), 0);
	}

	#[tokio::test]
	async fn an_already_aborted_signal_still_takes_a_free_permit() {
		let slots = Arc::new(BgLlmSlots::default());
		let abort = Abort::new();
		abort.abort();
		assert_eq!(with_bg_llm_slot(&slots, Priority::Own, Some(&abort), || async { 7 }).await, Ok(7));
		assert_eq!(active(&slots), 0);
	}

	#[tokio::test]
	async fn a_dropped_critical_section_gives_its_permit_back() {
		let slots = Arc::new(BgLlmSlots::default());
		let task = gs_base::tasks::spawn("test", {
			let slots = slots.clone();
			async move { with_bg_llm_slot(&slots, Priority::Own, None, std::future::pending::<()>).await }
		});
		settle().await;
		assert_eq!(active(&slots), 1);
		task.abort();
		let _ = task.await;
		assert_eq!(active(&slots), 0);
	}
}
