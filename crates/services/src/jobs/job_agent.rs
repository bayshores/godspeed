//! The agent background jobs run on: the lessons' agent, on the same runtime, one session per
//! job. A job waits only for one of the pool's permits.

use std::path::PathBuf;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use gs_agent::subagents::bg_llm_semaphore::{BgLlmPermit, BgLlmSlots, acquire_bg_llm_slot};
use gs_agent::subagents::job_agent::{JobAgent, Priority};
use gs_base::fsx;
use gs_engine::turn::abort::Abort;
use gs_engine::turn::job_session::{Approve, Finished, OneOff, RunError, run_once};
use gs_runtime::Verdict;
use parking_lot::Mutex;

use crate::App;
use crate::app::agents::runtime;

struct AppJobAgent(Arc<App>);

/// A job's own work folder, removed when the job ends or is dropped.
struct WorkDir {
	dir: PathBuf,
	label: String,
}

impl Drop for WorkDir {
	fn drop(&mut self) {
		if let Err(err) = std::fs::remove_dir_all(&self.dir) {
			eprintln!("[job {}] its folder {} could not be removed: {err}", self.label, self.dir.display());
		}
	}
}

/// The agent the server's jobs run on.
pub(crate) fn job_agent(app: &Arc<App>) -> Arc<dyn JobAgent> {
	Arc::new(AppJobAgent(app.clone()))
}

/// Frees the pool slot while a job waits on a human permission click, then takes one back once
/// answered so waiting jobs never clog the 3-slot pool.
fn release_while_approving(approve: Approve, pool: Arc<BgLlmSlots>, permit: Arc<Mutex<Option<BgLlmPermit>>>, priority: Priority, abort: Abort) -> Approve {
	Arc::new(move |ask| {
		let (approve, pool, permit, abort) = (approve.clone(), pool.clone(), permit.clone(), abort.clone());
		Box::pin(async move {
			drop(permit.lock().take());
			let verdict = approve(ask).await;
			if abort.is_aborted() {
				return Verdict { allow: false, message: None };
			}
			let Ok(next) = acquire_bg_llm_slot(&pool, priority, Some(&abort)).await else {
				return Verdict { allow: false, message: None };
			};
			*permit.lock() = Some(next);
			verdict
		})
	})
}

impl JobAgent for AppJobAgent {
	fn run<'a>(&'a self, mut job: OneOff, priority: Priority, label: &'a str) -> BoxFuture<'a, Result<Finished, RunError>> {
		Box::pin(async move {
			let app = &self.0;
			let abort = job.abort.clone();
			let Ok(permit) = acquire_bg_llm_slot(&app.jobs.pool, priority, Some(&abort)).await else {
				return Err(RunError::Aborted);
			};
			let permit: Arc<Mutex<Option<BgLlmPermit>>> = Arc::new(Mutex::new(Some(permit)));
			if let Some(approve) = job.approve.take() {
				job.approve = Some(release_while_approving(approve, app.jobs.pool.clone(), permit.clone(), priority, abort));
			}
			// A job with no folder of its own works in a new empty one, removed after.
			let not_made = |err: String| RunError::Failed(format!("the job's folder could not be made: {err}"));
			let result = match job.cwd.clone() {
				Some(folder) => match std::fs::create_dir_all(&folder) {
					Ok(()) => run_once(&runtime(app), &folder, job).await,
					Err(err) => Err(not_made(err.to_string())),
				},
				None => match fsx::make_temp_dir(&app.paths.tmp, "godspeed-job-") {
					Ok(dir) => {
						let _own = WorkDir { dir: dir.clone(), label: label.to_owned() };
						run_once(&runtime(app), &dir, job).await
					}
					Err(err) => Err(not_made(err)),
				},
			};
			drop(permit.lock().take());
			if let Err(RunError::Failed(why)) = &result {
				eprintln!("[job {label}] failed: {why}");
			}
			result
		})
	}
}

#[cfg(test)]
mod tests {
	use std::collections::HashSet;

	use gs_engine::turn::abort::Abort;
	use gs_engine::turn::tool_host::ToolHost;
	use gs_runtime::Part;
	use gs_runtime::fake::{FakeAgent, FakeStep};

	use super::*;
	use crate::app::agents::use_runtime;
	use crate::app::test_support::{scratch_dir, test_app};

	fn job(abort: &Abort) -> OneOff {
		OneOff::new("You read a file.".to_owned(), vec![Part::Text("Read it.".to_owned())], ToolHost::new(Vec::new(), None, HashSet::new()), 5, abort.clone())
	}

	#[tokio::test]
	async fn a_job_runs_on_the_lessons_agent_in_a_folder_of_its_own() {
		let root = scratch_dir("job-agent");
		let app = test_app(&root);
		let agent = FakeAgent::default();
		agent.push(vec![FakeStep::Text("Read.".to_owned())]);
		use_runtime(&app, agent.runtime());
		let abort = Abort::new();
		assert_eq!(job_agent(&app).run(job(&abort), Priority::Own, "Reading").await.map(|done| done.text), Ok("Read.".to_owned()));
		let left = std::fs::read_dir(&app.paths.tmp).unwrap().filter_map(Result::ok).filter(|entry| entry.file_name().to_string_lossy().starts_with("godspeed-job-")).count();
		assert_eq!(left, 0, "its folder is removed");
	}

	#[tokio::test]
	async fn a_job_waiting_on_permission_frees_its_slot_for_other_jobs() {
		use tokio::sync::oneshot;

		let root = scratch_dir("job-agent-approval-slot");
		let app = test_app(&root);
		let agent = FakeAgent::default();
		// Job 1 asks for approval, then prints "Resumed.".
		agent.push(vec![
			FakeStep::Approval { tool: "Write".to_owned(), input: gs_json::json!({}) },
			FakeStep::Text("Resumed.".to_owned()),
		]);
		// Jobs 2, 3, and 4 each finish immediately, proving all 3 pool slots were available.
		for label in ["J2", "J3", "J4"] {
			agent.push(vec![FakeStep::Text(label.to_owned())]);
		}
		use_runtime(&app, agent.runtime());

		let (asked_tx, asked_rx) = oneshot::channel::<()>();
		let (answer_tx, answer_rx) = oneshot::channel::<Verdict>();
		let asked_tx = Arc::new(Mutex::new(Some(asked_tx)));
		let answer_rx = Arc::new(tokio::sync::Mutex::new(Some(answer_rx)));

		let abort = Abort::new();
		let mut first = job(&abort);
		first.approve = Some(Arc::new(move |_| {
			let (asked_tx, answer_rx) = (asked_tx.clone(), answer_rx.clone());
			Box::pin(async move {
				if let Some(tx) = asked_tx.lock().take() {
					let _ = tx.send(());
				}
				let rx = answer_rx.lock().await.take();
				match rx {
					Some(rx) => rx.await.unwrap_or(Verdict { allow: false, message: None }),
					None => Verdict { allow: false, message: None },
				}
			})
		}));

		let runner = job_agent(&app);
		let first_task = {
			let runner = runner.clone();
			gs_base::tasks::spawn("test-job-1", async move { runner.run(first, Priority::Own, "J1").await })
		};
		asked_rx.await.unwrap();

		// While Job 1 waits for a click, 3 other jobs run concurrently and finish.
		let mut others = Vec::new();
		for name in ["J2", "J3", "J4"] {
			let runner = runner.clone();
			let a = Abort::new();
			others.push(gs_base::tasks::spawn("test-other", async move { runner.run(job(&a), Priority::Own, name).await }));
		}
		for task in others {
			assert!(task.await.unwrap().is_ok());
		}

		// Answer Job 1's permission question: it re-acquires a slot and finishes.
		answer_tx.send(Verdict { allow: true, message: None }).unwrap();
		assert_eq!(first_task.await.unwrap().unwrap().text, "Resumed.");
	}
}
