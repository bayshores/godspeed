//! Questions sent to the agent that wait for its answer by key: a request id, a session being
//! opened, a model list, a sign-in. The connection's reader settles them as answers come.

use std::collections::HashMap;
use std::future::Future;
use std::hash::Hash;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};

use parking_lot::Mutex;
use tokio::sync::oneshot;

type Answer<T> = Result<T, String>;

type Waiting<K, T> = HashMap<K, oneshot::Sender<Answer<T>>>;

/// A waiting answer for `key`. Dropping it before settlement removes its waiter from `Pending`.
pub(crate) struct Ask<K: Eq + Hash, T> {
	rx: oneshot::Receiver<Answer<T>>,
	waiting: Arc<Mutex<Result<Waiting<K, T>, String>>>,
	key: Option<K>,
}

impl<K: Eq + Hash, T> Ask<K, T> {
	/// Cancels the waiter synchronously, returning any answer that arrived just before cancellation.
	pub fn cancel(&mut self) -> Option<Answer<T>> {
		self.rx.close();
		if let Some(key) = self.key.take()
			&& let Ok(waiting) = self.waiting.lock().as_mut()
			&& waiting.get(&key).is_some_and(oneshot::Sender::is_closed)
		{
			waiting.remove(&key);
		}
		self.rx.try_recv().ok()
	}
}

impl<K: Eq + Hash + Unpin, T> Future for Ask<K, T> {
	type Output = Result<Answer<T>, oneshot::error::RecvError>;

	fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
		let this = self.get_mut();
		match Pin::new(&mut this.rx).poll(cx) {
			Poll::Ready(out) => {
				this.key = None;
				Poll::Ready(out)
			}
			Poll::Pending => Poll::Pending,
		}
	}
}

impl<K: Eq + Hash, T> Drop for Ask<K, T> {
	fn drop(&mut self) {
		let _ = self.cancel();
	}
}

/// Once closed, every ask still waiting fails with why, and so does every later ask, so none
/// waits on an answer that cannot come.
pub(crate) struct Pending<K, T> {
	/// Err with why once closed.
	waiting: Arc<Mutex<Result<Waiting<K, T>, String>>>,
	next: AtomicU64,
}

impl<K: Eq + Hash, T> Pending<K, T> {
	pub fn new() -> Pending<K, T> {
		Pending { waiting: Arc::new(Mutex::new(Ok(HashMap::new()))), next: AtomicU64::new(1) }
	}

	/// A number no earlier call gave, counting from 1.
	pub fn next_id(&self) -> u64 {
		self.next.fetch_add(1, Ordering::Relaxed)
	}

	/// Waits for the answer to `key`, or fails at once when closed.
	pub fn ask(&self, key: K) -> Result<Ask<K, T>, String>
	where
		K: Clone,
	{
		let (tx, rx) = oneshot::channel();
		self.waiting.lock().as_mut().map_err(|why| why.clone())?.insert(key.clone(), tx);
		Ok(Ask { rx, waiting: self.waiting.clone(), key: Some(key) })
	}

	/// Removes and returns the waiter for `key`, if one is still waiting.
	pub fn take_waiter(&self, key: &K) -> Option<oneshot::Sender<Answer<T>>> {
		self.waiting.lock().as_mut().ok()?.remove(key)
	}

	/// Gives the ask waiting on `key` its answer; false when none waits.
	pub fn settle(&self, key: &K, answer: Answer<T>) -> bool {
		let Some(tx) = self.take_waiter(key) else { return false };
		// Whoever asked may have stopped waiting.
		let _ = tx.send(answer);
		true
	}

	pub fn close(&self, why: &str) {
		let waiting = std::mem::replace(&mut *self.waiting.lock(), Err(why.to_owned()));
		for (_, tx) in waiting.into_iter().flatten() {
			let _ = tx.send(Err(why.to_owned()));
		}
	}

	#[cfg(test)]
	pub fn len(&self) -> usize {
		self.waiting.lock().as_ref().map_or(0, HashMap::len)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[tokio::test]
	async fn each_ask_gets_its_own_answer_once() {
		let pending = Pending::<u64, &str>::new();
		let (one, two) = (pending.next_id(), pending.next_id());
		assert_eq!((one, two), (1, 2));
		let (first, second) = (pending.ask(one).unwrap(), pending.ask(two).unwrap());
		assert!(pending.settle(&two, Err("refused".to_owned())));
		assert!(pending.settle(&one, Ok("yes")));
		assert!(!pending.settle(&one, Ok("again")), "an answered ask waits no more");
		assert_eq!((first.await.unwrap(), second.await.unwrap()), (Ok("yes"), Err("refused".to_owned())));
	}

	#[tokio::test]
	async fn closing_fails_waiting_asks_and_an_ask_after_it_fails_at_once() {
		let pending = Pending::<u64, ()>::new();
		let waiting = pending.ask(1).unwrap();
		pending.close("it stopped");
		assert_eq!(waiting.await.unwrap(), Err("it stopped".to_owned()));
		assert_eq!(pending.ask(2).err(), Some("it stopped".to_owned()));
		assert!(!pending.settle(&2, Ok(())), "no answer is taken once closed");
	}

	#[tokio::test]
	async fn dropping_an_unsettled_ask_removes_its_waiter() {
		let pending = Pending::<u64, &str>::new();
		let ask = pending.ask(1).unwrap();
		assert_eq!(pending.len(), 1);
		drop(ask);
		assert_eq!(pending.len(), 0);
		assert!(!pending.settle(&1, Ok("late")));

		// Dropping an older ask never removes a newer waiter registered on the same key.
		let old = pending.ask(2).unwrap();
		let fresh = pending.ask(2).unwrap();
		drop(old);
		assert_eq!(pending.len(), 1);
		assert!(pending.settle(&2, Ok("fresh")));
		assert_eq!(fresh.await.unwrap(), Ok("fresh"));
		assert_eq!(pending.len(), 0);

		// Cancelling after settlement recovers the buffered answer without leaking.
		let mut raced = pending.ask(3).unwrap();
		assert!(pending.settle(&3, Ok("just in time")));
		assert_eq!(raced.cancel(), Some(Ok("just in time")));
		assert_eq!(pending.len(), 0);
	}
}
