//! Homework problem projection, teacher-drawn `visual` figures, printed PDF page pieces, and
//! end-of-lesson vault notes read from `gs_services`. Kept separate from `records/lesson.rs` so
//! each module keeps one clear job.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_core::messages::native_messages::{active_problem_of, user_facing_text_of};
use gs_core::messages::role::Role;
use gs_core::session::problem_test::{ProblemTest, open_test};
use gs_json::Json;
use gs_services::app::reading_pages::PieceQuery;
use gs_services::spaces::citations::cited_page;
use gs_services::turns::lesson_problems::problems_view;
use gs_services::vault::{lesson_vault_notes, vault_status};

use super::JsonExt as _;
use crate::derive::lesson_layout::{SheetPart, step_sheets};
use crate::records::lesson::LessonPlan;

/// A PDF page crop attached to an open homework problem.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProblemPiece {
	pub(crate) file_id: SharedString,
	pub(crate) page: u32,
	pub(crate) crop: [f64; 4],
	pub(crate) aspect: f32,
	/// Decoded PNG bytes once loaded from `cited_page` (or supplied by a fixture).
	pub(crate) bytes: Option<Arc<[u8]>>,
	pub(crate) caption: SharedString,
}

/// Optional choices attached to an open problem (drawn under the problem on the same plate).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProblemChoices {
	pub(crate) labels: Vec<SharedString>,
	pub(crate) multi_select: bool,
}

/// An open homework or practice problem shown in `TurnPlace::Left` (wide) or `TurnPlace::Pinned` (narrow).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OpenProblem {
	pub(crate) tool_call_id: SharedString,
	/// Assignment number (`"3"`, `"2b"`, `"Ex. 4"`), if any.
	pub(crate) number: Option<SharedString>,
	/// Markdown and math statement.
	pub(crate) statement: SharedString,
	/// Active sub-part label from the teacher's `part` tool, if any.
	pub(crate) part: Option<SharedString>,
	/// Printed PDF crop, when the problem comes from an assignment PDF.
	pub(crate) piece: Option<ProblemPiece>,
	/// Clickable choices on the problem plate, when the problem declares choices.
	pub(crate) choices: Option<ProblemChoices>,
	/// The teacher's figure, shown under the statement.
	pub(crate) figure: Option<VisualFigure>,
	/// True once the learner has sent any message after this problem opened.
	pub(crate) sent_after_open: bool,
}

/// One problem in the lesson's homework problem list (`problems_view`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProblemListItem {
	pub(crate) number: SharedString,
	/// Its title, the number again when the assignment gives none.
	pub(crate) title: SharedString,
	pub(crate) done: bool,
	pub(crate) page: Option<usize>,
}

/// The problem to do next: the first one not done.
pub(crate) fn next_problem(list: &[ProblemListItem]) -> Option<&ProblemListItem> {
	list.iter().find(|p| !p.done)
}

/// A figure drawn by the teacher's `visual` tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VisualFigure {
	pub(crate) tool_call_id: SharedString,
	pub(crate) svg: SharedString,
	pub(crate) failed: Option<SharedString>,
}

/// Who owns a vault note page shown at the end of a lesson.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoteKind {
	Godspeed,
	Kept,
	Mine,
}

/// One vault note chip shown in a lesson's saved-notes strip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VaultNoteCard {
	pub(crate) topic_id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) color: SharedString,
	pub(crate) kind: NoteKind,
	pub(crate) path: Option<SharedString>,
	pub(crate) saving: bool,
}

/// End-of-lesson vault notes and status line (`"Saving to Obsidian"` / `"Saved to ..."`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EndNotesData {
	pub(crate) pages: Vec<VaultNoteCard>,
	pub(crate) saved_line: Option<SharedString>,
	pub(crate) obsidian: bool,
}

/// Supplemental homework, problem-list and vault-notes state read alongside `LessonRecord`.
#[derive(Clone, Debug, Default)]
pub(crate) struct LessonExtras {
	pub(crate) open_problem: Option<OpenProblem>,
	/// The open problem's test, in a folder chat. Only the terminal shows it.
	pub(crate) open_test: Option<ProblemTest>,
	pub(crate) problem_list: Vec<ProblemListItem>,
	pub(crate) end_notes: Option<EndNotesData>,
}

/// Formats a problem number as a heading: `"3"` -> `"Problem 3"`, `"Ex. 4"` -> `"Ex. 4"`.
pub(crate) fn problem_title(number: &str) -> String {
	let trimmed = number.trim();
	if trimmed.as_bytes().first().is_some_and(u8::is_ascii_digit) {
		format!("Problem {trimmed}")
	} else {
		let mut chars = trimmed.chars();
		match chars.next() {
			Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
			None => "Problem".to_owned(),
		}
	}
}

/// Reads open problem, homework problem list, and end-of-lesson vault notes for `chat_id`.
pub(crate) fn read_lesson_extras(app: &Arc<gs_services::App>, chat_id: &str) -> LessonExtras {
	let Some(raw) = app.stores.chats.get_chat(chat_id) else {
		return LessonExtras::default();
	};
	let (open_problem, open_test) = (extract_open_problem(&raw), open_test(&raw).map(|(_, test)| test));
	let problem_list = problems_view(app, &raw).map(|v| parse_problem_list(&v)).unwrap_or_default();
	let end_notes = read_end_notes(app, chat_id);
	LessonExtras { open_problem, open_test, problem_list, end_notes }
}

/// Extracts the active open problem (statement, active part, printed PDF piece, choices, and
/// whether the learner already sent a message after it opened) from raw chat JSON.
pub(crate) fn extract_open_problem(raw: &Json) -> Option<OpenProblem> {
	let messages = raw["messages"].items();
	let active = active_problem_of(messages)?;
	let call_id = active.tool_call_id.as_str();
	let args = &active.input;
	let number = args["number"].trimmed_shared();
	let mut statement = args["statement"]
		.as_str()
		.or_else(|| args["problem"].as_str())
		.or_else(|| args["text"].as_str())
		.unwrap_or("")
		.to_owned();
	let details = messages.iter().find(|m| Role::ToolResult.is(m) && m["toolCallId"].as_str() == Some(call_id) && !m["isError"].truthy()).map(|res| &res["details"]);
	if statement.is_empty()
		&& let Some(text) = details.and_then(|d| d["text"].as_str())
	{
		statement = text.to_owned();
	}
	let piece = details.and_then(|d| parse_problem_piece(&d["piece"]));
	let figure = details.and_then(|d| d["figure"].non_empty()).map(|svg| drawn_figure(call_id, svg));
	let clean: HashSet<&str> = messages.iter().filter(|m| Role::ToolResult.is(m) && !m["isError"].truthy()).filter_map(|m| m["toolCallId"].as_str()).collect();
	let owner_pos = messages.iter().position(|m| Role::Assistant.is(m) && m["content"].items().iter().any(|b| b["id"].as_str() == Some(call_id))).unwrap_or(0);
	let part = messages[owner_pos..]
		.iter()
		.rev()
		.filter(|m| Role::Assistant.is(m))
		.find_map(|m| {
			m["content"].items().iter().rev().find_map(|call| {
				if call["type"].as_str() == Some("toolCall")
					&& call["name"].as_str() == Some("part")
					&& call["id"].as_str().is_some_and(|id| clean.contains(id))
				{
					call["arguments"]["part"].trimmed_shared().or_else(|| call["arguments"]["label"].trimmed_shared())
				} else {
					None
				}
			})
		});
	let sent_after_open = messages[owner_pos + 1..].iter().any(|m| Role::User.is(m));
	let choices = parse_problem_choices(args);
	Some(OpenProblem { tool_call_id: SharedString::from(active.tool_call_id), number, statement: SharedString::from(statement), part, piece, choices, figure, sent_after_open })
}

fn parse_problem_piece(piece: &Json) -> Option<ProblemPiece> {
	let file_id = piece["fileId"].opt_shared()?;
	let first = piece["parts"].items().first()?;
	let page = first["page"].as_f64().filter(|n| *n >= 1.0)? as u32;
	let crop_arr = first["crop"].items();
	if crop_arr.len() != 4 {
		return None;
	}
	let crop = [
		crop_arr[0].as_f64().unwrap_or(0.0),
		crop_arr[1].as_f64().unwrap_or(0.0),
		crop_arr[2].as_f64().unwrap_or(1.0),
		crop_arr[3].as_f64().unwrap_or(1.0),
	];
	let aspect = first["aspect"].as_f64().filter(|a| *a > 0.05).unwrap_or(1.6) as f32;
	Some(ProblemPiece { file_id, page, crop, aspect, bytes: None, caption: SharedString::from(format!("Page {page}")) })
}

fn parse_problem_choices(args: &Json) -> Option<ProblemChoices> {
	let raw = args["choices"].as_arr().or_else(|| args["options"].as_arr())?;
	let labels: Vec<SharedString> = raw
		.iter()
		.filter_map(|item| {
			let text = item.as_str().or_else(|| item["label"].as_str()).or_else(|| item["value"].as_str())?;
			(!text.trim().is_empty()).then(|| SharedString::from(text.to_owned()))
		})
		.collect();
	if labels.is_empty() {
		return None;
	}
	Some(ProblemChoices { labels, multi_select: args["multiSelect"].truthy() })
}

/// Extracts a `VisualFigure` from a `visual` tool result message.
pub(crate) fn extract_visual_result(msg: &Json) -> Option<VisualFigure> {
	if msg["toolName"].as_str() != Some("visual") {
		return None;
	}
	let call_id = msg["toolCallId"].str_or_empty();
	let details = &msg["details"];
	let svg = details["svg"].as_str()?;
	if svg.is_empty() {
		let notes = details["notes"].as_str().unwrap_or("The figure could not be drawn.");
		return Some(VisualFigure { tool_call_id: SharedString::from(call_id.to_owned()), svg: SharedString::default(), failed: Some(SharedString::from(notes.to_owned())) });
	}
	Some(drawn_figure(call_id, svg))
}

fn drawn_figure(call_id: &str, svg: &str) -> VisualFigure {
	VisualFigure { tool_call_id: SharedString::from(call_id.to_owned()), svg: SharedString::from(svg.to_owned()), failed: None }
}

/// Fetches rendered PNG bytes for `piece` from `gs_services::spaces::citations::cited_page`.
pub(crate) async fn fetch_problem_piece_png(app: &Arc<gs_services::App>, piece: &ProblemPiece) -> Result<Arc<[u8]>, String> {
	let crop = format!("{},{},{},{}", piece.crop[0], piece.crop[1], piece.crop[2], piece.crop[3]);
	let page = piece.page.to_string();
	let query = PieceQuery { crop: Some(&crop), w: Some("960"), ink: None };
	let png = cited_page(app, &piece.file_id, &page, query).await.map_err(|err| format!("{err:?}"))?;
	Ok(Arc::from(png.as_slice()))
}

/// Reads end-of-lesson vault notes and destination status for `chat_id`.
pub(crate) fn read_end_notes(app: &gs_services::App, chat_id: &str) -> Option<EndNotesData> {
	let raw = match lesson_vault_notes(app, chat_id) {
		Ok(Some(raw)) => raw,
		Ok(None) => return None,
		Err(err) => {
			eprintln!("[lesson-sheets] could not read vault notes for {chat_id}: {err}");
			return None;
		}
	};
	let (obsidian, root) = match vault_status(app) {
		Ok(status) => (status["obsidian"].truthy(), status["folder"]["path"].non_empty().map(str::to_owned)),
		Err(err) => {
			eprintln!("[lesson-sheets] could not read vault status: {err}");
			(false, None)
		}
	};
	let data = parse_end_notes(&raw, obsidian, root.as_deref());
	(!data.pages.is_empty()).then_some(data)
}

/// Parses `{ pages }` from `lesson_vault_notes` into `EndNotesData`, joining relative note paths
/// onto `vault_root` so clicking a chip opens the file directly in Obsidian or the file browser.
pub(crate) fn parse_end_notes(raw: &Json, obsidian: bool, vault_root: Option<&str>) -> EndNotesData {
	let pages: Vec<VaultNoteCard> = raw["pages"]
		.items()
		.iter()
		.filter_map(|p| {
			let topic_id = p["topicId"].opt_shared()?;
			let name = p["name"].opt_shared()?;
			let kind = match p["kind"].as_str() {
				Some("kept") => NoteKind::Kept,
				Some("mine") => NoteKind::Mine,
				_ => NoteKind::Godspeed,
			};
			let path = p["path"].non_empty().and_then(|rel| super::files_ops::resolve_vault_note_path(rel, vault_root));
			Some(VaultNoteCard {
				topic_id,
				name,
				color: p["color"].shared(),
				kind,
				path,
				saving: p["saving"].truthy(),
			})
		})
		.collect();
	let saved_line = saved_status_line(&pages, obsidian).map(SharedString::from);
	EndNotesData { pages, saved_line, obsidian }
}

/// The status line in the saved-notes strip header.
pub(crate) fn saved_status_line(pages: &[VaultNoteCard], obsidian: bool) -> Option<String> {
	if pages.is_empty() {
		return None;
	}
	let verb = if pages.iter().any(|p| p.saving) { "Saving" } else { "Saved" };
	let dest = if obsidian { "Obsidian" } else { "notes folder" };
	Some(format!("{verb} to {dest}"))
}

fn parse_problem_list(raw: &Json) -> Vec<ProblemListItem> {
	raw["problems"]
		.items()
		.iter()
		.filter_map(|p| {
			let number = p["number"].non_empty()?;
			let page = p["page"].as_f64().filter(|n| *n >= 1.0).map(|n| n as usize);
			let title = p["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or(number);
			Some(ProblemListItem { number: SharedString::from(number.to_owned()), title: SharedString::from(title.to_owned()), done: p["done"].truthy(), page })
		})
		.collect()
}

/// Maps each teacher passage index to its step/problem sheet label when the lesson spans >1 sheet.
pub(crate) fn derive_sheet_labels(messages: &[Json], plan: &LessonPlan, failed: &std::collections::HashSet<String>) -> HashMap<usize, SharedString> {
	let plan_numbers: HashMap<String, usize> = plan.steps.iter().enumerate().map(|(i, step)| (step.id.to_string(), i + 1)).collect();
	let mut sheet_msgs: Vec<Vec<SheetPart>> = Vec::new();
	let mut passage_index_at: Vec<Option<usize>> = Vec::new();
	let mut next_passage: usize = 0;
	for msg in messages {
		if let Some(Role::Assistant) = Role::of(msg) {
			let mut parts = Vec::new();
			// Counted as the column counts its passages, `send_to_user` ones included, so a label
			// lands on the passage it belongs to.
			let passages = user_facing_text_of(&msg["content"], Some(failed)).len();
			let first_passage = (passages > 0).then_some(next_passage);
			next_passage += passages;
			for block in msg["content"].items() {
				match block["type"].as_str() {
					Some("text") if !block["text"].str_or_empty().trim().is_empty() => parts.push(SheetPart::text()),
					Some("toolCall") => {
						let id = block["id"].str_or_empty();
						parts.push(SheetPart::from_tool_call(block, failed.contains(id)));
					}
					_ => {}
				}
			}
			if !parts.is_empty() {
				sheet_msgs.push(parts);
				passage_index_at.push(first_passage);
			}
		}
	}
	let sheets = step_sheets(&sheet_msgs, &plan_numbers);
	if sheets.len() <= 1 {
		return HashMap::new();
	}
	let mut labels = HashMap::new();
	for sheet in sheets {
		let Some(label) = sheet.label else { continue };
		if let Some(first_passage) = sheet.rows.iter().find_map(|row| passage_index_at.get(row.message_index).copied().flatten()) {
			labels.entry(first_passage).or_insert(label);
		}
	}
	labels
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn extract_open_problem_reads_statement_part_piece_choices_figure_and_sent_flag() {
		let chat = json!({
			"id": "chat_hw",
			"messages": [
				{
					"role": "assistant",
					"content": [
						{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "number": "3", "statement": "Find the derivative of $x^2$.", "choices": ["$2x$", "$x$"] } }
					]
				},
				{
					"role": "toolResult",
					"toolCallId": "p1",
					"toolName": "problem",
					"isError": false,
					"details": {
						"piece": { "fileId": "f_hw1", "parts": [{ "page": 2, "crop": [0.1, 0.2, 0.9, 0.6], "aspect": 1.8 }] },
						"figure": "<svg width=\"10\" height=\"10\"></svg>"
					}
				},
				{ "role": "user", "content": "I used the power rule." },
				{
					"role": "assistant",
					"content": [
						{ "type": "toolCall", "id": "pt1", "name": "part", "arguments": { "part": "b" } }
					]
				},
				{ "role": "toolResult", "toolCallId": "pt1", "toolName": "part", "isError": false, "details": {} }
			]
		});
		let open = extract_open_problem(&chat).expect("open problem");
		assert_eq!(open.number.as_deref(), Some("3"));
		assert_eq!(open.part.as_deref(), Some("b"));
		assert!(open.sent_after_open);
		assert_eq!(open.choices.as_ref().map(|c| c.labels.len()), Some(2));
		let piece = open.piece.expect("piece");
		assert_eq!(piece.file_id.as_ref(), "f_hw1");
		assert_eq!(piece.page, 2);
		assert_eq!(open.figure.map(|f| f.svg.to_string()).as_deref(), Some("<svg width=\"10\" height=\"10\"></svg>"));
	}

	#[test]
	fn parse_end_notes_builds_cards_and_saved_status_line() {
		let raw = json!({
			"pages": [
				{ "topicId": "t1", "name": "Bayes' rule", "recall": "What flips P(+|D)?", "color": "#4f86c6", "kind": "godspeed", "path": "Prob/Bayes.md", "saving": false },
				{ "topicId": "t2", "name": "Base rates", "recall": null, "color": "#d97706", "kind": "mine", "path": null, "saving": true }
			]
		});
		let saving = parse_end_notes(&raw, true, Some("/vault"));
		assert_eq!(saving.pages.len(), 2);
		assert_eq!(saving.saved_line.as_deref(), Some("Saving to Obsidian"));
		// Compared as a path: Windows joins the two parts with a backslash.
		assert_eq!(saving.pages[0].path.as_deref().map(std::path::Path::new), Some(std::path::Path::new("/vault").join("Prob/Bayes.md").as_path()));
		assert_eq!(saving.pages[1].kind, NoteKind::Mine);
		let done = parse_end_notes(&json!({ "pages": [raw["pages"][0].clone()] }), false, None);
		assert_eq!(done.saved_line.as_deref(), Some("Saved to notes folder"));
		assert!(done.pages[0].path.is_none(), "relative path without a vault root must not stay clickable");
	}

	#[test]
	fn a_step_label_lands_on_its_own_passage_when_the_teacher_speaks_through_send_to_user() {
		use crate::records::lesson::{LessonPlan, PlanStep};
		let step = |id: &str, title: &str| PlanStep { id: id.into(), title: title.into(), jump: None, visited: false };
		let plan = LessonPlan { steps: vec![step("s1", "Split tilings by a cut"), step("s2", "Split at the middle")], done: 0, current: Some(0), links: vec![] };
		let messages = [
			json!({ "role": "assistant", "content": [
				{ "type": "toolCall", "id": "say", "name": "send_to_user", "arguments": { "message": "Picture a strip cut in two." } },
				{ "type": "toolCall", "id": "e1", "name": "explain", "arguments": { "nodeId": "s1" } },
			] }),
			json!({ "role": "assistant", "content": [
				{ "type": "text", "text": "Now cut it in the middle." },
				{ "type": "toolCall", "id": "q2", "name": "quiz", "arguments": { "nodeId": "s2" } },
			] }),
		];
		let labels = derive_sheet_labels(&messages, &plan, &HashSet::new());
		let first = labels.get(&0).map(SharedString::to_string).unwrap_or_default();
		let second = labels.get(&1).map(SharedString::to_string).unwrap_or_default();
		assert!(first.starts_with('1') && second.starts_with('2'), "labels out of order: {labels:?}");
	}

	#[test]
	fn problem_title_formats_numbers_and_named_labels() {
		assert_eq!(problem_title("3"), "Problem 3");
		assert_eq!(problem_title("2b"), "Problem 2b");
		assert_eq!(problem_title("Ex. 4"), "Ex. 4");
	}

	#[test]
	fn read_end_notes_resolves_real_obsidian_vault_paths_and_uri() {
		use gs_base::{clock, config::Paths, fsx::write_text_atomic, ids, time};
		use gs_json::stringify;
		use gs_services::vault::change_vault;

		let root = std::env::temp_dir().join(format!("gs-lesson-obsidian-{}", ids::uuid()));
		let vault = root.join("Vault");
		std::fs::create_dir_all(vault.join(".obsidian")).unwrap();
		std::fs::create_dir_all(vault.join("MATH 2400")).unwrap();
		let note_file = vault.join("MATH 2400/Fourier series.md");
		write_text_atomic(&note_file, "---\ngodspeed: t1\n---\n\nPeriodic decomposition.\n").unwrap();

		let paths = Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.join("res"));
		let app = gs_services::App::new(paths.clone(), None);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "MATH 2400" })).unwrap()["id"].as_str().unwrap().to_owned();
		let at = time::iso(clock::now_ms());
		let graph_dir = paths.spaces.join(&space_id).join("graph");
		std::fs::create_dir_all(&graph_dir).unwrap();
		let node = json!({ "id": "f_t1", "name": "Fourier series", "statement": "Fourier series", "createdAt": at, "aliases": [], "provenance": [] });
		let topics = json!({ "at": at, "topics": [{ "id": "t1", "name": "Fourier series", "members": ["f_t1"] }] });
		write_text_atomic(&graph_dir.join("nodes.jsonl"), &format!("{}\n", stringify(&node))).unwrap();
		write_text_atomic(&graph_dir.join("topics.jsonl"), &format!("{}\n", stringify(&topics))).unwrap();
		change_vault(&app, &json!({ "path": vault.to_string_lossy() })).unwrap();

		let chat_id = app.stores.chats.create_chat("Study", Some("study"), Some(&space_id), None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		app.stores.chats.set_vault_picked(&chat_id, true).unwrap();
		let details = json!({ "kind": "quiz", "dontKnow": false, "correct": true, "answers": [], "questionText": "Period?", "answeredAt": at });
		let messages = vec![
			json!({ "role": "assistant", "id": "m1", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "nodeId": "t1", "type": "check", "question": "Period?" } }], "timestamp": clock::now_ms() }),
			json!({ "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "details": details, "isError": false, "timestamp": clock::now_ms() }),
		];
		app.stores.chats.save_messages(&chat_id, &messages).unwrap();
		app.stores
			.vault_notes
			.update(|record| {
				record
					.as_obj_mut()
					.unwrap()
					.get_mut("notes")
					.unwrap()
					.as_obj_mut()
					.unwrap()
					.insert("t1", json!({ "spaceId": space_id, "path": "MATH 2400/Fourier series.md", "state": "active" }));
				Ok(())
			})
			.unwrap();

		let notes = read_end_notes(&app, &chat_id).expect("saved note from real obsidian sandbox");
		assert!(notes.obsidian, "vault with .obsidian/ must detect Obsidian");
		assert_eq!(notes.saved_line.as_deref(), Some("Saved to Obsidian"));
		assert_eq!(notes.pages.len(), 1);
		let path = notes.pages[0].path.as_deref().expect("resolved absolute path");
		assert!(std::path::Path::new(path).is_absolute(), "expected absolute path, got {path}");
		assert!(std::path::Path::new(path).is_file(), "expected real markdown file on disk at {path}");
		let uri = crate::os::open::obsidian_open_uri(path);
		assert!(uri.starts_with("obsidian://open?path="), "bad uri: {uri}");
		assert!(uri.contains("Fourier%20series.md"), "uri missing encoded file name: {uri}");

		let _ = std::fs::remove_dir_all(&root);
	}
}
