//! Newly scanned files in a space.

use gs_core::spaces::new_files::is_recent;

/// The files found lately in a space that its Files page has not shown yet.
pub(crate) fn new_files<'a>(found: &'a [String], seen: Option<&str>, now_ms: i64) -> Vec<&'a String> {
	found.iter().filter(|at| is_recent(Some(at.as_str()), now_ms) && seen.is_none_or(|seen| at.as_str() > seen)).collect()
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
}
