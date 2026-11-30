//! Typed records and direct `gs_services::cheat_sheets` calls for Cheat Sheet Studio.
//! Never duplicates server rules: reads views, renders PDF pages/crops via `render_sheet_page`,
//! posts ask/retry/stop/remove-rule actions, answers `AskedOn::Sheet` approvals, and reveals or
//! opens exported PDFs in the working folder.

use std::process::Command;
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_core::messages::attachments::ChatAttachment;
use gs_json::Json;
use gs_services::cheat_sheets::{AskInput, ask, cheat_sheet_file, cheat_sheet_view, remove_rule, render_sheet_page, retry, sheet_pdf_file, stop};
use gs_services::jobs::asks::{AskedOn, answer_job_ask};
use gs_services::outcome::Stop;
use gs_services::spaces::deadline_with_space;

use crate::derive::cheat_sheet::{SheetPageSize, SheetRegion};
use crate::records::lesson_approvals::{ApprovalItem, parse_approval};

/// One kept PDF version of a cheat sheet (`versions[]`, oldest first).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SheetVersionRecord {
	pub(crate) n: usize,
	pub(crate) prompt: SharedString,
	pub(crate) at: SharedString,
	pub(crate) pages: Vec<SheetPageSize>,
	pub(crate) from_folder: bool,
}

/// One picture or PDF attached to a learner message in the sheet's chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SheetFileRef {
	pub(crate) name: SharedString,
	pub(crate) file: Option<SharedString>,
	pub(crate) is_pdf: bool,
}

/// One message in the sheet's chat.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SheetMessageRecord {
	You {
		id: SharedString,
		text: SharedString,
		files: Vec<SheetFileRef>,
		region: Option<SheetRegion>,
	},
	Agent {
		id: SharedString,
		text: SharedString,
		version: Option<usize>,
		rules: Vec<SharedString>,
	},
}

/// One saved rule kept on this cheat sheet (`rules[]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SheetRuleRecord {
	pub(crate) text: SharedString,
	pub(crate) at: SharedString,
}

/// Complete typed view for Cheat Sheet Studio, parsed from `cheat_sheet_view`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SheetStudioView {
	pub(crate) space_id: SharedString,
	pub(crate) space_name: SharedString,
	pub(crate) deadline_id: SharedString,
	pub(crate) deadline_name: SharedString,
	pub(crate) versions: Vec<SheetVersionRecord>,
	pub(crate) messages: Vec<SheetMessageRecord>,
	pub(crate) rules: Vec<SheetRuleRecord>,
	pub(crate) older_format: bool,
	pub(crate) running: Option<SharedString>,
	pub(crate) approvals: Vec<ApprovalItem>,
	pub(crate) error: Option<SharedString>,
	pub(crate) newer: bool,
}

impl SheetStudioView {
	/// Newest version (`versions.last()`), matching `currentVersion`.
	pub(crate) fn current(&self) -> Option<&SheetVersionRecord> {
		self.versions.last()
	}

	/// Looks up a kept version by its version number `n`.
	pub(crate) fn version(&self, n: usize) -> Option<&SheetVersionRecord> {
		self.versions.iter().find(|v| v.n == n)
	}

	/// Number of pages in version `n`, falling back to 1 when `n` was pruned.
	pub(crate) fn pages_of(&self, n: usize) -> usize {
		self.version(n).map_or(1, |v| v.pages.len().max(1))
	}

	/// True before any version, message, or rule exists: the studio renders centered with no side panel.
	pub(crate) fn is_quiet(&self) -> bool {
		self.versions.is_empty() && self.messages.is_empty() && self.rules.is_empty()
	}
}

fn stop_text(stop: Stop) -> String {
	match stop {
		Stop::Refuse(_, msg) | Stop::Throw(msg) => msg,
	}
}

fn parse_region(raw: &Json) -> Option<SheetRegion> {
	let n = raw["n"].as_f64().filter(|&v| v >= 1.0 && v.fract() == 0.0)? as usize;
	let page = raw["page"].as_f64().filter(|&v| v >= 1.0 && v.fract() == 0.0)? as usize;
	let x = raw["x"].as_f64()? as f32;
	let y = raw["y"].as_f64()? as f32;
	let w = raw["w"].as_f64()? as f32;
	let h = raw["h"].as_f64()? as f32;
	Some(SheetRegion { n, page, x, y, w, h })
}

/// Parses `gs_services::cheat_sheets::cheat_sheet_view` JSON into `SheetStudioView`.
pub(crate) fn parse_studio_view(space_id: &str, deadline_id: &str, raw: &Json) -> SheetStudioView {
	let sheet = &raw["sheet"];
	let versions = sheet["versions"]
		.items()
		.iter()
		.filter_map(|v| {
			let n = v["n"].as_f64().filter(|&n| n >= 1.0 && n.fract() == 0.0)? as usize;
			let pages: Vec<SheetPageSize> = v["pages"]
				.items()
				.iter()
				.map(|p| SheetPageSize { width_pt: p["widthPt"].as_f64().unwrap_or(612.0) as f32, height_pt: p["heightPt"].as_f64().unwrap_or(792.0) as f32 })
				.collect();
			Some(SheetVersionRecord {
				n,
				prompt: SharedString::from(v["prompt"].str_or_empty().to_owned()),
				at: SharedString::from(v["at"].str_or_empty().to_owned()),
				pages: if pages.is_empty() { vec![SheetPageSize { width_pt: 612.0, height_pt: 792.0 }] } else { pages },
				from_folder: v["fromFolder"].truthy(),
			})
		})
		.collect();

	let messages = sheet["messages"]
		.items()
		.iter()
		.enumerate()
		.filter_map(|(idx, m)| {
			let id = SharedString::from(m["id"].as_str().filter(|s| !s.is_empty()).map_or_else(|| format!("msg_{idx}"), ToOwned::to_owned));
			let text = SharedString::from(m["text"].str_or_empty().to_owned());
			match m["role"].as_str() {
				Some("you") => {
					let files = m["files"]
						.items()
						.iter()
						.map(|f| {
							let name = SharedString::from(f["name"].str_or_empty().to_owned());
							let file = f["file"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
							let is_pdf = file.as_deref().unwrap_or(name.as_ref()).to_ascii_lowercase().ends_with(".pdf");
							SheetFileRef { name, file, is_pdf }
						})
						.collect();
					Some(SheetMessageRecord::You { id, text, files, region: parse_region(&m["region"]) })
				}
				Some("agent") => {
					let version = m["version"].as_f64().filter(|&v| v >= 1.0 && v.fract() == 0.0).map(|v| v as usize);
					let rules = m["rules"].items().iter().filter_map(|r| r.as_str()).filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned())).collect();
					Some(SheetMessageRecord::Agent { id, text, version, rules })
				}
				_ => None,
			}
		})
		.collect();

	let rules = sheet["rules"]
		.items()
		.iter()
		.filter_map(|r| {
			let text = r["text"].as_str().filter(|s| !s.is_empty())?;
			Some(SheetRuleRecord { text: SharedString::from(text.to_owned()), at: SharedString::from(r["at"].str_or_empty().to_owned()) })
		})
		.collect();

	let approvals = raw["approvals"].items().iter().filter_map(parse_approval).collect();
	let running = raw["running"]["messageId"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
	let error = raw["error"]["text"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));

	SheetStudioView {
		space_id: SharedString::from(space_id.to_owned()),
		space_name: SharedString::from(raw["spaceName"].str_or_empty().to_owned()),
		deadline_id: SharedString::from(deadline_id.to_owned()),
		deadline_name: SharedString::from(raw["deadlineName"].str_or_empty().to_owned()),
		versions,
		messages,
		rules,
		older_format: sheet["olderFormat"].truthy(),
		running,
		approvals,
		error,
		newer: raw["newer"].truthy(),
	}
}

/// Resolves `deadline_id` to its space and loads the cheat sheet view through `gs_services`.
pub(crate) async fn load_studio(app: &Arc<gs_services::App>, deadline_id: &str) -> Result<SheetStudioView, String> {
	let Some(found) = deadline_with_space(app, deadline_id) else {
		return Err("Couldn't find this deadline.".to_owned());
	};
	let Some(space_id) = found["spaceId"].as_str().filter(|s| !s.is_empty()) else {
		return Err("Couldn't find this deadline's space.".to_owned());
	};
	let raw = cheat_sheet_view(app, space_id, deadline_id).await.map_err(stop_text)?;
	Ok(parse_studio_view(space_id, deadline_id, &raw))
}

/// Renders one whole page (`crop == None`) or normalized crop (`[left, top, right, bottom]`) of
/// version `n` as PNG bytes through `gs_services::cheat_sheets::render_sheet_page`.
pub(crate) async fn render_sheet_png(
	app: &Arc<gs_services::App>,
	space_id: &str,
	deadline_id: &str,
	n: usize,
	page: usize,
	crop: Option<[f64; 4]>,
	width: u32,
) -> Result<Arc<[u8]>, String> {
	let bytes = render_sheet_page(app, space_id, deadline_id, n as f64, page as u32, crop, width).await.map_err(stop_text)?;
	Ok(Arc::from(bytes.as_slice()))
}

/// Reads an image file attached to a chat message beside the sheet.
pub(crate) fn load_chat_picture(app: &Arc<gs_services::App>, space_id: &str, deadline_id: &str, file: &str) -> Option<Arc<[u8]>> {
	let (bytes, kind) = cheat_sheet_file(app, space_id, deadline_id, file)?;
	kind.starts_with("image/").then(|| Arc::from(bytes.as_slice()))
}

/// Posts a learner message (with optional attachments and pointed region) to the sheet's agent.
pub(crate) fn ask_sheet(
	app: &Arc<gs_services::App>,
	space_id: &str,
	deadline_id: &str,
	text: String,
	attachments: Vec<ChatAttachment>,
	region: Option<SheetRegion>,
) -> Result<(), String> {
	ask(
		app,
		space_id,
		deadline_id,
		AskInput {
			text,
			attachments: (!attachments.is_empty()).then_some(attachments),
			region: region.map(SheetRegion::to_json),
		},
	)
	.map_err(stop_text)
}

/// Retries the failed cheat sheet request.
pub(crate) fn retry_sheet(app: &Arc<gs_services::App>, space_id: &str, deadline_id: &str) -> Result<(), String> {
	retry(app, space_id, deadline_id).map_err(stop_text)
}

/// Stops the running cheat sheet request.
pub(crate) fn stop_sheet(app: &Arc<gs_services::App>, deadline_id: &str) {
	stop(app, deadline_id);
}

/// Removes one saved rule from the cheat sheet.
pub(crate) fn remove_sheet_rule(app: &Arc<gs_services::App>, space_id: &str, deadline_id: &str, rule: &str) -> Result<(), String> {
	remove_rule(app, space_id, deadline_id, rule).map_err(stop_text)
}

/// Answers a waiting Permission or Plan approval card on the cheat sheet.
pub(crate) fn answer_sheet_approval(app: &Arc<gs_services::App>, deadline_id: &str, approval_id: &str, allow: bool, message: Option<String>) -> bool {
	answer_job_ask(app, &AskedOn::Sheet(deadline_id.to_owned()), approval_id, allow, message)
}

/// Reveals version `n`'s PDF in the OS file browser via `sheet_pdf_file`.
pub(crate) fn reveal_sheet_pdf(app: &Arc<gs_services::App>, space_id: &str, deadline_id: &str, n: usize) -> Result<(), String> {
	let path = sheet_pdf_file(app, space_id, deadline_id, n as f64).map_err(stop_text)?;
	open_in_file_browser(&path)
}

/// Opens version `n`'s PDF for printing via the system PDF viewer / print sheet.
pub(crate) fn print_sheet_pdf(app: &Arc<gs_services::App>, space_id: &str, deadline_id: &str, n: usize) -> Result<(), String> {
	let path = sheet_pdf_file(app, space_id, deadline_id, n as f64).map_err(stop_text)?;
	open_for_print(&path)
}

#[cfg(target_os = "macos")]
fn open_in_file_browser(path: &str) -> Result<(), String> {
	Command::new("open").args(["-R", path]).spawn().map(|_| ()).map_err(|err| format!("Couldn't open Finder: {err}"))
}

#[cfg(target_os = "windows")]
fn open_in_file_browser(path: &str) -> Result<(), String> {
	Command::new("explorer").arg(format!("/select,{path}")).spawn().map(|_| ()).map_err(|err| format!("Couldn't open Explorer: {err}"))
}

#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
fn open_in_file_browser(path: &str) -> Result<(), String> {
	let dir = std::path::Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_owned());
	Command::new("xdg-open").arg(dir).spawn().map(|_| ()).map_err(|err| format!("Couldn't open folder: {err}"))
}

#[cfg(target_os = "macos")]
fn open_for_print(path: &str) -> Result<(), String> {
	Command::new("open").args(["-a", "Preview", path]).spawn().map(|_| ()).map_err(|err| format!("Couldn't open Preview to print: {err}"))
}

#[cfg(target_os = "windows")]
fn open_for_print(path: &str) -> Result<(), String> {
	Command::new("cmd").args(["/C", "start", "", path]).spawn().map(|_| ()).map_err(|err| format!("Couldn't open PDF to print: {err}"))
}

#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
fn open_for_print(path: &str) -> Result<(), String> {
	Command::new("xdg-open").arg(path).spawn().map(|_| ()).map_err(|err| format!("Couldn't open PDF to print: {err}"))
}

/// Platform name shown on the top bar's Show-in-folder action.
pub(crate) fn file_browser_label() -> &'static str {
	#[cfg(target_os = "macos")]
	{
		"Show in Finder"
	}
	#[cfg(target_os = "windows")]
	{
		"Show in Explorer"
	}
	#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
	{
		"Show in Files"
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn parse_studio_view_reads_versions_messages_rules_and_approvals() {
		let raw = json!({
			"spaceName": "Probability",
			"deadlineName": "Midterm 1",
			"date": "2026-11-20",
			"sheet": {
				"deadlineId": "dl_mid",
				"versions": [
					{ "n": 1, "prompt": "Letter, both sides", "at": "2026-11-12T10:00:00Z", "pages": [{ "widthPt": 612, "heightPt": 792 }, { "widthPt": 612, "heightPt": 792 }] },
					{ "n": 2, "prompt": "Add Bayes", "at": "2026-11-12T11:00:00Z", "pages": [{ "widthPt": 612, "heightPt": 792 }, { "widthPt": 612, "heightPt": 792 }], "fromFolder": true }
				],
				"messages": [
					{ "id": "m1", "role": "you", "text": "Fix this box", "at": "2026-11-12T10:30:00Z", "region": { "n": 1, "page": 2, "x": 0.1, "y": 0.2, "w": 0.4, "h": 0.3 }, "files": [{ "name": "notes.pdf", "file": "abc-notes.pdf" }] },
					{ "id": "m2", "role": "agent", "text": "Updated Bayes' rule.", "at": "2026-11-12T11:00:00Z", "version": 2, "rules": ["Keep formulas boxed"] }
				],
				"rules": [{ "text": "Keep formulas boxed", "at": "2026-11-12T11:00:00Z" }]
			},
			"running": { "messageId": "m1" },
			"approvals": [{ "id": "ap_1", "kind": "permission", "text": "Quigley wants to run latexmk.", "subject": { "kind": "command", "text": "latexmk sheet.tex" } }],
			"error": null
		});
		let view = parse_studio_view("spc_1", "dl_mid", &raw);
		assert_eq!(view.deadline_name.as_ref(), "Midterm 1");
		assert_eq!(view.versions.len(), 2);
		assert_eq!(view.current().map(|v| v.n), Some(2));
		assert!(view.current().unwrap().from_folder);
		assert_eq!(view.pages_of(1), 2);
		assert_eq!(view.rules.len(), 1);
		assert_eq!(view.approvals.len(), 1);
		assert_eq!(view.running.as_deref(), Some("m1"));
		assert!(!view.is_quiet());
		assert!(matches!(&view.messages[0], SheetMessageRecord::You { region: Some(r), files, .. } if r.page == 2 && files[0].is_pdf));
		assert!(matches!(&view.messages[1], SheetMessageRecord::Agent { version: Some(2), rules, .. } if rules.len() == 1));
	}
}
