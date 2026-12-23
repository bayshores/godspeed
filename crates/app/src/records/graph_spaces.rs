//! The All spaces graph: every open space's graph and the graph of facts in no space (Unsorted) read and joined into one,
//! each topic and fact keeping the space it belongs to.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_core::graph::topics::MIN_FACTS_FOR_TOPICS;

use super::graph::{GraphData, GraphSnapshotView, GraphTopicLink, read_space_graph};

/// The graph of the open space `open` and then of the other spaces that are not closed, in the app's
/// order, and of Unsorted (`None`), joined, with the spaces whose read failed, which are logged and
/// left out. The spaces are listed here, from the services: the window's own list is still the old
/// one when the event that a space was closed or reopened starts this read. A space gone since they
/// were listed is left out too.
pub(crate) fn load_all_spaces(app: &Arc<gs_services::App>, open: Option<&SharedString>) -> (GraphData, Vec<Option<SharedString>>) {
	let listed = app.stores.spaces.list_spaces();
	let others = listed.iter().filter(|space| !space["closed"].truthy()).map(|space| SharedString::from(space["id"].str_or_empty().to_owned())).filter(|id| Some(id) != open);
	let spaces: Vec<Option<SharedString>> = std::iter::once(open.cloned()).chain(others.map(Some)).chain(open.is_some().then_some(None)).collect();
	let mut parts = Vec::with_capacity(spaces.len());
	let mut unread = Vec::new();
	for space in spaces.iter().map(Option::as_ref) {
		match read_space_graph(app, space.map(AsRef::as_ref)) {
			Ok(Some(data)) => parts.push(data),
			Ok(None) => {}
			Err(why) => {
				eprintln!("[graph] All spaces: {} could not be read: {why}", space.map_or("Unsorted", AsRef::as_ref));
				unread.push(space.cloned());
			}
		}
	}
	(join_spaces(open.cloned(), parts), unread)
}

/// One graph of `parts`, the first being the open space `scope`'s when it was read. Its blocks
/// are the parts in order with topics to draw, and each space with no facts at all yet. A fact already joined from an earlier part is the
/// same fact met twice: it is left out and logged. A topic id an earlier part holds (each space has
/// its own Ungrouped topic under one id) takes its space on, and its facts, links, notes and files
/// follow it.
pub(crate) fn join_spaces(scope: Option<SharedString>, parts: Vec<GraphData>) -> GraphData {
	let open = parts.first().filter(|part| part.scope == scope);
	let mut joined = GraphData {
		scope,
		grouping: open.is_some_and(|part| part.grouping),
		// Every part carries the service's one number.
		min_facts_for_topics: parts.first().map_or(MIN_FACTS_FOR_TOPICS, |part| part.min_facts_for_topics),
		..GraphData::default()
	};
	let mut seen: HashSet<SharedString> = HashSet::new();
	for part in parts {
		let home = part.scope.clone();
		let renamed: HashMap<SharedString, SharedString> =
			part.topics.iter().filter(|topic| seen.contains(&topic.id)).map(|topic| (topic.id.clone(), format!("{}:{}", topic.id, home.as_deref().unwrap_or_default()).into())).collect();
		let joined_id = |id: SharedString| renamed.get(&id).cloned().unwrap_or(id);
		let sketched_topics: HashSet<SharedString> = part.path_topics.iter().filter(|(_, meta)| meta.sketched_stars).map(|(id, _)| id.clone()).collect();
		let mut renamed_facts: HashMap<SharedString, SharedString> = HashMap::new();
		let mut left_out: HashSet<SharedString> = HashSet::new();
		let none_yet = part.facts.is_empty();
		for mut fact in part.facts {
			let is_sketched = fact.topic_id.as_ref().is_some_and(|tid| sketched_topics.contains(tid));
			let mapped_topic = fact.topic_id.clone().map(&joined_id);
			if is_sketched && (seen.contains(&fact.id) || fact.topic_id != mapped_topic) {
				let old_id = fact.id.clone();
				let next_id: SharedString = format!("{}:{}", old_id, home.as_deref().unwrap_or_default()).into();
				renamed_facts.insert(old_id, next_id.clone());
				fact.id = next_id;
			}
			if keep(&mut seen, &fact.id, &home) {
				fact.topic_id = mapped_topic;
				joined.homes.insert(fact.id.clone(), home.clone());
				joined.facts.push(fact);
			} else {
				left_out.insert(fact.id);
			}
		}
		let mut drawn = false;
		for mut topic in part.topics {
			if let Some(id) = renamed.get(&topic.id) {
				joined.own_ids.insert(id.clone(), std::mem::replace(&mut topic.id, id.clone()));
			}
			seen.insert(topic.id.clone());
			for member in &mut topic.members {
				if let Some(next_id) = renamed_facts.get(member) {
					*member = next_id.clone();
				}
			}
			topic.members.retain(|id| !left_out.contains(id));
			drawn |= !topic.members.is_empty();
			joined.homes.insert(topic.id.clone(), home.clone());
			joined.topics.push(topic);
		}
		joined.path_topics.extend(part.path_topics.into_iter().map(|(id, meta)| (joined_id(id), meta)));
		// A space is named before it has facts, so the learner sees it was not forgotten. One whose
		// facts all show under an earlier space is left out, as it has facts.
		if drawn || (none_yet && home.is_some()) {
			joined.blocks.push(home);
		}
		joined.topic_links.extend(part.topic_links.into_iter().map(|link| GraphTopicLink { from: joined_id(link.from), to: joined_id(link.to), ..link }));
		if let Some(snapshot) = part.snapshot {
			let into = joined.snapshot.get_or_insert_with(GraphSnapshotView::default);
			into.propositions.extend(snapshot.propositions);
			into.chains.extend(snapshot.chains);
			into.sessions.extend(snapshot.sessions);
			into.file_sources.extend(snapshot.file_sources);
		}
		joined.topic_notes.extend(part.topic_notes.into_iter().map(|(id, path)| (joined_id(id), path)));
		joined.topic_files.extend(part.topic_files.into_iter().map(|(id, files)| (joined_id(id), files)));
		joined.vault_obsidian |= part.vault_obsidian;
	}
	joined
}

/// True the first time the fact `id` is seen; a second space holding it is logged.
fn keep(seen: &mut HashSet<SharedString>, id: &SharedString, home: &Option<SharedString>) -> bool {
	if seen.insert(id.clone()) {
		return true;
	}
	eprintln!("[graph] All spaces: the fact {id} is also in {}, shown once in the first space", home.as_deref().unwrap_or("Unsorted"));
	false
}

#[cfg(test)]
mod tests {
	use gpui_kit::SharedString;
	use gs_core::study::progress::TopicStatus;

	use super::join_spaces;
	use crate::records::graph::{GraphData, GraphFactRecord, GraphTopicLink, GraphTopicRecord};

	fn space(scope: Option<&str>, topic: &str, facts: &[&str]) -> GraphData {
		let fact = |id: &&str| GraphFactRecord {
			id: (*id).into(),
			name: (*id).into(),
			statement: SharedString::default(),
			topic_id: Some(topic.into()),
			born: None,
			in_lessons: false,
			answers: Vec::new(),
			right: 0,
			hinted: 0,
			partial: 0,
			answered: 0,
			rate: None,
			latest: None,
			moon_phase: 0,
		};
		let members = facts.iter().map(|id| SharedString::from(*id)).collect();
		let topic = GraphTopicRecord { id: topic.into(), name: topic.into(), members, ungrouped: false, column: 0, status: TopicStatus::Untested, rate: None, right: 0, hinted: 0, partial: 0, answered: 0, sure_misses: 0 };
		GraphData { scope: scope.map(Into::into), topics: vec![topic], facts: facts.iter().map(fact).collect(), min_facts_for_topics: 7, ..GraphData::default() }
	}

	#[test]
	fn each_topic_and_fact_keeps_its_space_and_the_open_space_comes_first() {
		let joined = join_spaces(Some("spc_a".into()), vec![space(Some("spc_a"), "t_a", &["n_1"]), space(Some("spc_b"), "t_b", &["n_2", "n_3"]), space(None, "t_none", &["n_4"])]);
		assert_eq!(joined.blocks, vec![Some("spc_a".into()), Some("spc_b".into()), None]);
		assert_eq!(joined.home("n_2").as_deref(), Some("spc_b"));
		assert_eq!(joined.home("t_none"), None);
		assert_eq!(joined.home("n_1").as_deref(), Some("spc_a"));
		assert_eq!((joined.topics.len(), joined.facts.len(), joined.min_facts_for_topics), (3, 4, 7));
	}

	#[test]
	fn a_space_with_no_facts_yet_keeps_its_place_and_an_empty_unsorted_does_not() {
		let empty = |scope: Option<&str>| GraphData { scope: scope.map(Into::into), ..GraphData::default() };
		let joined = join_spaces(Some("spc_a".into()), vec![space(Some("spc_a"), "t_a", &["n_1"]), empty(Some("spc_b")), space(Some("spc_c"), "t_c", &["n_2"]), empty(None)]);
		assert_eq!(joined.blocks, vec![Some("spc_a".into()), Some("spc_b".into()), Some("spc_c".into())]);
	}

	#[test]
	fn every_space_keeps_its_own_ungrouped_topic_and_each_fact_sits_in_one() {
		let loose = |scope: Option<&str>, facts: &[&str]| {
			let mut part = space(scope, "ungrouped", facts);
			part.topics[0].ungrouped = true;
			part
		};
		let mut lin = loose(Some("spc_b"), &["n_2"]);
		lin.topic_links.push(GraphTopicLink { from: "ungrouped".into(), to: "t_b".into(), weight: 1 });
		let joined = join_spaces(Some("spc_a".into()), vec![loose(Some("spc_a"), &["n_1"]), lin, loose(Some("spc_c"), &["n_3", "n_4"]), loose(None, &["n_5"])]);
		assert_eq!(joined.blocks, vec![Some("spc_a".into()), Some("spc_b".into()), Some("spc_c".into()), None], "a space of loose facts only is drawn too");
		let ids: std::collections::HashSet<&str> = joined.topics.iter().map(|topic| topic.id.as_ref()).collect();
		assert_eq!(ids.len(), 4, "one Ungrouped topic per space, each under its own id");
		for fact in &joined.facts {
			let topic = joined.topics.iter().find(|topic| Some(&topic.id) == fact.topic_id.as_ref()).expect("the fact's topic is joined");
			assert!(topic.members.contains(&fact.id), "{} sits in its topic", fact.id);
			assert_eq!(joined.home(&topic.id), joined.home(&fact.id), "{} and its topic share a space", fact.id);
		}
		assert_eq!(joined.topic_links[0].from, joined.topics[1].id, "a link follows its renamed topic");
		assert_eq!(joined.own_ids.get(&joined.topics[1].id).map(ToString::to_string), Some("ungrouped".to_owned()), "Study sends the id its space knows");
		assert!(!joined.own_ids.contains_key("ungrouped"), "the open space keeps its ids");
	}

	#[test]
	fn a_fact_in_two_spaces_is_shown_once_and_only_a_space_with_no_facts_says_so() {
		let joined = join_spaces(None, vec![space(None, "t_x", &["n_1"]), space(Some("spc_b"), "t_y", &["n_1"]), space(Some("spc_c"), "t_z", &[])]);
		assert_eq!(joined.facts.len(), 1);
		assert_eq!(joined.home("n_1"), None, "the first space keeps it");
		assert_eq!(joined.blocks, vec![None, Some("spc_c".into())], "a space whose facts all show in another is left out; one with none yet is named");
	}

	#[test]
	fn two_spaces_with_sketched_paths_sharing_topic_ids_keep_all_stars_and_teach_targets() {
		use crate::derive::space_sky::{PathTopicMeta, Teach};
		use std::collections::HashMap;

		let sketched = |scope: &str, name: &str, covers: &str| {
			let mut part = space(Some(scope), "pth_0", &["pth_0#0", "pth_0#1"]);
			part.topics[0].name = name.into();
			part.path_topics = HashMap::from([(
				SharedString::from("pth_0"),
				PathTopicMeta { covers: covers.into(), teach: Teach::PathTopic("pth_0".into()), sketched_stars: true },
			)]);
			part
		};
		let joined = join_spaces(Some("spc_calc".into()), vec![sketched("spc_calc", "Limits", "Limit laws."), sketched("spc_lin", "Vectors", "Dot products.")]);
		assert_eq!(joined.topics.len(), 2);
		assert_eq!(joined.facts.len(), 4, "no synthetic star from the second space was dropped");
		assert_eq!(joined.real_fact_count(), 0);
		let second_tid = &joined.topics[1].id;
		assert_eq!(second_tid.as_ref(), "pth_0:spc_lin");
		assert_eq!(joined.topics[1].members.len(), 2);
		assert_eq!(joined.topic_covers(second_tid), Some("Dot products."));
		assert_eq!(joined.teach_for(second_tid), Teach::PathTopic("pth_0".into()));
		assert!(joined.is_sketched_topic(second_tid));
	}
}
