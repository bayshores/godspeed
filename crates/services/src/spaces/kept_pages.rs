//! The PDF reader's kept pages, server side: which space PDF a reading job's path is, and keeping
//! one more page of it (stored by `text_cache`, put into search by `pipeline`).

use std::path::Path;
use std::sync::Arc;

use gs_agent::subagents::runner::KeptPages;
use gs_files::fingerprint::fingerprint_file;

use super::files::{file_in};
use super::pipeline::reindex_kept_pages;
use super::space_card::space_file_path;
use super::text_cache::{read_kept_pages, write_kept_page};
use gs_core::spaces::file_state::FileStatus;
use crate::App;
use crate::app::reading_pages::is_pdf;

/// The ready space PDF at `path` (through any link to it) whose content is still the version it
/// was read as, with that version's kept pages.
pub(crate) async fn kept_pages_at(app: &App, path: &Path) -> Option<KeptPages> {
	let wanted = gs_base::fsx::real_path_async(path).await?;
	for record in app.stores.spaces.list_space_records() {
		for file in record["files"].items() {
			let fp = file["contentFp"].str_or_empty();
			if FileStatus::of(file) != Some(FileStatus::Ready) || fp.is_empty() || !is_pdf(Path::new(file["name"].str_or_empty())) {
				continue;
			}
			let Some(abs) = space_file_path(app, &record, file) else { continue };
			// Names first: only a same-named file is looked up on disk, which can hang on a paused Drive.
			if Path::new(&abs).file_name() != wanted.file_name() || gs_base::fsx::real_path_async(Path::new(&abs)).await.as_ref() != Some(&wanted) {
				continue;
			}
			if fingerprint_file(&wanted).await.ok().as_deref() != Some(fp) {
				return None;
			}
			let (space_id, file_id) = (record["id"].str_or_empty(), file["id"].str_or_empty());
			return Some(KeptPages { space_id: space_id.to_owned(), file_id: file_id.to_owned(), fp: fp.to_owned(), pages: read_kept_pages(app, space_id, file_id, fp) });
		}
	}
	None
}

/// Keeps one page of the file, unless the file changed since the job looked it up, and starts
/// putting it into search.
pub(crate) fn keep_page(app: &Arc<App>, file: &KeptPages, page: u32, markdown: &str) -> Result<(), String> {
	let record = app.stores.spaces.get_space(&file.space_id);
	if record.as_ref().and_then(|r| file_in(r, &file.file_id)).is_none_or(|f| f["contentFp"].str_or_empty() != file.fp) {
		return Err("the file changed or was removed while it was read, so nothing was saved".to_owned());
	}
	write_kept_page(app, &file.space_id, &file.file_id, &file.fp, page, markdown)?;
	reindex_kept_pages(app, &file.space_id, &file.file_id);
	Ok(())
}
