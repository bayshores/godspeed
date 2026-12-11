//! The `chat` command: the learner's terminal as a keyboard and a screen for the app already
//! running. It starts the app when none runs, says which folder it is in, sends each typed line and
//! each Ctrl-C, and prints what the app sends. It opens no data file and runs no service.

use std::io::Write as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

use gs_base::config::env_path;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::OwnedWriteHalf;
use tokio::signal::unix::{SignalKind, signal};

use super::wire::{FromTerminal, printed};
use crate::os::single_instance::{ChatStream, connect_chat};
use crate::start;

/// How long a started app gets to answer.
const START_WAIT: Duration = Duration::from_secs(30);
const START_POLL: Duration = Duration::from_millis(250);
/// The shell's exit code for a command ended by Ctrl-C.
const INTERRUPTED: u8 = 130;

/// Runs the folder's chat in this terminal, or a `new` one, until the learner leaves or the app
/// closes it.
pub(crate) fn run(new: bool) -> ExitCode {
	let folder = match typed_in().and_then(|folder| gs_base::fsx::try_real_path(&folder)) {
		Ok(folder) => folder.to_string_lossy().into_owned(),
		Err(err) => {
			eprintln!("godspeed cannot read this folder: {err}");
			return ExitCode::FAILURE;
		}
	};
	let packaged = start::packaged_resources();
	let installed = packaged.is_some();
	let Some(stream) = connect(&start::paths(packaged).data, installed) else {
		eprintln!("godspeed is not open. Open godspeed, then run this again.");
		return ExitCode::FAILURE;
	};
	let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
		Ok(runtime) => runtime,
		Err(err) => {
			eprintln!("godspeed cannot start its chat: {err}");
			return ExitCode::FAILURE;
		}
	};
	let ended = runtime.block_on(talk(stream, FromTerminal::Hello { folder, new }));
	// The read of the keyboard never returns, so its thread is not waited for.
	runtime.shutdown_background();
	ended.unwrap_or_else(|err| {
		eprintln!("godspeed's chat ended: {err}");
		ExitCode::FAILURE
	})
}

/// The folder the command was typed in. An AppImage starts its program inside its own mount and
/// keeps the learner's folder in `OWD`.
fn typed_in() -> std::io::Result<PathBuf> {
	match env_path("APPIMAGE").and_then(|_| env_path("OWD")) {
		Some(folder) => Ok(folder),
		None => std::env::current_dir(),
	}
}

/// The running app's chat line. An installed app that is closed is started first; a build run
/// from the repo never starts one, since its data folder depends on where it runs.
fn connect(data: &Path, installed: bool) -> Option<ChatStream> {
	if let Some(stream) = connect_chat(data) {
		return Some(stream);
	}
	if !installed || !start_app() {
		return None;
	}
	let tries = START_WAIT.as_millis() / START_POLL.as_millis();
	(0..tries).find_map(|_| {
		std::thread::sleep(START_POLL);
		connect_chat(data)
	})
}

/// Starts the app without bringing it forward. On the Mac its bundle is opened hidden and in the
/// background. Elsewhere the program starts in a process group of its own, so the terminal's
/// Ctrl-C never reaches it.
fn start_app() -> bool {
	let Ok(exe) = std::env::current_exe().and_then(|exe| gs_base::fsx::try_real_path(&exe)) else { return false };
	let quiet = |command: &mut Command| {
		command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
	};
	let bundle = exe.ancestors().find(|at| at.extension().is_some_and(|ext| ext == "app"));
	if cfg!(target_os = "macos")
		&& let Some(bundle) = bundle
	{
		let mut open = Command::new("/usr/bin/open");
		open.args(["-g", "-j"]).arg(bundle);
		quiet(&mut open);
		return open.status().is_ok_and(|status| status.success());
	}
	// An AppImage's own program sits in a mount that goes away with this command.
	let mut app = Command::new(env_path("APPIMAGE").unwrap_or(exe));
	app.current_dir("/").process_group(0);
	quiet(&mut app);
	app.spawn().is_ok()
}

async fn talk(stream: ChatStream, hello: FromTerminal) -> Result<ExitCode, String> {
	stream.set_nonblocking(true).map_err(broken)?;
	let (from_app, mut to_app) = UnixStream::from_std(stream).map_err(broken)?.into_split();
	let mut from_app = BufReader::new(from_app).lines();
	let mut keyboard = BufReader::new(tokio::io::stdin()).lines();
	let mut interrupts = signal(SignalKind::interrupt()).map_err(broken)?;
	send(&mut to_app, &hello).await?;
	// A Ctrl-C the app has not answered yet: a second one leaves at once.
	let mut unanswered = false;
	// How many of the app's prints are on screen; each typed line says so.
	let mut shown: u64 = 0;
	loop {
		tokio::select! {
			// A typed line goes out before a print that came with it, so its count leaves out what
			// was not on screen when Enter was pressed.
			biased;
			line = keyboard.next_line() => match line.map_err(broken)? {
				Some(text) => send(&mut to_app, &FromTerminal::Line { text, shown }).await?,
				// Ctrl-D leaves. The chat stays in the app.
				None => return Ok(ExitCode::SUCCESS),
			},
			line = from_app.next_line() => {
				let Some(line) = line.map_err(broken)? else { return Ok(ExitCode::SUCCESS) };
				unanswered = false;
				if let Some(text) = printed(&line) {
					print(&text);
					shown += 1;
				}
			}
			_ = interrupts.recv() => {
				if unanswered {
					return Ok(ExitCode::from(INTERRUPTED));
				}
				unanswered = true;
				send(&mut to_app, &FromTerminal::Interrupt).await?;
			}
		}
	}
}

async fn send(to_app: &mut OwnedWriteHalf, message: &FromTerminal) -> Result<(), String> {
	to_app.write_all(message.to_line().as_bytes()).await.map_err(broken)
}

#[expect(clippy::disallowed_methods, reason = "the chat, or the usage, is what the command was run to print")]
pub(crate) fn print(text: &str) {
	let mut out = std::io::stdout().lock();
	// A closed terminal has nowhere to print; the next read of the keyboard ends the run.
	let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
}

fn broken(err: std::io::Error) -> String {
	format!("the connection to godspeed broke: {err}")
}
