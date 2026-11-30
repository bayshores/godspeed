//! /api/proposals: waiting workspace proposals (new study files and pending space checks) and
//! the learner's actions on them, plus single-file "Build facts".

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::response::Response;
use gs_services::App;
use gs_services::spaces::proposals::{build_file_facts, decide_files, list_proposals};
use gs_services::spaces::space_checks::{run_approved_check, skip_check};

use crate::http::reply::{self, Unhandled, answer, error, json, json_body};
use crate::http::route::ApiRoute;

pub(crate) fn routes() -> Router<Arc<App>> {
	Router::new()
		.route("/api/proposals", ApiRoute::new().get(get_proposals).into_route())
		.route("/api/proposals/files/{spaceId}", ApiRoute::new().post(post_decide_files).into_route())
		.route("/api/proposals/checks/{spaceId}/run", ApiRoute::new().post(post_run_check).into_route())
		.route("/api/proposals/checks/{spaceId}/skip", ApiRoute::new().post(post_skip_check).into_route())
		.route("/api/spaces/{spaceId}/files/{fileId}/build-facts", ApiRoute::new().post(post_build_facts).into_route())
}

async fn get_proposals(State(app): State<Arc<App>>) -> Response {
	json(200, &list_proposals(&app))
}

fn string_list(value: &gs_json::Json) -> Option<Vec<String>> {
	if value.is_null() {
		return Some(Vec::new());
	}
	let arr = value.as_arr()?;
	let mut out = Vec::with_capacity(arr.len());
	for item in arr {
		out.push(item.as_str()?.to_owned());
	}
	Some(out)
}

async fn post_decide_files(State(app): State<Arc<App>>, Path(space_id): Path<String>, body: Body) -> Result<Response, Unhandled> {
	let Some(body) = json_body(body).await else { return Ok(error(400, "Invalid JSON body")) };
	let Some(extract_ids) = string_list(&body["extractIds"]) else {
		return Ok(error(400, "extractIds must be a list of file ids"));
	};
	let Some(keep_ids) = string_list(&body["keepSearchableIds"]) else {
		return Ok(error(400, "keepSearchableIds must be a list of file ids"));
	};
	answer(decide_files(&app, &space_id, &extract_ids, &keep_ids), |body| json(200, &body))
}

async fn post_run_check(State(app): State<Arc<App>>, Path(space_id): Path<String>) -> Result<Response, Unhandled> {
	answer(run_approved_check(&app, &space_id), |()| reply::ok())
}

async fn post_skip_check(State(app): State<Arc<App>>, Path(space_id): Path<String>) -> Result<Response, Unhandled> {
	answer(skip_check(&app, &space_id), |()| reply::ok())
}

async fn post_build_facts(State(app): State<Arc<App>>, Path((space_id, file_id)): Path<(String, String)>) -> Result<Response, Unhandled> {
	answer(build_file_facts(&app, &space_id, &file_id), |()| reply::ok())
}
