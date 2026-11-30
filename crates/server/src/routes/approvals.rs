//! Approval answer route (`POST /api/chats/{id}/approvals/{approvalId}`) and shared approval
//! message parser used by both chat approvals and cheat-sheet permission answers.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::response::Response;
use gs_json::Json;
use gs_services::App;
use gs_services::turns::turn_runs::answer_approval;

use crate::http::reply::{self, error, json_body};

const MAX_APPROVAL_MESSAGE_CHARS: usize = 1_000;

/// Parses optional `message` on an approval denial ("Instead…" / "Do it differently").
/// Rejects non-strings and messages past `MAX_APPROVAL_MESSAGE_CHARS` with a 400 reason.
pub(super) fn parse_approval_message(body: &Json) -> Result<Option<String>, &'static str> {
	match body.get("message") {
		None | Some(Json::Null) => Ok(None),
		Some(Json::Str(s)) => {
			let trimmed = s.trim();
			if trimmed.chars().count() > MAX_APPROVAL_MESSAGE_CHARS {
				return Err("message is too long");
			}
			Ok((!trimmed.is_empty()).then(|| trimmed.to_owned()))
		}
		Some(_) => Err("message must be a string"),
	}
}

struct ApprovalBody {
	allow: bool,
	message: Option<String>,
	selected_ids: Option<Vec<String>>,
}

/// Parses `{ allow, message?, selectedIds? }` for `POST /api/chats/{id}/approvals/{approvalId}`.
fn parse_approval_body(body: &Json) -> Result<ApprovalBody, &'static str> {
	let Some(allow) = body["allow"].as_bool() else { return Err("allow must be true or false") };
	let message = parse_approval_message(body)?;
	let selected_ids = match body.get("selectedIds") {
		None | Some(Json::Null) => None,
		Some(Json::Arr(arr)) => {
			let mut ids = Vec::with_capacity(arr.len());
			for item in arr {
				let Some(s) = item.as_str() else { return Err("selectedIds must be strings") };
				ids.push(s.to_owned());
			}
			Some(ids)
		}
		Some(_) => return Err("selectedIds must be an array of strings"),
	};
	Ok(ApprovalBody { allow, message, selected_ids })
}

/// `POST /api/chats/{id}/approvals/{approvalId}` — answers a permission question or Plan Card
/// waiting on the chat's running turn (or one of its jobs).
pub(super) async fn chat_approval(State(app): State<Arc<App>>, Path((id, approval_id)): Path<(String, String)>, body: Body) -> Response {
	let Some(body) = json_body(body).await else { return error(400, "Invalid JSON body") };
	let parsed = match parse_approval_body(&body) {
		Ok(parsed) => parsed,
		Err(msg) => return error(400, msg),
	};
	if !answer_approval(&app, &id, &approval_id, parsed.allow, parsed.message, parsed.selected_ids) {
		return error(404, "no permission question waits by that id");
	}
	reply::ok()
}
