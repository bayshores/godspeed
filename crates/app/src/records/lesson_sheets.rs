//! Homework problem projection, teacher-drawn `visual` figures, printed PDF page pieces, and
//! end-of-lesson vault notes read from `gs_services`. Kept separate from `records/lesson.rs` so
//! each module keeps one clear job.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_base::tasks;
use gs_core::contracts::chat::extracts_facts;
use gs_core::messages::native_messages::{active_problem_of, shown_text_of};
use gs_core::messages::role::{Role, is_custom};
use gs_core::session::plan::LessonPlanState;
use gs_core::session::question_core::posed_statement;
use gs_core::study::topic_end::shown_openers;
use gs_json::Json;
use gs_services::app::reading_pages::PieceQuery;
use gs_services::spaces::citations::{cited_page, pdf_changed};
use gs_services::turns::lesson_problems::{problems_view, stays_with_deadline};
use gs_services::turns::test_watch::{TestShown, test_shown};
use gs_services::vault::lesson_vault_notes;
use image::{ImageFormat, Rgb, RgbImage};

use super::JsonExt as _;
use super::files_ops::notes_folder;
use crate::derive::lesson_dock::PageBox;
use crate::derive::lesson_layout::{SheetLabel, SheetPart, step_sheets};
use crate::derive::test_runs::TestWords;
use crate::records::lesson::{LessonPlan, tree_steps};

/// The piece of a PDF that an open problem is printed on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProblemPiece {
	pub(crate) file_id: SharedString,
	/// The version of the file it was cut from; an older piece has none.
	pub(crate) content_fp: Option<SharedString>,
	/// The stretch of each page it is on, in order, at least one.
	pub(crate) parts: Vec<PageBox>,
	/// Where it starts on its first page, when that page is shown whole.
	pub(crate) mark: Option<PageBox>,
	/// The PNG of its parts under each other, once loaded (or supplied by a fixture).
	pub(crate) bytes: Option<Arc<[u8]>>,
	pub(crate) caption: SharedString,
}

impl ProblemPiece {
	/// Its places on the file's pages: each part, with the mark in place of a page shown whole.
	pub(crate) fn places(&self) -> Vec<PageBox> {
		self.mark.iter().chain(self.parts.iter().skip(usize::from(self.mark.is_some()))).cloned().collect()
	}

	/// The mark as fractions of the picture, where the first page has the other parts under it.
	pub(crate) fn mark_on_picture(&self) -> Option<PageBox> {
		let mark = self.mark.as_ref()?;
		let height = |part: &PageBox| part.h / part.aspect;
		let share = height(self.parts.first()?) / self.parts.iter().map(height).sum::<f32>();
		Some(PageBox { y: mark.y * share, h: mark.h * share, ..mark.clone() })
	}
}

/// Optional choices attached to an open problem (drawn under the problem on the same plate).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProblemChoices {
	pub(crate) labels: Vec<SharedString>,
	pub(crate) multi_select: bool,
}

/// A problem as the teacher posed it, kept at its place in the lesson text.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PosedProblem {
	pub(crate) tool_call_id: SharedString,
	/// Markdown and math statement.
	pub(crate) statement: SharedString,
	/// Printed PDF crop, when the problem comes from an assignment PDF.
	pub(crate) piece: Option<ProblemPiece>,
	pub(crate) choices: Option<ProblemChoices>,
	/// The teacher's figure, shown under the statement.
	pub(crate) figure: Option<VisualFigure>,
	/// The learner is done with it. An open problem shows beside the chat instead, and a discarded
	/// one leaves only its line.
	pub(crate) closed: bool,
}

/// An open homework or practice problem pinned over the lesson text.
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
	/// In a folder chat, a coding problem's file and test with its latest run.
	pub(crate) test: Option<TestWords>,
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

/// End-of-lesson vault notes and status line (`"Saving to Obsidian"` / `"Saved to ..."` /
/// `"Couldn't save to ..."`).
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
	pub(crate) problem_list: Vec<ProblemListItem>,
	pub(crate) end_notes: Option<EndNotesData>,
	/// The lesson works on a deadline of its space, so it can't move (`stays_with_deadline`).
	pub(crate) stays_with_deadline: bool,
	/// The chat gives its space's graph facts, which move with it (`extracts_facts`).
	pub(crate) gives_facts: bool,
	/// The next-topic openers without an answer, also one that waits behind a newer question.
	pub(crate) waiting_openers: Vec<SharedString>,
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

/// Reads open problem, homework problem list, and end-of-lesson vault notes from an already loaded
/// chat record `raw`.
pub(crate) fn read_lesson_extras_from(app: &Arc<gs_services::App>, chat_id: &str, raw: &Json) -> LessonExtras {
	let open_problem = extract_open_problem(raw, test_shown(app, raw, chat_id));
	let problem_list = problems_view(app, raw).map(|v| parse_problem_list(&v)).unwrap_or_default();
	let end_notes = read_end_notes(app, chat_id);
	let waiting_openers = shown_openers(raw["messages"].items())
		.iter()
		.filter(|(_, opener)| opener.get("answer").is_none())
		.map(|(id, _)| SharedString::from(id.clone()))
		.collect();
	LessonExtras { open_problem, problem_list, end_notes, stays_with_deadline: stays_with_deadline(app, raw), gives_facts: extracts_facts(raw), waiting_openers }
}

/// Extracts the active open problem (statement, active part, printed PDF piece, choices, and
/// whether the learner already sent a message after it opened) from raw chat JSON, with its
/// `test` as the services show it.
pub(crate) fn extract_open_problem(raw: &Json, test: Option<TestShown>) -> Option<OpenProblem> {
	let messages = raw["messages"].items();
	let active = active_problem_of(messages)?;
	let call_id = active.tool_call_id.as_str();
	let args = &active.input;
	let number = args["number"].trimmed_shared();
	let details = messages.iter().find(|m| Role::ToolResult.is(m) && m["toolCallId"].as_str() == Some(call_id) && !m["isError"].truthy()).map_or(&Json::Null, |res| &res["details"]);
	let PosedProblem { tool_call_id, statement, piece, choices, figure, .. } = posed_problem(call_id, args, details, false);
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
	Some(OpenProblem { tool_call_id, number, statement, part, piece, choices, figure, test: test.as_ref().map(TestWords::of) })
}

/// A posed problem's words, page, figure and choices, from its call's `args` and the `details` of
/// the result.
pub(super) fn posed_problem(call_id: &str, args: &Json, details: &Json, closed: bool) -> PosedProblem {
	PosedProblem {
		tool_call_id: SharedString::from(call_id.to_owned()),
		statement: SharedString::from(posed_statement(args, details).trim().to_owned()),
		piece: parse_problem_piece(&details["piece"]),
		choices: parse_problem_choices(args),
		figure: details["figure"].non_empty().map(|svg| drawn_figure(call_id, svg)),
		closed,
	}
}

fn parse_problem_piece(piece: &Json) -> Option<ProblemPiece> {
	let file_id = piece["fileId"].opt_shared()?;
	let parts = piece["parts"].items().iter().map(parse_piece_part).collect::<Option<Vec<_>>>()?;
	let (first, last) = (parts.first()?, parts.last()?);
	let caption = if first.page == last.page { format!("Page {}", first.page) } else { format!("Pages {} to {}", first.page, last.page) };
	// The mark is in fractions of the whole page, so it fits a picture of the whole page only.
	let whole = [first.x, first.y, first.w, first.h] == [0.0, 0.0, 1.0, 1.0];
	let mark = if whole { parse_piece_mark(&piece["mark"], first) } else { None };
	Some(ProblemPiece { file_id, content_fp: piece["contentFp"].opt_shared(), mark, parts, bytes: None, caption: SharedString::from(caption) })
}

fn parse_piece_part(part: &Json) -> Option<PageBox> {
	let page = part["page"].as_f64().filter(|n| *n >= 1.0)? as usize;
	let sides: Vec<f32> = part["crop"].items().iter().filter_map(|side| side.as_f64()).map(|side| side as f32).collect();
	let &[left, top, right, bottom] = sides.as_slice() else { return None };
	let aspect = part["aspect"].as_f64().filter(|a| *a > 0.05).unwrap_or(1.6) as f32;
	Some(PageBox { page, aspect, x: left, y: top, w: (right - left).max(0.0), h: (bottom - top).max(0.0) })
}

fn parse_piece_mark(mark: &Json, first: &PageBox) -> Option<PageBox> {
	let side = |name: &str| mark[name].as_f64().map(|side| side as f32);
	Some(PageBox { x: side("x")?, y: side("y")?, w: side("width")?, h: side("height")?, ..first.clone() })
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
	figure_of(msg["toolCallId"].str_or_empty(), &msg["details"])
}

/// Extracts a `VisualFigure` from an older lesson, where a background job drew the figure: the
/// `visual` tool result says only that the job was sent, and a later message brings the drawing.
pub(crate) fn extract_visual_steer(msg: &Json) -> Option<VisualFigure> {
	let details = &msg["details"];
	if !is_custom(msg, "subagent-steer") || details["kind"].as_str() != Some("visual") {
		return None;
	}
	figure_of(details["toolCallId"].str_or_empty(), &details["result"])
}

/// The figure `result` holds for the call `call_id`: drawn, or with why it could not be drawn.
fn figure_of(call_id: &str, result: &Json) -> Option<VisualFigure> {
	let svg = result["svg"].as_str()?;
	if svg.is_empty() {
		let notes = result["notes"].as_str().unwrap_or("The figure could not be drawn.");
		return Some(VisualFigure { tool_call_id: SharedString::from(call_id.to_owned()), svg: SharedString::default(), failed: Some(SharedString::from(notes.to_owned())) });
	}
	Some(drawn_figure(call_id, svg))
}

fn drawn_figure(call_id: &str, svg: &str) -> VisualFigure {
	VisualFigure { tool_call_id: SharedString::from(call_id.to_owned()), svg: SharedString::from(svg.to_owned()), failed: None }
}

/// Fetches the picture of each part of `piece` from `gs_services::spaces::citations::cited_page`
/// and joins them into one PNG. A piece of a file that changed since has no picture: its place may
/// hold another problem now.
pub(crate) async fn fetch_problem_piece_png(app: &Arc<gs_services::App>, piece: &ProblemPiece) -> Result<Arc<[u8]>, String> {
	if let Some(cut_from) = &piece.content_fp
		&& pdf_changed(app, &piece.file_id, cut_from).await
	{
		return Err("its PDF changed since the problem was posted".to_owned());
	}
	// Each picture is as wide as asked, whatever it shows, so all parts share their outer sides:
	// their letters are then one size. Only a very long page's picture can be narrower.
	let left = piece.parts.iter().map(|part| part.x).fold(1.0, f32::min);
	let right = piece.parts.iter().map(|part| part.x + part.w).fold(0.0, f32::max).min(1.0);
	let mut pictures = Vec::with_capacity(piece.parts.len());
	for part in &piece.parts {
		let crop = format!("{left},{},{right},{}", part.y, (part.y + part.h).min(1.0));
		let page = part.page.to_string();
		let query = PieceQuery { crop: Some(&crop), w: Some("960"), ink: None };
		pictures.push(cited_page(app, &piece.file_id, &page, query).await.map_err(|err| format!("{err:?}"))?);
	}
	if let [only] = pictures.as_slice() {
		return Ok(Arc::from(only.as_slice()));
	}
	tasks::spawn_blocking("join problem pages", move || under_each_other(&pictures)).await.map_err(|err| format!("joining the problem's pages stopped: {err}"))?
}

/// The pictures as one PNG on white paper, each right under the one before it.
fn under_each_other(pictures: &[Arc<Vec<u8>>]) -> Result<Arc<[u8]>, String> {
	let mut pages = Vec::with_capacity(pictures.len());
	for png in pictures {
		pages.push(image::load_from_memory(png).map_err(|err| format!("a page of the problem could not be read: {err}"))?.to_rgb8());
	}
	let width = pages.iter().map(|page| page.width()).max().unwrap_or(1);
	let mut sheet = RgbImage::from_pixel(width, pages.iter().map(|page| page.height()).sum(), Rgb([255; 3]));
	let mut top = 0;
	for page in &pages {
		image::imageops::replace(&mut sheet, page, 0, top);
		top += i64::from(page.height());
	}
	let mut png = Vec::new();
	sheet.write_to(&mut Cursor::new(&mut png), ImageFormat::Png).map_err(|err| format!("the problem's pages could not be joined: {err}"))?;
	Ok(Arc::from(png))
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
	let notes = notes_folder(app, "lesson-sheets");
	let data = parse_end_notes(&raw, notes.obsidian, notes.root.as_deref());
	(!data.pages.is_empty()).then_some(data)
}

/// Parses `{ pages, refused }` from `lesson_vault_notes` into `EndNotesData`, joining relative note paths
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
	let saved_line = saved_status_line(&pages, raw["refused"].truthy(), obsidian).map(SharedString::from);
	EndNotesData { pages, saved_line, obsidian }
}

/// The status line in the saved-notes strip header. `refused`: a note could not be written.
pub(crate) fn saved_status_line(pages: &[VaultNoteCard], refused: bool, obsidian: bool) -> Option<String> {
	if pages.is_empty() {
		return None;
	}
	let verb = if refused && pages.iter().any(|p| !p.saving) {
		"Couldn't save every note"
	} else if refused {
		"Couldn't save"
	} else if pages.iter().any(|p| p.saving) {
		"Saving"
	} else {
		"Saved"
	};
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

/// A step's name among the steps of every plan of the chat: two plans can use the same id.
pub(super) fn step_key(plan: usize, id: &str) -> String {
	format!("{plan} {id}")
}

/// The label of each step of every plan of the chat, by its `step_key`. `newest` is the last plan.
pub(super) fn step_labels(messages: &[Json], newest: &LessonPlan, plan_state: &LessonPlanState) -> HashMap<String, SheetLabel> {
	let earlier = plan_state.earlier_trees(messages);
	let mut plans: Vec<Vec<(&str, SharedString)>> = Vec::new();
	for tree in &earlier {
		let steps = tree.as_ref().map(tree_steps).unwrap_or_default();
		plans.push(steps.into_iter().map(|(id, title)| (id, SharedString::from(title.to_owned()))).collect());
	}
	plans.push(newest.steps.iter().map(|step| (step.id.as_ref(), step.title.clone())).collect());
	let mut labels = HashMap::new();
	for (plan, steps) in plans.into_iter().enumerate() {
		labels.extend(steps.into_iter().zip(1..).map(|((id, title), number)| (step_key(plan, id), SheetLabel::step(number, title))));
	}
	labels
}

/// Maps each teacher passage index to its step/problem sheet label when the lesson spans >1 sheet.
/// `labels` holds each step's label by the plan it was taught under, whatever plan came later.
pub(crate) fn derive_sheet_labels(messages: &[Json], labels: &HashMap<String, SheetLabel>, plan_state: &LessonPlanState, failed: &HashSet<String>) -> HashMap<usize, SheetLabel> {
	let mut sheet_msgs: Vec<Vec<SheetPart>> = Vec::new();
	let mut passage_index_at: Vec<Option<usize>> = Vec::new();
	let mut next_passage: usize = 0;
	for (message_index, msg) in messages.iter().enumerate() {
		if let Some(Role::Assistant) = Role::of(msg) {
			let mut parts = Vec::new();
			// Counted as the column counts its passages, `send_to_user` ones included, so a label
			// lands on the passage it belongs to.
			let passages = shown_text_of(&msg["content"], Some(failed)).len();
			let first_passage = (passages > 0).then_some(next_passage);
			next_passage += passages;
			for block in msg["content"].items() {
				match block["type"].as_str() {
					Some("text") if !block["text"].str_or_empty().trim().is_empty() => parts.push(SheetPart::text()),
					Some("toolCall") => {
						let id = block["id"].str_or_empty();
						let mut part = SheetPart::from_tool_call(block, failed.contains(id));
						part.node_id = part.node_id.map(|node| SharedString::from(step_key(plan_state.plan_at(message_index), &node)));
						parts.push(part);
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
	let sheets = step_sheets(&sheet_msgs, labels);
	if sheets.len() <= 1 {
		return HashMap::new();
	}
	let mut headed = HashMap::new();
	for sheet in sheets {
		let Some(label) = sheet.label else { continue };
		if let Some(first_passage) = sheet.rows.iter().find_map(|row| passage_index_at.get(row.message_index).copied().flatten()) {
			headed.entry(first_passage).or_insert(label);
		}
	}
	headed
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::records::lesson::{LessonRecord, project_chat};
	use crate::records::lesson_items::RecordItem;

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
		let open = extract_open_problem(&chat, None).expect("open problem");
		assert_eq!(open.number.as_deref(), Some("3"));
		assert_eq!(open.part.as_deref(), Some("b"));
		assert_eq!(open.choices.as_ref().map(|c| c.labels.len()), Some(2));
		let piece = open.piece.expect("piece");
		assert_eq!(piece.file_id.as_ref(), "f_hw1");
		assert_eq!((piece.parts.len(), piece.parts[0].page, piece.caption.as_ref()), (1, 2, "Page 2"));
		assert_eq!(open.figure.map(|f| f.svg.to_string()).as_deref(), Some("<svg width=\"10\" height=\"10\"></svg>"));
	}

	#[test]
	fn a_problem_on_two_pages_keeps_both() {
		let piece = parse_problem_piece(&json!({ "fileId": "f_hw1", "parts": [
			{ "page": 1, "crop": [0.1, 0.75, 0.9, 1], "aspect": 0.8 },
			{ "page": 2, "crop": [0.1, 0, 0.9, 0.25], "aspect": 0.8 },
		] }))
		.expect("piece");
		assert_eq!(piece.places().iter().map(|part| (part.page, part.y, part.h)).collect::<Vec<_>>(), [(1, 0.75, 0.25), (2, 0.0, 0.25)]);
		assert_eq!((piece.caption.as_ref(), piece.mark), ("Pages 1 to 2", None));
	}

	#[test]
	fn a_page_shown_whole_keeps_its_mark() {
		let part = |page: u32, crop: Json| json!({ "page": page, "crop": crop, "aspect": 0.8 });
		let mark = json!({ "page": 3, "x": 0.1, "y": 0.5, "width": 0.3, "height": 0.02 });
		let read = |parts: Json| parse_problem_piece(&json!({ "fileId": "f_hw1", "parts": parts, "mark": mark })).expect("piece");

		let whole = read(json!([part(3, json!([0, 0, 1, 1]))]));
		assert_eq!(whole.places(), [PageBox { page: 3, aspect: 0.8, x: 0.1, y: 0.5, w: 0.3, h: 0.02 }], "the mark's place, not the whole page");
		assert_eq!(whole.mark_on_picture(), whole.mark);

		let runs_on = read(json!([part(3, json!([0, 0, 1, 1])), part(4, json!([0, 0, 1, 1]))]));
		assert_eq!(runs_on.places().iter().map(|place| (place.page, place.y)).collect::<Vec<_>>(), [(3, 0.5), (4, 0.0)]);
		let drawn = runs_on.mark_on_picture().expect("mark");
		assert_eq!((drawn.x, drawn.y, drawn.w, drawn.h), (0.1, 0.25, 0.3, 0.01), "the first page is the upper half of the picture");

		assert_eq!(read(json!([part(3, json!([0.1, 0.2, 0.9, 0.6]))])).mark, None, "a cut shows its problem alone");
	}

	#[test]
	fn the_pages_of_a_problem_are_joined_under_each_other_on_white() {
		let png = |width: u32, height: u32| {
			let mut bytes = Vec::new();
			RgbImage::from_pixel(width, height, Rgb([20; 3])).write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png).unwrap();
			Arc::new(bytes)
		};
		let joined = image::load_from_memory(&under_each_other(&[png(6, 4), png(5, 3)]).unwrap()).unwrap().to_rgb8();
		assert_eq!(joined.dimensions(), (6, 7));
		assert_eq!((joined.get_pixel(4, 6).0, joined.get_pixel(5, 6).0), ([20; 3], [255; 3]));
		assert!(under_each_other(&[png(6, 4), Arc::new(vec![1, 2, 3])]).is_err(), "a page that can't be read is no picture");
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
		let refused = parse_end_notes(&json!({ "pages": raw["pages"], "refused": true }), true, None);
		assert_eq!(refused.saved_line.as_deref(), Some("Couldn't save every note to Obsidian"), "a failed save is not still under way");
		let none_saved = parse_end_notes(&json!({ "pages": [raw["pages"][1].clone()], "refused": true }), true, None);
		assert_eq!(none_saved.saved_line.as_deref(), Some("Couldn't save to Obsidian"));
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
		let plan_state = LessonPlanState::derive_parts(&messages, None);
		let labels = derive_sheet_labels(&messages, &step_labels(&messages, &plan, &plan_state), &plan_state, &HashSet::new());
		let wanted = [(0, SheetLabel::step(1, "Split tilings by a cut".into())), (1, SheetLabel::step(2, "Split at the middle".into()))];
		assert_eq!(labels, HashMap::from(wanted));
	}

	/// A plan written under the call `id`, its steps as `(id, title)`.
	fn plan_written(id: &str, steps: &[(&str, &str)]) -> [Json; 2] {
		let nodes: Vec<Json> = steps.iter().map(|(id, title)| json!({ "id": *id, "title": *title })).collect();
		[
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": id, "name": "plan_init", "arguments": {} }] }),
			json!({ "role": "toolResult", "toolCallId": id, "toolName": "plan_init", "isError": false, "content": [], "details": { "ok": true, "tree": { "nodes": nodes, "edges": [] } } }),
		]
	}

	/// A passage that ends with a question on `node`.
	fn taught(node: &str) -> Json {
		json!({ "role": "assistant", "content": [
			{ "type": "text", "text": "Words on the step." },
			{ "type": "toolCall", "id": "q", "name": "quiz", "arguments": { "nodeId": node } },
		] })
	}

	/// A chat whose newest plan is the last of `messages`.
	fn projected(messages: &[Json]) -> LessonRecord {
		let tree = messages.iter().rev().find_map(|m| m["details"].get("tree")).cloned().unwrap();
		project_chat(&json!({ "id": "c1", "kind": "chat", "tree": tree, "messages": messages }))
	}

	/// Each headed passage's index, number and title.
	fn headings(messages: &[Json]) -> Vec<(usize, String, String)> {
		let mut shown: Vec<_> = projected(messages).sheet_labels.into_iter().map(|(at, label)| (at, label.number.to_string(), label.title.unwrap_or_default().to_string())).collect();
		shown.sort();
		shown
	}

	fn heading(at: usize, number: &str, title: &str) -> (usize, String, String) {
		(at, number.to_owned(), title.to_owned())
	}

	#[test]
	fn a_passage_keeps_the_heading_of_the_plan_it_was_taught_under() {
		let mut messages = Vec::new();
		messages.extend(plan_written("p1", &[("n1", "Binary search"), ("n2", "Merge sort")]));
		messages.extend([taught("n1"), taught("n2"), json!({ "role": "custom", "customType": "plan-ended" })]);
		messages.extend(plan_written("p2", &[("n2", "Hash tables")]));
		messages.push(taught("n2"));
		// The two passages in the middle carry the same step id, one from each plan.
		assert_eq!(headings(&messages), [heading(0, "1", "Binary search"), heading(1, "2", "Merge sort"), heading(2, "1", "Hash tables")]);
	}

	#[test]
	fn an_up_next_card_keeps_the_title_of_the_plan_it_came_under() {
		let up_next = |newest: &[(&str, &str)]| {
			let quiz = json!({ "type": "predict", "nodeId": "n2", "question": "Which is faster?", "options": [{ "label": "One", "value": "a" }, { "label": "Two", "value": "b" }], "correctAnswer": "b" });
			let mut messages = Vec::new();
			messages.extend(plan_written("p1", &[("n1", "Binary search"), ("n2", "Merge sort")]));
			messages.extend([
				json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "t1", "name": "topic_done", "arguments": { "nodeId": "n1", "opener": { "quiz": quiz } } }] }),
				json!({ "role": "toolResult", "toolCallId": "t1", "toolName": "topic_done", "isError": false, "content": [], "details": { "part": "topic_done", "v": 1, "stop": { "kind": "topic", "nodeId": "n1" } } }),
				json!({ "role": "custom", "customType": "plan-ended" }),
			]);
			messages.extend(plan_written("p2", newest));
			projected(&messages).items.into_iter().find_map(|item| if let RecordItem::UpNext(title) = item { Some(title) } else { None })
		};
		assert_eq!(up_next(&[("n2", "Hash tables")]).as_deref(), Some("Merge sort"), "the newest plan has another step of that id");
		assert_eq!(up_next(&[("m1", "Hash tables")]).as_deref(), Some("Merge sort"), "the newest plan has no step of that id");
	}

	#[test]
	fn a_plan_rewritten_while_it_runs_heads_all_its_passages_anew() {
		let mut messages = Vec::new();
		messages.extend(plan_written("p1", &[("n1", "Binary search"), ("n2", "Merge sort")]));
		messages.extend([taught("n1"), taught("n2")]);
		messages.extend(plan_written("p2", &[("n0", "Arrays"), ("n1", "Halving a range"), ("n2", "Merge sort")]));
		assert_eq!(headings(&messages), [heading(0, "2", "Halving a range"), heading(1, "3", "Merge sort")]);
	}

	#[test]
	fn a_finished_plan_that_goes_on_keeps_its_headings() {
		let mut messages = Vec::new();
		messages.extend(plan_written("p1", &[("n1", "Binary search")]));
		messages.push(taught("n1"));
		messages.extend([
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "t1", "name": "topic_done", "arguments": { "nodeId": "n1" } }] }),
			json!({ "role": "toolResult", "toolCallId": "t1", "toolName": "topic_done", "isError": false, "details": { "part": "topic_done", "v": 1, "stop": { "kind": "topic", "nodeId": "n1" } } }),
		]);
		messages.extend(plan_written("p2", &[("n1", "Binary search"), ("n2", "Merge sort")]));
		messages.push(taught("n2"));
		assert_eq!(headings(&messages), [heading(0, "1", "Binary search"), heading(1, "2", "Merge sort")]);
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

		let wait = |failure: Json| {
			app.stores
				.vault_notes
				.update(|record| {
					let note = record.get_mut("notes").and_then(|notes| notes.get_mut("t1")).unwrap();
					note.try_set("pending", json!({ "text": "More." }))?;
					note.try_set("failure", failure)
				})
				.unwrap();
			read_end_notes(&app, &chat_id).unwrap().saved_line
		};
		assert_eq!(wait(json!("The disk is full, so the note was not written.")).as_deref(), Some("Couldn't save to Obsidian"));
		assert_eq!(wait(Json::Null).as_deref(), Some("Saving to Obsidian"), "a note that waits without a reason is still on its way");
		std::fs::remove_dir_all(&vault).unwrap();
		assert_eq!(wait(Json::Null).as_deref(), Some("Couldn't save to notes folder"), "the folder is gone");

		let _ = std::fs::remove_dir_all(&root);
	}
}
