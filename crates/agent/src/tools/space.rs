//! The space tools of a lesson in a space: the live space card,
//! the note on the space cover, and search over the space's files.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use gs_core::contracts::space::NOTE_MAX;
use gs_core::messages::native_messages::{space_card_text, space_files_text};
use gs_json::{Json, json};
use gs_search::index::PassageRef;

use super::fn_tool::FnTool;
use crate::fs_tools::fs_shared::SpaceFileLookup;
use gs_core::session::schema::{boolean, object, string, string_min};

/// Saves the space note and gives the tool's reply.
type SetNote = Arc<dyn Fn(&str) -> String + Send + Sync>;
/// Searches the space's files for a query, at most `limit` passages.
type SearchFiles = Box<dyn Fn(String, usize) -> BoxFuture<'static, Result<String, String>> + Send + Sync>;

/// What the space tools close over. Present only for lessons in a space.
#[derive(Clone)]
pub struct SpaceToolContext {
	/// The lesson's space card as it stands now; none when the space is gone, Err when its graph
	/// cannot be read.
	pub space_card: Arc<dyn Fn() -> Result<Option<Json>, String> + Send + Sync>,
	/// The [Today] note (date, time, open deadlines), added after the card.
	pub today_note: Option<Arc<dyn Fn() -> String + Send + Sync>>,
	/// Search over the space's files: with it, search_space_files and read_passage exist.
	pub search: Option<Arc<SpaceSearch>>,
	/// Saves the note on the space cover and gives the tool's reply: with it, set_space_note exists.
	pub set_note: Option<SetNote>,
	/// Maps a path on disk to its space file so `read` and `grep` steer space PDFs to `read_passage`.
	pub lookup_file: Option<SpaceFileLookup>,
}

/// The lesson's space-file search.
pub struct SpaceSearch {
	pub search_files: SearchFiles,
	pub read_passage: Box<dyn Fn(PassageRef) -> String + Send + Sync>,
}

/// read_space, then the note tool and the search tools when their readers exist.
pub(crate) fn space_tools(ctx: &SpaceToolContext) -> Vec<FnTool> {
	let mut tools = vec![read_space_tool(ctx)];
	if let Some(set_note) = &ctx.set_note {
		tools.push(set_space_note_tool(set_note.clone()));
	}
	if let Some(search) = &ctx.search {
		tools.extend(search_fn_tools(search.clone()));
	}
	tools
}

fn read_space_tool(ctx: &SpaceToolContext) -> FnTool {
	let (space_card, today_note) = (ctx.space_card.clone(), ctx.today_note.clone());
	let description = "Read the current card of this lesson's space: the space name, the learner's description of the space, how many files it has, and the topics of its knowledge graph. \
		Use it for space details that changed since the lesson started. To find something inside the files, use search_space_files instead. \
		It also returns today's date and time and the space's open deadlines (the [Today] note).";
	let files = boolean("true lists space files with their ids and paths. Pass name to filter a large space instead of listing every file.");
	let name = string("Filter listed files to those whose name contains this text (case ignored). Implies files: true.");
	FnTool::server("read_space", description, object(&[], vec![("files", files), ("name", name)]), move |args, _ctx| {
		let (space_card, today_note) = (space_card.clone(), today_note.clone());
		async move {
			let Some(card) = space_card()? else {
				return Ok(Json::from("This lesson's space no longer exists."));
			};
			let filter = args["name"].as_str().map(str::trim).filter(|s| !s.is_empty());
			let list_files = filter.is_some() || args["files"].as_bool().unwrap_or(false);
			let files = if list_files { space_files_text(&card, filter) } else { String::new() };
			// Keep today's date and open deadlines ahead of a potentially long file list so capping
			// a huge space at the 30,000-character limit never clips away the [Today] note.
			let parts = [space_card_text(&card), today_note.map(|note| note()).unwrap_or_default(), files];
			Ok(Json::from(parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n")))
		}
	})
}

fn set_space_note_tool(set_note: SetNote) -> FnTool {
	let parameters = object(&["text"], vec![("text", json!({ "type": "string", "minLength": 1, "maxLength": NOTE_MAX, "description": "Two short sentences in plain words, to the learner." }))]);
	let description = format!(
		"Replace the note on this space's cover page: two short sentences to the learner about where they stand in this space and what's next. \
		At most {NOTE_MAX} characters. Write it when you finish a topic or the learner wraps up; skip it when nothing changed."
	);
	FnTool::server("set_space_note", description, parameters, move |args, _ctx| {
		let set_note = set_note.clone();
		async move { Ok(Json::from(set_note(args["text"].str_or_empty()))) }
	})
}

/// search_space_files and read_passage, for the cheat sheet writer.
pub fn search_tools(search: SpaceSearch) -> Vec<Arc<dyn gs_engine::turn::tool::Tool>> {
	search_fn_tools(Arc::new(search)).into_iter().map(FnTool::into_arc).collect()
}

fn search_fn_tools(search: Arc<SpaceSearch>) -> Vec<FnTool> {
	let search_files = search.clone();
	let search_input = object(
		&["query"],
		vec![
			("query", string_min(1, "What to look for, in plain words.")),
			("limit", json!({ "type": "integer", "minimum": 1, "maximum": 20, "description": "Most passages to return (default 8)." })),
		],
	);
	let search_description = "Search all of this space's files (readings, slides, transcripts, syllabus, assignments) by meaning and keywords. \
		Returns the best passages, each with its id, file, place (page, time or lines) and a short snippet. Open the ones you need with read_passage instead of reading whole files.";
	let search_tool = FnTool::server("search_space_files", search_description, search_input, move |args, _ctx| {
		let search = search_files.clone();
		async move {
			let query = args["query"].str_or_empty().to_owned();
			let limit = args["limit"].as_f64().map_or(8, |n| n as usize);
			(search.search_files)(query, limit).await.map(Json::from)
		}
	});

	let read_input = object(
		&[],
		vec![
			("passage_id", string("A passage id from search_space_files (or a previous/next id).")),
			("file_id", string("Instead of passage_id: a space file id (the part of a passage id before the \":\"), with range.")),
			("range", string("With file_id: the place, e.g. \"p. 12\", \"12:30\" or \"lines 40\".")),
		],
	);
	let read_description = "Read one passage of a space file by its id from search_space_files, or a file's passages at a place (file_id + range, e.g. a whole page). \
		Returns the text with the ids of the passages before and after it, to keep reading.";
	let read_tool = FnTool::server("read_passage", read_description, read_input, move |args, _ctx| {
		let search = search.clone();
		async move { Ok(Json::from(PassageRef::of_args(&args).map_or_else(|| PassageRef::REFUSAL.to_owned(), |at| (search.read_passage)(at)))) }
	});
	vec![search_tool, read_tool]
}

#[cfg(test)]
mod tests {
	use gs_engine::turn::abort::Abort;
	use gs_engine::turn::tool::{Tool, ToolContext};

	use super::*;

	/// A space with 250 files: the list is what once filled a lesson's record.
	fn big_space() -> SpaceToolContext {
		let folder = "/Users/learner/Library/CloudStorage/GoogleDrive/My Drive/Courses/CSE 21";
		let mut files: Vec<Json> = (0..249)
			.map(|i| json!({ "id": format!("f_{i}"), "name": format!("Lecture {i}.pdf"), "kind": "study", "status": "ready", "path": format!("{folder}/Lectures/Lecture {i}.pdf") }))
			.collect();
		files.push(json!({ "id": "f_hw7", "name": "HW7_F26.pdf", "kind": "study", "status": "ready", "size": "4 pages", "path": format!("{folder}/Homework/HW7_F26.pdf") }));
		let card = json!({ "spaceId": "spc_1", "name": "CSE 21", "description": "", "linkedFolder": folder, "files": files });
		SpaceToolContext { space_card: Arc::new(move || Ok(Some(card.clone()))), today_note: None, search: None, set_note: None, lookup_file: None }
	}

	#[tokio::test]
	async fn read_space_lists_the_files_only_when_asked_and_supports_name_filter_and_ids() {
		let tool = read_space_tool(&big_space());
		let read = |args: Json| async {
			let result = tool.execute(args, ToolContext { tool_call_id: "c1".to_owned(), abort: Abort::new() }).await.unwrap();
			result["content"][0]["text"].as_str().unwrap().to_owned()
		};
		let card = read(json!({})).await;
		assert!(card.len() < 4_000, "the card alone is {} characters", card.len());
		assert!(card.contains("250 study material") && !card.contains("Lecture 248.pdf"), "{card}");

		let all = read(json!({ "files": true })).await;
		assert!(all.chars().count() <= gs_engine::turn::tool_execute::TOOL_RESULT_MAX_CHARS, "250-file list exceeded cap: {}", all.chars().count());
		assert!(all.contains("Linked folder: /Users/learner/Library/CloudStorage/GoogleDrive/My Drive/Courses/CSE 21"), "{all}");
		assert!(all.contains("- f_hw7 [study material] HW7_F26.pdf (4 pages) — Homework/HW7_F26.pdf"), "{all}");

		let filtered = read(json!({ "name": "hw7" })).await;
		assert!(filtered.chars().count() <= gs_engine::turn::tool_execute::TOOL_RESULT_MAX_CHARS);
		assert!(filtered.contains("f_hw7") && filtered.contains("HW7_F26.pdf") && !filtered.contains("Lecture 0.pdf"), "{filtered}");

		// Explicit `files: false` with `name` still lists matching files because `name` implies `files: true`.
		let explicit_false = read(json!({ "files": false, "name": "hw7" })).await;
		assert_eq!(explicit_false, filtered);

		// A 500-file space with 200-character paths caps cleanly at 30,000 chars while preserving [Today].
		let folder = "/Users/learner/Library/CloudStorage/GoogleDrive/My Drive/Courses/CSE 21";
		let deep = "nested/".repeat(25);
		let huge_files: Vec<Json> = (0..500)
			.map(|i| json!({ "id": format!("f_{i}"), "name": format!("Lecture_{i:03}.pdf"), "kind": "study", "status": "ready", "path": format!("{folder}/{deep}Lecture_{i:03}.pdf") }))
			.collect();
		let huge_card = json!({ "spaceId": "spc_huge", "name": "CSE 21", "description": "", "linkedFolder": folder, "files": huge_files });
		let huge_ctx = SpaceToolContext {
			space_card: Arc::new(move || Ok(Some(huge_card.clone()))),
			today_note: Some(Arc::new(|| "[Today] 2026-11-18 09:00. Open deadlines: HW 7 (due 2026-11-20).".to_owned())),
			search: None,
			set_note: None,
			lookup_file: None,
		};
		let huge_tool = read_space_tool(&huge_ctx);
		let huge_out = huge_tool.execute(json!({ "files": true }), ToolContext { tool_call_id: "c2".to_owned(), abort: Abort::new() }).await.unwrap();
		let huge_text = huge_out["content"][0]["text"].as_str().unwrap();
		assert!(huge_text.chars().count() <= gs_engine::turn::tool_execute::TOOL_RESULT_MAX_CHARS, "got {}", huge_text.chars().count());
		assert!(huge_text.contains("[Today] 2026-11-18 09:00. Open deadlines: HW 7"), "today note must survive capping: {huge_text}");
		assert!(huge_text.contains("[Truncated at 30000 characters"), "{huge_text}");
	}
}
