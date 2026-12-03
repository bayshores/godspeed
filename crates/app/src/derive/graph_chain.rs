//! Pure All-facts chain table model: filters chains for the current propositions, scores search
//! matches, groups chains by birth lesson or notes file, sorts groups and chains, and computes
//! tri-state selection ticks.

use std::collections::{HashMap, HashSet};

use gs_base::text::cmp16;

use crate::records::graph::{GraphChainRecord, GraphProposition};

/// Column the All-facts table sorts by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChainSortCol {
	Name,
	Props,
	Created,
}

/// Active sort column and direction (`true` = ascending, `false` = descending).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ChainSort {
	pub(crate) col: ChainSortCol,
	pub(crate) asc: bool,
}

impl Default for ChainSort {
	fn default() -> Self {
		ChainSort { col: ChainSortCol::Created, asc: false }
	}
}

/// Clicking the current column flips direction; a new column starts A-to-Z for names and
/// largest/newest first for facts or created date.
pub(crate) fn next_sort(prev: ChainSort, col: ChainSortCol) -> ChainSort {
	if prev.col == col {
		ChainSort { col, asc: !prev.asc }
	} else {
		ChainSort { col, asc: col == ChainSortCol::Name }
	}
}

/// One chain row in the All-facts table (a lone fact has empty `premises`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReasoningChain {
	pub(crate) id: String,
	pub(crate) premises: Vec<String>,
	pub(crate) conclusion: String,
}

impl ReasoningChain {
	/// Every fact id in the chain: premises first, then conclusion.
	pub(crate) fn all_ids(&self) -> Vec<String> {
		let mut ids = self.premises.clone();
		ids.push(self.conclusion.clone());
		ids
	}
}

/// Origin kind for a birth-session cluster group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GroupKind {
	Chat,
	Notes,
	Unknown,
}

/// One collapsible group of chains born in the same lesson or notes file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClusterGroup {
	pub(crate) key: String,
	pub(crate) label: Option<String>,
	pub(crate) kind: GroupKind,
	pub(crate) chains: Vec<ReasoningChain>,
	pub(crate) node_ids: Vec<String>,
	pub(crate) newest_created_at: String,
}

const UNLABELED: &str = "\0unlabeled";

/// Builds the full list of reasoning chains + singleton chains for facts in no chain.
pub(crate) fn chains_for_propositions(nodes: &[GraphProposition], stored: &[GraphChainRecord]) -> Vec<ReasoningChain> {
	let selected: HashSet<&str> = nodes.iter().map(|n| n.id.as_ref()).collect();
	let mut chained: HashSet<&str> = HashSet::new();
	let mut out: Vec<ReasoningChain> = Vec::new();
	for c in stored {
		if !selected.contains(c.conclusion.as_ref()) || !c.premises.iter().all(|p| selected.contains(p.as_ref())) {
			continue;
		}
		let mut premises: Vec<String> = c.premises.iter().map(|p| p.to_string()).collect();
		premises.sort_by(|a, b| cmp16(a, b));
		chained.insert(c.conclusion.as_ref());
		for p in &c.premises {
			chained.insert(p.as_ref());
		}
		out.push(ReasoningChain { id: c.id.to_string(), premises, conclusion: c.conclusion.to_string() });
	}
	for n in nodes {
		if !chained.contains(n.id.as_ref()) {
			out.push(ReasoningChain { id: n.id.to_string(), premises: Vec::new(), conclusion: n.id.to_string() });
		}
	}
	out.sort_by(|a, b| cmp16(&a.id, &b.id));
	out
}

/// Scores how well `query` matches one text (exact > prefix > substring > subsequence).
fn fuzzy_field_score(q: &str, text: &str) -> Option<u32> {
	let hay = text.to_lowercase();
	if hay == q {
		return Some(400);
	}
	if hay.starts_with(q) {
		return Some(300);
	}
	if let Some(pos) = hay.find(q) {
		return Some(200u32.saturating_sub(pos.min(100) as u32));
	}
	let mut chars = hay.chars();
	for qc in q.chars() {
		chars.find(|&hc| hc == qc)?;
	}
	Some(50)
}

fn node_score(q: &str, node: &GraphProposition) -> Option<u32> {
	let mut best = fuzzy_field_score(q, &node.name);
	if let Some(s) = fuzzy_field_score(q, &node.statement) {
		best = Some(best.map_or(s, |b| b.max(s)));
	}
	for alias in &node.aliases {
		if let Some(s) = fuzzy_field_score(q, alias) {
			best = Some(best.map_or(s, |b| b.max(s)));
		}
	}
	best
}

/// Filters chains to those with any fact matching `query`, best match first.
pub(crate) fn matching_chains(chains: &[ReasoningChain], by_id: &HashMap<&str, &GraphProposition>, query: &str) -> Vec<ReasoningChain> {
	let q = query.trim().to_lowercase();
	if q.is_empty() {
		return chains.to_vec();
	}
	let mut scored: Vec<(u32, &ReasoningChain)> = Vec::new();
	for c in chains {
		let mut best: Option<u32> = None;
		for id in c.premises.iter().map(String::as_str).chain(std::iter::once(c.conclusion.as_str())) {
			if let Some(node) = by_id.get(id)
				&& let Some(s) = node_score(&q, node)
			{
				best = Some(best.map_or(s, |b| b.max(s)));
			}
		}
		if let Some(score) = best {
			scored.push((score, c));
		}
	}
	scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
	scored.into_iter().map(|(_, c)| c.clone()).collect()
}

/// Groups chains by their conclusion's birth lesson or file, sorted by `sort` (unlabeled last).
pub(crate) fn group_chains(
	chains: &[ReasoningChain],
	by_id: &HashMap<&str, &GraphProposition>,
	sessions: &HashMap<String, String>,
	file_sources: &HashMap<String, String>,
	sort: ChainSort,
) -> Vec<ClusterGroup> {
	let mut map: HashMap<String, ClusterGroup> = HashMap::new();
	for c in chains {
		let birth = by_id.get(c.conclusion.as_str()).and_then(|n| n.born.as_deref());
		let key = birth.unwrap_or(UNLABELED).to_owned();
		let group = map.entry(key.clone()).or_insert_with(|| {
			let chat = birth.and_then(|b| sessions.get(b));
			let file = birth.and_then(|b| file_sources.get(b));
			let (label, kind) = if let Some(title) = chat {
				(Some(title.clone()), GroupKind::Chat)
			} else if let Some(path) = file {
				(Some(path.clone()), GroupKind::Notes)
			} else {
				(None, GroupKind::Unknown)
			};
			ClusterGroup { key, label, kind, chains: Vec::new(), node_ids: Vec::new(), newest_created_at: String::new() }
		});
		group.chains.push(c.clone());
		for id in c.all_ids() {
			if !group.node_ids.contains(&id) {
				group.node_ids.push(id.clone());
			}
			if let Some(created) = by_id.get(id.as_str()).map(|n| n.created_at.as_ref())
				&& created > group.newest_created_at.as_str()
			{
				group.newest_created_at = created.to_owned();
			}
		}
	}
	let cmp_dir = |ord: std::cmp::Ordering| if sort.asc { ord } else { ord.reverse() };
	let mut groups: Vec<ClusterGroup> = map.into_values().collect();
	groups.sort_by(|a, b| {
		let by_name = a.label.is_none().cmp(&b.label.is_none()).then_with(|| {
			let ord = a.label.as_deref().unwrap_or("").to_lowercase().cmp(&b.label.as_deref().unwrap_or("").to_lowercase());
			if sort.col == ChainSortCol::Name { cmp_dir(ord) } else { ord }
		});
		match sort.col {
			ChainSortCol::Props => cmp_dir(a.node_ids.len().cmp(&b.node_ids.len())).then(by_name),
			ChainSortCol::Created => cmp_dir(a.newest_created_at.cmp(&b.newest_created_at)).then(by_name),
			ChainSortCol::Name => by_name,
		}
	});
	for g in &mut groups {
		g.chains.sort_by(|a, b| {
			let name_a = by_id.get(a.conclusion.as_str()).map_or(a.conclusion.as_str(), |n| n.name.as_ref());
			let name_b = by_id.get(b.conclusion.as_str()).map_or(b.conclusion.as_str(), |n| n.name.as_ref());
			let by_name = {
				let ord = name_a.to_lowercase().cmp(&name_b.to_lowercase());
				if sort.col == ChainSortCol::Name { cmp_dir(ord) } else { ord }
			};
			let date_a = by_id.get(a.conclusion.as_str()).map_or("", |n| n.created_at.as_ref());
			let date_b = by_id.get(b.conclusion.as_str()).map_or("", |n| n.created_at.as_ref());
			match sort.col {
				ChainSortCol::Props => cmp_dir((a.premises.len() + 1).cmp(&(b.premises.len() + 1))).then(by_name),
				ChainSortCol::Created => cmp_dir(date_a.cmp(date_b)).then(by_name),
				ChainSortCol::Name => by_name,
			}
		});
	}
	groups
}

/// Tri-state checkbox mark for a group or chain row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TickMark {
	Empty,
	Mixed,
	Checked,
}

pub(crate) fn tick_state(ids: &[String], picked: &HashSet<String>) -> TickMark {
	let n = ids.iter().filter(|id| picked.contains(id.as_str())).count();
	if n == 0 {
		TickMark::Empty
	} else if n == ids.len() {
		TickMark::Checked
	} else {
		TickMark::Mixed
	}
}

/// Shows only the basename for imported notes files.
pub(crate) fn group_display_name(group: &ClusterGroup) -> String {
	match (&group.label, group.kind) {
		(Some(label), GroupKind::Notes) => label.rsplit(['/', '\\']).next().filter(|s| !s.is_empty()).unwrap_or(label).to_owned(),
		(Some(label), _) => label.clone(),
		(None, _) => "unlabeled".to_owned(),
	}
}

pub(crate) fn fact_count(n: usize) -> String {
	format!("{n} {}", if n == 1 { "fact" } else { "facts" })
}

pub(crate) fn count_line(n: usize, space_name: Option<&str>) -> String {
	match space_name {
		Some(name) => format!("{} in {name}", fact_count(n)),
		None => fact_count(n),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn prop(id: &str, name: &str, stmt: &str, born: Option<&str>, created: &str) -> GraphProposition {
		GraphProposition {
			id: id.to_owned().into(),
			name: name.to_owned().into(),
			statement: stmt.to_owned().into(),
			aliases: Vec::new(),
			created_at: created.to_owned().into(),
			born: born.map(|b| b.to_owned().into()),
		}
	}

	#[test]
	fn groups_sorts_filters_and_computes_ticks() {
		let nodes = vec![
			prop("a", "Axiom", "Base rule.", Some("src_1"), "2026-11-18T00:00:00Z"),
			prop("b", "Bayes", "Posterior rule.", Some("chat_1"), "2026-11-20T00:00:00Z"),
			prop("c", "Lone", "Standalone fact.", None, "2026-11-19T00:00:00Z"),
		];
		let stored = vec![GraphChainRecord { id: "arg_1".into(), premises: vec!["a".into()], conclusion: "b".into() }];
		let chains = chains_for_propositions(&nodes, &stored);
		assert_eq!(chains.len(), 2);

		let by_id: HashMap<&str, &GraphProposition> = nodes.iter().map(|n| (n.id.as_ref(), n)).collect();
		let sessions = HashMap::from([("chat_1".to_owned(), "Bayes Lesson".to_owned())]);
		let files = HashMap::from([("src_1".to_owned(), "/notes/lecture1.md".to_owned())]);
		let groups = group_chains(&chains, &by_id, &sessions, &files, ChainSort::default());
		assert_eq!(groups.len(), 2);
		assert_eq!(group_display_name(&groups[0]), "Bayes Lesson");
		assert_eq!(group_display_name(&groups[1]), "unlabeled");

		let hits = matching_chains(&chains, &by_id, "posterior");
		assert_eq!(hits.len(), 1);
		assert_eq!(hits[0].conclusion, "b");

		let picked = HashSet::from(["a".to_owned()]);
		assert_eq!(tick_state(&["a".to_owned(), "b".to_owned()], &picked), TickMark::Mixed);
		assert_eq!(tick_state(&["a".to_owned()], &picked), TickMark::Checked);
		assert_eq!(tick_state(&["c".to_owned()], &picked), TickMark::Empty);
		assert_eq!(next_sort(ChainSort::default(), ChainSortCol::Name), ChainSort { col: ChainSortCol::Name, asc: true });
		assert_eq!(count_line(2, Some("Probability")), "2 facts in Probability");
	}
}
