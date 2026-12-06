//! Typed views of Study hub records from `gs_services`: unified sessions list (lessons and talk
//! chats), active talk chat, and desk work (permission and interactive plan approvals).

use gpui_kit::SharedString;
use gs_core::contracts::chat::ChatKind;
use gs_core::session::turn_cause::TurnCause;
use gs_json::Json;
use gs_services::App;
use gs_services::talk::{all_sessions, chat_effort_view, chat_model_view, earlier_words};
use gs_services::turns::turn_liveness::is_turn_running;
use gs_services::turns::turn_runs::turn_failure;
use gs_services::turns::turn_work::lesson_work;

pub(crate) use crate::derive::settings_agent::{AgentHealthSummary, SetupFix};
use crate::derive::talk::{TalkLine, asks_date, read_earlier, talk_lines};
use crate::records::lesson::{BackgroundJob, parse_background_jobs};
use crate::records::lesson_approvals::{ApprovalItem, parse_approval};

/// One row in the Study hub's unified Sessions sidebar (either a Lesson or a quick Talk chat).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SessionSummary {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) kind: ChatKind,
	pub(crate) updated_at: i64,
	/// The agent whose session holds this record; None until a session starts on one.
	pub(crate) agent: Option<SharedString>,
	pub(crate) model: Option<SharedString>,
	/// The space the session belongs to; None for No space.
	pub(crate) space_id: Option<SharedString>,
	pub(crate) running: bool,
	pub(crate) asking: bool,
}

impl SessionSummary {
	pub(crate) fn is_lesson(&self) -> bool {
		self.kind != ChatKind::Talk
	}
}

/// Live desk work for a running Talk turn or active background helpers (steps, jobs, approvals).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AskDesk {
	pub(crate) live: bool,
	pub(crate) cause: Option<TurnCause>,
	pub(crate) steps: Vec<SharedString>,
	pub(crate) approvals: Vec<ApprovalItem>,
	pub(crate) jobs: Vec<BackgroundJob>,
}

/// Loaded state of one active Talk chat.
#[derive(Clone, Debug)]
pub(crate) struct AskChatLoad {
	pub(crate) title: SharedString,
	pub(crate) space_id: Option<SharedString>,
	pub(crate) model: Option<SharedString>,
	/// The effort the chat's next reply asks for, as the server works it out; None is the model's
	/// own default.
	pub(crate) effort: Option<SharedString>,
	pub(crate) lines: Vec<TalkLine>,
	pub(crate) asks_date: bool,
	pub(crate) running: bool,
	pub(crate) failure: Option<SharedString>,
	pub(crate) desk: AskDesk,
}

/// Outcome of loading a `/study/:id` record: either a Talk chat or a Lesson that opens in LessonPage.
pub(crate) enum OpenChatLoad {
	Talk(Box<AskChatLoad>),
	IsLesson,
}

/// Reads every session (lessons and talk chats) newest first, flagging approvals and open work.
pub(crate) fn read_all_sessions(app: &App) -> Vec<SessionSummary> {
	all_sessions(app)
		.into_iter()
		.map(|chat| {
			let id = SharedString::from(chat["id"].str_or_empty().to_owned());
			let kind = ChatKind::of(&chat);
			let fallback = if kind == ChatKind::Talk { "New chat" } else { "Untitled lesson" };
			let title = chat["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or(fallback);
			let updated_at = chat["updatedAt"]
				.as_str()
				.and_then(gs_base::time::parse_date)
				.or_else(|| chat["updatedAt"].as_i64())
				.or_else(|| chat["updatedAt"].as_f64().map(|v| v as i64))
				.unwrap_or(0);
			let agent = chat["agent"].as_str().filter(|a| !a.is_empty()).map(|a| SharedString::from(a.to_owned()));
			let model = chat["model"].as_str().filter(|m| !m.is_empty()).map(|m| SharedString::from(m.to_owned()));
			let running = chat["running"].truthy();
			let asking = lesson_work(app, &id).is_some_and(|work| !work["approvals"].items().is_empty());
			let space_id = chat["spaceId"].as_str().filter(|id| !id.is_empty()).map(|id| SharedString::from(id.to_owned()));
			SessionSummary { id, title: SharedString::from(title.to_owned()), kind, updated_at, agent, model, space_id, running, asking }
		})
		.collect()
}

/// Reads one session record: returns `OpenChatLoad::IsLesson` when `chat_id` is a Lesson so Study
/// routes seamlessly to the open-book Lesson view, or loads the full Talk chat otherwise.
pub(crate) fn read_talk_chat(app: &App, chat_id: &str) -> Result<OpenChatLoad, String> {
	let raw = app.stores.chats.get_chat(chat_id).ok_or_else(|| "Couldn't load this chat.".to_owned())?;
	if ChatKind::of(&raw) != ChatKind::Talk {
		return Ok(OpenChatLoad::IsLesson);
	}
	let title = raw["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or("Untitled chat");
	let space_id = raw["spaceId"].as_str().filter(|id| !id.is_empty()).map(|id| SharedString::from(id.to_owned()));
	let earlier = earlier_words(app, &raw).map_or_else(Vec::new, |v| read_earlier(&v));
	let messages = raw["messages"].items();
	let lines = talk_lines(messages, &earlier);
	let asks = asks_date(messages);
	let running = is_turn_running(app, chat_id);
	let failure = turn_failure(app, chat_id).map(SharedString::from);
	let desk = read_ask_work(app, chat_id);
	let model = chat_model_view(app, &raw).map(SharedString::from);
	let effort = chat_effort_view(app, &raw).map(SharedString::from);
	Ok(OpenChatLoad::Talk(Box::new(AskChatLoad { title: SharedString::from(title.to_owned()), space_id, model, effort, lines, asks_date: asks, running, failure, desk })))
}

/// Reads the live desk steps and permission/plan approval cards for `chat_id`.
pub(crate) fn read_ask_work(app: &App, chat_id: &str) -> AskDesk {
	let Some(raw) = lesson_work(app, chat_id) else {
		return AskDesk::default();
	};
	parse_ask_work(&raw)
}

/// Parses the work of a chat's running turn into `AskDesk`.
pub(crate) fn parse_ask_work(raw: &Json) -> AskDesk {
	let live = raw["live"].truthy();
	let cause = raw["cause"].as_str().and_then(TurnCause::parse);
	let steps: Vec<SharedString> = raw["steps"]
		.items()
		.iter()
		.filter_map(|step| step["text"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(|t| SharedString::from(t.to_owned())))
		.collect();
	let approvals: Vec<ApprovalItem> = raw["approvals"].items().iter().filter_map(parse_approval).collect();
	let jobs = parse_background_jobs(&raw["jobs"]);
	AskDesk { live, cause, steps, approvals, jobs }
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::records::lesson_approvals::{ApprovalKind, ApprovalSubject, ApprovalSubjectKind};

	#[test]
	fn parse_ask_work_reads_permission_and_plan_approvals() {
		let raw = json!({
			"live": true,
			"cause": "talk",
			"steps": [{ "text": "Reading syllabus.pdf" }],
			"jobs": [{ "id": "job_pdf_1", "line": "Looking closely at page 12 of HW5.pdf" }],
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
		assert_eq!(desk.jobs.len(), 1);
		assert_eq!(desk.jobs[0].id.as_ref(), "job_pdf_1");
		assert_eq!(desk.jobs[0].line.as_ref(), "Looking closely at page 12 of HW5.pdf");
		assert_eq!(desk.approvals.len(), 2);
		assert!(matches!(
			&desk.approvals[0].kind,
			ApprovalKind::Permission { subject: Some(ApprovalSubject { kind: ApprovalSubjectKind::Command, text }) } if text.as_ref() == "ls -la"
		));
		assert!(matches!(&desk.approvals[1].kind, ApprovalKind::Plan { title, items, .. } if title.as_ref() == "Update CSE 21" && items.len() == 1));
	}
}
