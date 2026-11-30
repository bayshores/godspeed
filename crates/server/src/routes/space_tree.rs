//! /api/spaces/{id}/tree, /tree/preview, /tree/folder, /tree/move, /tree/entry, /tree/upload.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Uri, header};
use axum::response::Response;
use gs_core::contracts::space::is_space_id;
use gs_json::{Json, json};
use gs_services::App;
use gs_services::app::reading_pages::parse_page;
use gs_services::spaces::{create_tree_folder, move_tree_entry, space_tree, trash_tree_entry, tree_file_preview, tree_pdf_page, upload_to_tree_folder};

use super::app::page_png;
use super::spaces::refused;
use crate::http::form;
use crate::http::paths::{param, query};
use crate::http::reply::{self, Unhandled, error, fields, read_body};
use crate::http::route::ApiRoute;

pub(crate) fn routes() -> Router<Arc<App>> {
	Router::new()
		.route("/api/spaces/{id}/tree", ApiRoute::new().get(read_tree).into_route())
		.route("/api/spaces/{id}/tree/preview", ApiRoute::new().get(preview).into_route())
		.route("/api/spaces/{id}/tree/folder", ApiRoute::new().post(make_folder).into_route())
		.route("/api/spaces/{id}/tree/move", ApiRoute::new().put(move_entry).into_route())
		.route("/api/spaces/{id}/tree/entry", ApiRoute::new().delete(trash_entry).into_route())
		.route("/api/spaces/{id}/tree/upload", ApiRoute::new().post(upload_into_folder).into_route())
}

/// GET /api/spaces/{id}/tree: `{ linkedRoot, tree, copiedFiles, truncated, folder }`.
async fn read_tree(State(app): State<Arc<App>>, Path(id): Path<String>) -> Result<Response, Unhandled> {
	if !is_space_id(&id) {
		return Ok(reply::no_such_space());
	}
	match space_tree(&app, &id) {
		Ok(tree) => Ok(reply::json_no_store(200, &tree)),
		Err(failure) => refused(failure),
	}
}

/// GET /api/spaces/{id}/tree/preview?path=<rel>&fileId=<fid>&page=<n>.
async fn preview(State(app): State<Arc<App>>, Path(id): Path<String>, uri: Uri) -> Result<Response, Unhandled> {
	if !is_space_id(&id) {
		return Ok(reply::no_such_space());
	}
	let params = query(&uri);
	let rel = param(&params, "path");
	let file_id = param(&params, "fileId");
	if let Some(page_raw) = param(&params, "page") {
		let Some(page) = parse_page(page_raw) else {
			return Ok(error(400, "page must be a whole number from 1"));
		};
		return page_png(tree_pdf_page(&app, &id, rel, file_id, page).await);
	}
	match tree_file_preview(&app, &id, rel, file_id).await {
		Ok(doc) => Ok(reply::json_no_store(200, &doc)),
		Err(failure) => refused(failure),
	}
}

/// POST /api/spaces/{id}/tree/folder { parentPath?, name }.
async fn make_folder(State(app): State<Arc<App>>, Path(id): Path<String>, body: Body) -> Result<Response, Unhandled> {
	if !is_space_id(&id) {
		return Ok(reply::no_such_space());
	}
	let body = fields(body).await?;
	let parent = body.get("parentPath").and_then(Json::as_str).unwrap_or("");
	let Some(name) = body.get("name").and_then(Json::as_str) else {
		return Ok(error(400, "name is required"));
	};
	match create_tree_folder(&app, &id, parent, name) {
		Ok(created) => Ok(reply::json(201, &created)),
		Err(failure) => refused(failure),
	}
}

/// PUT /api/spaces/{id}/tree/move { fromPath, toPath }.
async fn move_entry(State(app): State<Arc<App>>, Path(id): Path<String>, body: Body) -> Result<Response, Unhandled> {
	if !is_space_id(&id) {
		return Ok(reply::no_such_space());
	}
	let body = fields(body).await?;
	let Some(from_path) = body.get("fromPath").and_then(Json::as_str) else {
		return Ok(error(400, "fromPath is required"));
	};
	let Some(to_path) = body.get("toPath").and_then(Json::as_str) else {
		return Ok(error(400, "toPath is required"));
	};
	match move_tree_entry(&app, &id, from_path, to_path) {
		Ok(moved) => Ok(reply::json(200, &moved)),
		Err(failure) => refused(failure),
	}
}

/// DELETE /api/spaces/{id}/tree/entry { path }.
async fn trash_entry(State(app): State<Arc<App>>, Path(id): Path<String>, body: Body) -> Result<Response, Unhandled> {
	if !is_space_id(&id) {
		return Ok(reply::no_such_space());
	}
	let body = fields(body).await?;
	let Some(path) = body.get("path").and_then(Json::as_str) else {
		return Ok(error(400, "path is required"));
	};
	match trash_tree_entry(&app, &id, path) {
		Ok(()) => Ok(reply::ok()),
		Err(failure) => refused(failure),
	}
}

/// POST /api/spaces/{id}/tree/upload: multipart with optional "parentPath" and one or more "files".
async fn upload_into_folder(State(app): State<Arc<App>>, Path(id): Path<String>, headers: HeaderMap, body: Body) -> Result<Response, Unhandled> {
	if !is_space_id(&id) {
		return Ok(reply::no_such_space());
	}
	let content_type = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
	let Some(entries) = form::parse(content_type, &read_body(body).await) else {
		return Ok(error(400, "Invalid form body"));
	};
	let parent = entries
		.iter()
		.find(|e| e.name == "parentPath")
		.and_then(|e| std::str::from_utf8(&e.value).ok())
		.unwrap_or("")
		.to_owned();
	let files: Vec<&form::Entry> = entries.iter().filter(|e| e.name == "files" && e.file_name.is_some()).collect();
	if files.is_empty() {
		return Ok(error(400, "no files"));
	}
	let mut results = Vec::new();
	for file in files {
		let name = file.file_name.clone().unwrap_or_default();
		match upload_to_tree_folder(&app, &id, &parent, &name, &file.value) {
			Ok(added) => results.push(json!({ "name": added["name"], "relPath": added["relPath"], "ok": true })),
			Err(failure) if failure.code == "not_found" => return Ok(error(404, &failure.error)),
			Err(failure) if failure.is_thrown() => return refused(failure),
			Err(failure) => results.push(json!({ "name": name, "ok": false, "error": failure.error })),
		}
	}
	Ok(reply::json(200, &json!({ "results": results })))
}
