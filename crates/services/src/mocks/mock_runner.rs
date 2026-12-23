//! Run examples on this computer (mock-runner.ts): the learner's code for a mock's code question
//! is saved to a folder of its own in the system's temp folder and run with the computer's Node or
//! Python, with a time limit. What it printed is read by core `mock_run`.
//!
//! This runs the learner's own code: the run gets no input, none of godspeed's settings in its
//! environment, its own process group (all of it is ended with the run), a time limit and a cap
//! on what it prints.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use gs_base::child_env::{self, HOMEBREW_BIN_DIRS, find_in, hide_window};
use gs_base::tasks::detach;
use gs_base::{clock, fsx, ids, text};
use gs_core::mocks::mock::MockLanguage;
use gs_core::mocks::mock_run::{BEFORE_FILE, RUN_SECONDS, before_source, read_run, run_file, runner_source};
use gs_engine::turn::abort::Abort;
use gs_json::{Json, json};
use gs_runtime::process::env_value;
use gs_runtime::{OwnRun, OwnRuns};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};

use crate::App;
use crate::app::agents;

const MAX_OUTPUT: usize = 1024 * 1024;

/// The environment any program gets of the server's (`vars`, `child_env::program_vars`):
/// LH_DESKTOP_API_SECRET opens the app's whole API, and the learner's program has no use for any.
fn run_env(vars: impl Iterator<Item = (OsString, OsString)>) -> Vec<(OsString, OsString)> {
	let mut env: Vec<(OsString, OsString)> = child_env::program_vars(vars, std::env::consts::OS)
		.into_iter()
		.filter(|(key, _)| {
			let key = key.to_string_lossy();
			// The compile cache would gain a file for every run's new temp folder.
			key != "NODE_COMPILE_CACHE" && key != "NODE_OPTIONS" && key != "PYTHONIOENCODING"
		})
		.collect();
	// Python on Windows prints to a pipe in the old code page, so "→" would crash.
	env.push(("PYTHONIOENCODING".into(), "utf-8".into()));
	env
}

/// Node's name for this platform (`process.platform`).
fn platform() -> &'static str {
	match std::env::consts::OS {
		"macos" => "darwin",
		"windows" => "win32",
		other => other,
	}
}

/// A Python that only stands in for one: without Apple's developer tools the Mac's
/// /usr/bin/python3 opens their install dialog, and unless Python came from the Store, Windows'
/// WindowsApps python.exe opens the Store.
pub(crate) fn is_stand_in_python(file: &str, platform: &str, has_dev_tools: &dyn Fn() -> bool, has_store_python: &dyn Fn() -> bool) -> bool {
	match platform {
		"darwin" => file == "/usr/bin/python3" && !has_dev_tools(),
		"win32" => file.to_lowercase().contains("\\windowsapps\\") && !has_store_python(),
		_ => false,
	}
}

fn has_dev_tools() -> bool {
	std::process::Command::new("/usr/bin/xcode-select").arg("-p").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// Whether the Store's Python is installed: its package then has a folder beside its python.exe.
fn has_store_python(file: &Path) -> bool {
	let beside = file.parent().and_then(|apps| std::fs::read_dir(apps).ok());
	beside.is_some_and(|entries| entries.flatten().any(|entry| entry.file_name().to_string_lossy().starts_with("PythonSoftwareFoundation.Python.")))
}

fn path_env() -> Option<String> {
	std::env::var_os("PATH").map(|p| p.to_string_lossy().into_owned())
}

/// The command that runs Python files: Windows' py launcher first, then python3 or python. On a
/// Mac Homebrew's Python comes first, before Apple's older one.
fn python_command(path: Option<&str>) -> Option<Vec<PathBuf>> {
	let any = |_: &Path| true;
	if platform() == "win32"
		&& let Some(py) = find_in("py", path, &[], &any)
	{
		return Some(vec![py, PathBuf::from("-3")]);
	}
	let first: &[&str] = if platform() == "darwin" { &HOMEBREW_BIN_DIRS } else { &[] };
	let real = |file: &Path| !is_stand_in_python(&file.to_string_lossy(), platform(), &has_dev_tools, &|| has_store_python(file));
	let found = |name: &str| find_in(name, None, first, &real).or_else(|| find_in(name, path, &[], &real));
	found("python3").or_else(|| found("python")).map(|python| vec![python])
}

/// The command that runs a language, found on the `PATH` of `vars`, or why this computer has none.
/// JavaScript runs on the computer's own Node.
fn command_for(language: MockLanguage, vars: &[(OsString, OsString)]) -> Result<Vec<PathBuf>, &'static str> {
	let path = env_value(vars, "PATH");
	match language {
		MockLanguage::Javascript => find_in("node", path.as_deref(), &[], &|_| true).map(|node| vec![node]).ok_or("godspeed couldn't find Node.js on this computer. Install Node.js, or answer in Python."),
		MockLanguage::Python => python_command(path.as_deref()).ok_or("godspeed couldn't find Python on this computer. Install Python 3, or answer in JavaScript."),
	}
}

/// The variables runs in these languages start with (`run_examples`). An app opened from the Dock
/// has only the system folders on its own `PATH`, so the agent's holds what the learner's profile
/// adds, such as a Node installed with nvm.
pub(crate) async fn run_vars(app: &Arc<App>, languages: &[MockLanguage]) -> Arc<[(OsString, OsString)]> {
	agents::vars_with(app, |vars| languages.iter().all(|language| command_for(*language, vars).is_ok())).await
}

/// How to end a run and every process in it, or None when nothing may be ended: on macOS and
/// Linux the run leads its own process group, so the whole group; on Windows its process tree,
/// only while the program runs, since once it has ended its pid may already be another program's.
#[derive(Debug, PartialEq)]
pub(crate) enum Stop {
	Group(u32),
	Command(Vec<String>),
}

pub(crate) fn stop_command(pid: u32, platform: &str, running: bool) -> Option<Stop> {
	if platform != "win32" {
		return Some(Stop::Group(pid));
	}
	running.then(|| Stop::Command(["taskkill", "/T", "/F", "/PID", &pid.to_string()].map(str::to_owned).to_vec()))
}

/// Ends the run's processes.
async fn stop_all(pid: u32, running: bool) {
	let (program, args) = match stop_command(pid, platform(), running) {
		None => return,
		Some(Stop::Group(group)) => {
			// Without unsafe code there is no kill(2): the system's kill program, /bin/kill where
			// there is one (NixOS has none).
			let any = |_: &Path| true;
			let Some(kill) = find_in("kill", Some("/bin"), &[], &any).or_else(|| find_in("kill", path_env().as_deref(), &[], &any)) else { return };
			(kill.to_string_lossy().into_owned(), vec!["-KILL".to_owned(), "--".to_owned(), format!("-{group}")])
		}
		Some(Stop::Command(command)) => (command[0].clone(), command[1..].to_vec()),
	};
	let mut stop = Command::new(program);
	stop.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
	hide_window(&mut stop);
	// Every process of it may have ended already.
	let _ = stop.status().await;
}

/// `fs.mkdtempSync(path.join(tmp, "godspeed-run-"))`, by its real path: it is the one the error
/// text names.
fn make_run_dir(tmp: &Path) -> Result<PathBuf, String> {
	let dir = fsx::make_temp_dir(tmp, "godspeed-run-")?;
	fsx::try_real_path(&dir).map_err(|err| fsx::node_error_message(&err, "realpath", &dir))
}

/// `pathToFileURL(dir).href`: what Node names a module file by.
fn file_url(dir: &str) -> String {
	let path = if cfg!(windows) { format!("/{}", dir.replace('\\', "/")) } else { dir.to_owned() };
	let mut url = String::from("file://");
	for byte in path.bytes() {
		match byte {
			b'%' | b'\\' | b'\n' | b'\r' | b'\t' | b' ' | b'"' | b'#' | b'<' | b'>' | b'?' | b'`' | b'{' | b'}' | 0..=0x1f | 0x7f..=0xff => url.push_str(&format!("%{byte:02X}")),
			_ => url.push(byte as char),
		}
	}
	url
}

/// Python on Windows prints each line ending as CRLF; what it printed reads the same everywhere.
fn unix_newlines(text: &str) -> String {
	if cfg!(windows) { text.replace("\r\n", "\n") } else { text.to_owned() }
}

/// `fs.rm(dir, { recursive: true, force: true, maxRetries: 5 })`: Windows lets go of an ended
/// program's files a moment later.
async fn remove_run_dir(dir: &Path) {
	for attempt in 1..=6 {
		match tokio::fs::remove_dir_all(dir).await {
			Err(err) if err.kind() != std::io::ErrorKind::NotFound && attempt < 6 => clock::sleep(100 * attempt).await,
			_ => return,
		}
	}
}

/// Ends what is left of a run however it ends (also when the request that asked for it goes
/// away): its processes, then its folder, which Windows keeps while a program in it runs. One
/// left behind never holds up the answer.
struct Cleanup {
	/// The program and its place on the list of runs. Taken only on drop.
	program: Option<(Child, OwnRun)>,
	dir: PathBuf,
}

impl Drop for Cleanup {
	fn drop(&mut self) {
		// Without a runtime the program is killed as it drops (kill_on_drop).
		let (Some((mut child, listed)), Ok(_)) = (self.program.take(), tokio::runtime::Handle::try_current()) else { return };
		let dir = self.dir.clone();
		detach("mock", async move {
			// The program is ended last: Windows walks the process tree from it, and its open handle
			// keeps its pid from going to another program until then.
			let pid = child.id();
			let running = matches!(child.try_wait(), Ok(None));
			if let Some(pid) = pid {
				stop_all(pid, running).await;
			}
			drop(child);
			remove_run_dir(&dir).await;
			// Listed until here, so a quit in between ends what is left.
			drop(listed);
		});
	}
}

/// One pipe went past the cap.
struct TooMuch;

/// What one pipe gave until it closed.
async fn read_capped(mut pipe: impl AsyncRead + Unpin) -> Result<Vec<u8>, TooMuch> {
	let mut kept = Vec::new();
	let mut chunk = vec![0u8; 64 * 1024];
	loop {
		match pipe.read(&mut chunk).await {
			Ok(0) | Err(_) => return Ok(kept),
			Ok(n) if kept.len() + n > MAX_OUTPUT => return Err(TooMuch),
			Ok(n) => kept.extend_from_slice(&chunk[..n]),
		}
	}
}

fn stopped(error: &str) -> Json {
	json!({ "examples": [], "error": error })
}

async fn aborted(signal: Option<&Abort>) {
	match signal {
		Some(signal) => signal.aborted().await,
		None => std::future::pending().await,
	}
}

/// Saves the program in `dir`, and gives the arguments that run it.
fn save_program(dir: &Path, question: &Json, code: &str, language: MockLanguage, mark: &str) -> Result<Vec<PathBuf>, String> {
	let save = |name: &str, source: &str| -> Result<PathBuf, String> {
		let file = dir.join(name);
		fsx::write_text_atomic(&file, source).map_err(|err| fsx::node_error_message(&err, "open", &file))?;
		Ok(file)
	};
	let file = save(run_file(language), &runner_source(code, &question["fn"], question["examples"].items(), language, mark))?;
	Ok(match language {
		MockLanguage::Javascript => vec!["--require".into(), save(BEFORE_FILE, &before_source(&question["fn"]))?, file],
		MockLanguage::Python => vec![file],
	})
}

/// Runs the learner's code on a code question's examples: a run outcome (core `read_run`).
/// `vars` (`run_vars`) hold the program that runs it. `signal` stops it, as does dropping the
/// future, and a quit through `runs`.
pub(crate) async fn run_examples(runs: &OwnRuns, tmp: &Path, vars: &[(OsString, OsString)], question: &Json, code: &str, language: MockLanguage, signal: Option<&Abort>) -> Result<Json, String> {
	let command = match command_for(language, vars) {
		Ok(command) => command,
		Err(missing) => return Ok(stopped(missing)),
	};
	let examples = question["examples"].items();
	let mark = format!("__godspeed_{}__", ids::uuid());
	let dir = make_run_dir(tmp)?;
	let program = match save_program(&dir, question, code, language, &mark) {
		Ok(program) => program,
		Err(err) => {
			fsx::remove_leftover(&dir);
			return Err(err);
		}
	};
	let mut spawn = Command::new(&command[0]);
	spawn.args(&command[1..]).args(&program).current_dir(&dir).env_clear().envs(run_env(vars.iter().cloned())).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
	#[cfg(unix)]
	spawn.process_group(0);
	hide_window(&mut spawn);
	let started = runs.start(Some(&dir), || {
		let child = child_env::start(&mut spawn).map_err(|err| err.to_string())?;
		let leader = child.id();
		Ok((child, leader))
	});
	let (mut child, listed) = match started {
		Ok(started) => started,
		Err(_) => {
			fsx::remove_leftover(&dir);
			return Ok(read_run("", "", &mark, examples));
		}
	};
	let shown_dir = format!("{}{}", dir.to_string_lossy(), std::path::MAIN_SEPARATOR);
	let (out, err, pid) = (child.stdout.take(), child.stderr.take(), child.id());
	let mut run = Cleanup { program: Some((child, listed)), dir };
	let (Some(out), Some(err), Some((child, _))) = (out, err, run.program.as_mut()) else { return Err("the run had no output".to_owned()) };
	let finished = async {
		// What the program started may still hold its output open: end it all once the program
		// itself is done, so its output closes too.
		let ended = async {
			let _ = child.wait().await;
			if let Some(pid) = pid {
				stop_all(pid, false).await;
			}
			Ok(())
		};
		// Too much output stops the run at once.
		tokio::try_join!(ended, read_capped(out), read_capped(err)).map(|((), out, err)| (out, err))
	};
	let outcome = tokio::select! {
		printed = finished => match printed {
			Ok((out, err)) => {
				// The temp folder's path, also as a file:// URL when Node read the code as a module,
				// says nothing to the learner.
				let err = unix_newlines(&text::from_utf8_lossy(&err)).replace(&file_url(&shown_dir), "").replace(&shown_dir, "");
				read_run(&unix_newlines(&text::from_utf8_lossy(&out)), &err, &mark, examples)
			}
			Err(TooMuch) => stopped("Your code printed too much and was stopped."),
		},
		() = clock::sleep(i64::from(RUN_SECONDS) * 1000) => stopped(&format!("Your code ran for more than {RUN_SECONDS} seconds and was stopped.")),
		() = aborted(signal) => stopped("The run was stopped."),
	};
	drop(run);
	Ok(outcome)
}

#[cfg(test)]
#[path = "mock_runner_tests.rs"]
mod tests;
