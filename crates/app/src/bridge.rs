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
