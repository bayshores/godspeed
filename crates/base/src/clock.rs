//! The app clock: `Date.now()` and every timer go through here, so tests can fix the start time
//! and jump ahead.
//!
//! - `GODSPEED_CONTRACT_NOW` (an ISO time) starts the clock there; it then ticks in real time.
//! - `GODSPEED_CONTRACT_CLOCK_FILE` names a file holding the total ms advanced so far. When it
//!   grows, the clock moves on by the difference, every sleep that is now due ends at once in due
//!   order, and the number is written to `<file>.applied`.
//!
//! Use `sleep`/`sleep_until` instead of tokio's timers and `now_ms` instead of `SystemTime`
//! (clippy.toml refuses the others), or a jump would not reach that timer.
//!
//! A test that must draw the same on any day and any Mac holds its own thread's clock still, in
//! UTC (`hold_on_this_thread`), so the tests beside it keep the real one.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use tokio::sync::oneshot;

struct Clock {
	/// Fake time minus real time, in ms.
	offset: AtomicI64,
	seq: AtomicU64,
	/// Every pending sleep by (due time, start order), told to look again after a jump.
	sleepers: Mutex<BTreeMap<(i64, u64), oneshot::Sender<()>>>,
}

static CLOCK: LazyLock<Clock> = LazyLock::new(|| Clock { offset: AtomicI64::new(0), seq: AtomicU64::new(0), sleepers: Mutex::new(BTreeMap::new()) });

#[expect(clippy::disallowed_methods, reason = "the app clock reads the system time here and nowhere else")]
fn real_ms() -> i64 {
	std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// `Date.now()`.
pub fn now_ms() -> i64 {
	#[cfg(any(test, feature = "test-support"))]
	if let Some(held) = HELD.with(std::cell::Cell::get) {
		return held;
	}
	real_ms() + CLOCK.offset.load(Ordering::SeqCst)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
	/// The time `now_ms` gives on this thread while a test holds it.
	static HELD: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
}

/// Holds this thread's clock at `at`, read in UTC (`time::local`), until the returned hold drops.
#[cfg(any(test, feature = "test-support"))]
pub fn hold_on_this_thread(at: i64) -> HeldClock {
	HeldClock(HELD.with(|held| held.replace(Some(at))))
}

/// Whether this thread's clock is held, so its local time is read in UTC and frame timers stay still.
#[cfg(any(test, feature = "test-support"))]
pub fn held() -> bool {
	HELD.with(std::cell::Cell::get).is_some()
}

/// A held clock; dropped, it gives the thread back the clock it had.
#[cfg(any(test, feature = "test-support"))]
pub struct HeldClock(Option<i64>);

#[cfg(any(test, feature = "test-support"))]
impl Drop for HeldClock {
	fn drop(&mut self) {
		HELD.with(|held| held.set(self.0));
	}
}

/// Reads `GODSPEED_CONTRACT_NOW` and starts watching `GODSPEED_CONTRACT_CLOCK_FILE`. Called once
/// at start-up, inside the runtime.
pub fn init_from_env() -> Result<(), String> {
	if let Ok(iso) = std::env::var("GODSPEED_CONTRACT_NOW") {
		let start = crate::time::parse_date(&iso).ok_or_else(|| format!("bad GODSPEED_CONTRACT_NOW: {iso}"))?;
		CLOCK.offset.store(start - real_ms(), Ordering::SeqCst);
		if let Ok(file) = std::env::var("GODSPEED_CONTRACT_CLOCK_FILE") {
			crate::tasks::detach("clock", watch_clock_file(PathBuf::from(file)));
		}
	}
	Ok(())
}

/// Moves the clock on by `by_ms`, or back when it is negative, and wakes every sleeper in due order
/// to check again.
pub fn advance(by_ms: i64) {
	CLOCK.offset.fetch_add(by_ms, Ordering::SeqCst);
	let woken = std::mem::take(&mut *CLOCK.sleepers.lock());
	for (_, tx) in woken {
		let _ = tx.send(());
	}
}

/// `setTimeout`'s delay: below 1 ms or above 2^31-1 ms counts as 1. It never takes longer than that,
/// also when the computer's clock is set back meanwhile.
pub async fn sleep(ms: i64) {
	let delay = if (1..=2_147_483_647).contains(&ms) { ms } else { 1 };
	wait(now_ms() + delay, delay).await;
}

/// `work`'s output, or None when it takes longer than `ms`.
pub async fn within<T>(ms: i64, work: impl Future<Output = T>) -> Option<T> {
	tokio::select! {
		out = work => Some(out),
		() = sleep(ms) => None,
	}
}

/// The longest one timer runs before the clock is read again. A timer stands still while the
/// computer sleeps, so one for a whole day would end days late.
const LONGEST_TIMER_MS: i64 = 10 * 60_000;

/// How long the next timer runs with `left` ms to wait.
fn timer(left: i64) -> Duration {
	Duration::from_millis(left.clamp(0, LONGEST_TIMER_MS) as u64)
}

/// Ends once the app clock reaches `due` (ms since the epoch). For a time of day only: with the
/// computer's clock set back, it is that much further off. A wait of some length is a `sleep`.
pub async fn sleep_until(due: i64) {
	wait(due, i64::MAX).await;
}

/// Ends once the app clock reaches `due`, or once timers of `longest` ms in all ran to their end.
#[expect(clippy::disallowed_methods, reason = "the app clock's own sleep, which every other wait goes through")]
async fn wait(due: i64, mut longest: i64) {
	loop {
		let (tx, rx) = oneshot::channel();
		let key = (due, CLOCK.seq.fetch_add(1, Ordering::SeqCst));
		// Registered before reading the clock, so a jump in between still wakes this sleep.
		CLOCK.sleepers.lock().insert(key, tx);
		let _registered = Registered(key);
		let left = longest.min(due - now_ms());
		if left <= 0 {
			return;
		}
		let run = timer(left);
		tokio::select! {
			() = tokio::time::sleep(run) => longest -= run.as_millis() as i64,
			_ = rx => {}
		}
	}
}

/// Drops a sleeper's entry when its sleep ends or is cancelled.
struct Registered((i64, u64));

impl Drop for Registered {
	fn drop(&mut self) {
		CLOCK.sleepers.lock().remove(&self.0);
	}
}

#[expect(clippy::disallowed_methods, reason = "the clock file is polled in real time, since it is what moves the app clock")]
async fn watch_clock_file(file: PathBuf) {
	let applied_file = PathBuf::from(format!("{}.applied", file.display()));
	let mut applied = 0.0;
	loop {
		tokio::time::sleep(Duration::from_millis(20)).await;
		let Ok(text) = std::fs::read_to_string(&file) else { continue };
		let Ok(total) = crate::text::trim(&text).parse::<f64>() else { continue };
		if !total.is_finite() || total <= applied {
			continue;
		}
		advance((total - applied) as i64);
		applied = total;
		if let Err(err) = std::fs::write(&applied_file, gs_json::js_number(total)) {
			eprintln!("[clock] could not write {}: {err}", applied_file.display());
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[tokio::test]
	#[expect(clippy::disallowed_methods, reason = "real waits, so the woken tasks get to run")]
	async fn a_jump_ends_due_sleeps_in_order_and_keeps_later_ones() {
		let order = std::sync::Arc::new(Mutex::new(Vec::new()));
		let start = now_ms();
		let mut tasks = Vec::new();
		for (name, delay) in [("b", 60_000), ("a", 30_000), ("late", 3_600_000)] {
			let order = order.clone();
			tasks.push(crate::tasks::spawn("test", async move {
				sleep(delay).await;
				order.lock().push(name);
			}));
		}
		tokio::time::sleep(Duration::from_millis(20)).await;
		advance(61_000);
		tokio::time::sleep(Duration::from_millis(50)).await;
		assert_eq!(*order.lock(), ["a", "b"]);
		assert!(now_ms() - start >= 61_000);
		advance(3_600_000);
		for t in tasks {
			t.await.unwrap();
		}
		assert_eq!(*order.lock(), ["a", "b", "late"]);
		assert!(CLOCK.sleepers.lock().is_empty());
	}

	#[test]
	fn a_long_wait_reads_the_clock_again_every_ten_minutes() {
		assert_eq!(timer(24 * 60 * 60_000), Duration::from_secs(600));
		assert_eq!(timer(5_000), Duration::from_secs(5));
	}

	#[test]
	fn a_held_clock_stays_on_its_thread_reads_in_utc_and_lets_go_when_dropped() {
		let at = crate::time::parse_date("2026-12-11T23:20:00Z").unwrap();
		{
			let _held = hold_on_this_thread(at);
			assert_eq!(now_ms(), at);
			assert_eq!(crate::time::local(at).hour(), 23, "a held clock reads its local time in UTC");
			let other = std::thread::spawn(now_ms).join().unwrap();
			assert_ne!(other, at, "another thread kept the real clock");
		}
		assert_ne!(now_ms(), at, "the thread has its real clock back");
		assert!(!held());
	}
}
