//! /api/spaces/{id}/cheat-sheets and /api/spaces/{id}/deadlines/{deadline_id}/cheat-sheet and everything under it.

use std::sync::{Arc, LazyLock};

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, header};
use axum::response::Response;
use gs_base::re::Re;
use gs_core::contracts::space::is_space_id;
use gs_core::messages::input_events::parse_attachments;
use gs_core::study::cheat_sheet::sheet_region_of;
use gs_json::{Json, json};
use gs_services::App;
use gs_services::cheat_sheets::{AskInput, ask, cheat_sheet_file, cheat_sheet_pdf, cheat_sheet_view, space_sheets_view, remove_rule, retry, sheet_pdf_file, stop};
use gs_services::jobs::asks::{AskedOn, answer_job_ask};
use gs_services::outcome::Outcome;

use crate::http::reply::{self, Unhandled, error, json, json_body};
use crate::http::route::ApiRoute;

const SHEET: &str = "/api/spaces/{id}/deadlines/{deadline_id}/cheat-sheet";

pub(crate) fn routes() -> Router<Arc<App>> {
	Router::new()
		.route("/api/spaces/{id}/cheat-sheets", ApiRoute::new().get(get_space_sheets).into_route())
		.route(SHEET, ApiRoute::new().get(get_sheet).post(post_sheet).into_route())
		.route(&format!("{SHEET}/pdf/{{n}}"), ApiRoute::new().get(get_pdf).into_route())
		.route(&format!("{SHEET}/files/{{file}}"), ApiRoute::new().get(get_file).into_route())
}

fn answer(outcome: Outcome<Json>) -> Result<Response, Unhandled> {
	reply::answer(outcome, |body| json(200, &body))
}

fn done(outcome: Outcome<()>) -> Result<Response, Unhandled> {
	reply::answer(outcome, |()| reply::ok())
}

/// A kept file never changes, so the browser may keep it.
fn kept(bytes: Vec<u8>, kind: &'static str) -> Response {
	let mut res = Response::new(Body::from(bytes));
	res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
	res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=31536000, immutable"));
	res
}

async fn get_space_sheets(State(app): State<Arc<App>>, Path(id): Path<String>) -> Result<Response, Unhandled> {
	if !is_space_id(&id) {
		return Ok(reply::no_such_space());
	}
	answer(space_sheets_view(&app, &id))
}

async fn get_sheet(State(app): State<Arc<App>>, Path((id, deadline_id)): Path<(String, String)>) -> Result<Response, Unhandled> {
	if !is_space_id(&id) {
		return Ok(reply::no_such_space());
	}
	answer(cheat_sheet_view(&app, &id, &deadline_id).await)
}

async fn post_sheet(State(app): State<Arc<App>>, Path((id, deadline_id)): Path<(String, String)>, body: Body) -> Result<Response, Unhandled> {
	if !is_space_id(&id) {
		return Ok(reply::no_such_space());
	}
	let body = json_body(body).await.unwrap_or_else(|| json!({}));
	if body.is_null() {
		// `body.action` on null throws.
		return Err(Unhandled::from("Cannot read properties of null (reading 'action')"));
	}
	match body["action"].as_str() {
		Some("ask") => {
			let Some(text) = body["text"].as_str() else { return Ok(error(400, "Give text.")) };
			let attachments = match parse_attachments(body.get("attachments")) {
				Ok(attachments) => attachments,
				Err(refusal) => return Ok(error(400, &refusal.0)),
			};
			let region = body.get("region").map(sheet_region_of);
			if region == Some(None) {
				return Ok(error(400, "Give the region as n, page, x, y, w and h."));
			}
			done(ask(&app, &id, &deadline_id, AskInput { text: text.to_owned(), attachments, region: region.flatten() }))
		}
		Some("retry") => done(retry(&app, &id, &deadline_id)),
		Some("remove-rule") => match body["text"].as_str() {
			Some(text) => done(remove_rule(&app, &id, &deadline_id, text)),
			None => Ok(error(400, "Give text.")),
		},
		Some("file") => match body["n"].as_f64() {
			Some(n) => answer(sheet_pdf_file(&app, &id, &deadline_id, n).map(|path| json!({ "path": path }))),
			None => Ok(error(400, "Give n.")),
		},
		Some("stop") => {
			stop(&app, &deadline_id);
			Ok(reply::ok())
		}
		// The learner's answer to a permission question the sheet's agent waits on.
		Some("approval") => {
			let (Some(approval_id), Some(allow)) = (body["id"].as_str(), body["allow"].as_bool()) else { return Ok(error(400, "Give id and allow.")) };
			let message = match super::approvals::parse_approval_message(&body) {
				Ok(message) => message,
				Err(msg) => return Ok(error(400, msg)),
			};
			if !answer_job_ask(&app, &AskedOn::Sheet(deadline_id), approval_id, allow, message) {
				return Ok(error(404, "no permission question waits by that id"));
			}
			Ok(reply::ok())
		}
		_ => Ok(error(400, "Unknown action.")),
	}
}

async fn get_pdf(State(app): State<Arc<App>>, Path((id, deadline_id, n)): Path<(String, String, String)>) -> Response {
	static VERSION: LazyLock<Re> = LazyLock::new(|| Re::new(r"^[1-9]\d{0,8}$", ""));
	let pdf = if VERSION.test(&n) && is_space_id(&id) { cheat_sheet_pdf(&app, &id, &deadline_id, n.parse().unwrap_or(0.0)) } else { None };
	match pdf {
		Some(bytes) => kept(bytes, "application/pdf"),
		None => error(404, "No such cheat sheet"),
	}
}

async fn get_file(State(app): State<Arc<App>>, Path((id, deadline_id, file)): Path<(String, String, String)>) -> Response {
	match is_space_id(&id).then(|| cheat_sheet_file(&app, &id, &deadline_id, &file)).flatten() {
		Some((bytes, kind)) => kept(bytes, kind),
		None => error(404, "No such file"),
	}
}
