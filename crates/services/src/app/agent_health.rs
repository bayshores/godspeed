//! The setup card's checks of the picked agent: installed, new enough, signed in and on which
//! plan (gs-runtime runs them). One check runs at a time; one asked for while it runs follows it.
//! They run at start (the server's, or the app's shown window), when the agent or its start
//! command changes, after a sign-in or an update, and when a lesson's or job's session could not
//! start or the agent refused its sign-in. While one fails, they also run when the window comes back
//! to the front, since the learner may have put it right in the browser.
//! Each start and end is told with `agent-health`, except the start of a check at the window's return.

use std::sync::Arc;

use gs_base::events::EventKind;
use gs_base::tasks;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::{Json, Obj, json};
use gs_runtime::{AgentHealth, Check, Outcome, Problem};
use parking_lot::Mutex;

use super::agent_folder::start_command;
use super::agent_login::{login_view, passed_login};
use super::agent_update::{passed_update, update_view};
use super::agents::runtime;
use crate::App;
use crate::turns::lesson_session::forget_agents_sessions;

#[derive(Default)]
pub(crate) struct HealthState(Mutex<Checks>);

#[derive(Default)]
struct Checks {
	last: Option<AgentHealth>,
	running: bool,
	/// Another check was asked for while one ran.
	again: bool,
	/// The running check was started by the window's return and does not show: the card would come
	/// and go at every switch of windows.
	quiet: bool,
}

/// Tells the window a check started, ended or changed what the card shows.
pub(super) fn told(app: &App) {
	app.events.emit(EventKind::AgentHealth, json!({}));
}

/// Checks the picked agent, now or right after the check that runs.
pub fn check_health(app: &Arc<App>) {
	let (running, shows) = {
		let mut checks = app.agents.health.0.lock();
		let running = checks.running;
		let shows = !running || checks.quiet;
		(checks.running, checks.again, checks.quiet) = (true, running, false);
		(running, shows)
	};
	if shows {
		told(app);
	}
	if !running {
		run_checks(app);
	}
}

/// Checks the picked agent again if its last check failed, for the window's return to the front.
/// The failure stays shown until the check ends. Nothing starts while a check, a sign-in or an
/// update runs: the last two are about to change what a check finds.
pub fn recheck_failing(app: &Arc<App>) {
	let failing = {
		let checks = app.agents.health.0.lock();
		checks.last.as_ref().filter(|health| !checks.running && health.failing().is_some()).map(|health| health.agent)
	};
	let Some(agent) = failing else { return };
	if login_view(app, agent)["url"].as_str().is_some() || update_view(app, agent)["state"].as_str() == Some("running") {
		return;
	}
	{
		let mut checks = app.agents.health.0.lock();
		if checks.running {
			return;
		}
		(checks.running, checks.quiet) = (true, true);
	}
	run_checks(app);
}

/// Runs the check marked as running, and each one asked for meanwhile.
fn run_checks(app: &Arc<App>) {
	let app = Arc::downgrade(app);
	tasks::detach("agent health", async move {
		loop {
			let Some(app) = app.upgrade() else { return };
			let runtime = runtime(&app);
			let health = runtime.health().await;
			let passed = |check: Check| health.rows.iter().any(|row| row.check == check && row.outcome == Outcome::Passed);
			let (agent, logged_in, up_to_date) = (health.agent, passed(Check::LoggedIn), passed(Check::UpToDate));
			// The last check found it too old, or gone as it was being replaced, so it was updated,
			// here or by the learner. What was opened before runs the old program.
			let was_passed = |last: &AgentHealth| last.rows.iter().any(|row| row.check == Check::UpToDate && row.outcome == Outcome::Passed);
			let replaced = app.agents.health.0.lock().last.as_ref().is_some_and(|last| last.agent == agent && !was_passed(last));
			if up_to_date && replaced {
				runtime.forget_connection().await;
				forget_agents_sessions(&app, agent);
			}
			let again = {
				let mut checks = app.agents.health.0.lock();
				checks.last = Some(health);
				checks.running = std::mem::take(&mut checks.again);
				checks.running
			};
			if logged_in {
				passed_login(&app, agent);
			}
			if up_to_date {
				passed_update(&app, agent);
			}
			told(&app);
			if !again {
				return;
			}
		}
	});
}

/// A check and, when it failed, why: the problem, the reason a check that could not run gives, the
/// version it needs and the link to the page that fixes it.
fn failure(check: Check, problem: Option<&Problem>, agent: FolderAgent) -> Obj {
	let mut view = Obj::new();
	view.insert("check", check.name());
	view.insert("problem", problem.map(Problem::name));
	view.insert("reason", problem.and_then(Problem::reason).map(str::to_owned));
	view.insert("needs", problem.and_then(|problem| problem.needs(agent)));
	view.insert("link", problem.and_then(|problem| problem.link(agent)));
	view
}

/// The picked agent's checks, the first that failed (with the version it
/// needs and the link to the page that fixes it, where there is one), its sign-in and its update.
/// Before a check of this agent has ended its rows are unchecked; one starts if none runs.
pub fn health_view(app: &Arc<App>) -> Json {
	let rt = runtime(app);
	let agent = rt.agent();
	let own_command = start_command(app, agent).is_some();
	let (last, checking) = {
		let checks = app.agents.health.0.lock();
		(checks.last.clone().filter(|health| health.agent == agent && health.own_command == own_command), checks.running && !checks.quiet)
	};
	if last.is_none() && !checking {
		check_health(app);
	}
	let checking = checking || last.is_none();
	let health = last.unwrap_or_else(|| rt.unchecked_health());
	let checks: Json = health
		.rows
		.iter()
		.map(|row| {
			let (state, problem) = match &row.outcome {
				Outcome::Passed => ("passed", None),
				Outcome::Failed(problem) => ("failed", Some(problem)),
				Outcome::Unchecked => ("unchecked", None),
			};
			let mut view = failure(row.check, problem, agent);
			view.insert("state", state);
			view.insert("fact", row.fact.clone());
			Json::Obj(view)
		})
		.collect();
	let failing = health.failing().map(|(check, problem)| Json::Obj(failure(check, Some(&problem), agent)));
	json!({
		"agent": agent.name(),
		"checking": checking,
		"ownCommand": own_command,
		"checks": checks,
		"failing": failing,
		"login": login_view(app, agent),
		"update": update_view(app, agent),
	})
}

#[cfg(test)]
pub(crate) mod tests {
	use gs_base::clock;
	use gs_json::stringify;
	use gs_runtime::fake::FakeAgent;

	use super::*;
	use crate::app::agent_folder::set_folder_agent;
	use crate::app::agents::use_runtime;
	use crate::app::test_support::{scratch_dir, test_app};

	/// The last check, had it found the agent too old.
	pub(crate) fn found_too_old(app: &App) {
		let mut checks = app.agents.health.0.lock();
		let row = checks.last.as_mut().unwrap().rows.iter_mut().find(|row| row.check == Check::UpToDate).unwrap();
		row.outcome = Outcome::Failed(Problem::TooOld);
	}

	/// The view once the check running now has ended.
	pub(crate) async fn checked(app: &Arc<App>) -> Json {
		for _ in 0..500 {
			let view = health_view(app);
			if view["checking"] == Json::Bool(false) {
				return view;
			}
			clock::sleep(10).await;
		}
		panic!("the check never ended");
	}

	#[tokio::test]
	async fn the_first_read_starts_a_check_and_shows_unchecked_rows_until_it_ends() {
		let root = scratch_dir("health-first");
		let app = test_app(&root);
		let mut events = app.events.subscribe();
		let first = health_view(&app);
		assert_eq!(
			stringify(&first),
			r#"{"agent":"claude","checking":true,"ownCommand":false,"checks":[{"check":"installed","problem":null,"reason":null,"needs":null,"link":null,"state":"unchecked","fact":null},{"check":"node","problem":null,"reason":null,"needs":null,"link":null,"state":"unchecked","fact":null},{"check":"upToDate","problem":null,"reason":null,"needs":null,"link":null,"state":"unchecked","fact":null},{"check":"loggedIn","problem":null,"reason":null,"needs":null,"link":null,"state":"unchecked","fact":null}],"failing":null,"login":null,"update":null}"#
		);
		let view = checked(&app).await;
		assert!(view["checks"].items().iter().all(|check| check["state"].as_str() == Some("passed")), "the stand-in agent is ready");
		let mut told = 0;
		while let Ok(event) = events.try_recv() {
			told += usize::from(event.kind == EventKind::AgentHealth);
		}
		assert_eq!(told, 2, "the check's start and end");
	}

	#[tokio::test]
	async fn a_failing_check_runs_again_out_of_sight_when_the_window_comes_back() {
		let root = scratch_dir("health-return");
		let app = test_app(&root);
		let agent = FakeAgent::default();
		use_runtime(&app, agent.signed_out_runtime());
		let problem = |view: &Json| view["failing"]["problem"].as_str().map(str::to_owned);
		assert_eq!(problem(&checked(&app).await).as_deref(), Some("signedOut"));
		use_runtime(&app, agent.runtime());

		let mut events = app.events.subscribe();
		recheck_failing(&app);
		recheck_failing(&app);
		let meanwhile = health_view(&app);
		assert_eq!((problem(&meanwhile).as_deref(), &meanwhile["checking"]), (Some("signedOut"), &Json::Bool(false)), "the failure stays shown");
		assert!(events.try_recv().is_err(), "the start is not told");
		for _ in 0..500 {
			if problem(&health_view(&app)).is_none() {
				break;
			}
			clock::sleep(10).await;
		}
		assert_eq!(problem(&health_view(&app)), None);

		recheck_failing(&app);
		assert!(!app.agents.health.0.lock().running, "an agent that passed is not checked again");
	}

	#[tokio::test]
	async fn a_check_asked_for_while_one_runs_out_of_sight_shows() {
		let root = scratch_dir("health-asked");
		let app = test_app(&root);
		use_runtime(&app, FakeAgent::default().signed_out_runtime());
		checked(&app).await;
		recheck_failing(&app);
		let mut events = app.events.subscribe();
		check_health(&app);
		assert_eq!(health_view(&app)["checking"], Json::Bool(true));
		assert_eq!(events.try_recv().map(|event| event.kind).ok(), Some(EventKind::AgentHealth));
		checked(&app).await;
	}

	#[tokio::test]
	async fn picking_the_other_agent_checks_it() {
		let root = scratch_dir("health-pick");
		let app = test_app(&root);
		checked(&app).await;
		set_folder_agent(&app, FolderAgent::Codex).unwrap();
		let view = checked(&app).await;
		assert_eq!(view["agent"].as_str(), Some("codex"));
		let checks: Vec<&str> = view["checks"].items().iter().map(|check| check["check"].str_or_empty()).collect();
		assert_eq!(checks, ["installed", "upToDate", "loggedIn"]);
	}
}
