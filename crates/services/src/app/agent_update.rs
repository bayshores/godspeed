//! Updating the picked agent from the setup card, one update at a time for each agent, the way it
//! was installed (gs-runtime finds the way and runs it). Each line it prints is told with
//! `agent-update`; a finished update checks the agent again. A failed one stays on the card, with
//! the command the learner can run themselves or the page of what is missing, until the next starts
//! or a check finds the agent new enough.

use std::sync::Arc;

use gs_base::events::EventKind;
use gs_base::tasks;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::{Json, json};
use gs_runtime::Update;
use parking_lot::Mutex;

use super::agent_health::check_health;
use super::agents::runtime;
use crate::App;
use crate::turns::lesson_session::forget_agents_sessions;

#[derive(Default)]
pub(crate) struct UpdateState {
	/// At most one for each agent: its update that runs, or the last one that failed. The learner
	/// may pick another agent and update it while this one still updates.
	runs: Mutex<Vec<Run>>,
	/// Held while an update starts, so two starts never make two.
	starting: tokio::sync::Mutex<()>,
}

struct Run {
	agent: FolderAgent,
	stage: Stage,
	/// The last line it printed, or once it failed, what went wrong.
	line: Option<String>,
	/// What it runs, which the learner can run themselves. Empty when no command could work yet.
	command: &'static str,
	/// The page of what the learner installs first, when nothing here can install the agent.
	link: Option<&'static str>,
}

/// Where an update is. `Done` is only told, never kept: the card shows the new version from the
/// check that follows.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
	Running,
	Done,
	Failed,
}

impl Stage {
	fn name(self) -> &'static str {
		match self {
			Stage::Running => "running",
			Stage::Done => "done",
			Stage::Failed => "failed",
		}
	}
}

impl Run {
	/// How `agent`'s update starts out: running, or failed at once when only the learner can go on.
	fn starting(agent: FolderAgent, update: &Update) -> Run {
		let run = |stage, line: Option<&str>, command, link| Run { agent, stage, line: line.map(str::to_owned), command, link };
		match *update {
			Update::Running { command, .. } => run(Stage::Running, None, command, None),
			Update::Unknown { command } => run(Stage::Failed, None, command, None),
			Update::Missing { reason, link } => run(Stage::Failed, Some(reason), "", Some(link)),
		}
	}

	fn view(&self) -> Json {
		json!({ "state": self.stage.name(), "line": self.line, "command": self.command, "link": self.link })
	}
}

/// Tells the window where `agent`'s update is. It names the agent, since the learner may pick another
/// one while this one updates.
fn tell(app: &App, agent: FolderAgent, mut update: Json) {
	if let Some(fields) = update.as_obj_mut() {
		fields.insert("agent", agent.name());
	}
	app.events.emit(EventKind::AgentUpdate, update);
}

/// The health view's `update`: the picked agent's update running or failed, else null.
pub(super) fn update_view(app: &App, agent: FolderAgent) -> Json {
	app.agents.update.runs.lock().iter().find(|run| run.agent == agent).map_or(Json::Null, Run::view)
}

/// A check found `agent` new enough: its failed update no longer shows.
pub(super) fn passed_update(app: &App, agent: FolderAgent) {
	app.agents.update.runs.lock().retain(|run| run.agent != agent || run.stage != Stage::Failed);
}

/// Updates the picked agent and gives `{state, line, command, link}`. While one
/// runs for this agent, that one. When godspeed can't tell how the agent was installed, the
/// update has failed at once with the command to run; when something else must be installed first,
/// with that reason and its page. An error says why none could start (the learner's own command, or
/// no agent found).
pub async fn start_update(app: &Arc<App>) -> Result<Json, String> {
	let _starting = app.agents.update.starting.lock().await;
	let runtime = runtime(app);
	let agent = runtime.agent();
	if let Some(running) = app.agents.update.runs.lock().iter().find(|run| run.agent == agent && run.stage == Stage::Running) {
		return Ok(running.view());
	}
	// Windows cannot replace a program that runs, and an idle chat keeps its agent's running.
	forget_agents_sessions(app, agent);
	let update = match runtime.update().await {
		Ok(update) => update,
		Err(reason) => {
			eprintln!("[agent update] {reason}");
			return Err(reason);
		}
	};
	let run = Run::starting(agent, &update);
	let started = run.view();
	{
		let mut runs = app.agents.update.runs.lock();
		runs.retain(|run| run.agent != agent);
		runs.push(run);
	}
	tell(app, agent, started.clone());
	if let Update::Running { command, mut lines, ended } = update {
		let weak = Arc::downgrade(app);
		tasks::detach("agent update", async move {
			while let Some(line) = lines.recv().await {
				let Some(app) = weak.upgrade() else { return };
				let told = {
					let mut runs = app.agents.update.runs.lock();
					let Some(run) = runs.iter_mut().find(|run| run.agent == agent) else { return };
					run.line = Some(line);
					run.view()
				};
				tell(&app, agent, told);
			}
			let result = ended.await.unwrap_or_else(|_| Err("the update stopped".to_owned()));
			let Some(app) = weak.upgrade() else { return };
			let (told, done) = {
				let mut runs = app.agents.update.runs.lock();
				let Some(at) = runs.iter().position(|run| run.agent == agent) else { return };
				match result {
					Ok(()) => {
						let run = Run { stage: Stage::Done, ..runs.remove(at) };
						(run.view(), true)
					}
					Err(reason) => {
						eprintln!("[agent update] {command}: {reason}");
						let run = &mut runs[at];
						run.stage = Stage::Failed;
						run.line = Some(reason);
						(run.view(), false)
					}
				}
			};
			tell(&app, agent, told);
			if done {
				check_health(&app);
			}
		});
	}
	Ok(started)
}

#[cfg(test)]
mod tests {
	use gs_json::stringify;

	use super::*;

	#[test]
	fn an_agent_nothing_here_can_install_says_what_is_missing_and_gives_its_page() {
		let missing = Update::Missing { reason: "Install Node.js, then try again.", link: "https://example.com/node" };
		assert_eq!(stringify(&Run::starting(FolderAgent::Codex, &missing).view()), r#"{"state":"failed","line":"Install Node.js, then try again.","command":"","link":"https://example.com/node"}"#);
		let unknown = Update::Unknown { command: "npm install" };
		assert_eq!(stringify(&Run::starting(FolderAgent::Codex, &unknown).view()), r#"{"state":"failed","line":null,"command":"npm install","link":null}"#);
	}
}
