//! What the studio, the sheet beside a session and Show in Finder read.

use gs_base::clock::now_ms;
use gs_base::fsx::{node_error_message, write_atomic};
use gs_base::time::iso_now;
use gs_core::spaces::today_note::local_day;
use gs_core::study::cheat_sheet::{SPACE_SHEET_ID, new_cheat_sheet, sheet_cards, sheet_run_key};
use gs_json::{Json, js_number, json};
use gs_pdf::PageCrop;

use super::context::{Saved, context_for, read_saved};
use super::files::{extension, is_pdf_name, picture_type};
use super::folder::take_folder_pdf;
use crate::outcome::{Outcome, refuse};
use crate::App;
use crate::app::agent_folder::cheat_sheets_dir;
use crate::app::disk::make_dir;
use crate::app::inside_folder::real_path;
use crate::jobs::asks::{AskedOn, asks_on};

/// The view the studio and the sheet beside a session show, after taking a newer PDF from the
/// working folder.
pub async fn cheat_sheet_view(app: &App, space_id: &str, deadline_id: &str) -> Outcome<Json> {
	let mut ctx = context_for(app, space_id, deadline_id)?;
	if take_folder_pdf(app, &ctx).await? {
		ctx = context_for(app, space_id, deadline_id)?;
	}
	let run_key = sheet_run_key(space_id, deadline_id);
	let run = app.cheat_sheets.runs.lock().get(&run_key).map(|r| r.message_id.clone());
	let failed = app.cheat_sheets.failed.lock().get(&run_key).map(|f| (f.message_id.clone(), f.error.clone()));
	let (sheet, newer) = match ctx.saved {
		Saved::Sheet(sheet) => (sheet, false),
		Saved::Newer => (new_cheat_sheet(deadline_id, &iso_now()), true),
		Saved::None => (new_cheat_sheet(deadline_id, &iso_now()), false),
	};
	let mut view = json!({
		"spaceName": ctx.space_name,
		"deadlineName": ctx.deadline.name,
		"date": ctx.deadline.date,
		"sheet": sheet,
		"running": run.map(|message_id| json!({ "messageId": message_id })),
		"error": failed.map(|(message_id, text)| json!({ "messageId": message_id, "text": text })),
		"approvals": asks_on(app, &AskedOn::Sheet(run_key)),
	});
	if newer && let Some(o) = view.as_obj_mut() {
		o.insert("newer", true);
	}
	Ok(view)
}

/// True when a cheat sheet build for `(space_id, deadline_id)` is currently running.
pub fn is_sheet_running(app: &App, space_id: &str, deadline_id: &str) -> bool {
	app.cheat_sheets.runs.lock().contains_key(&sheet_run_key(space_id, deadline_id))
}

/// The space's Cheat sheets page: each deadline and where its sheet is.
pub fn space_sheets_view(app: &App, space_id: &str) -> Outcome<Json> {
	let Some(record) = app.stores.spaces.get_space(space_id) else { return refuse("No such space") };
	let deadlines: &[Json] = record["deadlines"].items();
	// A space's own deadline ids are valid sheet ids, so a read can't fail here.
	let sheet_of = |id: &str| app.stores.cheat_sheets.read_cheat_sheet(space_id, id).ok().flatten();
	let running = |id: &str| app.cheat_sheets.runs.lock().contains_key(id);
	let cards = sheet_cards(deadlines, sheet_of, running, &local_day(now_ms()));
	Ok(json!({ "spaceName": record["name"], "cards": cards }))
}

fn has_sheet_target(app: &App, space_id: &str, deadline_id: &str) -> bool {
	let Some(record) = app.stores.spaces.get_space(space_id) else { return false };
	deadline_id == SPACE_SHEET_ID || record["deadlines"].as_arr().is_some_and(|all| all.iter().any(|d| d["id"].as_str() == Some(deadline_id)))
}

/// A version's PDF, as the agent made it; None when there is none.
pub(crate) fn cheat_sheet_pdf(app: &App, space_id: &str, deadline_id: &str, n: f64) -> Option<Vec<u8>> {
	has_sheet_target(app, space_id, deadline_id).then(|| app.stores.cheat_sheets.read_sheet_pdf(space_id, deadline_id, n)).flatten()
}

/// A picture or PDF sent in the sheet's chat, with its type; None when there is none.
pub fn cheat_sheet_file(app: &App, space_id: &str, deadline_id: &str, file: &str) -> Option<(Vec<u8>, &'static str)> {
	let (_, bytes) = app.stores.cheat_sheets.read_cheat_sheet_file(space_id, deadline_id, file).filter(|_| has_sheet_target(app, space_id, deadline_id))?;
	let kind = if is_pdf_name(file) { "application/pdf" } else { picture_type(extension(file)).unwrap_or("application/octet-stream") };
	Some((bytes, kind))
}

/// Show in Finder and Print: where a version's PDF is in the sheet's working folder. Its own file
/// while it is still that version and inside the godspeed folder in use, else godspeed's copy
/// written there as "cheat sheet v<n>.pdf". A sheet made before the learner picked another
/// godspeed folder so gets its copy in the folder in use.
pub fn sheet_pdf_file(app: &App, space_id: &str, deadline_id: &str, n: f64) -> Outcome<String> {
	let gone = || refuse::<String>("No such cheat sheet");
	let Saved::Sheet(sheet) = read_saved(app, space_id, deadline_id)? else { return gone() };
	let version = sheet["versions"].as_arr().and_then(|all| all.iter().find(|v| v["n"].as_f64() == Some(n)));
	let bytes = version.and_then(|_| cheat_sheet_pdf(app, space_id, deadline_id, n));
	let (Some(version), Some(bytes), Some(folder)) = (version, bytes, sheet["folder"].as_str().filter(|f| !f.is_empty())) else { return gone() };
	let same = |file: &std::path::Path| std::fs::read(file).is_ok_and(|saved| saved == bytes);
	let root = cheat_sheets_dir(app);
	let in_use = |file: &std::path::Path| real_path(file).zip(real_path(&root)).is_some_and(|(file, root)| file.starts_with(root));
	if let Some(own) = version["file"].as_str().filter(|f| !f.is_empty())
		&& same(std::path::Path::new(own))
		&& in_use(std::path::Path::new(own))
	{
		return Ok(own.to_owned());
	}
	let dir = root.join(folder);
	let copy = dir.join(format!("cheat sheet v{}.pdf", js_number(n)));
	if !same(&copy) {
		make_dir(&dir)?;
		write_atomic(&copy, &bytes, None).map_err(|e| node_error_message(&e, "open", &copy))?;
	}
	Ok(copy.to_string_lossy().into_owned())
}

/// Renders one whole page or normalized crop (`[left, top, right, bottom]`) of a stored cheat
/// sheet version PDF as PNG bytes via `app.pdf`.
pub async fn render_sheet_page(app: &App, space_id: &str, deadline_id: &str, n: f64, page: u32, crop: Option<[f64; 4]>, width: u32) -> Outcome<Vec<u8>> {
	if !has_sheet_target(app, space_id, deadline_id) {
		return refuse("No such cheat sheet");
	}
	let Some(path) = app.stores.cheat_sheets.sheet_pdf_path(space_id, deadline_id, n) else {
		return refuse("No such cheat sheet version");
	};
	let page_crop = match crop {
		Some([left, top, right, bottom]) => PageCrop { left, top, right, bottom },
		None => PageCrop::WHOLE,
	};
	app.pdf.render_page_piece(&path, page, page_crop, width.clamp(120, 2400), None).await.map_err(crate::outcome::Stop::Throw)
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	/// A space with one deadline whose sheet's version 1 is `pdf`, with its own file at `own`.
	fn sheet_with_own_file(app: &App, own: &std::path::Path, pdf: &[u8]) -> (String, String) {
		let space = app.stores.spaces.create_space(&json!({ "name": "Calculus" })).unwrap()["id"].str_or_empty().to_owned();
		let deadline = app.stores.spaces.add_deadline(&space, &json!({ "kind": "quiz", "name": "Quiz", "date": "2099-01-01" })).unwrap()["id"].str_or_empty().to_owned();
		std::fs::create_dir_all(own.parent().unwrap()).unwrap();
		write_atomic(own, pdf, None).unwrap();
		app.stores.cheat_sheets.save_sheet_pdf(&space, &deadline, 1.0, pdf).unwrap();
		let sheet = json!({ "deadlineId": deadline.clone(), "folder": "quiz", "versions": [{ "n": 1, "prompt": "", "at": "t", "pages": [{ "widthPt": 612, "heightPt": 792 }], "file": own.to_string_lossy() }], "messages": [], "rules": [], "updatedAt": "t" });
		app.stores.cheat_sheets.write_cheat_sheet(&space, &sheet).unwrap();
		(space, deadline)
	}

	#[test]
	fn a_sheets_own_pdf_in_the_godspeed_folder_in_use_is_handed_out_as_it_is() {
		let root = scratch_dir("sheet-pdf-own");
		let app = test_app(&root);
		let own = cheat_sheets_dir(&app).join("quiz").join("sheet.pdf");
		let (space, deadline) = sheet_with_own_file(&app, &own, b"%PDF-1.7 own");
		assert_eq!(sheet_pdf_file(&app, &space, &deadline, 1.0).ok(), Some(own.to_string_lossy().into_owned()));
	}

	#[test]
	fn a_sheets_own_pdf_left_in_an_earlier_godspeed_folder_is_copied_into_the_one_in_use() {
		let root = scratch_dir("sheet-pdf-moved");
		let app = test_app(&root);
		let own = root.join("earlier-godspeed").join("cheat-sheets").join("quiz").join("sheet.pdf");
		let (space, deadline) = sheet_with_own_file(&app, &own, b"%PDF-1.7 earlier");
		let given = std::path::PathBuf::from(sheet_pdf_file(&app, &space, &deadline, 1.0).unwrap());
		assert_eq!(given, cheat_sheets_dir(&app).join("quiz").join("cheat sheet v1.pdf"));
		assert_eq!(std::fs::read(&given).unwrap(), b"%PDF-1.7 earlier");
	}

	#[tokio::test]
	async fn a_space_level_cheat_sheet_loads_and_saves_without_any_deadline() {
		let root = scratch_dir("sheet-space-level");
		let app = test_app(&root);
		let space = app
			.stores
			.spaces
			.create_space(&json!({
				"name": "Python",
				"path": { "goal": "backend dev", "topics": [{ "id": "pth_async", "name": "Async IO", "covers": "Event loop and coroutines." }] }
			}))
			.unwrap()["id"]
			.str_or_empty()
			.to_owned();
		let view = cheat_sheet_view(&app, &space, SPACE_SHEET_ID).await.unwrap();
		assert_eq!(view["spaceName"], json!("Python"));
		assert_eq!(view["deadlineName"], json!("Cheat sheet"));
		assert_eq!(view["date"], json!(""));
		assert_eq!(view["sheet"]["deadlineId"], json!(SPACE_SHEET_ID));
		app.stores.cheat_sheets.write_cheat_sheet(&space, &view["sheet"]).unwrap();
		let path = root.join("data").join("spaces").join(&space).join("cheat-sheets").join("space.json");
		assert!(path.is_file(), "space-level sheet should be stored at spaces/<id>/cheat-sheets/space.json");
	}
}
