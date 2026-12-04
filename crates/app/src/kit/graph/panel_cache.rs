//! Window-keyed lookup and neighbor caches for Knowledge Graph Topic and Fact detail slips.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::{App, SharedString, Window};

use crate::derive::graph::{fact_links, topic_neighbors};
use crate::pages::graph::GraphModel;
use crate::records::graph::{GraphData, GraphFactRecord, GraphTopicRecord};

type GraphDataKey = (u64, usize, usize);
type IdIndex = Rc<HashMap<SharedString, usize>>;
pub(super) type IndexList = Rc<Vec<usize>>;

#[derive(Default)]
struct GraphPanelIndex {
	key: Option<GraphDataKey>,
	topic_idx: IdIndex,
	fact_idx: IdIndex,
}

#[derive(Default)]
struct TopicPaneCache {
	key: Option<(GraphDataKey, SharedString, usize)>,
	needs: IndexList,
	leads: IndexList,
	facts: IndexList,
}

#[derive(Default)]
struct FactPaneCache {
	key: Option<(GraphDataKey, SharedString, usize)>,
	builds: IndexList,
	leads: IndexList,
}

fn panel_index(data_key: GraphDataKey, data: &GraphData, window: &mut Window, cx: &mut App) -> (IdIndex, IdIndex) {
	let state = window.use_keyed_state("graph:panel-index", cx, |_, _| GraphPanelIndex::default());
	if state.read(cx).key == Some(data_key) {
		let st = state.read(cx);
		return (Rc::clone(&st.topic_idx), Rc::clone(&st.fact_idx));
	}
	let topic_idx = Rc::new(data.topics.iter().enumerate().map(|(i, t)| (t.id.clone(), i)).collect());
	let fact_idx = Rc::new(data.facts.iter().enumerate().map(|(i, f)| (f.id.clone(), i)).collect());
	state.update(cx, |st, _| {
		st.key = Some(data_key);
		st.topic_idx = Rc::clone(&topic_idx);
		st.fact_idx = Rc::clone(&fact_idx);
	});
	(topic_idx, fact_idx)
}

pub(super) fn cached_topic_links(
	model: &GraphModel,
	data: &GraphData,
	topic: &GraphTopicRecord,
	window: &mut Window,
	cx: &mut App,
) -> (IndexList, IndexList, IndexList) {
	let data_key = (model.page.read(cx).data_version, data.topics.len(), data.facts.len());
	let topic_key = (data_key, topic.id.clone(), data.topic_links.len());
	let cache = window.use_keyed_state("graph:topic-pane-cache", cx, |_, _| TopicPaneCache::default());
	if cache.read(cx).key.as_ref() == Some(&topic_key) {
		let st = cache.read(cx);
		return (Rc::clone(&st.needs), Rc::clone(&st.leads), Rc::clone(&st.facts));
	}
	let (topic_idx, fact_idx) = panel_index(data_key, data, window, cx);
	let by_id: HashMap<&str, &GraphTopicRecord> = data.topics.iter().map(|t| (t.id.as_ref(), t)).collect();
	let (needs_refs, leads_refs) = topic_neighbors(&topic.id, &data.topic_links, &by_id);
	let needs_idx = Rc::new(needs_refs.into_iter().filter_map(|t| topic_idx.get(&t.id).copied()).collect::<Vec<_>>());
	let leads_idx = Rc::new(leads_refs.into_iter().filter_map(|t| topic_idx.get(&t.id).copied()).collect::<Vec<_>>());
	let facts_idx = Rc::new(topic.members.iter().filter_map(|id| fact_idx.get(id).copied()).collect::<Vec<_>>());
	cache.update(cx, |st, _| {
		st.key = Some(topic_key);
		st.needs = Rc::clone(&needs_idx);
		st.leads = Rc::clone(&leads_idx);
		st.facts = Rc::clone(&facts_idx);
	});
	(needs_idx, leads_idx, facts_idx)
}

pub(super) fn cached_fact_links(
	model: &GraphModel,
	data: &GraphData,
	fact: &GraphFactRecord,
	window: &mut Window,
	cx: &mut App,
) -> (IndexList, IndexList) {
	let data_key = (model.page.read(cx).data_version, data.topics.len(), data.facts.len());
	let chains_len = data.snapshot.as_ref().map_or(0, |s| s.chains.len());
	let fact_key = (data_key, fact.id.clone(), chains_len);
	let cache = window.use_keyed_state("graph:fact-pane-cache", cx, |_, _| FactPaneCache::default());
	if cache.read(cx).key.as_ref() == Some(&fact_key) {
		let st = cache.read(cx);
		return (Rc::clone(&st.builds), Rc::clone(&st.leads));
	}
	let (_, fact_idx) = panel_index(data_key, data, window, cx);
	let (builds_ids, leads_ids) = data.snapshot.as_ref().map_or_else(|| (Vec::new(), Vec::new()), |s| fact_links(&fact.id, &s.chains));
	let builds_idx = Rc::new(builds_ids.iter().filter_map(|id| fact_idx.get(id.as_str()).copied()).collect::<Vec<_>>());
	let leads_idx = Rc::new(leads_ids.iter().filter_map(|id| fact_idx.get(id.as_str()).copied()).collect::<Vec<_>>());
	cache.update(cx, |st, _| {
		st.key = Some(fact_key);
		st.builds = Rc::clone(&builds_idx);
		st.leads = Rc::clone(&leads_idx);
	});
	(builds_idx, leads_idx)
}
