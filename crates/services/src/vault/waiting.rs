//! The `write_vault_note` request a topic keeps while the vault is away, and how a newer request
//! for the same topic joins it, and whether it waits for its space.

use gs_base::text::same_name;
use gs_core::vault::mistakes::MAX_KINDS;
use gs_core::vault::note_tool::LINKS_MAX;
use gs_json::Json;

use crate::App;

/// The request's space is closed, so it waits until the learner opens the space again.
pub(super) fn waits_for_space(app: &App, request: &Json) -> bool {
	app.stores.spaces.get_space(request["space_id"].str_or_empty().trim()).is_some_and(|space| space["closed"].truthy())
}

fn given(value: &Json) -> bool {
	value.as_str().map_or(value.truthy(), |text| !text.trim().is_empty())
}

fn same_mistake(a: &Json, b: &Json) -> bool {
	(a["id"].truthy() && a["id"] == b["id"]) || (a["kind"] == b["kind"] && a["text"] == b["text"])
}

fn same_link(a: &Json, b: &Json) -> bool {
	same_name(a.str_or_empty(), b.str_or_empty())
}

/// The old items the new list does not repeat, then the new ones; the oldest go when there are
/// more than `max`.
fn joined_list(old: &Json, new: &Json, max: usize, same: fn(&Json, &Json) -> bool) -> Vec<Json> {
	let mut all: Vec<Json> = old.items().iter().filter(|a| !new.items().iter().any(|b| same(a, b))).chain(new.items()).cloned().collect();
	all.drain(..all.len().saturating_sub(max));
	all
}

/// One request for what both ask. The newer words win, and mistakes and links are added up, within
/// the limits of one request. A note covered by one of the learner's travels with nothing else, so
/// there the newer request stands alone.
pub(super) fn joined(old: &Json, new: &Json) -> Json {
	let Some(mut out) = old.as_obj().cloned().filter(|_| !given(&old["covered_by"]) && !given(&new["covered_by"])) else { return new.clone() };
	for (key, value) in new.as_obj().into_iter().flatten().filter(|(_, value)| given(value)) {
		out.insert(key, value.clone());
	}
	let mistakes = joined_list(&old["mistakes"], &new["mistakes"], MAX_KINDS, same_mistake);
	let links = joined_list(&old["links"], &new["links"], LINKS_MAX, same_link);
	for (key, list) in [("mistakes", mistakes), ("links", links)] {
		if !list.is_empty() {
			out.insert(key, Json::Arr(list));
		}
	}
	Json::Obj(out)
}

/// The request without what it points at, which may be gone since it was sent.
pub(super) fn without_refs(request: &Json) -> Json {
	let mut out = request.clone();
	if let Some(fields) = out.as_obj_mut() {
		fields.remove("links");
		fields.remove("source");
	}
	out
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn a_newer_request_joins_the_older_one_within_the_limits() {
		let old = json!({ "topic_id": "t1", "text": "First words.", "recall": "Why halve?", "asked": true, "links": ["Sorting", "U\u{308}bung"], "mistakes": [{ "id": "m1", "kind": "Off by one", "text": "Counted n." }] });
		let new = json!({ "topic_id": "t1", "text": " ", "recall": "Why log n?", "asked": false, "links": ["sorting", "\u{dc}bung", "Graphs"], "mistakes": [{ "id": "m2", "kind": "Wrong base", "text": "Used 10." }] });
		let both = joined(&old, &new);
		assert_eq!((both["text"].as_str(), both["recall"].as_str(), both["asked"].as_bool()), (Some("First words."), Some("Why log n?"), Some(true)));
		assert_eq!(both["links"], json!(["sorting", "\u{dc}bung", "Graphs"]));
		assert_eq!(both["mistakes"].items().iter().map(|m| m["id"].str_or_empty()).collect::<Vec<_>>(), ["m1", "m2"]);
		assert_eq!(joined(&both, &both), both, "a request sent again changes nothing");

		let many = |from: usize| Json::Arr((from..from + LINKS_MAX).map(|n| Json::from(format!("Note {n}"))).collect());
		assert_eq!(joined(&json!({ "links": many(0) }), &json!({ "links": many(3) }))["links"], many(3), "the newest links stay");
	}

	#[test]
	fn a_request_with_covered_by_stands_alone() {
		let (words, covered) = (json!({ "text": "x" }), json!({ "covered_by": "Mine.md" }));
		assert_eq!((joined(&words, &covered), joined(&covered, &words)), (covered, words));
	}
}
