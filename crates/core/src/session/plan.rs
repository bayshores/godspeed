//! Where a lesson stands on its plan tree.
//!
//! Position comes from the tagged question CALLS in the transcript, never from their results: the
//! latest tagged call's node is current, nodes of earlier tagged calls are visited.

use std::collections::{HashMap, HashSet};

use gs_json::Json;
use crate::contracts::chat::TOPIC_DONE_TOOL;
use crate::messages::lesson_markers::PLAN_ENDED;
use crate::messages::native_messages::PRACTICE_CONCLUDE_TOOL;
use crate::messages::role::{Role, is_custom, is_ok_tool_result};
use crate::messages::tool_calls;
use crate::study::study::{NO_TOPICS_PREFIX, study_context_tree};

/// The tools whose calls tag position.
pub(crate) const TAGGING_TOOLS: [&str; 3] = ["quiz", "explain", "problem"];

/// The derived view the plan panel renders.
pub struct PlanStatuses {
	/// The node the most recent tagged call is about.
	pub current: Option<String>,
	/// Nodes of earlier tagged calls.
	pub visited: HashSet<String>,
}

/// "current", "visited" or "upcoming".
pub fn derived_node_status(statuses: &PlanStatuses, node_id: &str) -> &'static str {
	if statuses.current.as_deref() == Some(node_id) {
		"current"
	} else if statuses.visited.contains(node_id) {
		"visited"
	} else {
		"upcoming"
	}
}

/// A plan_init result that saved its tree.
fn is_plan_written(message: &Json) -> bool {
	Role::ToolResult.is(message) && message["toolName"].as_str() == Some("plan_init") && message["details"]["ok"] == Json::Bool(true)
}

/// Whether `record` holds a plan: a non-empty plan tree or a succeeded `plan_init` result.
pub(crate) fn has_plan(record: &Json) -> bool {
	!record["tree"]["nodes"].items().is_empty() || record["messages"].items().iter().any(is_plan_written)
}

/// The active plan state at a message index: whether a plan is running and the message index
/// where the active plan began.
struct PlanState {
	running: bool,
	start: usize,
}

/// Whether `messages[..before]` already contains plan activity (a `plan-ended` marker, a tagged
/// question or problem with a non-empty `nodeId`, a `topic_done` result, or a topic-ending
/// conclude). Keeps legacy tree-only records from losing `born_with_tree` when a later `plan_init`
/// writes a second plan.
fn has_plan_activity_before(messages: &[Json], before: usize) -> bool {
	messages[..before].iter().any(|m| {
		is_custom(m, PLAN_ENDED)
			|| (Role::Assistant.is(m)
				&& tool_calls(m).any(|c| {
					c["name"].as_str().is_some_and(|n| TAGGING_TOOLS.contains(&n))
						&& c["arguments"]["nodeId"].as_str().is_some_and(|id| !id.is_empty())
				}))
			|| (is_ok_tool_result(m)
				&& (m["toolName"].as_str() == Some(TOPIC_DONE_TOOL)
					|| (m["toolName"].as_str() == Some(PRACTICE_CONCLUDE_TOOL) && m["details"]["stop"]["kind"].as_str() == Some("topic"))))
	})
}

/// Walks `messages` up to `message_index` to derive whether a study plan is running and where the
/// active plan began.
///
/// Starts running when the record was born with an app-made plan tree, starts a fresh plan on a
/// succeeded `plan_init` whenever no plan is running (plain chat, after `plan-ended`, or after an
/// un-continued `end` stop), treats a succeeded `plan_init` while already running as a mid-plan
/// rewrite that keeps `start` unchanged so prior statuses and stops survive, and turns off on a
/// `plan-ended` marker or an un-continued `end` stop.
fn plan_state_at(messages: &[Json], fallback_tree: Option<&Json>, message_index: usize) -> PlanState {
	let fallback_tree = fallback_tree.filter(|t| !t["nodes"].items().is_empty());
	let succeeded: HashMap<&str, Option<&Json>> = messages
		.iter()
		.filter(|m| is_plan_written(m))
		.filter_map(|m| {
			let id = m["toolCallId"].as_str()?;
			let tree = m["details"].get("tree").filter(|t| !t["nodes"].items().is_empty()).or(fallback_tree);
			Some((id, tree))
		})
		.collect();
	let is_plan_start = |m: &Json| {
		is_plan_written(m)
			|| (Role::Assistant.is(m)
				&& tool_calls(m).any(|c| c["name"].as_str() == Some("plan_init") && c["id"].as_str().is_some_and(|id| succeeded.contains_key(id))))
	};
	let has_no_topics_card = messages
		.iter()
		.take_while(|m| !Role::User.is(m))
		.any(|m| is_custom(m, "study-context") && m["content"].str_or_empty().starts_with(NO_TOPICS_PREFIX));
	let has_app_study_card = messages
		.iter()
		.take_while(|m| !Role::User.is(m))
		.any(|m| is_custom(m, "study-context") && !m["content"].str_or_empty().starts_with(NO_TOPICS_PREFIX));
	let app_study_tree = messages
		.iter()
		.take_while(|m| !Role::User.is(m))
		.filter(|m| is_custom(m, "study-context"))
		.find_map(|m| study_context_tree(m["content"].str_or_empty()));
	let first_plan_at = messages.iter().position(is_plan_start);
	let born_with_tree = has_app_study_card
		|| (!has_no_topics_card
			&& match first_plan_at {
				None => fallback_tree.is_some(),
				Some(at) => has_plan_activity_before(messages, at),
			});
	if messages.is_empty() {
		return PlanState { running: born_with_tree, start: 0 };
	}
	let mut running = born_with_tree;
	let mut active_tree: Option<&Json> = if born_with_tree { app_study_tree.as_ref().or(fallback_tree) } else { None };
	let mut plan_start = 0usize;
	let last = message_index.min(messages.len() - 1);
	for (i, m) in messages[..=last].iter().enumerate() {
		let plan_tree = if Role::Assistant.is(m) {
			tool_calls(m)
				.filter(|c| c["name"].as_str() == Some("plan_init"))
				.find_map(|c| c["id"].as_str().and_then(|id| succeeded.get(id).copied()))
		} else if is_plan_written(m) {
			Some(m["details"].get("tree").filter(|t| !t["nodes"].items().is_empty()).or(fallback_tree))
		} else {
			None
		};
		if let Some(tree) = plan_tree {
			if !running {
				plan_start = i;
				active_tree = tree;
			} else if tree.is_some() {
				active_tree = tree;
			}
			running = true;
		} else if is_custom(m, PLAN_ENDED) {
			running = false;
			active_tree = None;
			plan_start = i + 1;
		}
		if running
			&& crate::study::topic_end::lesson_stop_in_plan(&messages[plan_start..=i], active_tree, None)
				.is_some_and(|stop| stop["kind"].as_str() == Some("end") && !stop["keptGoing"].truthy())
		{
			running = false;
		}
	}
	PlanState { running, start: plan_start }
}

/// The message index where the active plan begins in `messages`: advances on `plan-ended` and on a
/// succeeded `plan_init` that starts a new plan while no plan is running, while staying put across
/// mid-plan `plan_init` rewrites.
pub(crate) fn active_plan_start(messages: &[Json], tree: Option<&Json>) -> usize {
	plan_state_at(messages, tree, messages.len()).start
}

/// Whether a study plan is running at `message_index` in `record`.
pub(crate) fn plan_running_at(record: &Json, message_index: usize) -> bool {
	plan_state_at(record["messages"].items(), Some(&record["tree"]), message_index).running
}

/// Whether a study plan is currently running in `record`.
pub fn plan_running_now(record: &Json) -> bool {
	plan_running_at(record, record["messages"].items().len())
}

/// Statuses from tagging calls over an already-sliced active plan transcript.
pub(crate) fn derive_plan_statuses_in_plan(tree: &Json, messages: &[Json], opener_nodes: &HashMap<String, String>) -> PlanStatuses {
	let ids: HashSet<&str> = tree["nodes"].items().iter().filter_map(|n| n["id"].as_str()).collect();
	let mut stays: Vec<&str> = Vec::new();
	for m in messages.iter().filter(|m| Role::Assistant.is(m)) {
		for block in tool_calls(m) {
			let tag = if block["name"].as_str().is_some_and(|n| TAGGING_TOOLS.contains(&n)) {
				block["arguments"]["nodeId"].as_str()
			} else {
				block["id"].as_str().and_then(|id| opener_nodes.get(id)).map(String::as_str)
			};
			let Some(node_id) = tag.filter(|id| ids.contains(id)) else { continue };
			if stays.last() != Some(&node_id) {
				stays.push(node_id);
			}
		}
	}
	let current = stays.last().map(|s| (*s).to_owned());
	let visited = stays[..stays.len().saturating_sub(1)].iter().map(|s| (*s).to_owned()).collect();
	PlanStatuses { current, visited }
}

/// Statuses from the native record's tagging calls in the active plan, in any state. A tag
/// that is not a node of the tree moves nothing, and consecutive repeats count as one stay.
/// `opener_nodes` maps each topic_done whose opener is shown to the opener question's node: that
/// call tags it, as the opener's question does in the window.
pub fn derive_plan_statuses_lh(tree: &Json, messages: &[Json], opener_nodes: &HashMap<String, String>) -> PlanStatuses {
	derive_plan_statuses_in_plan(tree, &messages[active_plan_start(messages, Some(tree))..], opener_nodes)
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	fn call(name: &str, node: &str) -> Json {
		json!({ "role": "assistant", "content": [{ "type": "toolCall", "name": name, "arguments": { "nodeId": node } }] })
	}

	#[test]
	fn latest_tag_is_current_and_earlier_ones_visited() {
		let tree = json!({ "nodes": [{ "id": "a" }, { "id": "b" }, { "id": "c" }], "edges": [] });
		let messages = [call("quiz", "a"), call("quiz", "a"), call("explain", "b"), call("quiz", "zzz"), call("read", "c"), call("problem", "a")];
		let s = derive_plan_statuses_lh(&tree, &messages, &HashMap::new());
		assert_eq!(s.current.as_deref(), Some("a"));
		assert_eq!(derived_node_status(&s, "a"), "current");
		assert_eq!(derived_node_status(&s, "b"), "visited");
		assert_eq!(derived_node_status(&s, "c"), "upcoming");
		assert!(derive_plan_statuses_lh(&tree, &[], &HashMap::new()).current.is_none());
	}

	fn plan_call(id: &str) -> Json {
		json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": id, "name": "plan_init", "arguments": {} }] })
	}

	fn plan_result(call: &str, ok: bool, tree: Option<Json>) -> Json {
		let details = match tree {
			Some(t) => json!({ "ok": ok, "tree": t }),
			None => json!({ "ok": ok }),
		};
		json!({ "role": "toolResult", "toolName": "plan_init", "toolCallId": call, "details": details })
	}

	fn plan_ended() -> Json {
		json!({ "role": "custom", "customType": PLAN_ENDED, "content": "[Plan ended]", "display": false, "details": {} })
	}

	fn end_stop(call_id: &str, node_id: &str) -> Json {
		json!({
			"role": "toolResult",
			"toolCallId": call_id,
			"toolName": "topic_done",
			"details": { "part": "topic_done", "v": 1, "stop": { "kind": "topic", "nodeId": node_id, "activeMinutes": 5, "at": "2026-11-18T10:00:00.000Z" } },
			"isError": false,
		})
	}

	#[test]
	fn plan_running_tracks_plain_chats_and_plan_init() {
		let one_node = json!({ "nodes": [{ "id": "a", "title": "Sets" }], "edges": [] });
		let user = json!({ "role": "user", "content": "Teach me" });
		let quiz = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "question": "?" } }] });

		// Plain chat with no plan at all.
		let plain = json!({ "kind": "study", "messages": [user.clone(), quiz.clone()] });
		assert!(!plan_running_at(&plain, 0));
		assert!(!plan_running_at(&plain, 1));
		assert!(!plan_running_now(&plain));

		// Plain chat before and after a later plan_init.
		let later_plan = json!({
			"kind": "study",
			"tree": one_node.clone(),
			"messages": [user.clone(), quiz.clone(), plan_call("p1"), plan_result("p1", true, None)],
		});
		for (idx, want) in [(0, false), (1, false), (2, true), (3, true)] {
			assert_eq!(plan_running_at(&later_plan, idx), want, "later_plan at {idx}");
		}
		assert!(plan_running_now(&later_plan));

		// Failed plan_init leaves the chat without a running plan.
		let failed = json!({
			"kind": "study",
			"messages": [user.clone(), plan_call("p1"), plan_result("p1", false, None)],
		});
		assert!(!plan_running_at(&failed, 1));
		assert!(!plan_running_now(&failed));

		// plan_init and quiz in the same assistant message: running at that message's index.
		let same_msg = json!({
			"kind": "study",
			"tree": one_node,
			"messages": [
				user,
				json!({
					"role": "assistant",
					"content": [
						{ "type": "toolCall", "id": "p1", "name": "plan_init", "arguments": {} },
						{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "nodeId": "a" } },
					],
				}),
				plan_result("p1", true, None),
			],
		});
		assert!(!plan_running_at(&same_msg, 0));
		assert!(plan_running_at(&same_msg, 1), "same-message plan_init + quiz runs at the assistant message");
		assert!(plan_running_now(&same_msg));
	}

	#[test]
	fn plan_running_tracks_app_born_and_legacy_trees() {
		let one_node = json!({ "nodes": [{ "id": "a", "title": "Sets" }], "edges": [] });
		let two_nodes = json!({ "nodes": [{ "id": "b", "title": "Maps" }, { "id": "c", "title": "Groups" }], "edges": [] });
		let user = json!({ "role": "user", "content": "Teach me" });
		let quiz = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "question": "?" } }] });

		// App-born tree runs from message 0 even with no messages yet.
		let app_born_empty = json!({ "kind": "study", "tree": one_node, "messages": [] });
		assert!(plan_running_at(&app_born_empty, 0));
		assert!(plan_running_now(&app_born_empty));

		// App-born study-context card stays born_with_tree even after a later plan_init.
		let app_born_restarted = json!({
			"kind": "study",
			"tree": two_nodes.clone(),
			"messages": [
				json!({ "role": "custom", "customType": "study-context", "content": crate::study::study::study_context_text(&[json!({ "id": "a", "name": "Sets", "status": "untested", "factIds": [] })]) }),
				user.clone(),
				quiz.clone(),
				plan_ended(),
				plan_call("p2"),
				plan_result("p2", true, Some(two_nodes.clone())),
			],
		});
		for (idx, want) in [(0, true), (1, true), (2, true), (3, false), (4, true), (5, true)] {
			assert_eq!(plan_running_at(&app_born_restarted, idx), want, "app_born_restarted at {idx}");
		}

		// Legacy tree-only record (no study-context) with prior plan work keeps born_with_tree after a later plan_init.
		let legacy_tree_restarted = json!({
			"kind": "study",
			"tree": two_nodes.clone(),
			"messages": [
				user.clone(),
				call("quiz", "a"),
				plan_ended(),
				plan_call("p2"),
				plan_result("p2", true, Some(two_nodes)),
			],
		});
		for (idx, want) in [(0, true), (1, true), (2, false), (3, true), (4, true)] {
			assert_eq!(plan_running_at(&legacy_tree_restarted, idx), want, "legacy_tree_restarted at {idx}");
		}

		// study-context from no_topics_text is NOT born with a tree.
		let no_topics = json!({
			"kind": "study",
			"messages": [
				json!({ "role": "custom", "customType": "study-context", "content": crate::study::study::no_topics_text("Sets", &[]) }),
				user,
				quiz,
			],
		});
		assert!(!plan_running_at(&no_topics, 0));
		assert!(!plan_running_now(&no_topics));
		assert!(!has_plan(&no_topics));
	}

	#[test]
	fn plan_running_tracks_end_stops_and_restarts() {
		let one_node = json!({ "nodes": [{ "id": "a", "title": "Sets" }], "edges": [] });
		let user = json!({ "role": "user", "content": "Teach me" });

		// Finished plan (end stop) turns running off.
		let finished = json!({
			"kind": "study",
			"tree": one_node.clone(),
			"messages": [
				user.clone(),
				plan_call("p1"),
				plan_result("p1", true, Some(one_node.clone())),
				call("quiz", "a"),
				end_stop("t1", "a"),
			],
		});
		for (idx, want) in [(0, false), (1, true), (2, true), (3, true), (4, false)] {
			assert_eq!(plan_running_at(&finished, idx), want, "finished at {idx}");
		}
		assert!(!plan_running_now(&finished));

		// Second plan after StopKind::End WITHOUT plan-ended (reusing slug "a") starts fresh and stays running.
		let second_without_end_marker = json!({
			"kind": "study",
			"tree": one_node.clone(),
			"messages": [
				user.clone(),
				plan_call("p1"),
				plan_result("p1", true, Some(one_node.clone())),
				call("quiz", "a"),
				end_stop("t1", "a"),
				plan_call("p2"),
				plan_result("p2", true, Some(one_node.clone())),
			],
		});
		for (idx, want) in [(0, false), (1, true), (4, false), (5, true), (6, true)] {
			assert_eq!(plan_running_at(&second_without_end_marker, idx), want, "second_without_end_marker at {idx}");
		}
		assert!(plan_running_now(&second_without_end_marker));
		let statuses_p2 = derive_plan_statuses_lh(&one_node, second_without_end_marker["messages"].items(), &HashMap::new());
		assert_eq!((statuses_p2.current.as_deref(), statuses_p2.visited.is_empty()), (None, true), "Plan 2 does not inherit Plan 1 tags");

		// Second plan after plan-ended reusing slug "a" starts fresh without inheriting Plan 1 stops or tags.
		let reused_two = json!({ "nodes": [{ "id": "a", "title": "Sets" }, { "id": "b", "title": "Maps" }], "edges": [] });
		let second_plan = json!({
			"kind": "study",
			"tree": reused_two.clone(),
			"messages": [
				user,
				plan_call("p1"),
				plan_result("p1", true, Some(one_node)),
				call("quiz", "a"),
				end_stop("t1", "a"),
				plan_ended(),
				plan_call("p2"),
				plan_result("p2", true, Some(reused_two.clone())),
				call("quiz", "b"),
				end_stop("t2", "b"),
			],
		});
		for (idx, want) in [(0, false), (1, true), (4, false), (5, false), (6, true), (7, true), (9, true)] {
			assert_eq!(plan_running_at(&second_plan, idx), want, "second_plan at {idx}");
		}
		assert!(plan_running_now(&second_plan), "Plan 2 still has node a left even though Plan 1 finished a");
		let statuses = derive_plan_statuses_lh(&reused_two, second_plan["messages"].items(), &HashMap::new());
		assert_eq!((statuses.current.as_deref(), derived_node_status(&statuses, "a")), (Some("b"), "upcoming"));
	}

	#[test]
	fn mid_plan_rewrite_keeps_prior_statuses_order_and_end_stop() {
		let tree1 = json!({
			"nodes": [
				{ "id": "n1", "title": "Sets" },
				{ "id": "n2", "title": "Maps" },
				{ "id": "n3", "title": "Groups" },
			],
			"edges": [],
		});
		let tree2 = json!({
			"nodes": [
				{ "id": "n1", "title": "Sets" },
				{ "id": "n2", "title": "Maps" },
				{ "id": "n2b", "title": "Bijections" },
				{ "id": "n3", "title": "Groups" },
			],
			"edges": [],
		});
		let user = json!({ "role": "user", "content": "Teach me" });
		let keep = json!({ "role": "custom", "customType": "keep-going", "content": "", "display": true, "details": { "stopOf": "t1", "at": "2026-11-18T10:05:00.000Z" } });
		let mut msgs = vec![
			user,
			plan_call("p1"),
			plan_result("p1", true, Some(tree1)),
			call("quiz", "n1"),
			end_stop("t1", "n1"),
			keep,
			call("quiz", "n2"),
			plan_call("p2"),
			plan_result("p2", true, Some(tree2.clone())),
		];
		let mid_record = json!({ "kind": "study", "tree": tree2.clone(), "messages": msgs.clone() });
		assert!(plan_running_now(&mid_record));
		let statuses = derive_plan_statuses_lh(&tree2, &msgs, &HashMap::new());
		assert_eq!(derived_node_status(&statuses, "n1"), "visited", "mid-plan rewrite keeps n1 visited");
		assert_eq!(derived_node_status(&statuses, "n2"), "current", "mid-plan rewrite keeps n2 current");
		assert_eq!(crate::session::plan_step_bar::skipped_node(&tree2, &msgs, "n2b"), None, "PlanOrder allows n2b after n1 and n2");
		assert_eq!(crate::session::plan_step_bar::skipped_node(&tree2, &msgs, "n3").as_deref(), Some("n2b"));

		// Finishing n2, n2b, and n3 reaches StopKind::End instead of looping back to Sets (n1).
		msgs.extend([end_stop("t2", "n2"), call("quiz", "n2b"), end_stop("t2b", "n2b"), call("quiz", "n3"), end_stop("t3", "n3")]);
		let end = crate::study::topic_end::lesson_stop(&msgs, Some(&tree2), None).unwrap();
		assert_eq!(end["kind"], json!("end"), "n1's stop from before the rewrite still counts toward completion");
		let done_record = json!({ "kind": "study", "tree": tree2, "messages": msgs });
		assert!(!plan_running_now(&done_record));
	}

	#[test]
	fn app_born_plan_distinguishes_mid_plan_rewrite_from_plan_two_after_end() {
		let user = json!({ "role": "user", "content": "Teach me" });
		let tree_two = json!({ "nodes": [{ "id": "n1", "title": "Sets" }, { "id": "n2", "title": "Maps" }], "edges": [] });
		let tree_three = json!({ "nodes": [{ "id": "n1", "title": "Sets" }, { "id": "n2", "title": "Maps" }, { "id": "n3", "title": "Groups" }], "edges": [] });

		// App-born 2-node plan rewritten mid-plan after n1 keeps n1 visited.
		let rewrite_msgs = vec![
			json!({ "role": "custom", "customType": "study-context", "content": crate::study::study::study_context_text(&[
				json!({ "id": "n1", "name": "Sets", "status": "untested", "factIds": [] }),
				json!({ "id": "n2", "name": "Maps", "status": "untested", "factIds": [] }),
			]) }),
			user.clone(),
			call("quiz", "n1"),
			end_stop("t1", "n1"),
			plan_call("p2"),
			plan_result("p2", true, Some(tree_three.clone())),
		];
		let rewrite_statuses = derive_plan_statuses_lh(&tree_three, &rewrite_msgs, &HashMap::new());
		assert_eq!(derived_node_status(&rewrite_statuses, "n1"), "current");
		assert_eq!(crate::session::plan_step_bar::skipped_node(&tree_three, &rewrite_msgs, "n2"), None);

		// App-born 1-node plan that reached StopKind::End followed by a new 2-node plan_init starts Plan 2 fresh.
		let restart_msgs = vec![
			json!({ "role": "custom", "customType": "study-context", "content": crate::study::study::study_context_text(&[
				json!({ "id": "n1", "name": "Sets", "status": "untested", "factIds": [] }),
			]) }),
			user,
			call("quiz", "n1"),
			end_stop("t1", "n1"),
			plan_call("p2"),
			plan_result("p2", true, Some(tree_two.clone())),
		];
		let restart_record = json!({ "kind": "study", "tree": tree_two.clone(), "messages": restart_msgs.clone() });
		assert!(plan_running_now(&restart_record));
		assert_eq!(crate::study::topic_end::lesson_stop(&restart_msgs, Some(&tree_two), None), None);
		let restart_statuses = derive_plan_statuses_lh(&tree_two, &restart_msgs, &HashMap::new());
		assert_eq!(derived_node_status(&restart_statuses, "n1"), "upcoming");
	}

	#[test]
	fn a_shown_opener_tags_its_question_node() {
		let tree = json!({ "nodes": [{ "id": "a" }, { "id": "b" }], "edges": [] });
		let done = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "t1", "name": "topic_done", "arguments": { "nodeId": "a" } }] });
		let messages = [call("quiz", "a"), done];
		assert_eq!(derive_plan_statuses_lh(&tree, &messages, &HashMap::new()).current.as_deref(), Some("a"));
		let shown = HashMap::from([("t1".to_owned(), "b".to_owned())]);
		let s = derive_plan_statuses_lh(&tree, &messages, &shown);
		assert_eq!((s.current.as_deref(), derived_node_status(&s, "a")), (Some("b"), "visited"));
	}
}
