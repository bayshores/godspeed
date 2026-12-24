//! Single-pass transcript fold for `LessonPlanState`, active stops, and shown openers.

use std::collections::{HashMap, HashSet};

use gs_json::{Json, Obj, json};

use super::{LessonPlanState, PlanStatuses, StepBar, TAGGING_TOOLS, finished_step, is_plan_written, step_bar_from_statuses};
use crate::contracts::chat::TOPIC_DONE_TOOL;
use crate::messages::lesson_markers::{PLAN_ENDED, PLAN_RESUMED};
use crate::messages::native_messages::PRACTICE_CONCLUDE_TOOL;
use crate::messages::role::{Role, is_custom, is_ok_tool_result};
use crate::messages::tool_calls;
use crate::session::plan_tree::ordered_plan_ids;
use crate::study::study::{NO_TOPICS_PREFIX, study_context_tree};

/// A stop in the record and the call carrying it.
pub(crate) struct StopRecord<'a> {
	pub stop_of: &'a str,
	pub stop: &'a Json,
	pub node_id: Option<String>,
}

/// Formats one stop payload (`kind`, `at`, `nodeId`, `stopOf`, `next`, `activeMinutes`,
/// `keptGoing`).
fn stop_json(stop: &StopRecord<'_>, kind: &str, next: Json, kept_going: bool) -> Json {
	json!({
		"kind": kind,
		"at": stop.stop["at"].clone(),
		"nodeId": stop.node_id.clone(),
		"stopOf": stop.stop_of,
		"next": next,
		"activeMinutes": stop.stop["activeMinutes"].clone(),
		"keptGoing": kept_going,
	})
}

/// A stored `topic_done` result with an opener, and the topic stop it follows.
pub(crate) struct StoredOpener<'a> {
	pub id: &'a str,
	pub details: &'a Json,
	pub quiz: &'a Json,
	pub stop_of: Option<&'a str>,
}

/// The topic stop a result's details carry, when well formed. A long problem's stop in an older
/// record is no stop any more: the lesson goes on past it.
pub(crate) fn stop_in(result: &Json) -> Option<&Json> {
	let stop = &result["details"]["stop"];
	let formed = stop["at"].as_str().is_some() && stop["activeMinutes"].as_f64().is_some() && stop["nodeId"].as_str().is_some();
	(formed && stop["kind"].as_str() == Some("topic")).then_some(stop)
}

/// Single-pass accumulator of tool calls, stops, `keep-going` markers, move-past tagging calls,
/// and openers over a slice.
#[derive(Default)]
pub(crate) struct RecordScan<'a> {
	pub calls: HashMap<&'a str, &'a Json>,
	pub stops: Vec<StopRecord<'a>>,
	last_topic_stop_by_node: HashMap<&'a str, &'a str>,
	pub kept: HashSet<&'a str>,
	tags_after_last_stop: Vec<(Option<&'a str>, &'a str)>,
	refused_after_last_stop: HashSet<&'a str>,
	stored_openers: Vec<StoredOpener<'a>>,
	first_opener_answers: HashMap<&'a str, (&'a Json, &'a Json)>,
}

impl<'a> RecordScan<'a> {
	/// Scans `messages` in one linear pass.
	pub(crate) fn scan(messages: &'a [Json]) -> Self {
		let mut acc = Self::default();
		for m in messages {
			acc.feed(m);
		}
		acc
	}

	fn clear(&mut self) {
		self.calls.clear();
		self.stops.clear();
		self.last_topic_stop_by_node.clear();
		self.kept.clear();
		self.tags_after_last_stop.clear();
		self.refused_after_last_stop.clear();
		self.stored_openers.clear();
		self.first_opener_answers.clear();
	}

	/// Feeds one message. Returns `(added_stop, newly_shown_opener_node, refused_after_stop)`.
	fn feed(&mut self, m: &'a Json) -> (bool, Option<(&'a str, &'a str)>, bool) {
		match Role::of(m) {
			Some(Role::Assistant) => {
				for block in tool_calls(m) {
					self.calls.insert(block["id"].str_or_empty(), &block["arguments"]);
					if !self.stops.is_empty()
						&& block["name"].as_str().is_some_and(|n| TAGGING_TOOLS.contains(&n))
						&& let Some(node_id) = block["arguments"]["nodeId"].as_str()
					{
						self.tags_after_last_stop.push((block["id"].as_str(), node_id));
					}
				}
				(false, None, false)
			}
			Some(Role::ToolResult) => {
				if m["isError"].truthy() {
					let refused = !self.stops.is_empty()
						&& m["toolCallId"].as_str().is_some_and(|id| self.refused_after_last_stop.insert(id));
					(false, None, refused)
				} else {
					let (added, opener) = self.feed_tool_result(m);
					(added, opener, false)
				}
			}
			Some(Role::Custom) => {
				if is_custom(m, "keep-going") {
					if let Some(stop_of) = m["details"]["stopOf"].as_str() {
						self.kept.insert(stop_of);
					}
				} else if is_custom(m, "opener-answer")
					&& let Some(id) = m["details"]["topicDoneCallId"].as_str()
				{
					self.first_opener_answers.entry(id).or_insert((&m["details"]["answer"], &m["timestamp"]));
				}
				(false, None, false)
			}
			_ => (false, None, false),
		}
	}

	fn feed_tool_result(&mut self, m: &'a Json) -> (bool, Option<(&'a str, &'a str)>) {
		let id = m["toolCallId"].str_or_empty();
		if !matches!(m["toolName"].as_str(), Some(PRACTICE_CONCLUDE_TOOL | TOPIC_DONE_TOOL)) {
			return (false, None);
		}
		// Check stored opener BEFORE inserting `m`'s own stop so `last_topic_stop_by_node`
		// strictly reflects stops earlier in the transcript.
		let mut shown_opener = None;
		if m["toolName"].as_str() == Some(TOPIC_DONE_TOOL) {
			let details = &m["details"];
			if details["part"].as_str() == Some("topic_done") && details.as_obj().is_some() {
				let args = self.calls.get(id).copied().unwrap_or(&Json::Null);
				let quiz = &args["opener"]["quiz"];
				if quiz.as_obj().is_some() {
					let stop_of = if details["stop"].truthy() {
						Some(id)
					} else {
						args["nodeId"].as_str().and_then(|n| self.last_topic_stop_by_node.get(n).copied())
					};
					// It shows as soon as it is stored: the learner answers it to go on.
					if stop_of.is_some()
						&& let Some(node) = quiz["nodeId"].as_str()
					{
						shown_opener = Some((id, node));
					}
					self.stored_openers.push(StoredOpener { id, details, quiz, stop_of });
				}
			}
		}
		let mut added_stop = false;
		if let Some(stop) = stop_in(m) {
			let node = stop["nodeId"].str_or_empty();
			self.last_topic_stop_by_node.insert(node, id);
			self.stops.push(StopRecord { stop_of: id, stop, node_id: Some(node.to_owned()) });
			self.tags_after_last_stop.clear();
			self.refused_after_last_stop.clear();
			added_stop = true;
		}
		(added_stop, shown_opener)
	}

	/// Whether the newest stop was kept going directly or passed by a later non-refused tagging
	/// call on another topic.
	pub(crate) fn is_last_stop_kept_going(&self) -> bool {
		let Some(last) = self.stops.last() else { return false };
		if self.kept.contains(last.stop_of) {
			return true;
		}
		let Some(stop_node) = last.node_id.as_deref() else { return false };
		self.tags_after_last_stop
			.iter()
			.any(|(id, node)| *node != stop_node && !id.is_some_and(|id| self.refused_after_last_stop.contains(id)))
	}

	/// Materializes `{ topicDoneCallId -> { topicDoneCallId, lead?, quiz, answer? } }` for every
	/// stored opener that follows a topic stop.
	pub(crate) fn shown_openers(&self) -> Obj {
		let mut out = Obj::new();
		for stored in self.stored_openers.iter().filter(|o| o.stop_of.is_some()) {
			let mut opener = Obj::new();
			opener.insert("topicDoneCallId", stored.id);
			if let Some(lead) = stored.details["lead"].as_str() {
				opener.insert("lead", lead);
			}
			opener.insert("quiz", stored.quiz.clone());
			if let Some((answer, timestamp)) = self.first_opener_answers.get(stored.id) {
				opener.insert("answer", json!({ "answer": (*answer).clone(), "timestamp": (*timestamp).clone() }));
			}
			out.insert(stored.id, opener);
		}
		out
	}
}

/// Cached node ids, learning order, and last-wins titles for one non-empty plan tree.
struct TreeIndex<'a> {
	ptr: *const Json,
	ids: HashSet<&'a str>,
	order: Vec<&'a str>,
	titles: HashMap<&'a str, &'a Json>,
}

impl<'a> TreeIndex<'a> {
	fn new(tree: &'a Json) -> Self {
		let nodes = tree["nodes"].items();
		let ids = nodes.iter().filter_map(|n| n["id"].as_str()).collect();
		let order = ordered_plan_ids(tree);
		let titles = nodes.iter().filter_map(|n| Some((n["id"].as_str()?, &n["title"]))).collect();
		Self { ptr: std::ptr::from_ref(tree), ids, order, titles }
	}
}

enum TagEntry<'a> {
	/// A tagging call: its id and its node.
	Direct(Option<&'a str>, &'a str),
	Opener(&'a str),
}

struct ActivePlan<'a> {
	start: usize,
	scan: RecordScan<'a>,
	ended_topic_nodes: HashSet<&'a str>,
	opener_nodes: HashMap<&'a str, &'a str>,
	tag_entries: Vec<TagEntry<'a>>,
	stays: Vec<&'a str>,
	visited: HashSet<&'a str>,
	tree_index: Option<TreeIndex<'a>>,
}

impl<'a> ActivePlan<'a> {
	fn new(tree: Option<&'a Json>) -> Self {
		Self {
			start: 0,
			scan: RecordScan::default(),
			ended_topic_nodes: HashSet::new(),
			opener_nodes: HashMap::new(),
			tag_entries: Vec::new(),
			stays: Vec::new(),
			visited: HashSet::new(),
			tree_index: tree.filter(|t| !t["nodes"].items().is_empty()).map(TreeIndex::new),
		}
	}

	fn reset(&mut self, start: usize, tree: Option<&'a Json>) {
		self.start = start;
		self.scan.clear();
		self.ended_topic_nodes.clear();
		self.opener_nodes.clear();
		self.tag_entries.clear();
		self.stays.clear();
		self.visited.clear();
		self.set_tree(tree);
	}

	fn set_tree(&mut self, tree: Option<&'a Json>) {
		self.tree_index = tree.filter(|t| !t["nodes"].items().is_empty()).map(TreeIndex::new);
	}

	fn same_tree(&self, tree: &Json) -> bool {
		self.tree_index.as_ref().is_some_and(|idx| std::ptr::eq(idx.ptr, tree))
	}

	fn current_node(&self) -> Option<&'a str> {
		self.stays.last().copied()
	}

	fn push_stay(&mut self, node_id: &'a str) -> bool {
		let Some(tree) = &self.tree_index else { return false };
		if !tree.ids.contains(node_id) || self.stays.last() == Some(&node_id) {
			return false;
		}
		if let Some(&prev) = self.stays.last() {
			self.visited.insert(prev);
		}
		self.stays.push(node_id);
		true
	}

	fn rebuild_stays(&mut self) {
		self.stays.clear();
		self.visited.clear();
		let Some(tree) = &self.tree_index else { return };
		for entry in &self.tag_entries {
			let node = match *entry {
				TagEntry::Direct(_, node) => Some(node),
				TagEntry::Opener(id) => self.opener_nodes.get(id).copied(),
			};
			let Some(node_id) = node.filter(|id| tree.ids.contains(id)) else { continue };
			if self.stays.last() != Some(&node_id) {
				if let Some(&prev) = self.stays.last() {
					self.visited.insert(prev);
				}
				self.stays.push(node_id);
			}
		}
	}

	/// Feeds one message into the active plan; returns true if end-stop state may have changed.
	fn feed(&mut self, m: &'a Json) -> bool {
		match Role::of(m) {
			Some(Role::Assistant) => self.feed_assistant(m),
			Some(Role::ToolResult) => self.feed_tool_result(m),
			// Keep going only passes the stop; its opener is shown already.
			Some(Role::Custom) if is_custom(m, "keep-going") => {
				self.scan.feed(m);
				false
			}
			_ => false,
		}
	}

	fn feed_assistant(&mut self, m: &'a Json) -> bool {
		self.scan.feed(m);
		let mut check_end = false;
		for block in tool_calls(m) {
			if block["name"].as_str().is_some_and(|n| TAGGING_TOOLS.contains(&n)) {
				let Some(node_id) = block["arguments"]["nodeId"].as_str() else { continue };
				self.tag_entries.push(TagEntry::Direct(block["id"].as_str(), node_id));
				if self.push_stay(node_id) {
					check_end = true;
				}
			} else if let Some(id) = block["id"].as_str() {
				self.tag_entries.push(TagEntry::Opener(id));
				if let Some(&node_id) = self.opener_nodes.get(id)
					&& self.push_stay(node_id)
				{
					check_end = true;
				}
			}
		}
		check_end
	}

	/// Takes a refused tagging call back out: the learner never saw its question.
	fn drop_refused(&mut self, m: &Json) -> bool {
		let Some(refused) = m["toolCallId"].as_str().filter(|_| m["isError"].truthy()) else { return false };
		let Some(at) = self.tag_entries.iter().rposition(|entry| matches!(entry, TagEntry::Direct(Some(id), _) if *id == refused)) else { return false };
		self.tag_entries.remove(at);
		self.rebuild_stays();
		true
	}

	fn feed_tool_result(&mut self, m: &'a Json) -> bool {
		let (added_stop, shown_opener, refused_after_stop) = self.scan.feed(m);
		if self.drop_refused(m) || refused_after_stop {
			return true;
		}
		let mut check_end = false;
		if let Some((id, node)) = shown_opener
			&& self.opener_nodes.insert(id, node).is_none()
		{
			self.rebuild_stays();
			check_end = true;
		}
		if added_stop {
			if let Some(last) = self.scan.stops.last()
				&& last.stop["kind"].as_str() == Some("topic")
				&& let Some(node) = last.stop["nodeId"].as_str()
			{
				self.ended_topic_nodes.insert(node);
			}
			check_end = true;
		}
		check_end
	}

	fn has_uncontinued_end_stop(&self) -> bool {
		let Some(tree) = &self.tree_index else { return false };
		let Some(last) = self.scan.stops.last() else { return false };
		if last.stop["kind"].as_str() != Some("topic") {
			return false;
		}
		let Some(node_id) = last.stop["nodeId"].as_str() else { return false };
		if self.scan.is_last_stop_kept_going() {
			return false;
		}
		next_topic_title(tree, node_id, &self.ended_topic_nodes, self.current_node(), &self.visited).is_none()
	}

	fn to_statuses(&self) -> PlanStatuses {
		PlanStatuses {
			current: self.current_node().map(str::to_owned),
			visited: self.visited.iter().map(|s| (*s).to_owned()).collect(),
		}
	}

	fn build_stop(&self, fallback_tree: Option<&Json>) -> Option<Json> {
		let last = self.scan.stops.last()?;
		let mut kind = last.stop["kind"].str_or_empty();
		let mut next = Json::Null;
		if fallback_tree.is_some()
			&& let (Some(idx), Some(node_id)) = (&self.tree_index, last.node_id.as_deref())
		{
			match next_topic_title(idx, node_id, &self.ended_topic_nodes, self.current_node(), &self.visited) {
				Some(title) => next = title,
				None => kind = "end",
			}
		}
		Some(stop_json(last, kind, next, self.scan.is_last_stop_kept_going()))
	}
}

/// Whether a topic of `tree` is still open once `done` ends, counted as the stop's "next" is.
pub(crate) fn topic_left_after(messages: &[Json], tree: &Json, done: &str) -> bool {
	let state = fold_plan_state(messages, Some(tree));
	let scan = RecordScan::scan(state.active_messages(messages));
	let ended: HashSet<&str> = scan.stops.iter().filter_map(|s| s.node_id.as_deref()).collect();
	let visited: HashSet<&str> = state.statuses.visited.iter().map(String::as_str).collect();
	next_topic_title(&TreeIndex::new(tree), done, &ended, state.statuses.current.as_deref(), &visited).is_some()
}

/// First open topic after `node_id` in learning order (wrapping before `node_id`), or none.
fn next_topic_title(tree: &TreeIndex<'_>, node_id: &str, ended_stops: &HashSet<&str>, current: Option<&str>, visited: &HashSet<&str>) -> Option<Json> {
	let open = |id: &&str| *id != node_id && !ended_stops.contains(id) && !(visited.contains(id) && current != Some(*id));
	let id = match tree.order.iter().position(|id| *id == node_id) {
		Some(at) => tree.order[at + 1..].iter().copied().find(open).or_else(|| tree.order[..at].iter().copied().find(open)),
		None => tree.order.iter().copied().find(open),
	}?;
	let title = tree.titles.get(id)?;
	(!title.is_null()).then(|| (*title).clone())
}

/// Whether `messages[..before]` already contains plan activity (a `plan-ended` marker, a tagged
/// question or problem with a non-empty `nodeId`, a `topic_done` result, or a topic-ending
/// conclude). Keeps legacy tree-only records from losing `born_with_tree` when a later `plan_init`
/// writes a second plan.
fn has_plan_activity_before(messages: &[Json], before: usize) -> bool {
	messages[..before].iter().any(|m| {
		is_custom(m, PLAN_ENDED)
			|| is_custom(m, PLAN_RESUMED)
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

/// The tree a succeeded `plan_init` result saved, when it holds one.
pub(super) fn written_tree(message: &Json) -> Option<&Json> {
	message["details"].get("tree").filter(|tree| is_plan_written(message) && !tree["nodes"].items().is_empty())
}

/// Pre-scan of succeeded `plan_init` results and opening study-context cards.
pub(super) struct PlanPrelude<'a> {
	succeeded: HashMap<&'a str, Option<&'a Json>>,
	born_with_tree: bool,
	pub(super) app_study_tree: Option<Json>,
}

pub(super) fn scan_prelude<'a>(messages: &'a [Json], fallback_tree: Option<&'a Json>) -> PlanPrelude<'a> {
	let mut succeeded: HashMap<&'a str, Option<&'a Json>> = HashMap::new();
	for m in messages.iter().filter(|m| is_plan_written(m)) {
		if let Some(id) = m["toolCallId"].as_str() {
			succeeded.insert(id, written_tree(m).or(fallback_tree));
		}
	}
	let (mut has_no_topics_card, mut has_app_study_card, mut app_study_tree) = (false, false, None);
	for m in messages.iter().take_while(|m| !Role::User.is(m)) {
		if is_custom(m, "study-context") {
			let content = m["content"].str_or_empty();
			if content.starts_with(NO_TOPICS_PREFIX) {
				has_no_topics_card = true;
			} else {
				has_app_study_card = true;
			}
			if app_study_tree.is_none() {
				app_study_tree = study_context_tree(content);
			}
		}
	}
	let first_plan_at = messages.iter().position(|m| {
		is_plan_written(m)
			|| (Role::Assistant.is(m)
				&& tool_calls(m).any(|c| c["name"].as_str() == Some("plan_init") && c["id"].as_str().is_some_and(|id| succeeded.contains_key(id))))
	});
	let born_with_tree = has_app_study_card
		|| (!has_no_topics_card
			&& match first_plan_at {
				None => fallback_tree.is_some(),
				Some(at) => has_plan_activity_before(messages, at),
			});
	PlanPrelude { succeeded, born_with_tree, app_study_tree }
}

/// Derives `LessonPlanState` in one linear pass over `messages`.
pub(super) fn fold_plan_state(messages: &[Json], fallback_tree: Option<&Json>) -> LessonPlanState {
	let fallback_tree = fallback_tree.filter(|t| !t["nodes"].items().is_empty());
	let prelude = scan_prelude(messages, fallback_tree);
	if messages.is_empty() {
		let statuses = PlanStatuses::default();
		let step_bar = fallback_tree.map(|t| step_bar_from_statuses(t, &statuses, None));
		return LessonPlanState {
			running: prelude.born_with_tree,
			active_start: 0,
			plan_starts: Vec::new(),
			statuses,
			stop: None,
			shown_openers: Obj::new(),
			step_bar,
			resumable_end_index: None,
			running_at: Vec::new(),
		};
	}

	let initial_tree = if prelude.born_with_tree { prelude.app_study_tree.as_ref().or(fallback_tree) } else { None };
	let mut running = prelude.born_with_tree;
	let mut plan_starts = if running { vec![0] } else { Vec::new() };
	let mut active = ActivePlan::new(initial_tree);
	let mut paused: Option<ActivePlan<'_>> = None;
	let mut resumable_end_index: Option<usize> = None;
	let mut full = RecordScan::default();
	let mut running_at = Vec::with_capacity(messages.len());

	for (i, m) in messages.iter().enumerate() {
		let plan_tree = if Role::Assistant.is(m) {
			tool_calls(m)
				.filter(|c| c["name"].as_str() == Some("plan_init"))
				.find_map(|c| c["id"].as_str().and_then(|id| prelude.succeeded.get(id).copied()))
		} else if is_plan_written(m) {
			Some(written_tree(m).or(fallback_tree))
		} else {
			None
		};
		let mut tree_changed = false;
		if let Some(tree) = plan_tree {
			paused = None;
			resumable_end_index = None;
			if !running {
				plan_starts.push(i);
				active.reset(i, tree);
				tree_changed = true;
			} else if let Some(tree) = tree
				&& !active.same_tree(tree)
			{
				active.set_tree(Some(tree));
				active.rebuild_stays();
				tree_changed = true;
			}
			running = true;
		} else if is_custom(m, PLAN_ENDED) {
			if running {
				paused = Some(std::mem::replace(&mut active, ActivePlan::new(None)));
				active.start = i + 1;
				running = false;
				resumable_end_index = Some(i);
			} else {
				active.reset(i + 1, None);
			}
			running_at.push(false);
			continue;
		} else if is_custom(m, PLAN_RESUMED) {
			if !running && let Some(prev) = paused.take() {
				active = prev;
				running = true;
				resumable_end_index = None;
			}
			running_at.push(running);
			continue;
		}
		full.feed(m);
		let active_changed = active.feed(m);
		if running && (tree_changed || active_changed) && active.has_uncontinued_end_stop() {
			running = false;
		}
		running_at.push(running);
	}

	if let Some(tree) = fallback_tree
		&& !active.same_tree(tree)
	{
		active.set_tree(Some(tree));
		active.rebuild_stays();
	}
	let resumable_end_index = (!running && paused.is_some() && fallback_tree.is_some()).then_some(resumable_end_index).flatten();
	let statuses = if fallback_tree.is_some() { active.to_statuses() } else { PlanStatuses::default() };
	let stop = active.build_stop(fallback_tree);
	let step_bar: Option<StepBar> = fallback_tree.map(|t| step_bar_from_statuses(t, &statuses, finished_step(stop.as_ref())));
	LessonPlanState {
		running,
		active_start: active.start,
		plan_starts,
		statuses,
		stop,
		shown_openers: full.shown_openers(),
		step_bar,
		resumable_end_index,
		running_at,
	}
}
