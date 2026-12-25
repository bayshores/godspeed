//! An edit left unsaved as the window closed: how it is kept, and how it goes back on the record it
//! was made to.

use gs_json::{Json, json};

/// The edit that took a record from `was` to `now`.
pub(crate) fn kept_edit(was: &Json, now: &Json) -> Json {
	json!({ "was": was, "now": now })
}

/// `saved` with `edit` made again. A field saved since the edit began keeps what was saved, and a
/// list keeps what both sides added and removed.
pub(crate) fn with_unsaved(saved: &Json, edit: &Json) -> Json {
	let mut out = saved.clone();
	let (Some(fields), Some(now)) = (out.as_obj_mut(), edit["now"].as_obj()) else { return out };
	for (key, now) in now.iter() {
		let (was, saved) = (&edit["was"][key.as_str()], &saved[key.as_str()]);
		if now.as_arr().is_some() {
			let kept = saved.items().iter().filter(|item| now.items().contains(item) || !was.items().contains(item));
			let added = now.items().iter().filter(|item| !was.items().contains(item) && !saved.items().contains(item));
			fields.insert(key.as_str(), kept.chain(added).cloned().collect::<Json>());
		} else if saved == was {
			fields.insert(key.as_str(), now.clone());
		}
	}
	out
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_kept_edit_changes_only_what_was_not_saved_since() {
		let was = json!({ "name": "Algebra", "note": null, "rules": ["Show steps", "Be brief"] });
		let now = json!({ "name": "Linear Algebra", "note": "For the final", "rules": ["Be brief", "Draw it"], "rule": "Ask me fir" });
		let edit = kept_edit(&was, &now);
		assert_eq!(with_unsaved(&was, &edit), now, "an edit came back different");
		assert_eq!(with_unsaved(&now, &edit), now, "an edit saved after all changed the record again");
		assert_eq!(with_unsaved(&was, &Json::Null), was);

		let since = json!({ "name": "Matrices", "note": null, "rules": ["Show steps", "Be brief", "Use examples"] });
		assert_eq!(
			with_unsaved(&since, &edit),
			json!({ "name": "Matrices", "note": "For the final", "rules": ["Be brief", "Use examples", "Draw it"], "rule": "Ask me fir" }),
			"a kept edit undid what was saved since"
		);
	}
}
