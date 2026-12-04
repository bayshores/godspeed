//! The changelog entries (crates/core/src/records/changelog.json), newest first.

use std::sync::LazyLock;

use gs_base::re::{Caps, Re};
use gs_json::{Json, parse};

#[expect(clippy::expect_used, reason = "the file is compiled into the app and the tests read it, so a broken one fails them first")]
static ENTRIES: LazyLock<Vec<Json>> = LazyLock::new(|| {
	let all = parse(include_str!("changelog.json")).expect("changelog.json is valid JSON");
	all.as_arr().cloned().unwrap_or_default()
});

static VERSION: LazyLock<Re> = LazyLock::new(|| Re::new(r"^(\d+)\.(\d+)\.(\d+)$", ""));

/// CHANGELOG: every release as `{ version, date, changes }`.
pub fn changelog() -> &'static [Json] {
	&ENTRIES
}

/// A string shaped "x.y.z".
pub fn is_version(value: &Json) -> bool {
	value.as_str().is_some_and(|v| VERSION.test(v))
}

/// Negative when a is older than b, 0 when equal, positive when newer. Anything that is not
/// "x.y.z" sorts as oldest.
pub fn compare_versions(a: &str, b: &str) -> f64 {
	let (Some(pa), Some(pb)) = (VERSION.captures(a), VERSION.captures(b)) else {
		return f64::from(u8::from(VERSION.test(a))) - f64::from(u8::from(VERSION.test(b)));
	};
	let part = |caps: &Caps, i: usize| caps.get(i).and_then(|d| d.parse::<f64>().ok()).unwrap_or(f64::NAN);
	for i in 1..=3 {
		let diff = part(&pa, i) - part(&pb, i);
		if diff != 0.0 {
			return diff;
		}
	}
	0.0
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn versions_compare() {
		assert!(compare_versions("0.5.10", "0.5.9") > 0.0);
		assert_eq!(compare_versions("1.2.3", "1.2.3"), 0.0);
		assert_eq!(compare_versions("junk", "1.0.0"), -1.0);
		assert_eq!(compare_versions("junk", "also junk"), 0.0);
		assert!(is_version(&Json::from("0.5.44")) && !is_version(&Json::from("0.5")) && !is_version(&Json::Null));
	}

	/// What's new reads the first entry as the newest and shows the rest in file order.
	#[test]
	fn the_shipped_changelog_is_newest_first_well_formed_and_covers_the_app_version() {
		let date = Re::new(r"^\d{4}-\d{2}-\d{2}$", "");
		let entries = changelog();
		assert!(!entries.is_empty());
		for entry in entries {
			assert!(is_version(&entry["version"]), "{entry:?}");
			assert!(entry["date"].as_str().is_some_and(|d| date.test(d)), "{entry:?}");
			let changes = entry["changes"].items();
			assert!(!changes.is_empty() && changes.iter().all(|c| c.as_str().is_some_and(|s| !s.trim().is_empty())), "{entry:?}");
		}
		let version_of = |entry: &Json| entry["version"].as_str().unwrap_or_default().to_owned();
		for (newer, older) in entries.iter().zip(entries.iter().skip(1)) {
			let (newer, older) = (version_of(newer), version_of(older));
			assert!(compare_versions(&newer, &older) > 0.0, "newest first, no duplicates: {newer} then {older}");
		}
		let version = gs_base::config::VERSION;
		assert!(entries.iter().any(|e| e["version"].as_str() == Some(version)), "crates/core/src/records/changelog.json needs notes for {version}");
	}
}
