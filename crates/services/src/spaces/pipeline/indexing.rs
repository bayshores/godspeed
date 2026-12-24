//! Search indexing for a processed file: its text and kept pages go into the space's search index.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use gs_base::encoding::decode_text;
use gs_base::hash::sha256_text;
use gs_base::{fsx, tasks::detach};
use gs_core::contracts::space::{extension_of, is_recording_file, is_transcript_file};
use gs_core::spaces::file_state::FileStatus;
use gs_json::Json;

use super::queue::{TextError, drop_replaced_from_search, file_text, still_there};
use crate::spaces::files::file_in;
use crate::spaces::space_card::{space_file_path, transcript_path_of};
use crate::spaces::text_cache::{read_kept_pages, reading_of};
use crate::App;

/// Puts this version of a file (study or info) in the space's search index. `text` is the
/// pipeline's text when it was already read. Captions are indexed from the raw file (search keeps
/// their times); a recording only once its transcript exists (never transcribed for search alone).
/// Best effort: a failure is logged and the file goes on. With no text to read, what the file held
/// before leaves the index.
pub(super) async fn index_for_search(app: &Arc<App>, space_id: &str, file: &Json, abs: &Path, fp: &str, text: Option<&str>) {
	let (name, file_id) = (file["name"].str_or_empty(), file["id"].str_or_empty());
	let kept = if extension_of(name) == ".pdf" { read_kept_pages(app, space_id, file_id, fp) } else { BTreeMap::new() };
	let indexed_fp = indexed_fp(name, fp, &kept);
	if app.search.is_file_indexed(space_id, file_id, &indexed_fp) {
		return;
	}
	let source = if is_transcript_file(name) {
		std::fs::read(abs).map(|bytes| decode_text(&bytes)).map_err(|err| fsx::node_error_message(&err, "open", abs))
	} else if let Some(text) = text {
		Ok(text.to_owned())
	} else if is_recording_file(name) {
		let Some(transcript) = transcript_path_of(app, space_id, file_id).filter(|t| t.exists()) else { return };
		fsx::read_text(&transcript).map_err(|err| fsx::node_error_message(&err, "open", &transcript))
	} else {
		file_text(app, space_id, file, abs, fp).await.map_err(|err| match err {
			TextError::WhisperMissing(message) | TextError::Failed(message) => message,
		})
	};
	let indexed = match source {
		Ok(source) => {
			let (check_app, check_space, check_file) = (app.clone(), space_id.to_owned(), file_id.to_owned());
			let still_listed = move || {
				let guard = check_app.locks.lock(gs_base::locks::LockKey::Space(&check_space));
				still_there(&check_app, &check_space, &check_file).then_some(guard)
			};
			app.search.index_space_file(space_id, file_id, name, &indexed_fp, &gs_pdf::with_kept_pages(&source, &kept), still_listed).await
		}
		Err(err) => {
			drop_replaced_from_search(app, space_id, file_id, fp).await;
			Err(err)
		}
	};
	if let Err(err) = indexed {
		eprintln!("[spaces] could not index {name} for search: {err}");
	}
}

/// The version the index records: the file's fingerprint, and with kept pages also a hash of them,
/// so a newly kept page brings one new index and an unchanged set none. A file whose reading has
/// changed says how it is read, so one indexed by a version that misread it is indexed again.
fn indexed_fp(name: &str, fp: &str, kept: &BTreeMap<u32, String>) -> String {
	let read = reading_of(name).map_or_else(|| fp.to_owned(), |reading| format!("{fp}+{reading}"));
	if kept.is_empty() {
		return read;
	}
	let pages: String = kept.iter().map(|(page, markdown)| format!("{page}\n{}\n", sha256_text(markdown))).collect();
	format!("{read}+{}", &sha256_text(&pages)[..16])
}

/// Whether a file keeps the search index an older version made of these contents, though it is read
/// another way now: reading a file that is only in the cloud would download it, so it is indexed
/// again once it is on this computer.
fn keeps_older_index(name: &str, has_older_index: bool, online_only: bool) -> bool {
	reading_of(name).is_some() && has_older_index && online_only
}

/// Puts a file's newly kept page into search, in the background. These re-indexes run one at a
/// time, each reading the kept pages when its turn comes, so the last one to run has every page.
pub(in crate::spaces) fn reindex_kept_pages(app: &Arc<App>, space_id: &str, file_id: &str) {
	static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
	let (app, space_id, file_id) = (app.clone(), space_id.to_owned(), file_id.to_owned());
	detach("spaces", async move {
		let _turn = ONE_AT_A_TIME.lock().await;
		// Looked up only now: the file can be replaced during the wait.
		let Some(record) = app.stores.spaces.get_space(&space_id) else { return };
		let Some(file) = file_in(&record, &file_id) else { return };
		let Some(abs) = space_file_path(&app, &record, file) else { return };
		index_for_search(&app, &space_id, file, Path::new(&abs), file["contentFp"].str_or_empty(), None).await;
	});
}

/// Indexes every processed file the search index lacks (spaces from before search, a failed
/// index), one file at a time in the background.
pub(super) async fn index_unindexed_files(app: &Arc<App>) {
	for summary in app.stores.spaces.list_spaces() {
		if summary["closed"].truthy() {
			continue;
		}
		let Some(record) = app.stores.spaces.get_space(summary["id"].str_or_empty()) else { continue };
		let space_id = record["id"].str_or_empty();
		let batch = app.search.begin_passage_batch(space_id);
		for file in record["files"].items() {
			if !matches!(FileStatus::of(file), Some(FileStatus::Ready | FileStatus::WaitingApproval | FileStatus::Failed)) || !file["contentFp"].truthy() {
				continue;
			}
			let Some(abs) = space_file_path(app, &record, file).filter(|p| Path::new(p).exists()) else { continue };
			let (abs, fp) = (Path::new(&abs), file["contentFp"].str_or_empty());
			let has_older_index = app.search.is_file_indexed_in_any_reading(space_id, file["id"].str_or_empty(), fp);
			if !keeps_older_index(file["name"].str_or_empty(), has_older_index, fsx::is_dataless_file(abs)) {
				index_for_search(app, space_id, file, abs, fp, None).await;
			}
		}
		if let Err(err) = batch.flush().await {
			eprintln!("[spaces] could not flush search index for {space_id}: {err}");
		}
	}
}

#[cfg(test)]
mod tests {
	use gs_base::clock;
	use gs_core::spaces::file_state::FileKind;
	use gs_search::index::PassageRef;

	use super::*;
	use crate::app::test_support::{scratch_dir, search_resources};
	use crate::spaces::files::{replace_copied_file, retry_file};
	use crate::spaces::space_search::space_search;
	use crate::spaces::text_cache::{read_cached_text, write_cached_text};
	use crate::spaces::{add_copied_file, keep_page, kept_pages_at, write_agent_file};

	#[tokio::test]
	async fn a_book_is_read_once_and_searched_by_section() {
		let root = scratch_dir("epub");
		let repo = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
		let app = App::new(gs_base::config::Paths::new(root.join("data"), root.join("home"), root.join("tmp"), search_resources(&root, repo)), None);
		let space_id = app.stores.spaces.create_space(&gs_json::json!({ "name": "Discrete math" })).unwrap()["id"].as_str().unwrap().to_owned();
		let book = std::fs::read(repo.join("tests/fixtures/sample-book.epub")).unwrap();
		let file_id = write_agent_file(&app, &space_id, "Sample Book.epub", &book, FileKind::Info).unwrap().0["id"].as_str().unwrap().to_owned();
		let mut fp = String::new();
		for _ in 0..600 {
			let record = app.stores.spaces.get_space(&space_id).unwrap();
			let file = file_in(&record, &file_id).unwrap();
			fp = file["contentFp"].str_or_empty().to_owned();
			if !fp.is_empty() && app.search.is_file_indexed(&space_id, &file_id, &indexed_fp("Sample Book.epub", &fp, &BTreeMap::new())) {
				break;
			}
			clock::sleep(50).await;
		}
		assert_eq!(app.search.file_extents(&space_id).get(&file_id), Some(&Json::from("2 sections")));
		assert!(!app.search.is_file_indexed(&space_id, &file_id, &fp), "an index that recorded only the file is made again");
		let saved = read_cached_text(&app, &space_id, &file_id, "Sample Book.epub", &fp).unwrap();
		assert_eq!(
			saved,
			"--- Section 1 ---\nSets\nA set is a collection of distinct objects, called its elements.\nThe empty set has no elements & is written \u{2205}.\n\n--- Section 2 ---\nLogic\nA proposition is a statement that is either true or false.\nConjunction: p and q\nDisjunction: p or q"
		);
		let second = app.search.passages_at(&space_id, &PassageRef::Place { file_id: file_id.clone(), range: "section 2".into() });
		assert_eq!((second.len(), second[0]["range"].as_str(), second[0]["text"].as_str().map(|t| t.starts_with("Logic\nA proposition"))), (1, Some("section 2"), Some(true)));
	}

	#[test]
	fn a_file_misread_by_an_older_version_is_indexed_again() {
		let none = BTreeMap::new();
		for name in ["Notes.txt", "Lecture.srt", "Handout.docx", "Lecture.pdf"] {
			assert!(!["fp1", "fp1+cues2"].contains(&indexed_fp(name, "fp1", &none).as_str()), "{name}");
		}
		assert_eq!(indexed_fp("Lecture.mp4", "fp1", &none), "fp1", "a recording takes long to read, and reads the same");
		let kept = |markdown: &str| indexed_fp("Lecture.pdf", "fp1", &BTreeMap::from([(2, markdown.to_owned())]));
		let read_only = indexed_fp("Lecture.pdf", "fp1", &none);
		assert!(kept("One").starts_with(&read_only) && kept("One") != read_only && kept("One") != kept("Two"), "a PDF's index records its reading and its kept pages");
	}

	#[test]
	fn only_an_online_only_file_with_an_older_index_is_left_unread() {
		assert!(keeps_older_index("Handout.docx", true, true));
		assert!(!keeps_older_index("Handout.docx", true, false), "a file on this computer is read again");
		assert!(!keeps_older_index("Handout.docx", false, true), "a file with no index of these contents is read, or search would never find it");
		assert!(keeps_older_index("Lecture.pdf", true, true));
		assert!(!keeps_older_index("Lecture.mp4", true, true), "a recording is indexed from its transcript");
	}

	async fn wait_indexed(app: &App, space_id: &str, file_id: &str, fp: &str) {
		for _ in 0..600 {
			if app.search.is_file_indexed(space_id, file_id, fp) {
				return;
			}
			clock::sleep(50).await;
		}
		panic!("{file_id} was not indexed as {fp}");
	}

	#[tokio::test]
	async fn captions_saved_as_utf16_are_searched_by_their_words() {
		let root = scratch_dir("utf16-captions");
		let repo = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
		let app = App::new(gs_base::config::Paths::new(root.join("data"), root.join("home"), root.join("tmp"), search_resources(&root, repo)), None);
		let space_id = app.stores.spaces.create_space(&gs_json::json!({ "name": "Biology" })).unwrap()["id"].as_str().unwrap().to_owned();
		let srt = "1\r\n00:00:01,000 --> 00:00:03,000\r\nCells divide.\r\n";
		let bytes: Vec<u8> = [0xff, 0xfe].into_iter().chain(srt.encode_utf16().flat_map(u16::to_le_bytes)).collect();
		let fp = gs_base::hash::sha256_hex(&bytes)[..16].to_owned();
		let file_id = write_agent_file(&app, &space_id, "Lecture 1.srt", &bytes, FileKind::Info).unwrap().0["id"].as_str().unwrap().to_owned();
		wait_indexed(&app, &space_id, &file_id, &indexed_fp("Lecture 1.srt", &fp, &BTreeMap::new())).await;
		let found = app.search.passages_at(&space_id, &PassageRef::Place { file_id: file_id.clone(), range: "0:01".into() });
		assert_eq!((found.len(), found[0]["text"].as_str()), (1, Some("Cells divide.")));
		assert!(!app.search.is_file_indexed(&space_id, &file_id, &fp), "an index that recorded only the file is made again");

		// An older version's index of a file on this computer is made again at the next start.
		app.search.index_space_file(&space_id, &file_id, "Lecture 1.srt", &fp, "1\n00:00:01,000 --> 00:00:03,000\nMisread.\n", || Some(())).await.unwrap();
		assert!(app.search.is_file_indexed(&space_id, &file_id, &fp));
		index_unindexed_files(&app).await;
		assert!(app.search.is_file_indexed(&space_id, &file_id, &indexed_fp("Lecture 1.srt", &fp, &BTreeMap::new())));
	}

	#[tokio::test]
	async fn a_replaced_recording_is_not_searched_by_the_words_of_the_one_before() {
		let root = scratch_dir("replaced-recording-search");
		let repo = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
		let app = App::new(gs_base::config::Paths::new(root.join("data"), root.join("home"), root.join("tmp"), search_resources(&root, repo)), None);
		let space_id = app.stores.spaces.create_space(&gs_json::json!({ "name": "Biology" })).unwrap()["id"].as_str().unwrap().to_owned();
		let file_id = write_agent_file(&app, &space_id, "Lecture 1.mp3", b"sound", FileKind::Info).unwrap().0["id"].as_str().unwrap().to_owned();
		// The recording's transcript, saved before the queue first runs, so nothing is transcribed here.
		let fp_of = |bytes: &[u8]| gs_base::hash::sha256_hex(bytes)[..16].to_owned();
		fsx::write_text_atomic(&transcript_path_of(&app, &space_id, &file_id).unwrap(), "Cells divide.\n").unwrap();
		write_cached_text(&app, &space_id, &file_id, "Lecture 1.mp3", &fp_of(b"sound"), "Cells divide.");
		wait_indexed(&app, &space_id, &file_id, &fp_of(b"sound")).await;

		let new_fp = fp_of(b"another sound");
		let mut record = app.stores.spaces.get_space(&space_id).unwrap();
		let sound = space_file_path(&app, &record, file_in(&record, &file_id).unwrap()).unwrap();
		fsx::write_atomic(Path::new(&sound), b"another sound", None).unwrap();
		retry_file(&app, &space_id, &file_id).unwrap();
		for _ in 0..400 {
			record = app.stores.spaces.get_space(&space_id).unwrap();
			if file_in(&record, &file_id).unwrap()["contentFp"].as_str() == Some(new_fp.as_str()) && app.spaces.queues.lock().is_empty() {
				break;
			}
			clock::sleep(10).await;
		}
		let file = file_in(&record, &file_id).unwrap();
		assert_eq!(file["contentFp"].as_str(), Some(new_fp.as_str()));
		let files = record["files"].items();
		let before = app.search.search_space_files(&space_id, files, "cells", 5).await.unwrap().0;
		assert!(!before.contains("Cells divide"), "{before}");

		// Its own transcript is indexed once it is made.
		let abs = space_file_path(&app, &record, file).unwrap();
		index_for_search(&app, &space_id, file, Path::new(&abs), &new_fp, Some("Rivers carve valleys.")).await;
		let after = app.search.search_space_files(&space_id, files, "rivers", 5).await.unwrap().0;
		assert!(after.contains("Rivers carve valleys") && !after.contains("Cells divide"), "{after}");
	}

	/// Waits until the file with the contents `fp` has failed to read and no queue runs.
	async fn wait_failed(app: &App, space_id: &str, file_id: &str, fp: &str) {
		for _ in 0..400 {
			let file = file_in(&app.stores.spaces.get_space(space_id).unwrap(), file_id).unwrap().clone();
			if file["contentFp"].as_str() == Some(fp) && FileStatus::of(&file) == Some(FileStatus::Failed) && app.spaces.queues.lock().is_empty() {
				return;
			}
			clock::sleep(10).await;
		}
		panic!("{file_id} did not fail to read");
	}

	#[tokio::test]
	async fn a_file_replaced_by_one_that_cannot_be_read_is_not_searched_by_its_old_words() {
		let root = scratch_dir("replaced-unreadable-search");
		let repo = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
		let app = App::new(gs_base::config::Paths::new(root.join("data"), root.join("home"), root.join("tmp"), search_resources(&root, repo)), None);
		let space_id = app.stores.spaces.create_space(&gs_json::json!({ "name": "Biology" })).unwrap()["id"].as_str().unwrap().to_owned();
		let fp_of = |bytes: &[u8]| gs_base::hash::sha256_hex(bytes)[..16].to_owned();
		for (name, kind) in [("Notes.docx", FileKind::Study), ("Rules.docx", FileKind::Info)] {
			let old = name.as_bytes();
			let file_id = write_agent_file(&app, &space_id, name, old, kind).unwrap().0["id"].as_str().unwrap().to_owned();
			// The first version's text, saved before the queue first runs, so it needs no real Word file.
			write_cached_text(&app, &space_id, &file_id, name, &fp_of(old), "Cells divide.");
			wait_indexed(&app, &space_id, &file_id, &indexed_fp(name, &fp_of(old), &BTreeMap::new())).await;

			let space = app.stores.spaces.get_space(&space_id).unwrap();
			let abs = space_file_path(&app, &space, file_in(&space, &file_id).unwrap()).unwrap();
			let new = b"not a Word file".as_slice();
			fsx::write_atomic(Path::new(&abs), new, None).unwrap();
			retry_file(&app, &space_id, &file_id).unwrap();
			wait_failed(&app, &space_id, &file_id, &fp_of(new)).await;
			assert_eq!(app.search.file_extents(&space_id).get(&file_id), None, "{name}");

			// Words of these same contents stay through a read that fails.
			app.search.index_space_file(&space_id, &file_id, name, &fp_of(new), "Rivers carve valleys.", || Some(())).await.unwrap();
			retry_file(&app, &space_id, &file_id).unwrap();
			clock::sleep(50).await;
			wait_failed(&app, &space_id, &file_id, &fp_of(new)).await;
			index_unindexed_files(&app).await;
			assert!(app.search.is_file_indexed(&space_id, &file_id, &fp_of(new)), "{name}");

			// Old words that an older version left behind go at the next start.
			app.search.index_space_file(&space_id, &file_id, name, &fp_of(old), "Cells divide.", || Some(())).await.unwrap();
			index_unindexed_files(&app).await;
			assert_eq!(app.search.file_extents(&space_id).get(&file_id), None, "{name}");
		}
	}

	#[tokio::test]
	async fn a_page_is_kept_while_its_pdf_waits_for_its_facts() {
		let root = scratch_dir("kept-pages-waiting");
		let repo = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
		let app = App::new(gs_base::config::Paths::new(root.join("data"), root.join("home"), root.join("tmp"), search_resources(&root, repo)), None);
		let space_id = app.stores.spaces.create_space(&gs_json::json!({ "name": "Physics" })).unwrap()["id"].as_str().unwrap().to_owned();
		let pdf = std::fs::read(repo.join("tests/fixtures/sample-3page.pdf")).unwrap();
		let fp = gs_base::hash::sha256_hex(&pdf)[..16].to_owned();
		let file_id = add_copied_file(&app, &space_id, "Lecture 1.pdf", &pdf).unwrap()["id"].as_str().unwrap().to_owned();
		// The PDF's text, saved before the queue first runs, so no PDF library is needed here.
		write_cached_text(&app, &space_id, &file_id, "Lecture 1.pdf", &fp, "--- Page 1 ---\nOne.\n--- Page 2 ---\nForce is F \u{25a0} ma.");
		wait_indexed(&app, &space_id, &file_id, &indexed_fp("Lecture 1.pdf", &fp, &BTreeMap::new())).await;
		let file = || file_in(&app.stores.spaces.get_space(&space_id).unwrap(), &file_id).unwrap().clone();
		for _ in 0..400 {
			if !FileStatus::of(&file()).is_some_and(FileStatus::is_waiting) {
				break;
			}
			clock::sleep(10).await;
		}
		assert_eq!(FileStatus::of(&file()), Some(FileStatus::WaitingApproval));
		let read = || (space_search(&app, &space_id).read_passage)(PassageRef::Place { file_id: file_id.clone(), range: "p. 2".into() });
		assert!(read().contains("Formulas on p. 2"));

		let abs = space_file_path(&app, &app.stores.spaces.get_space(&space_id).unwrap(), &file()).unwrap();
		let kept = kept_pages_at(&app, Some(&space_id), Path::new(&abs)).await.unwrap();
		keep_page(&app, &kept, 2, "Force is $F = ma$.").unwrap();
		wait_indexed(&app, &space_id, &file_id, &indexed_fp("Lecture 1.pdf", &fp, &read_kept_pages(&app, &space_id, &file_id, &fp))).await;
		assert!(!read().contains("Formulas on"));
	}

	#[tokio::test]
	async fn a_kept_page_is_searched_from_one_index_and_goes_when_the_file_changes() {
		let root = scratch_dir("kept-pages");
		let repo = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
		let app = App::new(gs_base::config::Paths::new(root.join("data"), root.join("home"), root.join("tmp"), search_resources(&root, repo)), None);
		let space_id = app.stores.spaces.create_space(&gs_json::json!({ "name": "Physics" })).unwrap()["id"].as_str().unwrap().to_owned();
		let pdf = std::fs::read(repo.join("tests/fixtures/sample-3page.pdf")).unwrap();
		let fp = gs_base::hash::sha256_hex(&pdf)[..16].to_owned();
		let file_id = write_agent_file(&app, &space_id, "Lecture 1.pdf", &pdf, FileKind::Info).unwrap().0["id"].as_str().unwrap().to_owned();
		// The PDF's text, saved before the queue first runs, so no PDF library is needed here.
		write_cached_text(&app, &space_id, &file_id, "Lecture 1.pdf", &fp, "--- Page 1 ---\nOne.\n--- Page 2 ---\nForce is F \u{25a0} ma.\n--- Page 3 ---\nThree.");
		wait_indexed(&app, &space_id, &file_id, &indexed_fp("Lecture 1.pdf", &fp, &BTreeMap::new())).await;
		let page_two = || app.search.passages_at(&space_id, &PassageRef::Place { file_id: file_id.clone(), range: "p. 2".into() }).remove(0);
		let before = page_two();
		let record = app.stores.spaces.get_space(&space_id).unwrap();
		let abs = space_file_path(&app, &record, file_in(&record, &file_id).unwrap()).unwrap();
		// A lesson reading a page whose formula lost a glyph has it looked at first.
		let read = |range: &str| (space_search(&app, &space_id).read_passage)(PassageRef::Place { file_id: file_id.clone(), range: range.into() });
		let note = format!("\n\nFormulas on p. 2 of Lecture 1.pdf may read broken here. Before you teach from them, have the page looked at with `pdf` (path: {abs}).");
		assert!(read("p. 2").ends_with(&note));
		assert!(!read("p. 1").contains("Formulas on"));

		let kept = kept_pages_at(&app, Some(&space_id), Path::new(&abs)).await.unwrap();
		assert!(kept.pages.is_empty());
		// A same-named copy somewhere else is another file.
		let copy = root.join("elsewhere").join(Path::new(&abs).file_name().unwrap());
		std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
		std::fs::copy(&abs, &copy).unwrap();
		assert!(kept_pages_at(&app, Some(&space_id), &copy).await.is_none());
		keep_page(&app, &kept, 2, "Force is $F = ma$.").unwrap();
		let kept_fp = indexed_fp("Lecture 1.pdf", &fp, &read_kept_pages(&app, &space_id, &file_id, &fp));
		wait_indexed(&app, &space_id, &file_id, &kept_fp).await;
		let after = page_two();
		assert_eq!((&after["id"], after["text"].as_str()), (&before["id"], Some("Force is $F = ma$.")));
		assert!(!read("p. 2").contains("Formulas on"), "a kept page");
		assert_eq!(kept_pages_at(&app, Some(&space_id), Path::new(&abs)).await.unwrap().pages.into_iter().collect::<Vec<_>>(), [(2, "Force is $F = ma$.".to_owned())]);
		// The next scan finds that index and leaves the table alone.
		let table = app.paths.data.join("spaces").join(&space_id).join("search/passages.json");
		let written = std::fs::metadata(&table).unwrap().modified().unwrap();
		index_unindexed_files(&app).await;
		assert_eq!(std::fs::metadata(&table).unwrap().modified().unwrap(), written);

		// A new version has no kept pages, and a keep for the old one is refused.
		let changed = [pdf.as_slice(), b"\n% changed\n"].concat();
		let new_fp = gs_base::hash::sha256_hex(&changed)[..16].to_owned();
		replace_copied_file(&app, &space_id, &file_id, &changed, FileKind::Info).unwrap();
		write_cached_text(&app, &space_id, &file_id, "Lecture 1.pdf", &new_fp, "--- Page 1 ---\nOne.\n--- Page 2 ---\nForce, changed.\n--- Page 3 ---\nThree.");
		wait_indexed(&app, &space_id, &file_id, &indexed_fp("Lecture 1.pdf", &new_fp, &BTreeMap::new())).await;
		assert_eq!(page_two()["text"].as_str(), Some("Force, changed."));
		assert!(kept_pages_at(&app, Some(&space_id), Path::new(&abs)).await.unwrap().pages.is_empty());
		assert!(read_kept_pages(&app, &space_id, &file_id, &fp).is_empty());
		assert_eq!(keep_page(&app, &kept, 2, "Old."), Err("the file changed or was removed while it was read, so nothing was saved".to_owned()));
	}
}
