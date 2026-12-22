//! In-process `ShellLink` bridge for `Mode::Shown`: connects `gs_services`'s `ToShell` messages
//! (menu bar countdown, deadline reminders, teacher-opened pages, and demo/svg requests) directly
//! to GPUI and platform OS integrations without spawning a child server process.

use gpui_kit::App;
use gs_shell_rpc::{DemoResult, ShellLink, ToShell};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::sync::oneshot;

use super::menus::EnsureWindow;
use super::notify;
use crate::frame::window::MainWindow;
use crate::pages::Place;
use crate::route;

/// Creates a live in-process `(ShellLink, receiver)` pair for `Mode::Shown`.
pub(crate) fn open_shell_link() -> (ShellLink, UnboundedReceiver<ToShell>) {
	ShellLink::channel()
}

/// Parses a shell navigation target like `"/space/deadline/dl_1?space=spc_1"` or
/// `"/graph?space=none"` into a typed `Place`.
pub(crate) fn parse_shell_page(raw: &str) -> Place {
	let (path, query) = raw.split_once('?').unwrap_or((raw, ""));
	let space = query.split('&').find_map(|pair| {
		let (key, val) = pair.split_once('=')?;
		(key == "space" && !val.is_empty() && val != "none").then_some(val)
	});
	route::place_of(path, space)
}

enum ProbeJob {
	Demo { html: String, probe: Option<String>, reply: oneshot::Sender<Result<DemoResult, String>> },
	Svg { svg: String, width: u32, height: u32, reply: oneshot::Sender<Result<String, String>> },
}

/// Spawns the GPUI task that reads incoming `ToShell` messages from `rx` and routes them to the
/// window, notifications, headless Wry probes, and macOS menu bar countdown.
pub(crate) fn start(mut rx: UnboundedReceiver<ToShell>, ensure_window: EnsureWindow, cx: &mut App) {
	#[cfg(target_os = "macos")]
	let (action_tx, mut action_rx) = mpsc::unbounded_channel::<super::mac::countdown::CountdownAction>();
	#[cfg(target_os = "macos")]
	{
		let menu_ensure = ensure_window.clone();
		cx.spawn(async move |cx| {
			while let Some(action) = action_rx.recv().await {
				cx.update(|cx| handle_countdown_action(action, &menu_ensure, cx));
			}
		})
		.detach();
	}

	// Run headless Wry demo/SVG probes sequentially on a dedicated task so they never block
	// notifications, window navigation, or menu bar countdown updates.
	let (probe_tx, mut probe_rx) = mpsc::unbounded_channel::<ProbeJob>();
	cx.spawn(async move |cx| {
		while let Some(job) = probe_rx.recv().await {
			match job {
				ProbeJob::Demo { html, probe, reply } => {
					let outcome = crate::browser::headless_probe::run_demo(html, probe, cx).await;
					let _ = reply.send(outcome);
				}
				ProbeJob::Svg { svg, width, height, reply } => {
					let outcome = crate::browser::headless_probe::render_svg(svg, width, height, cx).await;
					let _ = reply.send(outcome);
				}
			}
		}
	})
	.detach();

	cx.spawn(async move |cx| {
		while let Some(msg) = rx.recv().await {
			cx.update(|cx| {
				#[cfg(target_os = "macos")]
				dispatch_mac(msg, &ensure_window, &probe_tx, &action_tx, cx);
				#[cfg(not(target_os = "macos"))]
				dispatch_common(msg, &ensure_window, &probe_tx, cx);
			});
		}
	})
	.detach();
}

#[cfg(target_os = "macos")]
pub(crate) fn handle_countdown_action(action: super::mac::countdown::CountdownAction, ensure_window: &EnsureWindow, cx: &mut App) {
	match action {
		super::mac::countdown::CountdownAction::OpenPage(page) => open_page_in_window(&page, true, ensure_window, cx),
		super::mac::countdown::CountdownAction::OpenWindow => {
			let _ = ensure_window(cx);
		}
		super::mac::countdown::CountdownAction::Quit => cx.quit(),
	}
}

/// Brings the window forward, and takes it to `page` when the learner asked for that page or the
/// window was only opened now. A window that was open already follows the teacher by itself
/// (`frame/follow.rs`), which never leaves unsent words or a running mock.
fn open_page_in_window(page: &str, learner_asked: bool, ensure_window: &EnsureWindow, cx: &mut App) {
	if let Some(MainWindow { frame, made_now, .. }) = ensure_window(cx)
		&& (learner_asked || made_now)
	{
		frame.update(cx, |frame, cx| frame.go(parse_shell_page(page), cx));
	}
}

#[cfg(target_os = "macos")]
fn dispatch_mac(
	msg: ToShell,
	ensure_window: &EnsureWindow,
	probes: &UnboundedSender<ProbeJob>,
	countdown_tx: &UnboundedSender<super::mac::countdown::CountdownAction>,
	cx: &mut App,
) {
	match msg {
		ToShell::MenuBarCountdown { title, rows } => {
			let tx = countdown_tx.clone();
			super::mac::countdown::show(title.as_deref(), &rows, move |action| {
				let _ = tx.send(action);
			});
		}
		ToShell::MenuBarCountdownOff => super::mac::countdown::remove(),
		other => dispatch_common(other, ensure_window, probes, cx),
	}
}

fn dispatch_common(msg: ToShell, ensure_window: &EnsureWindow, probes: &UnboundedSender<ProbeJob>, cx: &mut App) {
	match msg {
		ToShell::Notify { title, body, reply } => {
			// Suppress notifications while the app window is already focused in front of the learner.
			if cx.active_window().is_some() {
				let _ = reply.send(false);
				return;
			}
			notify::show(title, body, move |shown| {
				let _ = reply.send(shown);
			});
		}
		ToShell::ShowWindow { page, learner_asked } => open_page_in_window(&page, learner_asked, ensure_window, cx),
		ToShell::Demo { html, probe, reply } => {
			if let Err(mpsc::error::SendError(ProbeJob::Demo { reply, .. })) = probes.send(ProbeJob::Demo { html, probe, reply }) {
				let _ = reply.send(Err("headless demo runner stopped".to_owned()));
			}
		}
		ToShell::Svg { svg, width, height, reply } => {
			if let Err(mpsc::error::SendError(ProbeJob::Svg { reply, .. })) = probes.send(ProbeJob::Svg { svg, width, height, reply }) {
				let _ = reply.send(Err("headless svg runner stopped".to_owned()));
			}
		}
		ToShell::MenuBarCountdown { .. } | ToShell::MenuBarCountdownOff => {}
	}
}

#[cfg(test)]
mod tests {
	use std::sync::LazyLock;

	use gs_shell_rpc::CountdownRow;

	use super::*;
	use crate::pages::SpacePage;
	use crate::records::feed::tests::RUNTIME;

	#[test]
	fn parses_shell_pages_with_and_without_space_query() {
		assert_eq!(parse_shell_page("/"), Place::NewSpace);
		assert_eq!(parse_shell_page("/space/files?space=spc_1"), Place::Space { id: "spc_1".into(), page: SpacePage::Progress });
		assert_eq!(parse_shell_page("/space/deadline/dl_9?space=spc_1"), Place::Deadline("dl_9".into()));
		assert_eq!(parse_shell_page("/graph?space=none"), Place::Graph);
		assert_eq!(parse_shell_page("/ask"), Place::NewSpace);
		assert_eq!(parse_shell_page("/study"), Place::NewSpace);
		assert_eq!(parse_shell_page("/study/chat_1"), Place::SavedLesson("chat_1".into()));
		assert_eq!(parse_shell_page("/ask/chat_1"), Place::SavedLesson("chat_1".into()));
	}

	#[test]
	fn in_process_shell_link_round_trips_notify_countdown_and_show_window() {
		let rt = LazyLock::force(&RUNTIME);
		rt.block_on(async {
			let (shell, mut rx) = open_shell_link();

			// 1. MenuBarCountdown & MenuBarCountdownOff travel verbatim across the channel.
			let row = CountdownRow { text: "Quiz 2 is tomorrow".into(), page: "/space/deadline/dl_1?space=spc_1".into() };
			shell.send(ToShell::MenuBarCountdown { title: Some("1d".into()), rows: vec![row.clone()] });
			shell.send(ToShell::MenuBarCountdownOff);
			shell.send(ToShell::ShowWindow { page: "/space/files?space=spc_1".into(), learner_asked: true });

			let ToShell::MenuBarCountdown { title, rows } = rx.recv().await.expect("countdown message") else { panic!("expected MenuBarCountdown") };
			assert_eq!(title.as_deref(), Some("1d"));
			assert_eq!(rows, vec![row]);
			assert!(matches!(rx.recv().await.expect("countdown off message"), ToShell::MenuBarCountdownOff));
			let ToShell::ShowWindow { page, learner_asked: true } = rx.recv().await.expect("show window message") else { panic!("expected ShowWindow") };
			assert_eq!(page, "/space/files?space=spc_1");

			// 2. Notify round-trip resolves `shell.notify(...)`.
			let caller = shell.clone();
			let pending = gs_base::tasks::spawn("shell-bridge-notify", async move { caller.notify("Quiz 2 is tomorrow", "Algebra.").await });
			match rx.recv().await.expect("notify message") {
				ToShell::Notify { title, body, reply } => {
					assert_eq!(title, "Quiz 2 is tomorrow");
					assert_eq!(body, "Algebra.");
					reply.send(true).expect("notify waiter alive");
				}
				other => panic!("expected Notify, got {other:?}"),
			}
			assert_eq!(pending.await.unwrap(), Ok(true));
		});
	}
}
