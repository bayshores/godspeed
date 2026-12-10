//! The one way between the services and the screens. The services run on tokio and read files
//! under locks; gpui's views live on the main thread and must never wait for them. Work goes to a
//! tokio thread and its result comes back to the view; events from `app.events` come back the
//! same way. Both arrive through futures that do not care which executor polls them (a tokio
//! `JoinHandle` and a tokio channel), so gpui's own executor awaits them.

use std::sync::Arc;

use gpui_kit::{Context, SharedString, Task};
use gs_base::events::{Event, EventKind, Events};
use gs_base::tasks;

/// Runs `work` on a tokio blocking thread and hands its result to `show` on the view's thread.
/// Dropping the returned task drops a result that has not landed yet, so a view that keeps only
/// its newest read never shows an older one. A panic in `work` arrives as `Err`.
pub(crate) fn read<V, T>(
	cx: &mut Context<V>,
	label: &'static str,
	work: impl FnOnce() -> T + Send + 'static,
	show: impl FnOnce(&mut V, Result<T, String>, &mut Context<V>) + 'static,
) -> Task<()>
where
	V: 'static,
	T: Send + 'static,
{
	let answer = tasks::spawn_blocking(label, work);
	cx.spawn(async move |view, cx| {
		let result = answer.await.map_err(|err| format!("[{label}] {err}"));
		// Err only when the view is gone, and then nobody is left to show it to.
		let _ = view.update(cx, |view, cx| show(view, result, cx));
	})
}

/// Saves `model` (None for the agent's own default) on `chat_id` and as the active agent's sticky
/// default in `agent-folder.json`.
pub(crate) fn set_chat_model<V: 'static>(
	cx: &mut Context<V>,
	app: Arc<gs_services::App>,
	chat_id: SharedString,
	model: Option<SharedString>,
	show: impl FnOnce(&mut V, Result<(), String>, &mut Context<V>) + 'static,
) -> Task<()> {
	let id = chat_id.to_string();
	let picked = model.map(String::from);
	read(cx, "set-chat-model", move || gs_services::workspace::set_chat_model(&app, &id, picked.as_deref()), |view, result, cx| {
		show(view, result.and_then(|saved| saved), cx);
	})
}

/// Saves `effort` (None for the model's own default) on `chat_id` and as the active agent's sticky
/// default in `agent-folder.json`.
pub(crate) fn set_chat_effort<V: 'static>(
	cx: &mut Context<V>,
	app: Arc<gs_services::App>,
	chat_id: SharedString,
	effort: Option<SharedString>,
	show: impl FnOnce(&mut V, Result<(), String>, &mut Context<V>) + 'static,
) -> Task<()> {
	let id = chat_id.to_string();
	let picked = effort.map(String::from);
	read(cx, "set-chat-effort", move || gs_services::workspace::set_chat_effort(&app, &id, picked.as_deref()), |view, result, cx| {
		show(view, result.and_then(|saved| saved), cx);
	})
}

/// Ends the active study plan on `chat_id` without starting a turn, dismissing any open check or
/// unanswered opener so the chat continues as a plain chat.
pub(crate) fn end_chat_plan<V: 'static>(
	cx: &mut Context<V>,
	app: Arc<gs_services::App>,
	chat_id: SharedString,
	show: impl FnOnce(&mut V, Result<(), String>, &mut Context<V>) + 'static,
) -> Task<()> {
	let id = chat_id.to_string();
	read(cx, "end-chat-plan", move || gs_services::turns::chats::end_chat_plan(&app, &id), |view, result, cx| {
		show(view, result.and_then(|ended| ended), cx);
	})
}

/// Runs an async tokio task `work` and hands its result to `show` on the view's thread.
pub(crate) fn run<V, F, T>(
	cx: &mut Context<V>,
	label: &'static str,
	work: F,
	show: impl FnOnce(&mut V, Result<T, String>, &mut Context<V>) + 'static,
) -> Task<()>
where
	V: 'static,
	F: std::future::Future<Output = T> + Send + 'static,
	T: Send + 'static,
{
	let answer = tasks::spawn(label, work);
	cx.spawn(async move |view, cx| {
		let result = answer.await.map_err(|err| format!("[{label}] {err}"));
		let _ = view.update(cx, |view, cx| show(view, result, cx));
	})
}

/// Calls `react` on the view's thread with each event of one of `kinds`, for as long as the view
/// and the returned task live. Subscribe before the first read, so a change during that read is
/// not missed.
pub(crate) fn on_event<V: 'static>(events: &Events, kinds: &'static [EventKind], cx: &mut Context<V>, mut react: impl FnMut(&mut V, Event, &mut Context<V>) + 'static) -> Task<()> {
	let mut events = events.subscribe();
	cx.spawn(async move |view, cx| {
		while let Some(event) = events.recv().await {
			if kinds.contains(&event.kind) && view.update(cx, |view, cx| react(view, event, cx)).is_err() {
				return;
			}
		}
	})
}

/// Saves that run one at a time, in the order they were picked. While one runs, a new pick of the
/// same thing as a waiting save folds into it (the newest value wins), and any other waits in turn.
/// Every save that does not land reaches `failed`, and every one that does reaches `saved`. The
/// view keeps the line for as long as its saves matter.
pub(crate) struct SaveLine<J> {
	running: bool,
	waiting: Vec<J>,
	_task: Task<()>,
}

impl<J> Default for SaveLine<J> {
	fn default() -> Self {
		Self { running: false, waiting: Vec::new(), _task: Task::ready(()) }
	}
}

/// How a view runs its jobs through a line: where the line is, the job itself (a save, or a read
/// that answers `T`), how a new pick folds into a waiting job of the same thing (handing it back
/// when they are different things), and who hears a job that landed or did not. `more` tells
/// whether jobs still wait, so a view can leave putting things right until the line settles.
pub(crate) struct SaveWork<V, J, T> {
	pub(crate) label: &'static str,
	pub(crate) line: fn(&mut V) -> &mut SaveLine<J>,
	pub(crate) save: fn(&J) -> Result<T, String>,
	pub(crate) fold: fn(&mut J, J) -> Option<J>,
	pub(crate) saved: fn(&mut V, J, T, bool, &mut Context<V>),
	pub(crate) failed: fn(&mut V, J, String, bool, &mut Context<V>),
}

impl<V, J, T> Clone for SaveWork<V, J, T> {
	fn clone(&self) -> Self {
		*self
	}
}

impl<V, J, T> Copy for SaveWork<V, J, T> {}

impl<J: Clone + Send + 'static> SaveLine<J> {
	/// Runs `job` now, or once the jobs before it end.
	pub(crate) fn push<V: 'static, T: Send + 'static>(&mut self, job: J, work: SaveWork<V, J, T>, cx: &mut Context<V>) {
		if self.running {
			let mut job = Some(job);
			for waiting in &mut self.waiting {
				job = job.and_then(|job| (work.fold)(waiting, job));
			}
			self.waiting.extend(job);
			return;
		}
		self.running = true;
		let ran = job.clone();
		self._task = read(cx, work.label, move || (work.save)(&ran), move |view, result, cx| {
			let line = (work.line)(view);
			line.running = false;
			let more = !line.waiting.is_empty();
			match result.and_then(|answer| answer) {
				Ok(answer) => (work.saved)(view, job, answer, more, cx),
				Err(why) => (work.failed)(view, job, why, more, cx),
			}
			let line = (work.line)(view);
			if !line.running && !line.waiting.is_empty() {
				let next = line.waiting.remove(0);
				line.push(next, work, cx);
			}
		});
	}
}

#[cfg(test)]
mod tests {
	use std::sync::{Arc, Mutex};
	use std::time::Duration;

	use gpui_kit::{AppContext as _, TestAppContext};

	use super::*;

	/// A save that waits a little, writes its number, and fails for 2. Numbers with the same tens
	/// save the same thing.
	type Job = (Arc<Mutex<Vec<u32>>>, u32);

	#[derive(Default)]
	struct Saver {
		line: SaveLine<Job>,
		failures: Vec<(String, bool)>,
	}

	const WORK: SaveWork<Saver, Job, ()> = SaveWork {
		label: "test-save",
		line: |saver| &mut saver.line,
		save: |(written, n)| {
			std::thread::sleep(Duration::from_millis(40));
			written.lock().map_err(|err| err.to_string())?.push(*n);
			if *n == 2 { Err("two is refused".to_owned()) } else { Ok(()) }
		},
		fold: |waiting, job| {
			if waiting.1 / 10 != job.1 / 10 {
				return Some(job);
			}
			*waiting = job;
			None
		},
		saved: |_, _, (), _, _| {},
		failed: |saver, (_, n), why, more, _| saver.failures.push((format!("{n}: {why}"), more)),
	};

	/// Quick picks: the first saves at once and is refused, 13 takes the place of 11 in the wait
	/// while 21 waits beside it, and the refusal is heard along with the fact that picks still wait.
	#[gpui_kit::test]
	async fn saves_go_one_at_a_time_and_the_newest_waiting_one_saves_next(cx: &mut TestAppContext) {
		std::sync::LazyLock::force(&crate::records::feed::tests::RUNTIME);
		cx.executor().allow_parking();
		let written = Arc::new(Mutex::new(Vec::new()));
		let saver = cx.new(|_| Saver::default());
		saver.update(cx, |saver, cx| {
			for n in [2, 11, 21, 13] {
				saver.line.push((written.clone(), n), WORK, cx);
			}
		});
		for _ in 0..200 {
			if saver.read_with(cx, |saver, _| !saver.line.running && saver.line.waiting.is_empty()) {
				break;
			}
			std::thread::sleep(Duration::from_millis(10));
			cx.run_until_parked();
		}
		assert_eq!(*written.lock().unwrap(), [2, 13, 21]);
		saver.read_with(cx, |saver, _| assert_eq!(saver.failures, [("2: two is refused".to_owned(), true)]));
	}
}
