//! Where a lesson stands on its plan tree, derived in one linear pass over the transcript.
//!
//! Position comes from the tagged question CALLS in the transcript, before any result arrives: the
//! latest tagged call's node is current, nodes of earlier tagged calls are visited. Only a refused
//! call (an error result) stops counting, because the learner never saw its question.

mod fold;

use std::collections::HashSet;

use gs_json::{Json, Obj};

pub(crate) use fold::{RecordScan, stop_in, topic_left_after};
use crate::messages::role::Role;
use crate::session::plan_tree::ordered_plan_ids;

/// The tools whose calls tag position.
pub(crate) const TAGGING_TOOLS: [&str; 4] = ["quiz", "explain", "write_code", "problem"];

/// The derived view the plan panel renders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanStatuses {
	/// The node the most recent tagged call is about.
	pub current: Option<String>,
	/// Nodes of earlier tagged calls.
	pub visited: HashSet<String>,
}

/// What the step bar shows: the steps it ticks, how many steps there are, the current step's
/// number and its title.
#[derive(Clone, Debug, PartialEq)]
pub struct StepBar {
	pub done: usize,
	pub total: usize,
	pub step: usize,
	/// None before the first tagged call or when the current step has no title.
	pub current_title: Option<Json>,
}

/// Single-pass derivation of a lesson's study plan lifecycle, active-plan statuses, step bar,
/// active stop card, and full-record shown openers.
#[derive(Clone, Debug)]
pub struct LessonPlanState {
	/// Whether a study plan is currently running at the end of the transcript.
	pub running: bool,
	/// Message index where the active plan began.
	active_start: usize,
	/// Message index where each plan of the chat began, oldest first. A plan rewritten while it runs
	/// and a resumed one go on as they were.
	plan_starts: Vec<usize>,
	/// Derived node statuses (`current`, `visited`) for the active plan.
	pub statuses: PlanStatuses,
	/// Active plan's newest stop card, if any.
	pub stop: Option<Json>,
	/// Every shown next-topic opener in the full record, keyed by `topicDoneCallId`.
	pub shown_openers: Obj,
	/// Step bar for the active plan, ticking visited steps plus the current topic's stop when not
	/// kept going.
	pub step_bar: Option<StepBar>,
	/// Message index of the latest `plan-ended` marker that can currently be resumed.
	pub resumable_end_index: Option<usize>,
	/// Running flag after each message index `0..messages.len()`.
	running_at: Vec<bool>,
}

impl LessonPlanState {
	/// Derives the complete plan state for a full chat record in one O(N) pass.
	pub fn derive(record: &Json) -> Self {
		let tree = record.get("tree").filter(|t| !t.is_null());
		Self::derive_parts(record["messages"].items(), tree)
	}

	/// Derives the plan state from separate `messages` and optional `tree` references in one pass.
	pub fn derive_parts(messages: &[Json], tree: Option<&Json>) -> Self {
		fold::fold_plan_state(messages, tree)
	}

	/// Whether a study plan was running at `message_index`.
	pub(crate) fn running_at(&self, message_index: usize) -> bool {
		if self.running_at.is_empty() {
			self.running
		} else {
			self.running_at[message_index.min(self.running_at.len() - 1)]
		}
	}

	/// The active plan's part of `messages`, the ones this state was derived from.
	pub fn active_messages<'a>(&self, messages: &'a [Json]) -> &'a [Json] {
		&messages[self.active_start..]
	}

	/// Which plan of the chat, counted from 0, the message at `message_index` belongs to. What stands
	/// before the first plan counts with it, and what follows an ended plan counts with that one.
	pub fn plan_at(&self, message_index: usize) -> usize {
		self.plan_starts.partition_point(|start| *start <= message_index).saturating_sub(1)
	}

	/// The tree each plan before the newest last had, oldest first, or none where the record does not
	/// hold it. `messages` are the ones this state was derived from.
	pub fn earlier_trees(&self, messages: &[Json]) -> Vec<Option<Json>> {
		let last_tree = |plan: &[usize]| messages[plan[0]..plan[1]].iter().rev().find_map(fold::written_tree).cloned();
		let mut trees: Vec<Option<Json>> = self.plan_starts.windows(2).map(last_tree).collect();
		// A plan the app wrote has its first tree in the study card only.
		if let Some(first) = trees.first_mut().filter(|tree| tree.is_none()) {
			*first = fold::scan_prelude(messages, None).app_study_tree;
		}
		trees
	}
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

/// The step bar's count: the current step's number, or the steps done while none is current.
pub fn step_position(statuses: &[&str]) -> usize {
	statuses.iter().position(|s| *s == "current").map_or_else(|| statuses.iter().filter(|s| **s == "visited").count(), |i| i + 1)
}

/// The step whose topic the lesson's `stop` finished, unless the learner kept going in it.
pub fn finished_step(stop: Option<&Json>) -> Option<&str> {
	stop.filter(|stop| !stop["keptGoing"].truthy())?["nodeId"].as_str()
}

/// Derives `StepBar` from precomputed `PlanStatuses` without rescanning the transcript.
pub(crate) fn step_bar_from_statuses(tree: &Json, derived: &PlanStatuses, finished: Option<&str>) -> StepBar {
	let order = ordered_plan_ids(tree);
	let statuses: Vec<&str> = order.iter().map(|id| derived_node_status(derived, id)).collect();
	let done = order
		.iter()
		.zip(&statuses)
		.filter(|(id, status)| match **status {
			"visited" => true,
			"current" => finished == Some(**id),
			_ => false,
		})
		.count();
	let current = derived
		.current
		.as_deref()
		.and_then(|current| tree["nodes"].as_arr()?.iter().find(|n| n["id"].str_or_empty() == current));
	StepBar {
		done,
		total: statuses.len(),
		step: step_position(&statuses),
		current_title: current.and_then(|node| node["title"].as_str().filter(|t| !t.is_empty())).map(Json::from),
	}
}

/// A `plan_init` result that saved its tree.
pub(super) fn is_plan_written(message: &Json) -> bool {
	Role::ToolResult.is(message) && message["toolName"].as_str() == Some("plan_init") && message["details"]["ok"] == Json::Bool(true)
}

/// Whether `record` holds a plan: a non-empty plan tree or a succeeded `plan_init` result.
pub(crate) fn has_plan(record: &Json) -> bool {
	!record["tree"]["nodes"].items().is_empty() || record["messages"].items().iter().any(is_plan_written)
}

/// Whether a study plan is currently running in `record`.
pub fn plan_running_now(record: &Json) -> bool {
	LessonPlanState::derive(record).running
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::messages::lesson_markers::{PLAN_ENDED, PLAN_RESUMED};

	fn plan_running_at(record: &Json, message_index: usize) -> bool {
		LessonPlanState::derive(record).running_at(message_index)
	}

	fn statuses_of(tree: &Json, messages: &[Json]) -> PlanStatuses {
		LessonPlanState::derive_parts(messages, Some(tree)).statuses
	}

	fn call(name: &str, node: &str) -> Json {
		json!({ "role": "assistant", "content": [{ "type": "toolCall", "name": name, "arguments": { "nodeId": node } }] })
	}

	#[test]
	fn latest_tag_is_current_and_earlier_ones_visited() {
		let tree = json!({ "nodes": [{ "id": "a" }, { "id": "b" }, { "id": "c" }], "edges": [] });
		let messages = [call("quiz", "a"), call("quiz", "a"), call("explain", "b"), call("quiz", "zzz"), call("read", "c"), call("problem", "a")];
		let s = statuses_of(&tree, &messages);
		assert_eq!(s.current.as_deref(), Some("a"));
		assert_eq!(derived_node_status(&s, "a"), "current");
		assert_eq!(derived_node_status(&s, "b"), "visited");
		assert_eq!(derived_node_status(&s, "c"), "upcoming");
		assert!(statuses_of(&tree, &[]).current.is_none());
	}

	#[test]
	fn a_code_question_moves_the_plan_like_any_other() {
		let tree = json!({ "nodes": [{ "id": "a" }, { "id": "b" }], "edges": [] });
		let s = statuses_of(&tree, &[call("quiz", "a"), call("write_code", "b")]);
		assert_eq!(derived_node_status(&s, "a"), "visited");
		assert_eq!(derived_node_status(&s, "b"), "current");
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

	fn plan_resumed() -> Json {
		json!({ "role": "custom", "customType": PLAN_RESUMED, "content": "[Plan resumed]", "display": false, "details": {} })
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

		let plain = json!({ "kind": "study", "messages": [user.clone(), quiz.clone()] });
		assert!(!plan_running_at(&plain, 0));
		assert!(!plan_running_at(&plain, 1));
		assert!(!plan_running_now(&plain));

		let later_plan = json!({
			"kind": "study",
			"tree": one_node.clone(),
			"messages": [user.clone(), quiz.clone(), plan_call("p1"), plan_result("p1", true, None)],
		});
		let later_state = LessonPlanState::derive(&later_plan);
		for (idx, want) in [(0, false), (1, false), (2, true), (3, true)] {
			assert_eq!(later_state.running_at(idx), want, "later_plan at {idx}");
		}
		assert!(later_state.running);
		assert!(has_plan(&later_plan));

		let failed = json!({
			"kind": "study",
			"messages": [user.clone(), plan_call("p1"), plan_result("p1", false, None)],
		});
		assert!(!plan_running_at(&failed, 1));
		assert!(!plan_running_now(&failed));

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

		let app_born_empty = json!({ "kind": "study", "tree": one_node, "messages": [] });
		assert!(plan_running_at(&app_born_empty, 0));
		assert!(plan_running_now(&app_born_empty));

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
		let statuses_p2 = statuses_of(&one_node, second_without_end_marker["messages"].items());
		assert_eq!((statuses_p2.current.as_deref(), statuses_p2.visited.is_empty()), (None, true), "Plan 2 does not inherit Plan 1 tags");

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
		let statuses = statuses_of(&reused_two, second_plan["messages"].items());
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
		let statuses = statuses_of(&tree2, &msgs);
		assert_eq!(derived_node_status(&statuses, "n1"), "visited", "mid-plan rewrite keeps n1 visited");
		assert_eq!(derived_node_status(&statuses, "n2"), "current", "mid-plan rewrite keeps n2 current");
		assert_eq!(crate::session::plan_step_bar::skipped_node(&tree2, &msgs, "n2b"), None, "PlanOrder allows n2b after n1 and n2");
		assert_eq!(crate::session::plan_step_bar::skipped_node(&tree2, &msgs, "n3").as_deref(), Some("n2b"));

		msgs.extend([end_stop("t2", "n2"), call("quiz", "n2b"), end_stop("t2b", "n2b"), call("quiz", "n3"), end_stop("t3", "n3")]);
		let end = crate::study::topic_end::lesson_stop(&msgs, Some(&tree2)).unwrap();
		assert_eq!(end["kind"], json!("end"), "n1's stop from before the rewrite still counts toward completion");
		let done_record = json!({ "kind": "study", "tree": tree2, "messages": msgs });
		assert!(!plan_running_now(&done_record));
	}

	#[test]
	fn app_born_plan_distinguishes_mid_plan_rewrite_from_plan_two_after_end() {
		let user = json!({ "role": "user", "content": "Teach me" });
		let tree_two = json!({ "nodes": [{ "id": "n1", "title": "Sets" }, { "id": "n2", "title": "Maps" }], "edges": [] });
		let tree_three = json!({ "nodes": [{ "id": "n1", "title": "Sets" }, { "id": "n2", "title": "Maps" }, { "id": "n3", "title": "Groups" }], "edges": [] });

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
		let rewrite_statuses = statuses_of(&tree_three, &rewrite_msgs);
		assert_eq!(derived_node_status(&rewrite_statuses, "n1"), "current");
		assert_eq!(crate::session::plan_step_bar::skipped_node(&tree_three, &rewrite_msgs, "n2"), None);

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
		assert_eq!(crate::study::topic_end::lesson_stop(&restart_msgs, Some(&tree_two)), None);
		let restart_statuses = statuses_of(&tree_two, &restart_msgs);
		assert_eq!(derived_node_status(&restart_statuses, "n1"), "upcoming");
	}

	#[test]
	fn single_pass_derive_returns_all_fields_consistently_including_refused_move_past() {
		let tree = json!({ "nodes": [{ "id": "a", "title": "Sets" }], "edges": [] });
		let messages = vec![
			json!({ "role": "user", "content": "Go" }),
			plan_call("p1"),
			plan_result("p1", true, Some(tree.clone())),
			call("quiz", "a"),
			end_stop("t1", "a"),
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q_refused", "name": "quiz", "arguments": { "nodeId": "other" } }] }),
			json!({ "role": "toolResult", "toolCallId": "q_refused", "toolName": "quiz", "isError": true }),
		];
		let record = json!({ "kind": "study", "tree": tree, "messages": messages });
		let state = LessonPlanState::derive(&record);
		assert!(has_plan(&record));
		assert!(!state.running);
		assert_eq!(state.active_start, 1);
		assert_eq!(state.statuses.current.as_deref(), Some("a"));
		assert_eq!(state.stop.as_ref().and_then(|s| s["kind"].as_str()), Some("end"));
		assert_eq!(state.step_bar.as_ref().map(|b| (b.done, b.total, b.step)), Some((1, 1, 1)));
		assert_eq!(state.resumable_end_index, None, "naturally completed plan is not resumable");
	}

	#[test]
	fn a_refused_call_leaves_its_step_open() {
		let tree = json!({ "nodes": [{ "id": "a", "title": "Sets" }, { "id": "b", "title": "Maps" }, { "id": "c", "title": "Groups" }, { "id": "d", "title": "Rings" }], "edges": [] });
		let quiz = |id: &str, node: &str| json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": id, "name": "quiz", "arguments": { "nodeId": node } }] });
		let result = |id: &str, is_error: bool| json!({ "role": "toolResult", "toolCallId": id, "toolName": "quiz", "isError": is_error });
		let mut messages = vec![plan_call("p1"), plan_result("p1", true, Some(tree.clone())), quiz("q1", "a"), result("q1", false), quiz("q2", "c")];
		assert_eq!(statuses_of(&tree, &messages).current.as_deref(), Some("c"), "a call with no result yet counts");

		messages.push(result("q2", true));
		assert_eq!(statuses_of(&tree, &messages).current.as_deref(), Some("a"));

		messages.extend([quiz("q3", "b"), result("q3", false)]);
		let statuses = statuses_of(&tree, &messages);
		assert_eq!((derived_node_status(&statuses, "b"), derived_node_status(&statuses, "c")), ("current", "upcoming"));
		assert_eq!(crate::session::plan_step_bar::skipped_node(&tree, &messages, "d").as_deref(), Some("c"));
		let three = json!({ "nodes": [{ "id": "a", "title": "Sets" }, { "id": "b", "title": "Maps" }, { "id": "c", "title": "Groups" }], "edges": [] });
		assert!(topic_left_after(&messages, &three, "b"), "the refused step is still to teach");
	}

	#[test]
	fn a_message_belongs_to_the_plan_it_was_taught_under() {
		let tree = |title: &str| json!({ "nodes": [{ "id": "a", "title": title }], "edges": [] });
		let newest = tree("Maps");
		let messages = [
			json!({ "role": "user", "content": "Teach me" }),
			plan_call("p1"),
			plan_result("p1", true, Some(tree("Sets"))),
			plan_call("p2"),
			plan_result("p2", true, Some(tree("Sets, rewritten while it runs"))),
			plan_ended(),
			plan_resumed(),
			call("quiz", "a"),
			plan_ended(),
			call("quiz", "a"),
			plan_call("p3"),
			plan_result("p3", true, Some(newest.clone())),
		];
		let state = LessonPlanState::derive_parts(&messages, Some(&newest));
		let plans: Vec<usize> = (0..messages.len()).map(|at| state.plan_at(at)).collect();
		assert_eq!(plans, [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1]);
		assert_eq!(state.earlier_trees(&messages), [Some(tree("Sets, rewritten while it runs"))]);

		let card = crate::study::study::study_context_text(&[json!({ "id": "a", "name": "Sets", "status": "untested", "factIds": [] })]);
		let app_born = [
			json!({ "role": "custom", "customType": "study-context", "content": card }),
			call("quiz", "a"),
			plan_ended(),
			plan_call("p1"),
			plan_result("p1", true, Some(newest.clone())),
		];
		let earlier = |messages: &[Json]| LessonPlanState::derive_parts(messages, Some(&newest)).earlier_trees(messages);
		assert_eq!(earlier(&app_born), [Some(tree("Sets"))], "the study card holds the first plan the app wrote");
		assert_eq!(earlier(&app_born[1..]), [None], "the newest plan's tree is not the old one's");
	}

	#[test]
	fn plan_resumed_restores_paused_progress_across_free_chat_and_multiple_cycles() {
		let tree = json!({
			"nodes": [
				{ "id": "a", "title": "Sets" },
				{ "id": "b", "title": "Maps" },
				{ "id": "c", "title": "Groups" },
			],
			"edges": [],
		});
		let free_user = json!({ "role": "user", "content": "Quick side question" });
		let free_reply = json!({ "role": "assistant", "content": [{ "type": "text", "text": "Here is the answer." }] });
		let free_quiz = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "qf", "name": "quiz", "arguments": { "question": "Free?" } }] });

		// 1. End -> free chat -> Resume restores exact step, visited, stays, done, active_start.
		let ended_record = json!({
			"kind": "study",
			"tree": tree.clone(),
			"messages": [
				json!({ "role": "user", "content": "Teach me" }),
				plan_call("p1"),
				plan_result("p1", true, Some(tree.clone())),
				call("quiz", "a"),
				end_stop("t1", "a"),
				call("quiz", "b"),
				plan_ended(),
				free_user.clone(),
				free_reply.clone(),
				free_quiz.clone(),
			],
		});
		let ended_state = LessonPlanState::derive(&ended_record);
		assert!(!ended_state.running);
		assert_eq!(ended_state.resumable_end_index, Some(6));
		assert_eq!(ended_state.stop, None);

		let mut resumed_msgs = ended_record["messages"].as_arr().unwrap().clone();
		resumed_msgs.push(plan_resumed());
		let resumed_record = json!({ "kind": "study", "tree": tree.clone(), "messages": resumed_msgs.clone() });
		let resumed_state = LessonPlanState::derive(&resumed_record);
		assert!(resumed_state.running);
		assert_eq!(resumed_state.resumable_end_index, None);
		assert_eq!(resumed_state.active_start, 1);
		assert_eq!(resumed_state.statuses.current.as_deref(), Some("b"));
		assert_eq!(derived_node_status(&resumed_state.statuses, "a"), "visited");
		assert_eq!(derived_node_status(&resumed_state.statuses, "b"), "current");
		assert_eq!(derived_node_status(&resumed_state.statuses, "c"), "upcoming");
		assert_eq!(resumed_state.step_bar.as_ref().map(|b| (b.done, b.total, b.step)), Some((1, 3, 2)));
		assert_eq!(resumed_state.step_bar.as_ref().and_then(|b| b.current_title.as_ref()).and_then(Json::as_str), Some("Maps"));

		// 2. Second end/resume cycle preserves earlier progress plus new progress.
		resumed_msgs.push(call("quiz", "c"));
		let second_end_idx = resumed_msgs.len();
		resumed_msgs.push(plan_ended());
		let ended_again = LessonPlanState::derive(&json!({ "kind": "study", "tree": tree.clone(), "messages": resumed_msgs.clone() }));
		assert!(!ended_again.running);
		assert_eq!(ended_again.resumable_end_index, Some(second_end_idx), "only the latest plan-ended is resumable");
		resumed_msgs.push(plan_resumed());
		let resumed_again = LessonPlanState::derive(&json!({ "kind": "study", "tree": tree.clone(), "messages": resumed_msgs.clone() }));
		assert!(resumed_again.running);
		assert_eq!(resumed_again.resumable_end_index, None);
		assert_eq!(resumed_again.statuses.current.as_deref(), Some("c"));
		assert_eq!(derived_node_status(&resumed_again.statuses, "a"), "visited");
		assert_eq!(derived_node_status(&resumed_again.statuses, "b"), "visited");

		// 3. New plan_init clears paused state and resumable_end_index.
		let mut replaced_msgs = ended_record["messages"].as_arr().unwrap().clone();
		replaced_msgs.extend([plan_call("p2"), plan_result("p2", true, Some(tree.clone()))]);
		let replaced = LessonPlanState::derive(&json!({ "kind": "study", "tree": tree.clone(), "messages": replaced_msgs }));
		assert!(replaced.running);
		assert_eq!(replaced.resumable_end_index, None);
		assert_eq!(replaced.statuses.current, None, "replacement plan starts fresh");

		// 4. Natural end stop followed by plan-ended is NOT resumable.
		let one_node = json!({ "nodes": [{ "id": "a", "title": "Sets" }], "edges": [] });
		let finished_then_ended = json!({
			"kind": "study",
			"tree": one_node.clone(),
			"messages": [
				json!({ "role": "user", "content": "Go" }),
				plan_call("p1"),
				plan_result("p1", true, Some(one_node)),
				call("quiz", "a"),
				end_stop("t1", "a"),
				plan_ended(),
				plan_resumed(),
			],
		});
		let finished_state = LessonPlanState::derive(&finished_then_ended);
		assert!(!finished_state.running, "completed plan cannot be resumed");
		assert_eq!(finished_state.resumable_end_index, None);
	}
}
