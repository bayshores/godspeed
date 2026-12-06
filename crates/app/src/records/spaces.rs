//! A space as the pages show it.

use gpui_kit::SharedString;
use gs_core::contracts::space::is_space_color;
use gs_json::{Json, lone};

use super::JsonExt;

/// A space as the pages show it, from one summary of `list_spaces`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Space {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	/// Which of the eight space colors, 0 to 7 (stored 1 to 8; anything else is the first).
	pub(crate) color_index: usize,
	pub(crate) closed: bool,
	/// When each file a scan of its linked folder found lately was added: read only while the
	/// summary says a scan found some in the last few days.
	pub(crate) found: Vec<String>,
	/// How many files the space holds, counted beside its Files tab.
	pub(crate) file_count: usize,
	/// The linked folder path on disk when the space is linked to a folder.
	pub(crate) linked_folder: Option<SharedString>,
}

impl Space {
	pub(crate) fn from_summary(summary: &Json) -> Space {
		let stored = is_space_color(&summary["color"]).then(|| summary["color"].as_f64()).flatten();
		Space {
			id: summary["id"].shared(),
			// A lone UTF-16 half is drawn as U+FFFD, as every UTF-8 output writes it.
			name: lone::to_well_formed(summary["name"].str_or_empty()).into_owned().into(),
			color_index: stored.map_or(0, |n| n as usize - 1),
			closed: summary["closed"].as_bool() == Some(true),
			found: Vec::new(),
			file_count: summary["fileCount"].as_f64().map_or(0, |n| n as usize),
			linked_folder: summary["linkedFolder"].opt_shared(),
		}
	}

	/// The added times of the record's files that a scan of its linked folder found.
	pub(crate) fn found_in(record: &Json) -> Vec<String> {
		record["files"].items().iter().filter(|file| file["foundByScan"].as_bool() == Some(true)).filter_map(|file| file["addedAt"].as_str().map(str::to_owned)).collect()
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn a_summary_keeps_its_id_name_color_and_closed_and_missing_fields_are_empty() {
		let space = Space::from_summary(&json!({ "id": "spc_1", "name": "Calculus", "closed": true, "color": 3, "fileCount": 3, "linkedFolder": "/Users/test/Calc" }));
		assert_eq!(space, Space { id: "spc_1".into(), name: "Calculus".into(), color_index: 2, closed: true, found: vec![], file_count: 3, linked_folder: Some("/Users/test/Calc".into()) });
		let bare = Space::from_summary(&json!({ "id": "spc_2" }));
		assert_eq!((bare.name.as_ref(), bare.color_index, bare.closed), ("", 0, false));
		assert_eq!(Space::from_summary(&json!({ "id": "spc_3", "color": 9 })).color_index, 0, "a color outside 1 to 8 is the first");
	}

	#[test]
	fn only_files_a_scan_found_count_as_found() {
		let record = json!({ "files": [{ "addedAt": "2026-11-26T10:00:00.000Z", "foundByScan": true }, { "addedAt": "2026-11-26T11:00:00.000Z" }, { "foundByScan": true }] });
		assert_eq!(Space::found_in(&record), ["2026-11-26T10:00:00.000Z"]);
	}

	#[test]
	fn a_lone_surrogate_in_a_name_shows_as_the_replacement_character() {
		let name = lone::from_utf16(&[u16::from(b'a'), 0xD800, u16::from(b'b')]);
		assert_eq!(Space::from_summary(&json!({ "id": "spc_1", "name": name })).name, "a\u{FFFD}b");
	}
}
