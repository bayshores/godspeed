//! The order of a list's rows while some of them are leaving: each row that is gone from the list
//! keeps the place it had, after the row that stood before it.

use gpui_kit::SharedString;

/// The rows drawn this frame, as `(key, in the list now)`: those of `now` in their order, and each
/// row of `before` that `now` no longer has, kept after the nearest row before it that is drawn.
pub(crate) fn with_leaving(before: &[SharedString], now: &[SharedString]) -> Vec<(SharedString, bool)> {
	let mut rows: Vec<(SharedString, bool)> = now.iter().map(|key| (key.clone(), true)).collect();
	for (at, key) in before.iter().enumerate() {
		if now.contains(key) {
			continue;
		}
		let after = before[..at].iter().rev().find_map(|earlier| rows.iter().position(|(drawn, _)| drawn == earlier));
		rows.insert(after.map_or(0, |after| after + 1), (key.clone(), false));
	}
	rows
}

#[cfg(test)]
mod tests {
	use super::*;

	fn keys(names: &[&'static str]) -> Vec<SharedString> {
		names.iter().map(|name| SharedString::from(*name)).collect()
	}

	fn drawn(before: &[&'static str], now: &[&'static str]) -> Vec<(String, bool)> {
		with_leaving(&keys(before), &keys(now)).into_iter().map(|(key, here)| (key.to_string(), here)).collect()
	}

	fn rows(list: &[(&str, bool)]) -> Vec<(String, bool)> {
		list.iter().map(|(key, here)| ((*key).to_owned(), *here)).collect()
	}

	#[test]
	fn rows_that_stay_keep_their_order_and_a_row_that_left_keeps_its_place() {
		assert_eq!(drawn(&["a", "b", "c"], &["a", "c"]), rows(&[("a", true), ("b", false), ("c", true)]));
		assert_eq!(drawn(&["a", "b", "c"], &["b", "c"]), rows(&[("a", false), ("b", true), ("c", true)]));
		assert_eq!(drawn(&["a", "b", "c"], &["a", "b"]), rows(&[("a", true), ("b", true), ("c", false)]));
	}

	#[test]
	fn a_row_that_comes_stands_where_the_list_puts_it_and_a_row_that_left_stays_before_what_came() {
		assert_eq!(drawn(&["a", "b"], &["a", "x", "b"]), rows(&[("a", true), ("x", true), ("b", true)]));
		assert_eq!(drawn(&["a", "b", "c"], &["x", "c"]), rows(&[("a", false), ("b", false), ("x", true), ("c", true)]));
		assert_eq!(drawn(&["a", "b"], &[]), rows(&[("a", false), ("b", false)]));
		assert_eq!(drawn(&[], &["a"]), rows(&[("a", true)]));
	}
}
