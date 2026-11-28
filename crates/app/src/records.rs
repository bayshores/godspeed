//! Typed views of the services' records. The services hand out `gs_json::Json`; each screen gets
//! a struct holding only the fields it shows, made here and nowhere else.

use gpui_kit::SharedString;
use gs_json::{Json, lone};

/// A space as the spaces screen shows it, from one summary of `list_spaces`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Space {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
}

impl Space {
	pub(crate) fn from_summary(summary: &Json) -> Space {
		Space {
			id: summary["id"].str_or_empty().to_owned().into(),
			// A lone UTF-16 half is drawn as U+FFFD, as every UTF-8 output writes it.
			name: lone::to_well_formed(summary["name"].str_or_empty()).into_owned().into(),
		}
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn a_summary_keeps_its_id_and_name_and_a_missing_name_is_empty() {
		let space = Space::from_summary(&json!({ "id": "spc_1", "name": "Calculus", "closed": false, "fileCount": 3 }));
		assert_eq!(space, Space { id: "spc_1".into(), name: "Calculus".into() });
		assert_eq!(Space::from_summary(&json!({ "id": "spc_2" })).name, "");
	}

	#[test]
	fn a_lone_surrogate_in_a_name_shows_as_the_replacement_character() {
		let name = lone::from_utf16(&[u16::from(b'a'), 0xD800, u16::from(b'b')]);
		assert_eq!(Space::from_summary(&json!({ "id": "spc_1", "name": name })).name, "a\u{FFFD}b");
	}
}
