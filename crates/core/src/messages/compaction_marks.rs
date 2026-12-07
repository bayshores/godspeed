//! The active compaction and the kept index, here so the messages module needs nothing from
//! session.

use gs_json::Json;
use crate::messages::role::is_custom;

/// The latest compaction marker that names its first kept message, if any.
pub fn active_compaction_of(messages: &[Json]) -> Option<&Json> {
	messages.iter().rev().find(|m| is_custom(m, "compaction") && m["details"]["firstKeptMessageId"].as_str().is_some())
}

/// Whether the compaction marker `m` stays out of what the model is sent: an earlier one always,
/// since the active one carries what it said, and the active one once it went `first`. `active`
/// must come from `active_compaction_of` on the same slice; with no active marker every marker
/// is sent where it stands.
pub(crate) fn is_spent_summary(m: &Json, active: Option<&Json>, first: bool) -> bool {
	is_custom(m, "compaction") && active.is_some_and(|a| first || !std::ptr::eq(a, m))
}

/// Where the marker's first kept message is; None when it is gone (TypeScript's -1).
pub(crate) fn kept_index_for(messages: &[Json], marker: &Json) -> Option<usize> {
	let id = marker["details"]["firstKeptMessageId"].as_str()?;
	messages.iter().position(|m| m["id"].as_str() == Some(id))
}
