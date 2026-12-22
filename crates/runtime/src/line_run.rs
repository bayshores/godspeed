//! One command line run for the app itself, the way the learner's terminal would run it: from a
//! folder, with no input, a time limit, and only the end of what it printed kept. Everything the
//! line started ends with it, also when the run is dropped.

use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use gs_base::clock;
use parking_lot::Mutex;
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::own_runs::OwnRuns;
use crate::process::{AgentProcess, Launch};
use crate::session::Runtime;

/// How long a line that ended is still read from: what it left running outside its own group
/// may hold its outputs open for good.
const LINGER_MS: i64 = 1000;

/// How a line's run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineRun {
	/// Its exit code. None when it was stopped at the time limit, or ended by a signal.
	pub code: Option<i32>,
	/// It ran past the time limit and was stopped.
	pub timed_out: bool,
	/// The end of what it printed, both of its outputs as they arrived.
	pub output: String,
	/// How long it ran, in milliseconds.
	pub ms: u64,
}

/// The last `keep` bytes the line's two outputs gave.
struct Tail {
	bytes: Vec<u8>,
	keep: usize,
	cut: bool,
}

impl Tail {
	fn push(&mut self, chunk: &[u8]) {
		self.bytes.extend_from_slice(chunk);
		// Cut at twice the size, so a long output is not moved on every chunk.
		if self.bytes.len() > self.keep * 2 {
			self.trim();
		}
	}

	fn trim(&mut self) {
		if self.bytes.len() > self.keep {
			self.bytes.drain(..self.bytes.len() - self.keep);
			self.cut = true;
		}
	}

	/// The kept text. A cut output begins at its first whole line, unless one line is all of it.
	fn text(mut self) -> String {
		self.trim();
		let text = String::from_utf8_lossy(&self.bytes);
		match text.split_once('\n') {
			Some((_, whole)) if self.cut && !whole.is_empty() => whole.to_owned(),
			_ => text.into_owned(),
		}
	}
}

async fn drain(mut pipe: impl AsyncRead + Unpin, tail: &Mutex<Tail>) {
	let mut chunk = vec![0u8; 16 * 1024];
	// A pipe that breaks has given what it had.
	while let Ok(read @ 1..) = pipe.read(&mut chunk).await {
		tail.lock().push(&chunk[..read]);
	}
}

impl Runtime {
	/// Runs `line` from `folder` with the environment the agent gets (the learner's terminal
	/// PATH), for at most `limit_ms`, and keeps the last `keep` bytes it printed. The line is on
	/// `runs` until it ended. Err when the line cannot be started at all.
	pub async fn run_line(&self, runs: &OwnRuns, line: &str, folder: &Path, limit_ms: i64, keep: usize) -> Result<LineRun, String> {
		let vars: Arc<[(OsString, OsString)]> = match self.env() {
			Some(env) => env.vars().await,
			// A stand-in agent has no environment of its own.
			None => std::env::vars_os().collect(),
		};
		let ((mut process, stdout, stderr), listed) = runs.start(None, || {
			let started = AgentProcess::start_reading(&Launch::shell(line), &vars, Some(folder))?;
			let leader = started.0.id();
			Ok((started, leader))
		})?;
		let tail = Mutex::new(Tail { bytes: Vec::new(), keep, cut: false });
		let began = Instant::now();
		let ended = async move {
			let status = process.status().await;
			// What the line started may still hold its outputs open: it ends with the line.
			drop(process);
			drop(listed);
			status
		};
		let status = {
			let mut read = std::pin::pin!(async {
				tokio::join!(drain(stdout, &tail), drain(stderr, &tail));
			});
			// Past the limit the run is dropped, which ends the line and all it started.
			let status = clock::within(limit_ms, async {
				let mut ended = std::pin::pin!(ended);
				tokio::select! {
					status = &mut ended => (status, false),
					() = &mut read => (ended.await, true),
				}
			})
			.await;
			// Outside the limit: a line that ended in time did not time out.
			if matches!(status, Some((_, false))) {
				clock::within(LINGER_MS, &mut read).await;
			}
			status.map(|(status, _)| status)
		};
		let ms = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
		let output = tail.into_inner().text();
		Ok(match status {
			Some(status) => LineRun { code: status?.code(), timed_out: false, output, ms },
			None => LineRun { code: None, timed_out: true, output, ms },
		})
	}
}

#[cfg(all(test, unix))]
mod tests {
	use super::*;
	use crate::fake::FakeAgent;

	async fn run(line: &str, limit_ms: i64, keep: usize) -> LineRun {
		let folder = std::env::temp_dir();
		FakeAgent::default().runtime().run_line(&OwnRuns::default(), line, &folder, limit_ms, keep).await.unwrap()
	}

	#[tokio::test]
	async fn a_line_gives_its_exit_code_and_both_its_outputs() {
		let passed = run("echo to out; echo to err >&2", 10_000, 1024).await;
		assert_eq!((passed.code, passed.timed_out), (Some(0), false));
		assert!(passed.output.contains("to out\n") && passed.output.contains("to err\n"), "{passed:?}");
		assert_eq!(run("exit 3", 10_000, 1024).await.code, Some(3));
		let missing = run("godspeed-no-such-program", 10_000, 1024).await;
		assert_eq!(missing.code, Some(127), "the shell's own answer to a program that is not there: {missing:?}");
	}

	#[tokio::test]
	async fn a_line_runs_from_its_folder() {
		let folder = std::env::temp_dir().canonicalize().unwrap();
		let there = FakeAgent::default().runtime().run_line(&OwnRuns::default(), "pwd -P", &folder, 10_000, 1024).await.unwrap();
		assert_eq!(there.output.trim_end(), folder.to_string_lossy());
	}

	#[tokio::test]
	async fn only_the_end_of_a_long_output_is_kept_from_a_whole_line_on() {
		let long = run("seq 1 20000", 10_000, 1024).await;
		assert!(long.output.len() <= 1024 && long.output.ends_with("\n19999\n20000\n"), "{} bytes", long.output.len());
		let first = long.output.lines().next().unwrap();
		assert_eq!(first.len(), 5, "the first kept line is a whole number: {first:?}");
		let one_line = run("printf '%05000d\\n' 7", 10_000, 1024).await;
		assert!(one_line.output.len() == 1024 && one_line.output.ends_with("07\n"), "one line longer than what is kept keeps its end: {:?}", one_line.output.len());
	}

	#[tokio::test]
	async fn a_line_past_its_limit_is_stopped_with_all_it_started() {
		let pid_file = std::env::temp_dir().join(format!("godspeed-line-run-{}", std::process::id()));
		// Long enough for a busy machine to start the line.
		let slow = run(&format!("sleep 30 & echo $! > '{}'; echo began; wait", pid_file.display()), 3000, 1024).await;
		assert_eq!((slow.code, slow.timed_out, slow.output.as_str()), (None, true, "began\n"));
		assert!(slow.ms < 10_000, "it was not waited for: {} ms", slow.ms);
		let started: i32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
		std::fs::remove_file(&pid_file).unwrap();
		let pid = rustix::process::Pid::from_raw(started).unwrap();
		for _ in 0..40 {
			if rustix::process::test_kill_process(pid).is_err() {
				return;
			}
			std::thread::sleep(std::time::Duration::from_millis(50));
		}
		panic!("the program the line started ({started}) outlived the stopped run");
	}

	#[tokio::test]
	async fn a_quit_ends_the_line_in_flight_and_lets_no_other_start() {
		let (runtime, runs, folder) = (FakeAgent::default().runtime(), OwnRuns::default(), std::env::temp_dir());
		// The line starts on its first poll, so it runs once the second branch is polled.
		let (line, ()) = tokio::join!(biased; runtime.run_line(&runs, "sleep 30; echo late", &folder, 20_000, 1024), async { runs.stop_all() });
		let line = line.unwrap();
		assert_eq!((line.code, line.timed_out, line.output.as_str()), (None, false, ""), "it was ended by the quit, not by its limit");
		let refused = runtime.run_line(&runs, "echo late", &folder, 20_000, 1024).await;
		assert!(refused.is_err(), "a line started after the quit would outlive the app: {refused:?}");
	}

	#[tokio::test]
	async fn a_line_that_ended_leaves_the_list() {
		let (runtime, runs, folder) = (FakeAgent::default().runtime(), OwnRuns::default(), std::env::temp_dir());
		runtime.run_line(&runs, "true", &folder, 10_000, 1024).await.unwrap();
		assert_eq!(runs.listed(), 0, "its process id may go to another program");
	}

	#[tokio::test]
	async fn a_program_left_running_by_the_line_does_not_hold_up_its_end() {
		let left = run("sleep 30 & echo done", 20_000, 1024).await;
		assert_eq!((left.code, left.timed_out, left.output.as_str()), (Some(0), false, "done\n"));
		assert!(left.ms < 10_000, "the run ended with the line: {} ms", left.ms);
		// A program in a session of its own outlives the line's group and keeps its outputs open.
		// The line waits a second, so the program has left the group before the line ends.
		let own_session = "perl -MPOSIX -e 'POSIX::setsid(); sleep 8' & sleep 1; echo done";
		let left = run(own_session, 20_000, 1024).await;
		assert_eq!((left.code, left.timed_out, left.output.as_str()), (Some(0), false, "done\n"));
		assert!(left.ms < 5000, "the run did not wait for the program to close the outputs: {} ms", left.ms);
		// The moment the outputs are read from after the line's end is not counted against the limit.
		let near_limit = run(own_session, 1950, 1024).await;
		assert_eq!((near_limit.code, near_limit.timed_out), (Some(0), false), "a line that ended inside its limit did not time out: {near_limit:?}");
	}
}
