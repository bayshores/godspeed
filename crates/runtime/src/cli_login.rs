//! Child-process browser OAuth sign-in shared by Claude Code (`claude auth login --claudeai`) and
//! Antigravity (`agy login --no-browser`). Both print an `https://` sign-in URL (to stdout or
//! stderr) and wait for a pasted authorization code on stdin, exiting 0 once signed in.

use std::ffi::OsString;
use std::sync::Arc;

use gs_base::{clock, tasks};
use parking_lot::Mutex;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::ChildStdin;
use tokio::sync::{Mutex as AsyncMutex, oneshot};

use crate::process::{AgentProcess, Launch};

/// How long the link may take to be printed.
const LINK_MS: i64 = 15_000;
/// How long the learner has to finish signing in.
const LOGIN_MS: i64 = 5 * 60_000;

pub(crate) type Ended = oneshot::Receiver<Result<(), String>>;

/// A running CLI OAuth login child (`claude auth login` or `agy login --no-browser`).
pub(crate) struct CliLogin {
	stdin: AsyncMutex<ChildStdin>,
	/// Sending, or dropping it with the login, ends the child.
	cancel: Mutex<Option<oneshot::Sender<()>>>,
}

impl CliLogin {
	pub async fn start(label: &'static str, launch: &Launch, vars: &[(OsString, OsString)]) -> Result<(CliLogin, String, Ended), String> {
		let (process, stdin, stdout, stderr) = AgentProcess::start_both(label, launch, vars)?;
		let (link, linked) = oneshot::channel();
		let (cancel, cancelled) = oneshot::channel();
		let (done, mut ended) = oneshot::channel();
		tasks::detach(label, watch(label, process, stdout, stderr, link, cancelled, done));
		let login = CliLogin { stdin: AsyncMutex::new(stdin), cancel: Mutex::new(Some(cancel)) };
		match clock::within(LINK_MS, linked).await {
			Some(Ok(url)) => Ok((login, url, ended)),
			// It ended without printing a link.
			Some(Err(_)) => Err(match (&mut ended).await {
				Ok(Err(why)) => why,
				_ => format!("{label} printed no sign-in link"),
			}),
			// Dropping `login` ends the child.
			None => Err(format!("{label} printed no sign-in link within {} seconds", LINK_MS / 1000)),
		}
	}

	/// Writes the code the sign-in page showed to the child's stdin.
	pub async fn send_code(&self, code: &str) -> Result<(), String> {
		let code = code.trim();
		if code.is_empty() || code.contains(['\n', '\r']) {
			return Err("The code is one line of text.".to_owned());
		}
		let mut input = self.stdin.lock().await;
		let wrote = async {
			input.write_all(format!("{code}\n").as_bytes()).await?;
			input.flush().await
		};
		wrote.await.map_err(|err| format!("the sign-in has ended: {err}"))
	}

	pub fn cancel(&self) {
		if let Some(cancel) = self.cancel.lock().take() {
			let _ = cancel.send(());
		}
	}
}

async fn watch(
	label: &'static str,
	mut process: AgentProcess,
	stdout: tokio::process::ChildStdout,
	stderr: tokio::process::ChildStderr,
	link: oneshot::Sender<String>,
	cancelled: oneshot::Receiver<()>,
	done: oneshot::Sender<Result<(), String>>,
) {
	let shared_link = Arc::new(Mutex::new(Some(link)));
	let result = {
		let finishing = async {
			let (_, _, status) = tokio::join!(
				read_link(label, stdout, shared_link.clone(), false),
				read_link(label, stderr, shared_link.clone(), true),
				process.status(),
			);
			status
		};
		tokio::select! {
			_ = cancelled => Err("the sign-in was cancelled".to_owned()),
			status = clock::within(LOGIN_MS, finishing) => match status {
				None => Err(format!("the sign-in didn't finish within {} minutes", LOGIN_MS / 60_000)),
				Some(Ok(status)) if status.success() => Ok(()),
				Some(Ok(status)) => Err(format!("{label} ended with {status}")),
				Some(Err(err)) => Err(err),
			},
		}
	};
	drop(process);
	let _ = done.send(result);
}

async fn read_link<R: AsyncRead + Unpin>(label: &'static str, mut stream: R, link: Arc<Mutex<Option<oneshot::Sender<String>>>>, log_lines: bool) {
	let mut printed = Vec::new();
	let mut chunk = [0u8; 4096];
	while let Ok(read @ 1..) = stream.read(&mut chunk).await {
		if log_lines {
			for line in String::from_utf8_lossy(&chunk[..read]).lines() {
				if !line.trim().is_empty() {
					eprintln!("[{label}] {line}");
				}
			}
		}
		if link.lock().is_none() {
			continue;
		}
		printed.extend_from_slice(&chunk[..read]);
		if let Some(url) = sign_in_link(&String::from_utf8_lossy(&printed))
			&& let Some(tx) = link.lock().take()
		{
			let _ = tx.send(url.to_owned());
		}
	}
}

/// The sign-in link printed by a login CLI, once its line is whole. A terminal hyperlink around it
/// ends at its control character.
pub(crate) fn sign_in_link(printed: &str) -> Option<&str> {
	let start = printed.find("https://")?;
	let rest = &printed[start..];
	let end = rest.find(|c: char| c.is_whitespace() || c.is_control())?;
	Some(&rest[..end])
}
