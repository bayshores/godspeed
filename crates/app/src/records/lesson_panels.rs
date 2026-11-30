//! Service reads and typed projections for Lesson stats, Document panel files, Cheat sheet views,
//! and problem dismissal (`dismiss_appends` / `park_dismissal`).

use std::sync::Arc;

use gpui_kit::SharedString;
use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_core::graph::graph_deletion::ChatDeleteMode;
use gs_core::messages::input_events::{ChatInput, DismissInput, dismiss_appends};
use gs_core::session::prices::session_cost;
use gs_json::{Json, json};
use gs_services::app::reading_pages::PieceQuery;
use gs_services::cheat_sheets::space_sheets_view;
use gs_services::spaces::citations::cited_page;
use gs_services::turns::chats::{delete_chat_session, session_coverage};
use gs_services::turns::compaction::summarize_at_tokens;
use gs_services::turns::dismissal_park::park_dismissal;
use gs_services::turns::lesson_problems::documents_view;
use gs_services::turns::turn_liveness::is_turn_running;

use crate::derive::lesson_dock::LessonDocument;
use crate::records::lesson::{PendingQuestion, QuestionKind};

/// Summary figures shown in the Lesson stats pop-up card.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LessonStatsData {
	pub(crate) replies: usize,
	pub(crate) context_tokens: Option<f64>,
	pub(crate) summarize_at: Option<f64>,
	pub(crate) providers: Vec<String>,
	pub(crate) covered_count: usize,
	pub(crate) total_messages: usize,
	pub(crate) extracting: bool,
}

/// One deadline in the lesson's space that can be viewed in the Cheat sheet dock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SheetDeadline {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
}

/// One card/section rendered inside the docked Cheat sheet panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SheetSection {
	pub(crate) heading: SharedString,
	pub(crate) body: SharedString,
}

/// Loaded Cheat sheet view for the docked Cheat sheet panel.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SheetViewData {
	pub(crate) deadline_id: SharedString,
	pub(crate) deadline_name: SharedString,
	pub(crate) date: Option<SharedString>,
	pub(crate) version_count: usize,
	pub(crate) rules: Vec<SharedString>,
	pub(crate) sections: Vec<SheetSection>,
	pub(crate) running: bool,
	pub(crate) error: Option<SharedString>,
}

/// Combined panel metadata read for an open lesson.
pub(crate) struct PanelsSnapshot {
	pub(crate) stats: LessonStatsData,
	pub(crate) documents: Vec<LessonDocument>,
	pub(crate) list_file_id: Option<SharedString>,
	pub(crate) sheet_deadlines: Vec<SheetDeadline>,
	pub(crate) default_deadline_id: Option<SharedString>,
}

/// Renders one full PDF page as PNG bytes for the docked Document panel.
pub(crate) async fn fetch_doc_page_png(app: &Arc<gs_services::App>, file_id: &str, page_num: usize) -> Result<Arc<[u8]>, String> {
	let query = PieceQuery { crop: None, w: Some("1000"), ink: None };
	cited_page(app, file_id, &page_num.to_string(), query).await.map(|b| Arc::<[u8]>::from(b.as_slice())).map_err(|err| format!("{err:?}"))
}

/// Deletes `chat_id` while preserving graph facts, returning any server refusal message.
pub(crate) async fn delete_lesson_now(app: &Arc<gs_services::App>, chat_id: &str) -> Result<(), String> {
	match delete_chat_session(app, chat_id, ChatDeleteMode::PreserveGraph).await {
		Ok(Ok(_)) => Ok(()),
		Ok(Err(refusal)) => Err(refusal.error.to_owned()),
		Err(err) => Err(err),
	}
}

/// Discards the open problem `call_id` in `chat_id`, parking it when a turn is currently running.
pub(crate) fn dismiss_problem_now(app: &Arc<gs_services::App>, chat_id: &str, call_id: &str) -> Result<(), String> {
	let input = DismissInput { problem_call_id: call_id.to_owned() };
	{
		let _guard = app.locks.lock(LockKey::Chat(chat_id));
		let chat = app.stores.chats.get_chat(chat_id).ok_or_else(|| "Unknown chat".to_owned())?;
		if is_turn_running(app, chat_id) {
			park_dismissal(app, chat_id, input);
			return Ok(());
		}
		let appends = dismiss_appends(&chat, &input).map_err(|err| err.0)?;
		let mut messages = chat["messages"].as_arr().cloned().unwrap_or_default();
		messages.extend(appends);
		app.stores.chats.save_messages(chat_id, &messages)?;
	}
	app.events.emit(EventKind::RecordChanged, json!({ "chatId": chat_id }));
	Ok(())
}

/// Builds the `ChatInput` that skips/dismisses a waiting question without recording a graded miss:
/// `OpenerAnswer { answer: None }` for a next-topic opener, or `Answer { dismissed: true }` for a
/// teacher-asked question.
pub(crate) fn build_skip_input(question: &PendingQuestion) -> ChatInput {
	if let Some(id) = &question.opener_call_id {
		return ChatInput::OpenerAnswer { topic_done_call_id: id.to_string(), answer: None };
	}
	let kind = match &question.kind {
		QuestionKind::Choice { .. } => "quiz",
		QuestionKind::MultiChoice(spec) => if spec.allow_other { "ask" } else { "quiz" },
		QuestionKind::Typed { kind_name, .. } => kind_name,
		QuestionKind::Written(spec) => spec.kind_name,
		QuestionKind::Code(_) => "code",
	};
	ChatInput::Answer {
		tool_call_id: question.tool_call_id.to_string(),
		answer: json!({
			"kind": kind,
			"questionText": question.question.as_ref(),
			"dismissed": true,
			"dontKnow": false,
			"answers": [],
		}),
		attachments: None,
	}
}

/// Parses `space_sheets_view`'s `{ cards }` (`sheet_cards` emits `deadlineId` + `name`).
pub(crate) fn parse_sheet_deadlines(view: &Json) -> Vec<SheetDeadline> {
	view["cards"]
		.items()
		.iter()
		.filter_map(|card| {
			let id = card["deadlineId"].as_str().filter(|s| !s.is_empty())?;
			let name = card["name"].as_str().filter(|s| !s.is_empty())?;
			Some(SheetDeadline { id: SharedString::from(id.to_owned()), name: SharedString::from(name.to_owned()) })
		})
		.collect()
}

/// Reads Lesson stats, Document list and Cheat sheet deadlines for `chat_id`.
pub(crate) async fn read_panels_snapshot(app: &Arc<gs_services::App>, chat_id: &str) -> Option<PanelsSnapshot> {
	let chat = app.stores.chats.get_chat(chat_id)?;
	let cost = session_cost(&chat);
	let providers = cost["subscriptionProviders"].items().iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
	let replies = chat["usage"]["turns"].items().len();
	let context_tokens = chat["usage"]["contextTokens"].as_f64();
	let summarize_at = app.stores.settings.effective_settings().ok().map(|eff| summarize_at_tokens(&eff, &Json::Null));
	let cov = session_coverage(app, &chat).ok();
	let stats = LessonStatsData {
		replies,
		context_tokens,
		summarize_at,
		providers,
		covered_count: cov.as_ref().and_then(|c| c["coveredCount"].as_f64()).unwrap_or(0.0) as usize,
		total_messages: cov.as_ref().and_then(|c| c["totalMessages"].as_f64()).unwrap_or(0.0) as usize,
		extracting: cov.as_ref().is_some_and(|c| c["running"].truthy()),
	};
	let docs_json = documents_view(app, &chat).await;
	let documents: Vec<LessonDocument> = docs_json["documents"]
		.items()
		.iter()
		.map(|d| LessonDocument {
			id: SharedString::from(d["id"].str_or_empty().to_owned()),
			name: SharedString::from(d["name"].str_or_empty().to_owned()),
			path: d["path"].as_str().map(|s| SharedString::from(s.to_owned())),
			pdf: d["pdf"].truthy(),
			pages: d["pages"].as_f64().map(|n| n as usize),
			aspect: d["aspect"].as_f64().map(|n| n as f32),
		})
		.collect();
	let list_file_id = docs_json["listFileId"].as_str().map(|s| SharedString::from(s.to_owned()));
	let sheet_deadlines = chat["spaceId"]
		.as_str()
		.filter(|s| !s.is_empty())
		.and_then(|space_id| space_sheets_view(app, space_id).ok())
		.map(|view| parse_sheet_deadlines(&view))
		.unwrap_or_default();
	let default_deadline_id = chat["deadlineId"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
	Some(PanelsSnapshot { stats, documents, list_file_id, sheet_deadlines, default_deadline_id })
}

/// Projects `cheat_sheet_view`'s JSON into `SheetViewData`.
pub(crate) fn parse_sheet_view(deadline_id: &SharedString, view: &Json) -> SheetViewData {
	let sheet = &view["sheet"];
	let rules = sheet["rules"].items().iter().filter_map(|r| r["text"].as_str().filter(|s| !s.trim().is_empty()).map(|s| SharedString::from(s.to_owned()))).collect();
	let sections = sheet["messages"]
		.items()
		.iter()
		.filter(|m| matches!(m["role"].as_str(), Some("agent" | "assistant")))
		.filter_map(|m| {
			let body = m["text"].as_str().or_else(|| m["content"].as_str())?.trim();
			(!body.is_empty()).then(|| SheetSection { heading: SharedString::from("Cheat sheet update"), body: SharedString::from(body.to_owned()) })
		})
		.collect();
	SheetViewData {
		deadline_id: deadline_id.clone(),
		deadline_name: SharedString::from(view["deadlineName"].str_or_empty().to_owned()),
		date: view["date"].as_str().map(|s| SharedString::from(s.to_owned())),
		version_count: sheet["versions"].items().len(),
		rules,
		sections,
		running: view["running"].as_obj().is_some(),
		error: view["error"]["text"].as_str().map(|s| SharedString::from(s.to_owned())),
	}
}

#[cfg(test)]
mod tests {
	use gs_core::study::cheat_sheet::sheet_cards;

	use super::*;
	use crate::records::lesson::ChoiceOption;

	#[test]
	fn parse_sheet_deadlines_reads_real_sheet_cards_payload() {
		let deadlines = [
			json!({ "id": "dl_mid", "name": "Midterm 1", "kind": "exam", "date": "2026-12-10" }),
			json!({ "id": "dl_fin", "name": "Final exam", "kind": "exam", "date": "2026-12-20" }),
		];
		let cards = sheet_cards(&deadlines, |_| None, |_| false, "2026-12-01");
		let parsed = parse_sheet_deadlines(&json!({ "spaceName": "Prob", "cards": cards }));
		assert_eq!(parsed.len(), 2);
		assert_eq!(parsed[0].id.as_ref(), "dl_mid");
		assert_eq!(parsed[0].name.as_ref(), "Midterm 1");
		assert_eq!(parsed[1].id.as_ref(), "dl_fin");
		assert_eq!(parsed[1].name.as_ref(), "Final exam");
	}

	#[test]
	fn parse_sheet_view_reads_agent_role_messages_and_rules() {
		let view = json!({
			"deadlineName": "Midterm 1",
			"date": "2026-12-10",
			"sheet": {
				"versions": [{ "n": 1 }],
				"rules": [{ "text": "Keep Bayes concise." }],
				"messages": [
					{ "id": "m1", "role": "user", "text": "Add Bayes" },
					{ "id": "m2", "role": "agent", "text": "Added Bayes' rule and screening table." },
				],
			},
			"running": null,
			"error": null,
		});
		let parsed = parse_sheet_view(&SharedString::from("dl_mid"), &view);
		assert_eq!(parsed.version_count, 1);
		assert_eq!(parsed.rules, vec![SharedString::from("Keep Bayes concise.")]);
		assert_eq!(parsed.sections.len(), 1);
		assert_eq!(parsed.sections[0].body.as_ref(), "Added Bayes' rule and screening table.");
		assert!(!parsed.running);
	}

	#[test]
	fn build_skip_input_dismisses_pending_questions_and_openers() {
		let choice = PendingQuestion {
			tool_call_id: SharedString::from("q1"),
			opener_call_id: None,
			question: SharedString::from("What is $P(D \\mid +)$?"),
			kind: QuestionKind::Choice { choices: vec![ChoiceOption { label: "50%".into(), value: "50%".into() }], right: vec![0] },
		};
		match build_skip_input(&choice) {
			ChatInput::Answer { tool_call_id, answer, attachments } => {
				assert_eq!(tool_call_id, "q1");
				assert_eq!(answer["kind"], json!("quiz"));
				assert_eq!(answer["dismissed"], json!(true));
				assert_eq!(answer["dontKnow"], json!(false));
				assert_eq!(answer["answers"], json!([]));
				assert!(attachments.is_none());
			}
			other => panic!("expected Answer, got {other:?}"),
		}
		let opener = PendingQuestion {
			tool_call_id: SharedString::from("op1"),
			opener_call_id: Some(SharedString::from("t1")),
			question: SharedString::from("Ready for base rates?"),
			kind: QuestionKind::Typed { correct_answer: None, kind_name: "explain" },
		};
		assert_eq!(build_skip_input(&opener), ChatInput::OpenerAnswer { topic_done_call_id: "t1".to_owned(), answer: None });
	}
}
