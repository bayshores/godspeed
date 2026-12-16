//! What a space's page and its chats show of it: its newly scanned files, and the space a new
//! one's chat is offered a move to.

use gs_core::spaces::new_files::is_recent;

use crate::records::spaces::Space;

/// The files found lately in a space that its Files page has not shown yet.
pub(crate) fn new_files<'a>(found: &'a [String], seen: Option<&str>, now_ms: i64) -> Vec<&'a String> {
	found.iter().filter(|at| is_recent(Some(at.as_str()), now_ms) && seen.is_none_or(|seen| at.as_str() > seen)).collect()
}

/// The space a chat in `space_id` is offered a move to: the one its own, new space is listed as
/// fitting. The services list it only while the offer stands.
pub(crate) fn move_offer<'a>(spaces: &'a [Space], space_id: &str) -> Option<&'a Space> {
	let fits = spaces.iter().find(|space| space.id == space_id)?.fits.as_ref()?;
	spaces.iter().find(|space| &space.id == fits)
}

#[cfg(test)]
mod tests {
	use gs_base::time::parse_date;

	use super::*;

	fn found(day: u32, hour: u32) -> String {
		gs_base::time::iso(parse_date(&format!("2026-11-{day:02}T{hour:02}:00")).unwrap())
	}

	#[test]
	fn new_files_excludes_seen_and_old_scans() {
		let now = parse_date("2026-11-13T10:00").unwrap();
		let seen = found(12, 9);
		assert_eq!(new_files(&[found(1, 9), found(11, 9), found(12, 9), found(13, 9)], Some(&seen), now).len(), 1);
	}

	#[test]
	fn a_chat_is_offered_the_space_its_new_space_is_listed_as_fitting() {
		let space = |id: &str, fits: Option<&str>| Space::from_summary(&gs_json::json!({ "id": id, "name": id, "fits": fits }));
		let spaces = [space("spc_new", Some("spc_21")), space("spc_21", None)];
		assert_eq!(move_offer(&spaces, "spc_new").map(|to| to.id.as_ref()), Some("spc_21"));
		assert_eq!(move_offer(&spaces, "spc_21"), None, "a space that fits nothing offers nothing");
		assert_eq!(move_offer(&spaces, "spc_none"), None);
	}
}
