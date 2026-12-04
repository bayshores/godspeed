//! Single live service owner for Activity, You asked, Follow recent actions, Graph costs, and
//! sidebar teacher status, reading `gs_services` directly with zero HTTP.

use std::sync::Arc;

use gpui_kit::SharedString;
use gs_json::Json;
use gs_services::app::agent_actions::recent_agent_actions;
use gs_services::graph::extraction_runs::abort_extraction;
use gs_services::graph::graph::graph_costs;
use gs_services::jobs::observability::activity_feed;
use gs_services::jobs::{AbortRefusal, abort_job};
use gs_services::talk::talk_chats;
use gs_services::turns::is_turn_running;
use gs_services::turns::turn_runs::abort_turn;
use gs_services::turns::turn_work::{lesson_work, teacher_work};

use crate::derive::activity::{
	ActionTarget, ActivityBlob, ActivityFeedData, ActivityProcess, AgentActionRecord, ContextFootprint, CostRun, FailedJob, GraphCostData, ReadyLesson, StageCost, TalkSummary, TeacherRound,
	TeacherStep, iso_ms,
};

/// Complete snapshot of live Activity and teacher status read from `gs_services` or supplied by a test.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ActivitySnapshot {
	pub(crate) feed: ActivityFeedData,
	pub(crate) round: TeacherRound,
	pub(crate) recent: Vec<AgentActionRecord>,
	pub(crate) talks: Vec<TalkSummary>,
	pub(crate) lessons: Vec<ReadyLesson>,
	pub(crate) waiting_talks: Vec<SharedString>,
	pub(crate) waiting_lessons: Vec<SharedString>,
	pub(crate) graph_costs: Option<GraphCostData>,
}

/// Reads live Activity slices for `scope` (active space id, or `None` for no-space lessons).
/// `graph_costs` is only fetched when `include_costs` is true (i.e. when the Activity drawer is open).
pub(crate) fn read_activity_snapshot(app: &Arc<gs_services::App>, scope: Option<&str>, space_name: Option<SharedString>, include_costs: bool) -> ActivitySnapshot {
	let feed = read_activity_feed(app);
	let round = read_teacher_work(app);
	let recent = read_recent_actions(app);
	let talks = read_talk_summaries(app);
	let lessons = read_lesson_summaries(app);
	let (waiting_talks, waiting_lessons) = read_waiting_approvals(app, &talks, &lessons, &feed);
	let graph_costs = include_costs.then(|| read_graph_costs(app, scope, space_name)).flatten();
	ActivitySnapshot { feed, round, recent, talks, lessons, waiting_talks, waiting_lessons, graph_costs }
}

/// Parses one `AgentAction` JSON record from `recent_agent_actions` or an `EventKind::AgentAction` payload.
pub(crate) fn parse_action(raw: &Json) -> AgentActionRecord {
	let at = raw["at"].str_or_empty();
	let target = (!raw["target"].is_null()).then(|| ActionTarget {
		kind: raw["target"]["kind"].str_or_empty().to_owned().into(),
		id: raw["target"]["id"].str_or_empty().to_owned().into(),
	});
	AgentActionRecord {
		id: raw["id"].str_or_empty().to_owned().into(),
		at: at.to_owned().into(),
		at_ms: iso_ms(at),
		agent: raw["agent"].str_or_empty().to_owned().into(),
		label: raw["label"].str_or_empty().to_owned().into(),
		space_id: raw["spaceId"].as_str().map(|s| SharedString::from(s.to_owned())),
		target,
		page: raw["page"].str_or_empty().to_owned().into(),
		removed: raw["removed"].truthy(),
		open: raw["open"].truthy(),
		background: raw["background"].truthy(),
		stay: raw["stay"].truthy(),
	}
}

/// Reads the live background feed (`jobs`, `extractions`, `requests`, `failed`), oldest-first blobs.
pub(crate) fn read_activity_feed(app: &Arc<gs_services::App>) -> ActivityFeedData {
	parse_activity_feed(&activity_feed(app))
}

fn parse_activity_feed(raw: &Json) -> ActivityFeedData {
	let mut blobs: Vec<ActivityBlob> = Vec::new();
	for job in raw["jobs"].items() {
		let usage = &job["usage"];
		let last = &usage["lastStep"];
		let limit = as_u64(&job["contextLimit"]);
		let context = limit.and_then(|limit| {
			let input = as_u64(&last["inputTokens"])?;
			let used = input
				+ as_u64(&last["outputTokens"]).unwrap_or(0)
				+ as_u64(&last["cacheReadTokens"]).unwrap_or(0)
				+ as_u64(&last["cacheWriteTokens"]).unwrap_or(0);
			Some(ContextFootprint { used, limit })
		});
		blobs.push(ActivityBlob {
			id: job["id"].str_or_empty().to_owned().into(),
			process: ActivityProcess::Job,
			job_kind: job["kind"].as_str().map(|s| SharedString::from(s.to_owned())),
			phase: None,
			title: job["title"].str_or_empty().to_owned().into(),
			chat_id: job["chatId"].str_or_empty().to_owned().into(),
			opens_lesson: true,
			started_at: iso_ms(job["createdAt"].str_or_empty()),
			context,
			activity: job["activity"].str_or_empty().to_owned().into(),
			model: usage["model"].as_str().map(|s| SharedString::from(s.to_owned())),
			steps: as_u64(&usage["steps"]),
		});
	}
	for run in raw["extractions"].items() {
		blobs.push(ActivityBlob {
			id: run["id"].str_or_empty().to_owned().into(),
			process: ActivityProcess::Extraction,
			job_kind: None,
			phase: run["phase"].as_str().map(|s| SharedString::from(s.to_owned())),
			title: run["title"].str_or_empty().to_owned().into(),
			chat_id: run["chatId"].str_or_empty().to_owned().into(),
			opens_lesson: run["kind"].as_str() == Some("chat"),
			started_at: as_i64(&run["startedAt"]).unwrap_or(0),
			context: None,
			activity: SharedString::default(),
			model: None,
			steps: None,
		});
	}
	for req in raw["requests"].items() {
		blobs.push(ActivityBlob {
			id: req["id"].str_or_empty().to_owned().into(),
			process: ActivityProcess::Request,
			job_kind: None,
			phase: None,
			title: req["title"].str_or_empty().to_owned().into(),
			chat_id: SharedString::default(),
			opens_lesson: false,
			started_at: as_i64(&req["startedAt"]).unwrap_or(0),
			context: None,
			activity: SharedString::default(),
			model: None,
			steps: None,
		});
	}
	blobs.sort_by_key(|b| b.started_at);
	let failed = raw["failed"]
		.items()
		.iter()
		.map(|item| FailedJob {
			id: item["id"].str_or_empty().to_owned().into(),
			title: item["title"].str_or_empty().to_owned().into(),
			error: item["error"].str_or_empty().to_owned().into(),
		})
		.collect();
	ActivityFeedData { blobs, failed }
}

/// Reads the currently running Ask round of work from `teacher_work`.
pub(crate) fn read_teacher_work(app: &gs_services::App) -> TeacherRound {
	let raw = teacher_work(app);
	let steps = raw["steps"]
		.items()
		.iter()
		.map(|s| TeacherStep {
			id: s["id"].str_or_empty().to_owned().into(),
			at_ms: iso_ms(s["at"].str_or_empty()),
			text: s["text"].str_or_empty().to_owned().into(),
		})
		.collect();
	TeacherRound {
		live: raw["live"].truthy(),
		since_ms: raw["since"].as_str().map(iso_ms).filter(|ms| *ms > 0),
		chat_id: raw["chatId"].as_str().map(|s| SharedString::from(s.to_owned())),
		writing: raw["writing"].truthy(),
		steps,
	}
}

/// Reads recent actions newest first.
pub(crate) fn read_recent_actions(app: &gs_services::App) -> Vec<AgentActionRecord> {
	recent_agent_actions(app).iter().map(parse_action).collect()
}

/// Reads talk chat summaries newest first for Activity's "You asked" section.
pub(crate) fn read_talk_summaries(app: &gs_services::App) -> Vec<TalkSummary> {
	talk_chats(app)
		.into_iter()
		.map(|chat| TalkSummary {
			id: chat["id"].str_or_empty().to_owned().into(),
			title: chat["title"].str_or_empty().to_owned().into(),
			running: chat["running"].truthy(),
			answered: chat["answered"].truthy(),
		})
		.collect()
}

/// Reads open non-talk lesson ids and titles for tracking ready lessons (`your turn`).
fn read_lesson_summaries(app: &gs_services::App) -> Vec<ReadyLesson> {
	app.stores
		.chats
		.list_chats()
		.into_iter()
		.filter(|c| c["kind"].as_str() != Some("talk"))
		.map(|c| {
			let id = c["id"].str_or_empty().to_owned();
			let title = c["title"].as_str().filter(|t| !t.is_empty()).unwrap_or(&id).to_owned();
			ReadyLesson { id: id.into(), title: title.into() }
		})
		.collect()
}

/// Finds running talk chats and active lessons (running turn or active background job) whose desk
/// currently holds at least one waiting approval card, avoiding O(N) reads across idle history.
fn read_waiting_approvals(app: &gs_services::App, talks: &[TalkSummary], lessons: &[ReadyLesson], feed: &ActivityFeedData) -> (Vec<SharedString>, Vec<SharedString>) {
	let has_approval = |id: &str| lesson_work(app, id).is_some_and(|w| !w["approvals"].items().is_empty());
	let waiting_talks = talks.iter().filter(|t| t.running && has_approval(&t.id)).map(|t| t.id.clone()).collect();
	let waiting_lessons = lessons
		.iter()
		.filter(|l| (is_turn_running(app, &l.id) || feed.blobs.iter().any(|b| b.chat_id == l.id)) && has_approval(&l.id))
		.map(|l| l.id.clone())
		.collect();
	(waiting_talks, waiting_lessons)
}

/// Reads Graph costs for `scope`, returning `None` when no extraction runs exist yet.
pub(crate) fn read_graph_costs(app: &gs_services::App, scope: Option<&str>, space_name: Option<SharedString>) -> Option<GraphCostData> {
	let raw = match graph_costs(app, scope) {
		Ok(raw) => raw,
		Err(err) => {
			eprintln!("[activity] couldn't read graph costs: {err}");
			return None;
		}
	};
	parse_graph_costs(&raw, space_name)
}

fn parse_graph_costs(raw: &Json, space_name: Option<SharedString>) -> Option<GraphCostData> {
	let runs: Vec<CostRun> = raw["runs"]
		.items()
		.iter()
		.map(|r| CostRun {
			title: r["title"].str_or_empty().to_owned().into(),
			started_at: as_i64(&r["startedAt"]).unwrap_or(0),
			merged_nodes: as_u64(&r["merged"]["nodes"]),
		})
		.collect();
	if runs.is_empty() {
		return None;
	}
	Some(GraphCostData {
		space_name,
		extraction: parse_stage(&raw["stages"]["extraction"]),
		audit: parse_stage(&raw["stages"]["audit"]),
		runs,
	})
}

fn parse_stage(stage: &Json) -> StageCost {
	let providers: Vec<SharedString> = if let Some(arr) = stage["subscriptionProviders"].as_arr() {
		arr.iter().filter_map(|v| v.as_str()).map(|s| SharedString::from(s.to_owned())).collect()
	} else if as_u64(&stage["subscriptionRuns"]).unwrap_or(0) > 0 {
		vec!["ChatGPT".into()]
	} else {
		Vec::new()
	};
	StageCost {
		input_tokens: as_u64(&stage["tokens"]["inputTokens"]).unwrap_or(0),
		output_tokens: as_u64(&stage["tokens"]["outputTokens"]).unwrap_or(0),
		unpriced_runs: as_u64(&stage["unpricedRuns"]).unwrap_or(0),
		providers,
	}
}

/// Stops a running sub-agent job or extraction run; already-ended jobs succeed cleanly.
pub(crate) fn abort_background(app: &Arc<gs_services::App>, process: ActivityProcess, id: &str, chat_id: &str) -> Result<(), String> {
	match process {
		ActivityProcess::Job => match abort_job(app, id)? {
			Ok(()) | Err(AbortRefusal::NotFound | AbortRefusal::NotRunning) => Ok(()),
		},
		ActivityProcess::Extraction => {
			let _ = abort_extraction(app, chat_id);
			Ok(())
		}
		ActivityProcess::Request => Ok(()),
	}
}

/// Aborts a running Ask talk turn by chat id.
pub(crate) fn abort_talk_turn(app: &gs_services::App, chat_id: &str) -> bool {
	abort_turn(app, chat_id)
}

fn as_u64(v: &Json) -> Option<u64> {
	v.as_i64().and_then(|n| u64::try_from(n).ok()).or_else(|| v.as_f64().filter(|f| f.is_finite() && *f >= 0.).map(|f| f as u64))
}

fn as_i64(v: &Json) -> Option<i64> {
	v.as_i64().or_else(|| v.as_f64().filter(|f| f.is_finite()).map(|f| f as i64))
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn parses_activity_feed_and_graph_costs_faithfully() {
		let feed = parse_activity_feed(&json!({
			"jobs": [{
				"id": "job_1",
				"kind": "pdf",
				"chatId": "c1",
				"title": "Probability",
				"createdAt": "2026-11-29T12:00:00Z",
				"activity": "Reading page 3",
				"contextLimit": 200000,
				"usage": {
					"model": "agent:claude",
					"steps": 4,
					"lastStep": { "inputTokens": 1200, "outputTokens": 300, "cacheReadTokens": 500 }
				}
			}],
			"extractions": [{ "id": "c2", "chatId": "c2", "kind": "chat", "title": "Eigenvalues", "phase": "extracting", "startedAt": 1000 }],
			"failed": [{ "id": "job_old", "title": "Old job", "error": "Timed out" }],
			"requests": []
		}));
		assert_eq!(feed.blobs.len(), 2);
		assert_eq!(feed.blobs[0].process, ActivityProcess::Extraction);
		assert_eq!(feed.blobs[1].context, Some(ContextFootprint { used: 2000, limit: 200000 }));
		assert_eq!(feed.failed.len(), 1);

		let costs = parse_graph_costs(
			&json!({
				"stages": {
					"extraction": { "tokens": { "inputTokens": 4000, "outputTokens": 500 }, "unpricedRuns": 1, "subscriptionProviders": ["Your agent"] },
					"audit": { "tokens": { "inputTokens": 1000, "outputTokens": 200 }, "unpricedRuns": 0 }
				},
				"runs": [{ "title": "/notes/ch1.md", "startedAt": 5000, "merged": { "nodes": 6 } }]
			}),
			Some("Linear algebra".into()),
		)
		.unwrap();
		assert_eq!(costs.extraction.input_tokens, 4000);
		assert_eq!(costs.runs[0].merged_nodes, Some(6));
	}
}
