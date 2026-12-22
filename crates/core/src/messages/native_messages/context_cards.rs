//! The markers that tell the teacher where a session came from: the map picks, the study topics
//! and the space card. The model reads their text; the view reads `details`.

use gs_base::text::{self, composed};
use gs_json::{Json, json};

use crate::spaces::file_state::{FileKind, FileStatus};
use super::marker;
use gs_json::js_text::js_string;
use crate::messages::message_id::new_message_id;

/// The session's map context, a separate marker before the learner's first message: each
/// picked proposition once with its id, then the reasoning chains among them. `picks` are
/// `{id, name, statement}` as the learner saw them.
pub fn new_graph_context_message(picks: &[Json], chains: &[String]) -> Json {
	// The brackets mark it as injected context, because markers reach the model as user messages.
	let mut lines = vec![
		"[Session context] — picked from the learner's knowledge map when starting this session:".to_owned(),
		String::new(),
		"Propositions (id — name: statement; the problem tool's target field uses these ids):".to_owned(),
	];
	for p in picks {
		lines.push(format!("- [{}] {}: {}", js_string(p.get("id")), js_string(p.get("name")), js_string(p.get("statement"))));
	}
	if !chains.is_empty() {
		lines.push(String::new());
		lines.push("Reasoning chains among them (premises → conclusion):".to_owned());
		lines.extend(chains.iter().map(|c| format!("- {c}")));
	}
	let details = json!({ "propositions": picks.to_vec(), "chains": chains.to_vec() });
	Json::Obj(marker(new_message_id(), "graph-context", lines.join("\n"), true, details))
}

/// A study session's topics, or a homework session's deadline and problems, for the model only.
/// `custom_type` is "study-context" or "homework-context".
pub fn new_study_context_message(text: &str, custom_type: &str) -> Json {
	Json::Obj(marker(new_message_id(), custom_type, text, false, Json::Null))
}

/// What the card of a space nobody has named asks of the teacher.
const NAME_THE_SPACE: &str = "The learner just made this space and nobody has named it. In your next reply, after your words to the learner, call update_space once with only_if_unnamed true: \
	a name of two to four words for what they are working on, and a description only of what they told you (their level, their source, what they work toward). \
	In the same call send path, the subject's map: about 20 to 30 topics in the order to learn them, each with after naming the topics it builds on. \
	Do not mention the naming.";

/// What that card adds when the learner has other spaces, listed under it as `others`.
const SAY_WHERE_IT_FITS: &str = "If one of their other spaces covers what they are working on, add fits_space_id with that space's id to the same call. \
	The app then offers the learner to move this chat there, so do not mention it. Leave it out when none covers it. Their other spaces:";

/// The model-facing space card text. `card` is `{spaceId, name, description, files, topics?}`,
/// with `unnamed` while nobody has named the space, and then `others`, the learner's other spaces
/// as `{id, name, description}`. It counts the files; read_space lists them when asked
/// (`space_files_text`).
pub fn space_card_text(card: &Json) -> String {
	let mut lines = vec!["[Space context] — this lesson belongs to one of the learner's spaces:".to_owned(), String::new(), format!("Space: {}", js_string(card.get("name")))];
	if card["unnamed"].as_bool() == Some(true) {
		lines.push(NAME_THE_SPACE.to_owned());
		let others = card["others"].items();
		if !others.is_empty() {
			lines.push(SAY_WHERE_IT_FITS.to_owned());
			lines.extend(others.iter().map(|other| {
				let about = text::trim(other["description"].str_or_empty());
				let about = if about.is_empty() { String::new() } else { format!(": {about}") };
				format!("- {} (id {}){about}", js_string(other.get("name")), js_string(other.get("id")))
			}));
		}
	}
	let description = text::trim(card["description"].str_or_empty());
	if !description.is_empty() {
		lines.extend(["".to_owned(), "About the space (the learner's own words):".to_owned(), description.to_owned()]);
	}
	let readable = readable_files(card);
	if !readable.is_empty() {
		let study = readable.iter().filter(|f| FileKind::of(f) == Some(FileKind::Study)).count();
		lines.push(String::new());
		lines.push(format!(
			"Space files: {study} study material, {} space info. Open them only when a question or step needs their contents: search_space_files finds passages; read_space with name (or files: true) lists them with their ids and paths.",
			readable.len() - study
		));
	}
	let topics = card["topics"].as_arr().filter(|t| !t.is_empty());
	if let Some(topics) = topics {
		lines.push(String::new());
		lines.push("Topics in the space's knowledge graph (facts in each):".to_owned());
		lines.push(topics.iter().map(|t| format!("{} ({})", js_string(t.get("name")), js_string(t.get("facts")))).collect::<Vec<_>>().join(", "));
	}
	lines.join("\n")
}

/// The files the teacher can read: a file without a path (not readable) is left out.
fn readable_files(card: &Json) -> Vec<&Json> {
	card["files"].items().iter().filter(|f| !matches!(f.get("path"), Some(Json::Null))).collect()
}

/// Strips `linked_folder` from `path` when `path` sits directly inside it, treating `/` and `\`
/// separators equivalently so mixed Windows paths still become relative, while keeping paths
/// outside the linked folder untouched.
fn relative_to_folder<'a>(path: &'a str, linked_folder: Option<&str>) -> &'a str {
	let Some(folder) = linked_folder.map(|f| f.trim_end_matches(['/', '\\'])).filter(|f| !f.is_empty()) else {
		return path;
	};
	let (pb, fb) = (path.as_bytes(), folder.as_bytes());
	if pb.len() <= fb.len() {
		return path;
	}
	let same_byte = |a: u8, b: u8| a == b || (matches!(a, b'/' | b'\\') && matches!(b, b'/' | b'\\'));
	if pb[..fb.len()].iter().zip(fb.iter()).all(|(&a, &b)| same_byte(a, b)) && matches!(pb[fb.len()], b'/' | b'\\') {
		return path[fb.len()..].trim_start_matches(['/', '\\']);
	}
	path
}

/// Formats a space's file list for both the lesson and workspace `read_space` tools: optional
/// case-insensitive substring `name_filter`, every file's `id` printed on its line, and the
/// `linked_folder` printed once at the top with paths inside it shown relative to that folder.
pub fn format_space_files(files: &[Json], linked_folder: Option<&str>, name_filter: Option<&str>) -> String {
	let needle = name_filter.map(str::trim).filter(|s| !s.is_empty());
	if files.is_empty() && needle.is_none() {
		return String::new();
	}
	let needle_lower = needle.map(|name| composed(name).to_lowercase());
	let matched: Vec<&Json> = match &needle_lower {
		Some(q) => files.iter().filter(|f| composed(f["name"].str_or_empty()).to_lowercase().contains(q)).collect(),
		None => files.iter().collect(),
	};
	if matched.is_empty() {
		let label = needle.unwrap_or_default();
		return format!("No space files match \"{label}\" ({} files in space).", files.len());
	}
	let header = match needle {
		Some(label) => format!("Space files matching \"{label}\" ({} of {}; study material = turned into the space's knowledge graph; space info = a syllabus, a schedule, logistics):", matched.len(), files.len()),
		None => format!("Space files ({}; study material = turned into the space's knowledge graph; space info = a syllabus, a schedule, logistics):", matched.len()),
	};
	let folder = linked_folder.map(|f| f.trim_end_matches(['/', '\\'])).filter(|f| !f.is_empty());
	let mut lines = vec![header];
	if let Some(folder) = folder {
		lines.push(format!("Linked folder: {folder}"));
	}
	for f in matched {
		// Only a status other than "ready" is worth showing.
		let status = (FileStatus::of(f) != Some(FileStatus::Ready)).then_some(&f["status"]).filter(|v| v.truthy());
		let mut parts: Vec<String> = Vec::new();
		if f["size"].truthy() {
			parts.push(js_string(Some(&f["size"])));
		}
		if let Some(st) = status {
			parts.push(js_string(Some(st)));
		}
		if f["error"].truthy() {
			parts.push(format!("error: {}", js_string(Some(&f["error"]))));
		}
		if f["pdfId"].truthy() {
			parts.push(format!("pdfId: {}", js_string(Some(&f["pdfId"]))));
		}
		if f["madeFrom"].truthy() {
			parts.push(format!("madeFrom: {}", js_string(Some(&f["madeFrom"]))));
		}
		if f["lessonId"].truthy() {
			parts.push(format!("lessonId: {}", js_string(Some(&f["lessonId"]))));
		}
		let about = if parts.is_empty() { String::new() } else { format!(" ({})", parts.join(", ")) };
		let kind = if FileKind::of(f) == Some(FileKind::Study) { "study material" } else { "space info" };
		let id = f["id"].str_or_empty();
		let id_prefix = if id.is_empty() { String::new() } else { format!("{id} ") };
		let path_part = match f["path"].as_str().filter(|p| !p.is_empty()) {
			Some(path) => format!(" — {}", relative_to_folder(path, folder)),
			None => String::new(),
		};
		lines.push(format!("- {id_prefix}[{kind}] {}{about}{path_part}", js_string(f.get("name"))));
	}
	lines.join("\n")
}

/// The space's readable files, one line each with its id and path. Only `read_space` shows it
/// (with `files: true` or a `name` filter): the card just counts them, so lessons do not carry the
/// whole list.
pub fn space_files_text(card: &Json, name_filter: Option<&str>) -> String {
	let readable: Vec<Json> = readable_files(card).into_iter().cloned().collect();
	format_space_files(&readable, card["linkedFolder"].as_str(), name_filter)
}

pub fn new_space_context_message(card: &Json) -> Json {
	Json::Obj(marker(new_message_id(), "space-context", space_card_text(card), true, card.clone()))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_graph_card_lists_picks_then_chains() {
		let picks = [json!({ "id": "p1", "name": "Limits", "statement": "A limit is a value." })];
		let message = new_graph_context_message(&picks, &["a → b".to_owned()]);
		assert_eq!(
			message["content"].as_str().unwrap(),
			"[Session context] — picked from the learner's knowledge map when starting this session:\n\nPropositions (id — name: statement; the problem tool's target field uses these ids):\n- [p1] Limits: A limit is a value.\n\nReasoning chains among them (premises → conclusion):\n- a → b"
		);
		assert_eq!(message["details"], json!({ "propositions": picks.to_vec(), "chains": ["a → b"] }));
		assert_eq!(new_graph_context_message(&[], &[])["details"]["chains"], json!([]));
	}

	#[test]
	fn the_file_list_finds_a_name_with_separate_accents() {
		let files = [json!({ "id": "f_1", "name": "Re\u{301}sume\u{301}.pdf", "status": "ready" }), json!({ "id": "f_2", "name": "Notes.pdf", "status": "ready" })];
		let listed = format_space_files(&files, None, Some("r\u{e9}sum\u{e9}"));
		assert!(listed.contains("f_1") && !listed.contains("f_2"), "{listed}");
	}

	#[test]
	fn the_space_card_counts_readable_files_and_lists_topics() {
		let card = json!({
			"spaceId": "c1",
			"name": "Algebra 1",
			"description": "  my words \n",
			"linkedFolder": "/a",
			"files": [
				{ "id": "f_notes", "name": "notes.pdf", "kind": "study", "path": "/a/notes.pdf", "size": "98 pages", "status": "ready" },
				{ "id": "f_syl", "name": "syl.pdf", "kind": "info", "path": "/a/sub/syl.pdf", "status": "reading" },
				{ "id": "f_gone", "name": "gone.pdf", "kind": "info", "path": null },
			],
			"topics": [{ "name": "Sums", "facts": 4 }, { "name": "Logs", "facts": 2 }],
		});
		assert_eq!(
			space_card_text(&card),
			"[Space context] — this lesson belongs to one of the learner's spaces:\n\nSpace: Algebra 1\n\nAbout the space (the learner's own words):\nmy words\n\nSpace files: 1 study material, 1 space info. Open them only when a question or step needs their contents: search_space_files finds passages; read_space with name (or files: true) lists them with their ids and paths.\n\nTopics in the space's knowledge graph (facts in each):\nSums (4), Logs (2)"
		);
		assert_eq!(
			space_files_text(&card, None),
			"Space files (2; study material = turned into the space's knowledge graph; space info = a syllabus, a schedule, logistics):\nLinked folder: /a\n- f_notes [study material] notes.pdf (98 pages) — notes.pdf\n- f_syl [space info] syl.pdf (reading) — sub/syl.pdf"
		);
		assert_eq!(
			space_files_text(&card, Some("SYL")),
			"Space files matching \"SYL\" (1 of 2; study material = turned into the space's knowledge graph; space info = a syllabus, a schedule, logistics):\nLinked folder: /a\n- f_syl [space info] syl.pdf (reading) — sub/syl.pdf"
		);
		assert_eq!(space_files_text(&card, Some("hw9")), "No space files match \"hw9\" (2 files in space).");
		let bare = json!({ "name": "X", "description": "", "files": [], "topics": [] });
		assert_eq!(space_card_text(&bare), "[Space context] — this lesson belongs to one of the learner's spaces:\n\nSpace: X");
		let unnamed = space_card_text(&json!({ "spaceId": "c", "name": "New space", "unnamed": true, "description": "", "files": [] }));
		assert!(unnamed.ends_with(&format!("Space: New space\n{NAME_THE_SPACE}")), "{unnamed}");
		let others = json!([{ "id": "spc_21", "name": "CSE 21", "description": "Discrete math" }, { "id": "spc_es", "name": "Spanish", "description": "" }]);
		let with_others = space_card_text(&json!({ "spaceId": "c", "name": "New space", "unnamed": true, "others": others.clone(), "description": "", "files": [] }));
		assert!(with_others.ends_with(&format!("{NAME_THE_SPACE}\n{SAY_WHERE_IT_FITS}\n- CSE 21 (id spc_21): Discrete math\n- Spanish (id spc_es)")), "{with_others}");
		let named = space_card_text(&json!({ "spaceId": "c", "name": "X", "others": others, "description": "", "files": [] }));
		assert!(!named.contains("fits_space_id"), "a named space's card asked where it fits");
		assert_eq!(space_files_text(&bare, None), "");
		assert_eq!(new_space_context_message(&bare)["details"], bare);
		assert_eq!(new_study_context_message("t", "homework-context")["display"], json!(false));
	}

	#[test]
	fn relative_to_folder_only_strips_complete_folder_prefixes() {
		assert_eq!(relative_to_folder("/a/notes.pdf", Some("/a")), "notes.pdf");
		assert_eq!(relative_to_folder("/a/notes.pdf", Some("/a/")), "notes.pdf");
		assert_eq!(relative_to_folder("/a-other/notes.pdf", Some("/a")), "/a-other/notes.pdf");
		assert_eq!(relative_to_folder("C:\\Course\\HW7.pdf", Some("C:\\Course")), "HW7.pdf");
		assert_eq!(relative_to_folder("C:\\Course\\HW7.pdf", Some("C:/Course")), "HW7.pdf");
		assert_eq!(relative_to_folder("C:/Course/sub/HW7.pdf", Some("C:\\Course\\")), "sub/HW7.pdf");
		assert_eq!(relative_to_folder("/Users/café/HW7.pdf", Some("/Users/café")), "HW7.pdf");
	}
}
