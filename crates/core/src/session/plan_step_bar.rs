//! Plan-order and current-step queries over the native record (`skipped_node`, `current_step_id`),
//! backed by the single-pass `LessonPlanState` fold.

use gs_json::Json;

use super::plan::LessonPlanState;
use super::plan_tree::ordered_plan_ids;

/// The first plan node before `node_id` in learning order that nothing in the record tagged (a
/// shown opener's question counts): a first tagged call on `node_id` skips it. None once
/// `node_id` itself is tagged, or when it is in no plan.
pub fn skipped_node(tree: &Json, messages: &[Json], node_id: &str) -> Option<String> {
	let order = ordered_plan_ids(tree);
	let at = order.iter().position(|id| *id == node_id)?;
	let statuses = LessonPlanState::derive_parts(messages, Some(tree)).statuses;
	let tagged = |id: &str| statuses.current.as_deref() == Some(id) || statuses.visited.contains(id);
	if tagged(node_id) {
		return None;
	}
	order[..at].iter().find(|id| !tagged(id)).map(|id| (*id).to_owned())
}

/// The current step's node id, which is its topic's id.
pub fn current_step_id(tree: &Json, messages: &[Json]) -> Option<String> {
	LessonPlanState::derive_parts(messages, Some(tree)).statuses.current
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::session::plan::{StepBar, step_bar_from_statuses, step_position};

	fn call(node: &str) -> Json {
		json!({ "role": "assistant", "content": [{ "type": "toolCall", "name": "quiz", "arguments": { "nodeId": node } }] })
	}

	fn step_bar(tree: &Json, messages: &[Json], finished: Option<&str>) -> StepBar {
		let state = LessonPlanState::derive_parts(messages, Some(tree));
		step_bar_from_statuses(tree, &state.statuses, finished)
	}

	#[test]
	fn the_count_follows_the_current_step_or_the_visited_ones() {
		let tree = json!({ "nodes": [{ "id": "a" }, { "id": "b" }, { "id": "c" }], "edges": [] });
		let count = |messages: &[Json]| {
			let bar = step_bar(&tree, messages, None);
			(bar.step, bar.total)
		};
		assert_eq!(count(&[]), (0, 3));
		assert_eq!(count(&[call("a"), call("b")]), (2, 3));
		assert_eq!(step_position(&["visited", "upcoming", "visited"]), 2);
	}

	#[test]
	fn the_ticked_count_is_the_visited_steps_and_the_current_one_once_finished() {
		let tree = json!({ "nodes": [{ "id": "a" }, { "id": "b" }, { "id": "c" }], "edges": [] });
		let done = |messages: &[Json], finished: Option<&str>| step_bar(&tree, messages, finished).done;
		assert_eq!(done(&[], None), 0);
		assert_eq!(done(&[call("a"), call("c")], None), 1, "c is under way");
		assert_eq!(done(&[call("a"), call("c")], Some("c")), 2, "c's topic stopped");
		assert_eq!(done(&[call("a"), call("c")], Some("a")), 1, "only the current step finishes this way");
		assert_eq!(done(&[call("c"), call("a")], None), 1, "a step behind the current one in learning order still counts");
	}

	#[test]
	fn a_first_call_on_a_node_skips_the_earlier_untagged_ones() {
		let tree = json!({ "nodes": [{ "id": "c" }, { "id": "a" }, { "id": "b" }], "edges": [{ "from": "a", "to": "c" }] });
		assert_eq!(skipped_node(&tree, &[], "a"), None, "the first node skips nothing");
		assert_eq!(skipped_node(&tree, &[], "b").as_deref(), Some("a"), "learning order, prerequisites first");
		assert_eq!(skipped_node(&tree, &[call("a")], "b").as_deref(), Some("c"));
		assert_eq!(skipped_node(&tree, &[call("a"), call("c")], "b"), None);
		assert_eq!(skipped_node(&tree, &[call("b")], "b"), None, "a node already tagged goes on");
		assert_eq!(skipped_node(&tree, &[], "zz"), None);
	}

	#[test]
	fn the_current_step_title_needs_a_tagged_call_and_a_title() {
		let tree = json!({ "nodes": [{ "id": "a", "title": "Regularization" }, { "id": "b", "title": "" }], "edges": [] });
		let title = |messages: &[Json]| step_bar(&tree, messages, None).current_title;
		assert_eq!(title(&[]), None);
		assert_eq!(title(&[call("a")]), Some(json!("Regularization")));
		assert_eq!(title(&[call("a"), call("b")]), None);
		assert_eq!(title(&[call("zz")]), None);
		assert_eq!(current_step_id(&tree, &[call("b")]).as_deref(), Some("b"));
	}
}
