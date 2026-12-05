//! In-process `ShellLink` bridge for `Mode::Shown`: connects `gs_services`'s `ToShell` messages
//! (menu bar countdown, deadline reminders, teacher-opened pages, and demo/svg requests) directly
//! to GPUI and platform OS integrations without spawning a child server process.

use std::io::{self, Write};
use std::sync::Arc;

use gpui_kit::App;
use gs_shell_rpc::{DemoOutcome, ShellLink, SvgOutcome, ToServer, ToShell, read_lines};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use super::menus::EnsureWindow;
use super::notify;
use crate::pages::Place;
use crate::route;

/// `Write` adapter feeding line-delimited JSON written by `ShellLink::send` into an unbounded
/// tokio channel, flushing complete `\n`-terminated chunks immediately.
struct ChannelWriter {
	tx: UnboundedSender<Vec<u8>>,
	buf: Vec<u8>,
}

impl Write for ChannelWriter {
	fn write(&mut self, data: &[u8]) -> io::Result<usize> {
		self.buf.extend_from_slice(data);
		while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
			let line: Vec<u8> = self.buf.drain(..=pos).collect();
			let _ = self.tx.send(line);
		}
		Ok(data.len())
	}

	fn flush(&mut self) -> io::Result<()> {
		if !self.buf.is_empty() {
			let rest = std::mem::take(&mut self.buf);
			let _ = self.tx.send(rest);
		}
		Ok(())
	}
}

/// Creates a live in-process `(ShellLink, receiver)` pair for `Mode::Shown`.
pub(crate) fn open_shell_link() -> (ShellLink, UnboundedReceiver<Vec<u8>>) {
	let (tx, rx) = mpsc::unbounded_channel();
	let link = ShellLink::new(ChannelWriter { tx, buf: Vec::new() });
	(link, rx)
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
	Demo { id: u64, html: String, probe: Option<String> },
	Svg { id: u64, svg: String, width: u32, height: u32 },
}

/// Spawns the GPUI task that reads incoming `ToShell` messages from `rx` and routes them to the
/// window, notifications, headless Wry probes, and macOS menu bar countdown.
pub(crate) fn start(app: Arc<gs_services::App>, mut rx: UnboundedReceiver<Vec<u8>>, ensure_window: EnsureWindow, cx: &mut App) {
	let Some(shell) = app.shell.clone() else { return };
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
	let probe_shell = shell.clone();
	cx.spawn(async move |cx| {
		while let Some(job) = probe_rx.recv().await {
			match job {
				ProbeJob::Demo { id, html, probe } => {
					let outcome = match crate::browser::headless_probe::run_demo(html, probe, cx).await {
						Ok(result) => DemoOutcome::Result(result),
						Err(err) => DemoOutcome::Error(err),
					};
					probe_shell.receive(ToServer::DemoDone { id, outcome });
				}
				ProbeJob::Svg { id, svg, width, height } => {
					let outcome = match crate::browser::headless_probe::render_svg(svg, width, height, cx).await {
						Ok(png) => SvgOutcome::Png(png),
						Err(err) => SvgOutcome::Error(err),
					};
					probe_shell.receive(ToServer::SvgDone { id, outcome });
				}
			}
		}
	})
	.detach();

	cx.spawn(async move |cx| {
		while let Some(line) = rx.recv().await {
			for parsed in read_lines::<ToShell>(&line[..]) {
				match parsed {
					Ok(msg) => {
						#[cfg(target_os = "macos")]
						let tx = action_tx.clone();
						let probes = probe_tx.clone();
						cx.update(|cx| {
							#[cfg(target_os = "macos")]
							dispatch_message(msg, &shell, &ensure_window, &probes, Some(tx), cx);
							#[cfg(not(target_os = "macos"))]
							dispatch_message(msg, &shell, &ensure_window, &probes, cx);
						});
					}
					Err(err) => eprintln!("[shell-bridge] ignoring malformed message: {err}"),
				}
			}
		}
	})
	.detach();
}

#[cfg(target_os = "macos")]
fn handle_countdown_action(action: super::mac::countdown::CountdownAction, ensure_window: &EnsureWindow, cx: &mut App) {
	match action {
		super::mac::countdown::CountdownAction::OpenPage(page) => open_page_in_window(&page, ensure_window, cx),
		super::mac::countdown::CountdownAction::OpenWindow => {
			let _ = ensure_window(cx);
		}
		super::mac::countdown::CountdownAction::Quit => cx.quit(),
	}
}

fn open_page_in_window(page: &str, ensure_window: &EnsureWindow, cx: &mut App) {
	let target = parse_shell_page(page);
	if let Some((window, frame)) = ensure_window(cx) {
		let _ = window.update(cx, |_, _, cx| {
			frame.update(cx, |frame, cx| frame.go(target, cx));
		});
	}
}

#[cfg(target_os = "macos")]
fn dispatch_message(
	msg: ToShell,
	shell: &ShellLink,
	ensure_window: &EnsureWindow,
	probes: &UnboundedSender<ProbeJob>,
	countdown_tx: Option<UnboundedSender<super::mac::countdown::CountdownAction>>,
	cx: &mut App,
) {
	match msg {
		ToShell::MenuBarCountdown { title, rows } => {
			if let Some(tx) = countdown_tx {
				super::mac::countdown::show(title.as_deref(), &rows, move |action| {
					let _ = tx.send(action);
				});
			}
		}
		ToShell::MenuBarCountdownOff => super::mac::countdown::remove(),
		other => dispatch_common(other, shell, ensure_window, probes, cx),
	}
}

#[cfg(not(target_os = "macos"))]
fn dispatch_message(msg: ToShell, shell: &ShellLink, ensure_window: &EnsureWindow, probes: &UnboundedSender<ProbeJob>, cx: &mut App) {
	match msg {
		ToShell::MenuBarCountdown { .. } | ToShell::MenuBarCountdownOff => {}
		other => dispatch_common(other, shell, ensure_window, probes, cx),
	}
}

fn dispatch_common(msg: ToShell, shell: &ShellLink, ensure_window: &EnsureWindow, probes: &UnboundedSender<ProbeJob>, cx: &mut App) {
	match msg {
		ToShell::Notify { id, title, body } => {
			// Suppress notifications while the app window is already focused in front of the learner.
			if cx.active_window().is_some() {
				shell.receive(ToServer::NotifyDone { id, shown: false });
				return;
			}
			let reply = shell.clone();
			notify::show(title, body, move |shown| {
				reply.receive(ToServer::NotifyDone { id, shown });
			});
		}
		ToShell::ShowWindow { page } => open_page_in_window(&page, ensure_window, cx),
		ToShell::Demo { id, html, probe } => {
			if probes.send(ProbeJob::Demo { id, html, probe }).is_err() {
				shell.receive(ToServer::DemoDone { id, outcome: DemoOutcome::Error("headless demo runner stopped".to_owned()) });
			}
		}
		ToShell::Svg { id, svg, width, height } => {
			if probes.send(ProbeJob::Svg { id, svg, width, height }).is_err() {
				shell.receive(ToServer::SvgDone { id, outcome: SvgOutcome::Error("headless svg runner stopped".to_owned()) });
			}
		}
		ToShell::Ready | ToShell::LoginOk { .. } | ToShell::AgentFolder { .. } | ToShell::MenuBarCountdown { .. } | ToShell::MenuBarCountdownOff => {}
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
		assert_eq!(parse_shell_page("/"), Place::Home);
		assert_eq!(parse_shell_page("/space/files?space=spc_1"), Place::Space { id: "spc_1".into(), page: SpacePage::Files });
		assert_eq!(parse_shell_page("/space/deadline/dl_9?space=spc_1"), Place::Deadline("dl_9".into()));
		assert_eq!(parse_shell_page("/graph?space=none"), Place::Graph);
		assert_eq!(parse_shell_page("/ask"), Place::Study(None));
		assert_eq!(parse_shell_page("/study"), Place::Study(None));
	}

	#[test]
	fn in_process_shell_link_round_trips_notify_countdown_and_show_window() {
		let rt = LazyLock::force(&RUNTIME);
		rt.block_on(async {
			let (shell, mut rx) = open_shell_link();

			// 1. MenuBarCountdown & MenuBarCountdownOff travel verbatim across the channel.
			let row = CountdownRow { text: "Quiz 2 is tomorrow".into(), page: "/space/deadline/dl_1?space=spc_1".into() };
			shell.send(&ToShell::MenuBarCountdown { title: Some("1d".into()), rows: vec![row.clone()] });
			shell.send(&ToShell::MenuBarCountdownOff);
			shell.send(&ToShell::ShowWindow { page: "/space/files?space=spc_1".into() });

			let first = rx.recv().await.expect("countdown line");
			assert_eq!(
				read_lines::<ToShell>(&first[..]).next().unwrap().unwrap(),
				ToShell::MenuBarCountdown { title: Some("1d".into()), rows: vec![row] }
			);
			let second = rx.recv().await.expect("countdown off line");
			assert_eq!(read_lines::<ToShell>(&second[..]).next().unwrap().unwrap(), ToShell::MenuBarCountdownOff);
			let third = rx.recv().await.expect("show window line");
			assert_eq!(
				read_lines::<ToShell>(&third[..]).next().unwrap().unwrap(),
				ToShell::ShowWindow { page: "/space/files?space=spc_1".into() }
			);

			// 2. Notify -> NotifyDone round-trip resolves `shell.notify(...)`.
			let caller = shell.clone();
			let pending = gs_base::tasks::spawn("shell-bridge-notify", async move { caller.notify("Quiz 2 is tomorrow", "Algebra.").await });
			let notify_line = rx.recv().await.expect("notify line");
			match read_lines::<ToShell>(&notify_line[..]).next().unwrap().unwrap() {
				ToShell::Notify { id, title, body } => {
					assert_eq!(title, "Quiz 2 is tomorrow");
					assert_eq!(body, "Algebra.");
					shell.receive(ToServer::NotifyDone { id, shown: true });
				}
				other => panic!("expected Notify, got {other:?}"),
			}
			assert_eq!(pending.await.unwrap(), Ok(true));
		});
	}
}
