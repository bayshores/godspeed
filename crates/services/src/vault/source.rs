//! The "Check yourself" line of a note: the space file and page a passage id names. A file
//! inside the vault is embedded; a file outside it, or one whose path an embed cannot hold, is a
//! link that opens in its own app.

use std::path::Path;

use gs_core::vault::note_file::Source;
use gs_json::Json;
use gs_search::chunks::range_span;

use crate::App;
use crate::spaces::citations::passage_range;
use crate::spaces::space_card::space_file_path;

/// The percent-encoded `file://` address of an absolute path.
fn file_address(path: &str) -> String {
	let mut out = String::from("file://");
	if !path.starts_with('/') {
		out.push('/');
	}
	for byte in path.replace('\\', "/").bytes() {
		match byte {
			b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => out.push(char::from(byte)),
			other => out.push_str(&format!("%{other:02X}")),
		}
	}
	out
}

/// The line for a file at `on_disk`: an embed, a link, or its title alone when it is not on this
/// computer.
fn source_line(vault: &Path, on_disk: Option<&str>, title: &str, page: Option<i64>) -> String {
	let Some(path) = on_disk else { return title.to_owned() };
	let page = page.map_or_else(String::new, |p| format!("#page={p}"));
	// Obsidian ends an embed's path at any of these characters, and has no way to escape them.
	let inside = Path::new(path).strip_prefix(vault).ok().map(|rel| rel.to_string_lossy().replace('\\', "/")).filter(|rel| !rel.contains(['#', '^', '|', '[', ']']));
	match inside {
		Some(rel) => format!("![[{rel}{page}]]"),
		None => {
			let label = title.replace('\\', r"\\").replace('[', r"\[").replace(']', r"\]");
			format!("[Open {label}]({}{page})", file_address(path))
		}
	}
}

/// The source for passage id `<file id>:<n>` of the space `record`; Err when the space holds no
/// such passage.
pub(crate) fn source_for(app: &App, record: &Json, vault: &Path, passage_id: &str) -> Result<Source, String> {
	let no_passage = || format!("There is no passage {passage_id} in this space.");
	let (file_id, n) = passage_id.split_once(':').ok_or_else(no_passage)?;
	let file = record["files"].items().iter().find(|f| f["id"].as_str() == Some(file_id)).ok_or_else(no_passage)?;
	let range = passage_range(app, file_id, n).ok_or_else(no_passage)?;
	let name = file["name"].str_or_empty();
	let is_pdf = name.to_lowercase().ends_with(".pdf");
	let page = range_span(&range).filter(|_| is_pdf).map(|(p, _)| p as i64);
	let title = page.map_or_else(|| name.to_owned(), |p| format!("{name}, page {p}"));
	let line = source_line(vault, space_file_path(app, record, file).as_deref(), &title, page);
	Ok(Source { title, line })
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn an_address_encodes_spaces_and_keeps_slashes() {
		assert_eq!(file_address("/Users/me/Day6 Stars.pdf"), "file:///Users/me/Day6%20Stars.pdf");
		assert_eq!(file_address(r"C:\Users\me\a b.pdf"), "file:///C:/Users/me/a%20b.pdf");
	}

	#[test]
	fn a_file_whose_path_would_break_an_embed_is_a_link() {
		let line = |path: &str, title: &str| source_line(Path::new("/Notes"), Some(path), title, Some(2));
		assert_eq!(line("/Notes/CSE 21/Day6 Stars.pdf", "Day6 Stars.pdf, page 2"), "![[CSE 21/Day6 Stars.pdf#page=2]]");
		assert_eq!(line("/Notes/Homework #3.pdf", "Homework #3.pdf, page 2"), "[Open Homework #3.pdf, page 2](file:///Notes/Homework%20%233.pdf#page=2)");
		assert_eq!(line("/Notes/CSE 21 [Fall]/Day6.pdf", "Day6.pdf, page 2"), "[Open Day6.pdf, page 2](file:///Notes/CSE%2021%20%5BFall%5D/Day6.pdf#page=2)");
		assert_eq!(line("/Elsewhere/Day6 [old].pdf", "Day6 [old].pdf, page 2"), r"[Open Day6 \[old\].pdf, page 2](file:///Elsewhere/Day6%20%5Bold%5D.pdf#page=2)");
		assert_eq!(source_line(Path::new("/Notes"), None, "Day6.pdf", None), "Day6.pdf");
	}
}
