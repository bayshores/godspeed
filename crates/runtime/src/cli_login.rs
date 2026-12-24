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

use crate::outputs::until_ended;
use crate::process::{AgentProcess, Launch, LeftRunning};

/// How long the link may take to be printed.
const LINK_MS: i64 = 15_000;
/// How long the learner has to finish signing in.
const LOGIN_MS: i64 = 5 * 60_000;

/// What the learner reads when no sign-in page opened. The log says how the program ended.
const NO_PAGE: &str = "The sign-in page didn't open. Check your internet connection and try again.";

pub(crate) type Ended = oneshot::Receiver<Result<(), String>>;

/// A running CLI OAuth login child (`claude auth login` or `agy login --no-browser`).
pub(crate) struct CliLogin {
	/// Names the program in the log.
	label: &'static str,
	stdin: AsyncMutex<ChildStdin>,
	/// Sending, or dropping it with the login, ends the child.
	cancel: Mutex<Option<oneshot::Sender<()>>>,
}

impl CliLogin {
	/// Starts the sign-in and waits for its link. `left` says what becomes of the programs it starts.
	pub async fn start(label: &'static str, launch: &Launch, vars: &[(OsString, OsString)], left: LeftRunning) -> Result<(CliLogin, String, Ended), String> {
		let (process, stdin, stdout, stderr) = AgentProcess::start_both(label, launch, vars, left)?;
		let (link, linked) = oneshot::channel();
		let (cancel, cancelled) = oneshot::channel();
		let (done, ended) = oneshot::channel();
		tasks::detach(label, watch(label, process, stdout, stderr, link, cancelled, done));
		let login = CliLogin { label, stdin: AsyncMutex::new(stdin), cancel: Mutex::new(Some(cancel)) };
		match clock::within(LINK_MS, linked).await {
			Some(Ok(url)) => Ok((login, url, ended)),
			Some(Err(_)) => {
				eprintln!("[{label}] it ended without printing a sign-in link");
				Err(NO_PAGE.to_owned())
			}
			// Dropping `login` ends the child.
			None => {
				eprintln!("[{label}] it printed no sign-in link within {} seconds", LINK_MS / 1000);
				Err(NO_PAGE.to_owned())
			}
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
		wrote.await.map_err(|err| {
			eprintln!("[{}] the code could not be sent: {err}", self.label);
			"The sign-in has ended. Try again.".to_owned()
		})
	}

	pub fn cancel(&self) {
		if let Some(cancel) = self.cancel.lock().take() {
			let _ = cancel.send(());
		}
	}
}

async fn watch(
	label: &'static str,
	process: AgentProcess,
	stdout: tokio::process::ChildStdout,
	stderr: tokio::process::ChildStderr,
	link: oneshot::Sender<String>,
	cancelled: oneshot::Receiver<()>,
	done: oneshot::Sender<Result<(), String>>,
) {
	let shared_link = Arc::new(Mutex::new(Some(link)));
	let read = async {
		tokio::join!(read_link(label, stdout, shared_link.clone(), false), read_link(label, stderr, shared_link.clone(), true));
	};
	// The process is dropped before the result is sent. A browser it opened may hold its outputs
	// open for as long as it runs, so they are not waited for.
	let result = tokio::select! {
		_ = cancelled => Err("the sign-in was cancelled".to_owned()),
		status = until_ended(LOGIN_MS, process.run_to_end(), read) => match status {
			None => Err(format!("the sign-in didn't finish within {} minutes", LOGIN_MS / 60_000)),
			Some(Ok(status)) if status.success() => Ok(()),
			Some(ended) => {
				let how = ended.map_or_else(|err| err, |status| status.to_string());
				eprintln!("[{label}] ended with {how}");
				Err("The sign-in didn't work. Try again.".to_owned())
			}
		},
	};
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
