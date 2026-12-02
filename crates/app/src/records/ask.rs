//! Typed views of Ask page records from `gs_services`: talk chats list, active talk chat,
//! desk work (permission and interactive plan approvals), agent health, and agent models.

use std::sync::Arc;

use gpui_kit::SharedString;
use gs_core::session::turn_cause::TurnCause;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::Json;
use gs_services::App;
use gs_services::app::agent_folder::agent_folder_view;
use gs_services::app::agent_health::health_view;
use gs_services::app::agent_models::agent_models;
use gs_services::talk::{earlier_words, talk_chats};
use gs_services::turns::turn_liveness::is_turn_running;
use gs_services::turns::turn_runs::turn_failure;
use gs_services::turns::turn_work::lesson_work;

use crate::derive::talk::{TalkLine, agent_label, asks_date, read_earlier, talk_lines};

/// One row in the Ask page's Chats list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TalkChatSummary {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) updated_at: i64,
	pub(crate) agent: SharedString,
	pub(crate) model: Option<SharedString>,
	/// The space the chat is about; None for No space.
	pub(crate) space_id: Option<SharedString>,
	pub(crate) running: bool,
	pub(crate) asking: bool,
}

/// One model choice offered by the active agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AgentModelOption {
	pub(crate) id: SharedString,
	pub(crate) label: SharedString,
	pub(crate) default: bool,
}

/// What `SetupFoot`'s primary fix button does when the agent check fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SetupFix {
	SignIn,
	Update,
	Install { link: SharedString },
	Recheck,
}

/// Compact agent-setup state shown above the Ask writing row when the picked agent is not ready.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AgentHealthSummary {
	pub(crate) agent: SharedString,
	pub(crate) checking: bool,
	pub(crate) askable: bool,
	pub(crate) title: Option<SharedString>,
	pub(crate) detail: Option<SharedString>,
	pub(crate) fix: Option<SetupFix>,
	pub(crate) login_url: Option<SharedString>,
	pub(crate) login_takes_code: bool,
	pub(crate) login_failed: Option<SharedString>,
	pub(crate) updating: bool,
	pub(crate) update_line: Option<SharedString>,
	pub(crate) update_failed: Option<SharedString>,
}

impl Default for AgentHealthSummary {
	fn default() -> Self {
		AgentHealthSummary {
			agent: "claude".into(),
			checking: false,
			askable: true,
			title: None,
			detail: None,
			fix: None,
			login_url: None,
			login_takes_code: false,
			login_failed: None,
			updating: false,
			update_line: None,
			update_failed: None,
		}
	}
}

/// What a permission card's subject block displays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SubjectKind {
	Command,
	Other,
}

pub(crate) use super::lesson_approvals::PlanApprovalItem;

/// A permission or interactive plan card waiting on the Ask desk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ApprovalCardKind {
	Permission {
		text: SharedString,
		subject: Option<(SubjectKind, SharedString)>,
	},
	Plan {
		title: SharedString,
		summary: SharedString,
		tier: SharedString,
		scope: SharedString,
		items: Vec<PlanApprovalItem>,
	},
}

/// One waiting approval card on the Ask desk, oldest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AskApproval {
	pub(crate) id: SharedString,
	pub(crate) kind: ApprovalCardKind,
}

/// Live desk work for a running Ask turn (steps + permission/plan approvals, no paper sheet).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AskDesk {
	pub(crate) live: bool,
	pub(crate) cause: Option<TurnCause>,
	pub(crate) steps: Vec<SharedString>,
	pub(crate) approvals: Vec<AskApproval>,
}

/// Loaded state of one active Ask chat.
#[derive(Clone, Debug)]
pub(crate) struct AskChatLoad {
	pub(crate) model: Option<SharedString>,
	pub(crate) lines: Vec<TalkLine>,
	pub(crate) asks_date: bool,
	pub(crate) running: bool,
	pub(crate) failure: Option<SharedString>,
	pub(crate) desk: AskDesk,
}

/// Reads every talk chat newest first, flagging any waiting approval (`asking`).
pub(crate) fn read_talk_chats(app: &App) -> Vec<TalkChatSummary> {
	talk_chats(app)
		.into_iter()
		.map(|chat| {
			let id = SharedString::from(chat["id"].str_or_empty().to_owned());
			let title = chat["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or("New chat");
			let updated_at = chat["updatedAt"]
				.as_str()
				.and_then(gs_base::time::parse_date)
				.or_else(|| chat["updatedAt"].as_i64())
				.or_else(|| chat["updatedAt"].as_f64().map(|v| v as i64))
				.unwrap_or(0);
			let agent = chat["agent"].as_str().filter(|a| !a.is_empty()).unwrap_or("claude");
			let model = chat["model"].as_str().filter(|m| !m.is_empty()).map(|m| SharedString::from(m.to_owned()));
			let running = chat["running"].truthy();
			let asking = lesson_work(app, &id).is_some_and(|work| !work["approvals"].items().is_empty());
			let space_id = chat["spaceId"].as_str().filter(|id| !id.is_empty()).map(|id| SharedString::from(id.to_owned()));
			TalkChatSummary { id, title: SharedString::from(title.to_owned()), updated_at, agent: SharedString::from(agent.to_owned()), model, space_id, running, asking }
		})
		.collect()
}

/// Reads one talk chat's persisted record, carried-over terminal words, live work, and failure.
pub(crate) fn read_talk_chat(app: &App, chat_id: &str) -> Result<AskChatLoad, String> {
	let raw = app.stores.chats.get_chat(chat_id).ok_or_else(|| "Couldn't load this chat.".to_owned())?;
	let earlier = earlier_words(app, &raw).map_or_else(Vec::new, |v| read_earlier(&v));
	let messages = raw["messages"].items();
	let lines = talk_lines(messages, &earlier);
	let asks = asks_date(messages);
	let running = is_turn_running(app, chat_id);
	let failure = turn_failure(app, chat_id).map(SharedString::from);
	let desk = read_ask_work(app, chat_id);
	let model = raw["model"].as_str().filter(|m| !m.is_empty()).map(|m| SharedString::from(m.to_owned()));
	Ok(AskChatLoad { model, lines, asks_date: asks, running, failure, desk })
}

/// Reads the live desk steps and permission/plan approval cards for `chat_id`.
pub(crate) fn read_ask_work(app: &App, chat_id: &str) -> AskDesk {
	let Some(raw) = lesson_work(app, chat_id) else {
		return AskDesk::default();
	};
	parse_ask_work(&raw)
}

/// Parses `GET /api/chats/{id}/work` JSON into `AskDesk`.
pub(crate) fn parse_ask_work(raw: &Json) -> AskDesk {
	let live = raw["live"].truthy();
	let cause = raw["cause"].as_str().and_then(TurnCause::parse);
	let steps: Vec<SharedString> = raw["steps"]
		.items()
		.iter()
		.filter_map(|step| step["text"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(|t| SharedString::from(t.to_owned())))
		.collect();
	let approvals: Vec<AskApproval> = raw["approvals"].items().iter().filter_map(parse_approval).collect();
	AskDesk { live, cause, steps, approvals }
}

fn parse_approval(raw: &Json) -> Option<AskApproval> {
	let id = raw["id"].as_str().filter(|id| !id.is_empty())?;
	let kind = if raw["kind"].as_str() == Some("plan") {
		let title = raw["title"].as_str().or_else(|| raw["text"].as_str()).unwrap_or("Proposed plan");
		let summary = raw["summary"].as_str().unwrap_or_default();
		let tier = raw["weight"]["tier"].as_str().unwrap_or("medium");
		let scope = raw["weight"]["label"].as_str().unwrap_or_default();
		let items = raw["items"]
			.items()
			.iter()
			.filter_map(|item| {
				let item_id = item["id"].as_str().filter(|s| !s.is_empty())?;
				let label = item["label"].as_str().filter(|s| !s.is_empty())?;
				let detail = item["detail"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
				Some(PlanApprovalItem { id: SharedString::from(item_id.to_owned()), label: SharedString::from(label.to_owned()), detail })
			})
			.collect();
		ApprovalCardKind::Plan {
			title: SharedString::from(title.to_owned()),
			summary: SharedString::from(summary.to_owned()),
			tier: SharedString::from(tier.to_owned()),
			scope: SharedString::from(scope.to_owned()),
			items,
		}
	} else {
		let text = raw["text"].as_str().filter(|t| !t.is_empty())?;
		let subject = raw["subject"].as_obj().and_then(|sub| {
			let body = sub.get("text")?.as_str().filter(|t| !t.is_empty())?;
			let kind = if sub.get("kind").and_then(Json::as_str) == Some("command") { SubjectKind::Command } else { SubjectKind::Other };
			Some((kind, SharedString::from(body.to_owned())))
		});
		ApprovalCardKind::Permission { text: SharedString::from(text.to_owned()), subject }
	};
	Some(AskApproval { id: SharedString::from(id.to_owned()), kind })
}

/// Reads the picked agent's health status for `SetupFoot`.
pub(crate) fn read_agent_health(app: &Arc<App>) -> AgentHealthSummary {
	parse_agent_health(&health_view(app))
}

/// Parses `health_view` JSON into `AgentHealthSummary`.
pub(crate) fn parse_agent_health(raw: &Json) -> AgentHealthSummary {
	let agent = raw["agent"].as_str().filter(|a| !a.is_empty()).unwrap_or("claude");
	let label = agent_label(agent);
	let checking = raw["checking"].truthy();
	let login_url = raw["login"]["url"].as_str().filter(|u| !u.is_empty()).map(|u| SharedString::from(u.to_owned()));
	let login_takes_code = raw["login"]["code"].truthy();
	let login_failed = raw["login"]["failed"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
	let update_state = raw["update"]["state"].as_str();
	let updating = update_state == Some("running");
	let update_line = raw["update"]["line"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
	let update_failed = (update_state == Some("failed")).then(|| {
		let cmd = raw["update"]["command"].as_str().unwrap_or_default();
		let line = raw["update"]["line"].as_str().unwrap_or("Update failed.");
		if cmd.is_empty() { SharedString::from(line.to_owned()) } else { SharedString::from(format!("{line} Run: {cmd}")) }
	});

	let failing = raw["failing"].as_obj();
	let (askable, title, detail, fix) = match failing {
		None => (true, None, None, None),
		Some(fail) => {
			let problem = fail.get("problem").and_then(Json::as_str).unwrap_or_default();
			let needs = fail.get("needs").and_then(Json::as_str);
			let reason = fail.get("reason").and_then(Json::as_str);
			let link = fail.get("link").and_then(Json::as_str).filter(|l| !l.is_empty());
			let (title, detail, fix) = match problem {
				"notInstalled" => (
					format!("{label} isn't installed."),
					reason.map(str::to_owned),
					link.map_or(SetupFix::Recheck, |l| SetupFix::Install { link: SharedString::from(l.to_owned()) }),
				),
				"noNode" => (
					"Node.js needs an update.".to_owned(),
					needs.map(|n| format!("Needs Node.js {n} or newer.")).or_else(|| reason.map(str::to_owned)),
					link.map_or(SetupFix::Recheck, |l| SetupFix::Install { link: SharedString::from(l.to_owned()) }),
				),
				"tooOld" => (
					format!("{label} needs an update."),
					needs.map(|n| format!("Version {n} or newer is required.")),
					SetupFix::Update,
				),
				"signedOut" => (
					format!("Sign in to {label} to ask."),
					reason.map(str::to_owned),
					SetupFix::SignIn,
				),
				"billsByUse" => (
					format!("{label} is signed in with pay-per-use billing."),
					reason.map(str::to_owned).or_else(|| Some("Sign in with a subscription plan to avoid per-use API billing.".to_owned())),
					SetupFix::SignIn,
				),
				"freeAccount" => (
					format!("{label} needs a paid plan."),
					reason.map(str::to_owned),
					link.map_or(SetupFix::Recheck, |l| SetupFix::Install { link: SharedString::from(l.to_owned()) }),
				),
				"noHelper" => (
					"godspeed needs to be reinstalled.".to_owned(),
					reason.map(str::to_owned),
					link.map_or(SetupFix::Recheck, |l| SetupFix::Install { link: SharedString::from(l.to_owned()) }),
				),
				_ => (
					format!("{label} isn't ready."),
					reason.map(str::to_owned),
					SetupFix::Recheck,
				),
			};
			(checking, Some(SharedString::from(title)), detail.map(SharedString::from), Some(fix))
		}
	};

	AgentHealthSummary {
		agent: SharedString::from(agent.to_owned()),
		checking,
		askable,
		title,
		detail,
		fix,
		login_url,
		login_takes_code,
		login_failed,
		updating,
		update_line,
		update_failed,
	}
}

/// Fetches the picked agent's available models and its saved starting model.
pub(crate) async fn read_agent_models(app: &Arc<App>) -> (SharedString, Vec<AgentModelOption>, Option<SharedString>) {
	let folder = agent_folder_view(app);
	let agent = folder["agent"].as_str().filter(|a| !a.is_empty()).unwrap_or("claude").to_owned();
	let saved = folder["model"][agent.as_str()].as_str().filter(|m| !m.is_empty()).map(|m| SharedString::from(m.to_owned()));
	let models = match agent_models(app).await {
		Ok(raw) => raw["models"]
			.items()
			.iter()
			.filter_map(|item| {
				let id = item["id"].as_str().filter(|id| !id.is_empty())?;
				let label = item["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(id);
				Some(AgentModelOption { id: SharedString::from(id.to_owned()), label: SharedString::from(label.to_owned()), default: item["default"].truthy() })
			})
			.collect(),
		Err(why) => {
			eprintln!("[ask] could not list models for {agent}: {why}");
			Vec::new()
		}
	};
	(SharedString::from(agent), models, saved)
}

/// Parses an agent identifier string into `FolderAgent`.
pub(crate) fn parse_folder_agent(name: &str) -> FolderAgent {
	FolderAgent::from_name(name).unwrap_or(FolderAgent::Claude)
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn parse_ask_work_reads_permission_and_plan_approvals() {
		let raw = json!({
			"live": true,
			"cause": "talk",
			"steps": [{ "text": "Reading syllabus.pdf" }],
			"approvals": [
				{ "id": "a1", "kind": "permission", "text": "Claude wants to run this command.", "subject": { "kind": "command", "text": "ls -la" } },
				{
					"id": "p1",
					"kind": "plan",
					"title": "Update CSE 21",
					"summary": "Check the syllabus and add new homework deadlines.",
					"weight": { "tier": "medium", "label": "2 files, ~8k tokens" },
					"items": [{ "id": "hw7", "label": "Add HW 7", "detail": "Due Friday" }]
				}
			]
		});
		let desk = parse_ask_work(&raw);
		assert!(desk.live);
		assert_eq!(desk.cause, Some(TurnCause::Talk));
		assert_eq!(desk.steps, vec![SharedString::from("Reading syllabus.pdf")]);
		assert_eq!(desk.approvals.len(), 2);
		assert!(matches!(&desk.approvals[0].kind, ApprovalCardKind::Permission { subject: Some((SubjectKind::Command, cmd)), .. } if cmd.as_ref() == "ls -la"));
		assert!(matches!(&desk.approvals[1].kind, ApprovalCardKind::Plan { title, items, .. } if title.as_ref() == "Update CSE 21" && items.len() == 1));
	}

	#[test]
	fn parse_agent_health_marks_unhealthy_agent_unaskable_when_not_checking() {
		let healthy = parse_agent_health(&json!({ "agent": "claude", "checking": false, "failing": null, "login": null, "update": null }));
		assert!(healthy.askable);
		assert!(healthy.title.is_none());

		let not_signed_in = parse_agent_health(&json!({
			"agent": "claude",
			"checking": false,
			"failing": { "check": "account", "problem": "signedOut", "reason": null, "needs": null, "link": null },
			"login": null,
			"update": null
		}));
		assert!(!not_signed_in.askable);
		assert_eq!(not_signed_in.title.as_deref(), Some("Sign in to Claude Code to ask."));
		assert_eq!(not_signed_in.fix, Some(SetupFix::SignIn));

		let no_node = parse_agent_health(&json!({
			"agent": "claude",
			"checking": false,
			"failing": { "check": "node", "problem": "noNode", "reason": null, "needs": "22", "link": "https://nodejs.org" },
			"login": null,
			"update": null
		}));
		assert!(!no_node.askable);
		assert_eq!(no_node.detail.as_deref(), Some("Needs Node.js 22 or newer."));
		assert_eq!(no_node.fix, Some(SetupFix::Install { link: SharedString::from("https://nodejs.org") }));

		let bills = parse_agent_health(&json!({
			"agent": "claude",
			"checking": false,
			"failing": { "check": "account", "problem": "billsByUse", "reason": null, "needs": null, "link": null },
			"login": null,
			"update": null
		}));
		assert_eq!(bills.fix, Some(SetupFix::SignIn));

		let free = parse_agent_health(&json!({
			"agent": "claude",
			"checking": false,
			"failing": { "check": "account", "problem": "freeAccount", "reason": null, "needs": null, "link": "https://claude.ai/upgrade" },
			"login": null,
			"update": null
		}));
		assert_eq!(free.fix, Some(SetupFix::Install { link: SharedString::from("https://claude.ai/upgrade") }));
	}
}
