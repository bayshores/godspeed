//! Service reads and typed projections for Lesson stats, Document panel files and problem
//! dismissal (`dismiss_problem`).

use std::sync::Arc;

use gpui_kit::SharedString;
use gs_core::graph::graph_deletion::ChatDeleteMode;
use gs_core::messages::input_events::{ChatInput, DismissInput};
use gs_core::session::compaction::lesson_tokens;
use gs_core::session::prices::session_cost;
use gs_core::session::question_core::question_skip_input;
use gs_json::Json;
use gs_services::app::reading_pages::PieceQuery;
use gs_services::spaces::citations::{cited_page, quote_boxes};
use gs_services::turns::chats::{delete_chat_session, session_coverage};
use gs_services::turns::compaction::agent_summarize_at_tokens;
use gs_services::turns::lesson_events::{DismissOutcome, dismiss_problem};
use gs_services::turns::lesson_problems::documents_view;

use super::JsonExt;
use crate::derive::lesson_dock::{LessonDocument, PageSpot};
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

/// Document list and problem-list file id read for an open lesson.
pub(crate) struct LessonDocumentsSnapshot {
	pub(crate) documents: Vec<LessonDocument>,
	pub(crate) list_file_id: Option<SharedString>,
}

/// Renders one full PDF page as PNG bytes for the docked Document panel.
pub(crate) async fn fetch_doc_page_png(app: &Arc<gs_services::App>, file_id: &str, page_num: usize) -> Result<Arc<[u8]>, String> {
	let query = PieceQuery { crop: None, w: Some("1000"), ink: None };
	cited_page(app, file_id, &page_num.to_string(), query).await.map(|b| Arc::<[u8]>::from(b.as_slice())).map_err(|err| format!("{err:?}"))
}

/// Where the words `quote` stand on a page of a space's PDF, a box for each line they run over.
pub(crate) async fn fetch_quote_boxes(app: &Arc<gs_services::App>, file_id: &str, page_num: usize, quote: &str) -> Result<Vec<PageSpot>, String> {
	let page = u32::try_from(page_num).map_err(|err| err.to_string())?;
	let boxes = quote_boxes(app, file_id, page, quote).await?;
	Ok(boxes.iter().map(|at| [at.x as f32, at.y as f32, at.w as f32, at.h as f32]).collect())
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
	match dismiss_problem(app, chat_id, input)? {
		DismissOutcome::Done | DismissOutcome::Parked => Ok(()),
		DismissOutcome::UnknownLesson => Err("Unknown chat".to_owned()),
		DismissOutcome::Refused(why) => Err(why),
	}
}

/// Builds the `ChatInput` that skips/dismisses a waiting question without recording a graded miss:
/// `OpenerAnswer { answer: None }` for a next-topic opener, or `Answer { dismissed: true }` for a
/// teacher-asked question.
pub(crate) fn build_skip_input(question: &PendingQuestion) -> ChatInput {
	let kind = match &question.kind {
		QuestionKind::MultiChoice(spec) => if spec.allow_other { "ask" } else { "quiz" },
		QuestionKind::Written(spec) => spec.kind_name,
		QuestionKind::Code(_) => "code",
	};
	question_skip_input(&question.tool_call_id, question.opener_call_id.as_deref(), kind, question.question.as_ref())
}

/// Computes Lesson stats synchronously from an already loaded chat record `chat`.
pub(crate) fn read_stats_from(app: &Arc<gs_services::App>, chat_id: &str, chat: &Json) -> LessonStatsData {
	let cost = session_cost(chat);
	let providers = cost["subscriptionProviders"].items().iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
	let replies = chat["turns"].items().len();
	let tokens = lesson_tokens(chat["messages"].items());
	let context_tokens = (tokens > 0.0).then_some(tokens);
	let summarize_at = match app.stores.settings.effective_settings() {
		Ok(eff) => Some(agent_summarize_at_tokens(&eff)),
		Err(err) => {
			eprintln!("[lesson-panels] could not read settings for {chat_id}: {err}");
			None
		}
	};
	let cov = match session_coverage(app, chat) {
		Ok(cov) => Some(cov),
		Err(err) => {
			eprintln!("[lesson-panels] could not read coverage for {chat_id}: {err}");
			None
		}
	};
	LessonStatsData {
		replies,
		context_tokens,
		summarize_at,
		providers,
		covered_count: cov.as_ref().and_then(|c| c["coveredCount"].as_f64()).unwrap_or(0.0) as usize,
		total_messages: cov.as_ref().and_then(|c| c["totalMessages"].as_f64()).unwrap_or(0.0) as usize,
		extracting: cov.as_ref().is_some_and(|c| c["running"].truthy()),
	}
}

/// Resolves the Document list from an already loaded chat record `chat`.
pub(crate) async fn read_documents_from(app: &Arc<gs_services::App>, chat: Arc<Json>) -> LessonDocumentsSnapshot {
	let docs_json = documents_view(app, &chat).await;
	let documents: Vec<LessonDocument> = docs_json["documents"]
		.items()
		.iter()
		.map(|d| LessonDocument {
			id: d["id"].shared(),
			name: d["name"].shared(),
			path: d["path"].as_str().map(|s| SharedString::from(s.to_owned())),
			pdf: d["pdf"].truthy(),
			aspects: d["aspects"].as_arr().map(|pages| pages.iter().map(|aspect| (aspect.as_f64().unwrap_or(0.77) as f32).clamp(0.4, 2.5)).collect()),
			version: d["version"].opt_shared(),
		})
		.collect();
	let list_file_id = docs_json["listFileId"].as_str().map(|s| SharedString::from(s.to_owned()));
	LessonDocumentsSnapshot { documents, list_file_id }
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn build_skip_input_dismisses_pending_questions_and_openers() {
		let choice = super::super::lesson_questions::build_pending_question(
			"q1",
			None,
			"quiz",
			&json!({ "question": "What is $P(D \\mid +)$?", "options": [{ "label": "50%" }], "correctAnswer": "50%" }),
		);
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
		let opener = super::super::lesson_questions::build_pending_question(
			"op1",
			Some("t1"),
			"explain",
			&json!({ "question": "Ready for base rates?" }),
		);
		assert_eq!(build_skip_input(&opener), ChatInput::OpenerAnswer { topic_done_call_id: "t1".to_owned(), answer: None });
	}
}
