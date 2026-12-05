//! Typed views of the services' records. The services hand out `gs_json::Json`; each page gets
//! structs holding only the fields it shows, made here and nowhere else. A missing field reads as
//! empty or `None`, never as a panic.

pub(crate) mod activity;
pub(crate) mod agent_models;
pub(crate) mod ask;
pub(crate) mod cheat_sheet;
pub(crate) mod deadlines;
pub(crate) mod deadlines_page;
pub(crate) mod feed;
mod feed_read;
pub(crate) mod files;
pub(crate) mod files_ops;
pub(crate) mod graph;
pub(crate) mod lesson;
pub(crate) mod lesson_approvals;
pub(crate) mod lesson_items;
pub(crate) mod lesson_panels;
pub(crate) mod lesson_questions;
pub(crate) mod lesson_sheets;
pub(crate) mod lesson_start;
pub(crate) mod mock;
pub(crate) mod plugins_runtime;
pub(crate) mod progress;
pub(crate) mod send;
pub(crate) mod settings_agent;
pub(crate) mod settings_page;
pub(crate) mod settings_plugins;
pub(crate) mod space_study;
pub(crate) mod spaces;
pub(crate) mod ticks;

use std::time::Instant;

use gpui_kit::SharedString;
use gs_json::Json;

/// Shorthand JSON field readers shared across record parsers.
pub(super) trait JsonExt {
	/// Non-empty string slice (`None` when missing, non-string, or `""`).
	fn non_empty(&self) -> Option<&str>;
	/// Trimmed non-empty string slice (`None` when missing, non-string, or whitespace-only).
	fn trimmed(&self) -> Option<&str>;
	/// Owned `SharedString` (empty when missing or non-string).
	fn shared(&self) -> SharedString;
	/// Optional non-empty `SharedString`.
	fn opt_shared(&self) -> Option<SharedString>;
	/// Optional trimmed non-empty `SharedString`.
	fn trimmed_shared(&self) -> Option<SharedString>;
	/// Epoch milliseconds parsed from an ISO date string.
	fn date_ms(&self) -> Option<i64>;
}

impl JsonExt for Json {
	fn non_empty(&self) -> Option<&str> {
		self.as_str().filter(|s| !s.is_empty())
	}

	fn trimmed(&self) -> Option<&str> {
		self.as_str().map(str::trim).filter(|s| !s.is_empty())
	}

	fn shared(&self) -> SharedString {
		SharedString::from(self.str_or_empty().to_owned())
	}

	fn opt_shared(&self) -> Option<SharedString> {
		self.non_empty().map(|s| SharedString::from(s.to_owned()))
	}

	fn trimmed_shared(&self) -> Option<SharedString> {
		self.trimmed().map(|s| SharedString::from(s.to_owned()))
	}

	fn date_ms(&self) -> Option<i64> {
		self.as_str().and_then(gs_base::time::parse_date)
	}
}

/// A read from the services: still waiting since it began, its answer, or why it failed.
#[derive(Clone, Debug)]
pub(crate) enum Read<T> {
	Waiting { since: Instant },
	Ready(T),
	Failed(String),
}

impl<T> Read<T> {
	pub(crate) fn ready(&self) -> Option<&T> {
		match self {
			Read::Ready(value) => Some(value),
			Read::Waiting { .. } | Read::Failed(_) => None,
		}
	}

	/// The same state with `change` made to an answer.
	pub(crate) fn map<U>(&self, change: impl FnOnce(&T) -> U) -> Read<U> {
		match self {
			Read::Waiting { since } => Read::Waiting { since: *since },
			Read::Ready(value) => Read::Ready(change(value)),
			Read::Failed(why) => Read::Failed(why.clone()),
		}
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn json_ext_reads_strings_and_dates() {
		let obj = json!({
			"empty": "",
			"blank": "   ",
			"spaced": "  Bayes  ",
			"at": "2026-11-26T12:00:00.000Z"
		});
		assert_eq!(obj["empty"].non_empty(), None);
		assert_eq!(obj["blank"].non_empty(), Some("   "));
		assert_eq!(obj["blank"].trimmed(), None);
		assert_eq!(obj["spaced"].trimmed(), Some("Bayes"));
		assert_eq!(obj["missing"].shared().as_ref(), "");
		assert_eq!(obj["spaced"].shared().as_ref(), "  Bayes  ");
		assert_eq!(obj["empty"].opt_shared(), None);
		assert_eq!(obj["spaced"].opt_shared().as_deref(), Some("  Bayes  "));
		assert_eq!(obj["blank"].trimmed_shared(), None);
		assert_eq!(obj["spaced"].trimmed_shared().as_deref(), Some("Bayes"));
		assert_eq!(obj["at"].date_ms(), gs_base::time::parse_date("2026-11-26T12:00:00.000Z"));
		assert_eq!(obj["missing"].date_ms(), None);
	}
}
