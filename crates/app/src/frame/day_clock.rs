//! The clock the pages count from. It moves on when some words on screen change, and a new local
//! day or time zone has what was read for the old one read again.

use gpui_kit::{Context, Task};
use gs_base::clock;

use super::Frame;
use crate::derive::time_left::{LocalDay, clock_step, next_wake};

/// What the frame's time moves on by.
pub(super) struct DayClock {
	/// The local day and time zone what is on screen was read for.
	local_day: LocalDay,
	/// When some words on screen next change (`next_wake`).
	next_change: i64,
	pub(super) wait: Option<Task<()>>,
}

impl DayClock {
	pub(super) fn at(now: i64) -> DayClock {
		DayClock { local_day: LocalDay::at(now), next_change: now, wait: None }
	}
}

impl Frame {
	/// Moves the time on, and sets the clock for the next change of any words the pages count.
	pub(super) fn tick(&mut self, cx: &mut Context<Self>) {
		let before = std::mem::replace(&mut self.now, clock::now_ms());
		let local_day = LocalDay::at(self.now);
		if self.clock.local_day != local_day {
			// Kept before the reads, since the deadlines tick again as they land.
			self.clock.local_day = local_day;
			self.feed.update(cx, |feed, cx| feed.read_day(cx));
			self.deadline_detail.update(cx, |page, cx| page.reload_shown(cx));
		}
		let dues: Vec<i64> = self.feed.read(cx).data().deadlines.ready().map(|deadlines| deadlines.open.iter().filter_map(|deadline| deadline.due_ms).collect()).unwrap_or_default();
		// The teacher's note about an exam ends with it, which the read of its space decides.
		if dues.iter().any(|&due| before < due && due <= self.now) {
			self.feed.update(cx, |feed, cx| feed.read_day(cx));
		}
		self.clock.next_change = next_wake(&dues, self.now);
		// A held clock never moves; waiting on it would re-arm a 1 ms timer in a tight loop.
		#[cfg(test)]
		if clock::held() {
			self.clock.wait = None;
			return;
		}
		self.clock.wait = Some(cx.spawn(async move |frame, cx| {
			loop {
				let Ok(wait) = frame.read_with(cx, |frame, _| clock_step(frame.clock.next_change, clock::now_ms())) else { return };
				cx.background_executor().timer(wait).await;
				// The frame is gone only once its window has closed, and then nothing is left to draw.
				if frame.update(cx, Frame::catch_up).unwrap_or(true) {
					return;
				}
			}
		}));
	}

	/// Ticks when the planned change has passed, or the local day or time zone is another one, and
	/// says whether it did. The time stays as it is otherwise, since pages are built again when it
	/// moves. With no clock set, as when a test froze it, nothing moves.
	pub(super) fn catch_up(&mut self, cx: &mut Context<Self>) -> bool {
		let now = clock::now_ms();
		let behind = self.clock.wait.is_some() && (now >= self.clock.next_change || self.clock.local_day != LocalDay::at(now));
		if behind {
			self.tick(cx);
			cx.notify();
		}
		behind
	}
}

#[cfg(all(test, target_os = "macos"))]
pub(super) mod tests {
	use std::time::Duration;

	use gpui_kit::{App, AppContext as _, HeadlessAppContext, px, size};
	use gs_base::time::{DAY_MS, parse_date};
	use gs_json::json;

	use super::*;
	use crate::headless;
	use crate::pages::Place;
	use crate::records::Read;
	use crate::records::feed::{Snapshot, tests::scratch_app};

	#[test]
	fn a_window_back_in_front_moves_the_time_on_only_when_the_words_have_changed() {
		let moment = |text: &str| parse_date(text).unwrap();
		let opened = moment("2026-12-15T10:00:00Z");
		let _opened = clock::hold_on_this_thread(opened);
		let mut cx = headless::context();
		let (window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| {
			let since = cx.background_executor().now();
			cx.new(|cx| Frame::fixed(Snapshot::waiting(since), window, cx))
		});
		// A held clock sets no wait, so the test stands one in for the wait the Mac slept through.
		let mut back = |waiting: bool| {
			cx.update_window(window, |_, window, cx| {
				frame.update(cx, |frame, cx| {
					frame.clock.wait = waiting.then(|| Task::ready(()));
					frame.window_switched(window, cx);
					frame.now
				})
			})
			.unwrap()
		};
		let _soon = clock::hold_on_this_thread(moment("2026-12-15T11:00:00Z"));
		assert_eq!(back(true), opened, "no words changed within the hour");
		let slept = moment("2026-12-18T09:00:00Z");
		let _slept = clock::hold_on_this_thread(slept);
		assert_eq!(back(false), opened, "a frozen clock stays");
		assert_eq!(back(true), slept);
	}

	#[test]
	fn a_new_day_reads_the_deadlines_and_the_open_deadline_page_again() {
		let (_scratch, app) = scratch_app();
		let space = app.stores.spaces.create_space(&json!({ "name": "Wave Optics" })).unwrap()["id"].str_or_empty().to_owned();
		let exam = app.stores.spaces.add_deadline(&space, &json!({ "kind": "exam", "name": "Final", "date": "2099-03-02" })).unwrap()["id"].str_or_empty().to_owned();
		let mut cx = headless::context();
		cx.allow_parking();
		let (_window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| cx.new(|cx| Frame::new(app, window, cx)));
		until(&mut cx, "the window to open on its first place", |cx| !frame.read(cx).opening && frame.read(cx).feed.read(cx).data().deadlines.ready().is_some());
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Deadline(exam.into()), cx)));
		let page = cx.update(|cx| frame.read(cx).deadline_detail.clone());
		until(&mut cx, "the deadline's page", |cx| page.read(cx).record.ready().is_some());

		let before = cx.update(|cx| {
			page.update(cx, |page, _| page.record = Read::Failed("yesterday's read".to_owned()));
			frame.update(cx, |frame, cx| {
				let before = frame.feed.read(cx).versions();
				assert!(!frame.catch_up(cx), "it is still the same day");
				frame.clock.local_day = LocalDay::at(frame.now - DAY_MS);
				assert!(frame.catch_up(cx));
				before
			})
		});
		until(&mut cx, "the new day's reads", |cx| {
			let after = frame.read(cx).feed.read(cx).versions();
			after.deadlines > before.deadlines && after.progress > before.progress && page.read(cx).record.ready().is_some()
		});
	}

	/// The teacher's note about an exam is left out of what is read once the exam is over.
	#[test]
	fn a_deadline_whose_moment_passes_has_its_space_read_again() {
		let (_scratch, app) = scratch_app();
		let space = app.stores.spaces.create_space(&json!({ "name": "Wave Optics" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores.spaces.add_deadline(&space, &json!({ "kind": "exam", "name": "Midterm", "date": "2020-03-02", "time": "14:00" })).unwrap();
		let mut cx = headless::context();
		cx.allow_parking();
		let (_window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| cx.new(|cx| Frame::new(app, window, cx)));
		until(&mut cx, "the window to open on its first place", |cx| !frame.read(cx).opening && frame.read(cx).feed.read(cx).data().deadlines.ready().is_some());
		let due = cx.update(|cx| frame.read(cx).feed.read(cx).data().deadlines.ready().unwrap().open[0].due_ms).expect("the exam has its moment");

		let tick_from = |cx: &mut HeadlessAppContext, before: i64| {
			cx.update(|cx| {
				frame.update(cx, |frame, cx| {
					let progress = frame.feed.read(cx).versions().progress;
					frame.now = before;
					frame.tick(cx);
					progress
				})
			})
		};
		let read = tick_from(&mut cx, due - 1);
		until(&mut cx, "the space's read", |cx| frame.read(cx).feed.read(cx).versions().progress > read);
		let read = tick_from(&mut cx, due);
		for _ in 0..20 {
			cx.run_until_parked();
			std::thread::sleep(Duration::from_millis(5));
		}
		assert_eq!(cx.update(|cx| frame.read(cx).feed.read(cx).versions().progress), read, "a moment passed before was read for again");
	}

	pub(crate) fn until(cx: &mut HeadlessAppContext, what: &str, done: impl Fn(&App) -> bool) {
		for _ in 0..200 {
			cx.background_executor.advance_clock(Duration::from_millis(20));
			cx.run_until_parked();
			if cx.update(|cx| done(cx)) {
				return;
			}
			std::thread::sleep(Duration::from_millis(10));
		}
		panic!("waited for {what}");
	}
}
