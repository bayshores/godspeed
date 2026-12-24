//! The godspeed folder's spaces/: where each space file's shortcut goes, grouped like Files in a
//! space's sidebar (spaces/<space>/<group>/<file>, closed spaces under spaces/Closed/). Names are
//! made safe on every OS, and two of one name get " (2)".

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use gs_base::{re::Re, text};
use gs_json::Json;

use super::file_groups::file_groups;
use crate::contracts::space::{cut_file_name, name_of};

const CLOSED_DIR: &str = "Closed";
pub const README_NAME: &str = "READ ME.txt";
/// The longest name in spaces/, in UTF-16 units.
const ENTRY_NAME_MAX: usize = 150;

/// A file or folder name every OS accepts: reserved characters become "-", leading and trailing
/// dots and spaces go (a leading dot would hide the folder on macOS/Linux), Windows device names
/// get a "_", at most ENTRY_NAME_MAX units.
pub fn safe_entry_name(name: &str) -> String {
	static BAD: LazyLock<Re> = LazyLock::new(|| Re::new(r#"[/\\:*?"<>|\x00-\x1f]"#, "g"));
	static EDGE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^[. ]+|[. ]+$", "g"));
	static RESERVED: LazyLock<Re> = LazyLock::new(|| Re::new(r"^(con|prn|aux|nul|com\d|lpt\d)$", "i"));
	let mut out = text::trim(&EDGE.replace(&BAD.replace(name, "-"), "")).to_owned();
	if out.is_empty() {
		out = "Untitled".to_owned();
	}
	let stem = match text::last_index_of16(&out, ".") {
		Some(dot) if dot > 0 => text::slice16(&out, 0, Some(dot as i64)),
		_ => out.clone(),
	};
	if RESERVED.test(&stem) {
		out = format!("{stem}_{}", text::slice16(&out, text::len16(&stem) as i64, None));
	}
	text::slice16(&out, 0, Some(ENTRY_NAME_MAX as i64))
}

/// `name`, or "name (2).ext", "name (3).ext"... when it's taken. Marks the result taken. `taken`
/// holds each name composed and in lower case, since macOS takes names that differ only in letter
/// case or in how an accent is stored for one, and Windows those that differ in case.
pub fn unique_name(name: &str, taken: &mut HashSet<String>) -> String {
	let (stem, ext) = match text::last_index_of16(name, ".") {
		Some(dot) if dot > 0 => (text::slice16(name, 0, Some(dot as i64)), text::slice16(name, dot as i64, None)),
		_ => (name.to_owned(), String::new()),
	};
	let mut pick = name.to_owned();
	let mut n = 2;
	while taken.contains(&text::composed(&pick).to_lowercase()) {
		pick = format!("{stem} ({n}){ext}");
		n += 1;
	}
	taken.insert(text::composed(&pick).to_lowercase());
	pick
}

/// One shortcut spaces/ should hold.
#[derive(Debug, Clone, PartialEq)]
pub struct Shortcut {
	/// Path segments under spaces/, the file's name last.
	pub at: Vec<String>,
	pub file_id: String,
}

/// Each space's folder under spaces/ (path segments), by space id. Spaces are records with
/// `id`, `name` and `closed`.
pub fn space_dirs(spaces: &[Json]) -> HashMap<String, Vec<String>> {
	let mut out = HashMap::new();
	let mut top: HashSet<String> = [CLOSED_DIR, README_NAME].iter().map(|n| n.to_lowercase()).collect();
	let mut closed = HashSet::new();
	for space in spaces {
		let is_closed = space["closed"].truthy();
		let dir = unique_name(&safe_entry_name(space["name"].str_or_empty()), if is_closed { &mut closed } else { &mut top });
		let path = if is_closed { vec![CLOSED_DIR.to_owned(), dir] } else { vec![dir] };
		out.insert(space["id"].str_or_empty().to_owned(), path);
	}
	out
}

/// Every shortcut spaces/ should hold, in the order of the sidebar's Files. Spaces are records
/// with `id`, `name`, `closed` and `files`.
pub fn shortcut_layout(spaces: &[Json]) -> Vec<Shortcut> {
	let mut out = Vec::new();
	let dirs = space_dirs(spaces);
	for space in spaces {
		let base = &dirs[space["id"].str_or_empty()];
		let mut groups = HashSet::new();
		let files = space["files"].items();
		for group in file_groups(files) {
			let group_dir = unique_name(&safe_entry_name(&group.label), &mut groups);
			let mut names = HashSet::new();
			for item in &group.items {
				for file in &item.files {
					let mut at = base.clone();
					at.push(group_dir.clone());
					// Cut first with its extension kept: Windows opens a shortcut by its own name's ending.
					at.push(unique_name(&safe_entry_name(&cut_file_name(name_of(file), ENTRY_NAME_MAX)), &mut names));
					out.push(Shortcut { at, file_id: file["id"].str_or_empty().to_owned() });
				}
			}
		}
	}
	out
}

/// The note in spaces/, plus the files that couldn't get a shortcut.
pub fn readme_text(skipped: &[String]) -> String {
	let mut lines = vec![
		"These are shortcuts to your space files in godspeed, grouped like Files in a space's sidebar.".to_owned(),
		String::new(),
		"Add, remove or switch files in the godspeed window, not here. godspeed keeps this folder up to date and removes only the shortcuts it made, so anything else you put here stays.".to_owned(),
	];
	if !skipped.is_empty() {
		lines.push(String::new());
		lines.push("These files couldn't get a shortcut on this computer:".to_owned());
		lines.extend(skipped.iter().map(|s| format!("- {s}")));
	}
	format!("{}\n", lines.join("\n"))
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn names_are_safe_everywhere() {
		assert_eq!(safe_entry_name("a/b:c?. "), "a-b-c-");
		assert_eq!(safe_entry_name("CON.txt"), "CON_.txt");
		assert_eq!(safe_entry_name(" .. "), "Untitled");
		assert_eq!(safe_entry_name(".hidden"), "hidden");
		assert_eq!(safe_entry_name("..foo."), "foo");
		assert_eq!(safe_entry_name(" . .bar "), "bar");
	}

	#[test]
	fn taken_names_get_a_number() {
		let mut taken = HashSet::new();
		assert_eq!(unique_name("a.pdf", &mut taken), "a.pdf");
		assert_eq!(unique_name("A.pdf", &mut taken), "A (2).pdf");
		assert_eq!(unique_name("a.pdf", &mut taken), "a (3).pdf");
		assert_eq!(unique_name("R\u{e9}sum\u{e9}.pdf", &mut taken), "R\u{e9}sum\u{e9}.pdf");
		assert_eq!(unique_name("Re\u{301}sume\u{301}.pdf", &mut taken), "Re\u{301}sume\u{301} (2).pdf", "one name on a Mac's disk");
	}

	#[test]
	fn files_whose_names_store_an_accent_two_ways_each_get_a_shortcut() {
		let file = |id: &str, folder: &str, name: &str| json!({ "id": id, "origin": "linked", "name": name, "path": format!("{folder}/{name}"), "kind": "info" });
		let files = vec![file("a", "A", "\u{dc}bung.pdf"), file("b", "B", "U\u{308}bung.pdf")];
		let layout = shortcut_layout(&[json!({ "id": "x", "name": "Algebra", "closed": false, "files": files })]);
		assert_eq!(layout.len(), 2);
		let on_disk: HashSet<String> = layout.iter().map(|shortcut| text::composed(&shortcut.at.join("/"))).collect();
		assert_eq!(on_disk.len(), 2, "{on_disk:?}");
	}

	#[test]
	fn a_long_file_s_shortcut_keeps_its_extension() {
		let file = json!({ "id": "f", "name": format!("{}.pdf", "a".repeat(170)), "kind": "study" });
		let layout = shortcut_layout(&[json!({ "id": "x", "name": "Algebra", "closed": false, "files": [file] })]);
		assert_eq!(layout.len(), 1);
		assert_eq!(layout[0].at.last(), Some(&format!("{}.pdf", "a".repeat(146))));
	}

	#[test]
	fn closed_spaces_go_under_closed() {
		let spaces = [json!({ "id": "x", "name": "Closed", "closed": false }), json!({ "id": "y", "name": "Old", "closed": true })];
		let dirs = space_dirs(&spaces);
		assert_eq!(dirs["x"], ["Closed (2)"]);
		assert_eq!(dirs["y"], ["Closed", "Old"]);
	}

	#[test]
	fn the_readme_lists_skipped_files() {
		assert!(readme_text(&[]).ends_with("stays.\n"));
		assert!(readme_text(&["a.pdf".to_owned()]).ends_with("this computer:\n- a.pdf\n"));
	}
}
