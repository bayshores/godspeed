//! What the All facts sheet lists: every fact once, under the chat or notes file it was born in,
//! with the chains it concludes as one quiet line; search, sort and the tick of a group.

use std::collections::{HashMap, HashSet};

use gs_base::text::cmp16;

use crate::derive::search::fuzzy_score;
use crate::records::graph::{GraphChainRecord, GraphProposition};

/// How All facts orders its groups: each starts the natural way, names A to Z, the rest most first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FactSort {
	Name,
	Facts,
	#[default]
	Created,
}

/// Where a group's facts were born.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GroupKind {
	Chat,
	Notes,
	Unknown,
}

/// One fact's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FactRow {
	pub(crate) id: String,
	pub(crate) name: String,
	/// The chains this fact concludes, written `A ∧ B ⟹ C`; None when it concludes none.
	pub(crate) chain: Option<String>,
	created_at: String,
}

/// The facts born in one chat or notes file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FactGroup {
	pub(crate) key: String,
	pub(crate) label: Option<String>,
	pub(crate) kind: GroupKind,
	pub(crate) facts: Vec<FactRow>,
	newest_created_at: String,
}

impl FactGroup {
	/// What the group's tick picks: its own facts, and none it only names in a chain.
	pub(crate) fn ids(&self) -> Vec<String> {
		self.facts.iter().map(|f| f.id.clone()).collect()
	}

	/// The group's name: a notes file's base name, a chat's title.
	pub(crate) fn name(&self) -> String {
		match (&self.label, self.kind) {
			(Some(label), GroupKind::Notes) => label.rsplit(['/', '\\']).next().filter(|s| !s.is_empty()).unwrap_or(label).to_owned(),
			(Some(label), _) => label.clone(),
			(None, _) => "Unlabeled".to_owned(),
		}
	}

	/// The quiet words at the row's end: "Chat, 3 facts" for a chat, "4 facts" for a file.
	pub(crate) fn count_line(&self) -> String {
		let count = fact_count(self.facts.len());
		if self.kind == GroupKind::Chat { format!("Chat, {count}") } else { count }
	}
}

const UNLABELED: &str = "\0unlabeled";

/// Groups `facts` matching `query` by where each was born, sorted by `sort` (unlabeled last).
pub(crate) fn group_facts(
	facts: &[GraphProposition],
	chains: &[GraphChainRecord],
	(sessions, file_sources): (&HashMap<String, String>, &HashMap<String, String>),
	query: &str,
	sort: FactSort,
) -> Vec<FactGroup> {
	let names: HashMap<&str, &str> = facts.iter().map(|f| (f.id.as_ref(), f.name.as_ref())).collect();
	// The chains by the fact they conclude, so a row reads only its own and never all of them.
	let mut concluding: HashMap<&str, Vec<&GraphChainRecord>> = HashMap::new();
	for chain in chains {
		concluding.entry(chain.conclusion.as_ref()).or_default().push(chain);
	}
	let q = query.trim().to_lowercase();
	let mut map: HashMap<String, FactGroup> = HashMap::new();
	for fact in facts.iter().filter(|f| q.is_empty() || fact_matches(&q, f)) {
		let birth = fact.born.as_deref();
		let group = map.entry(birth.unwrap_or(UNLABELED).to_owned()).or_insert_with(|| {
			let (label, kind) = match (birth.and_then(|b| sessions.get(b)), birth.and_then(|b| file_sources.get(b))) {
				(Some(title), _) => (Some(title.clone()), GroupKind::Chat),
				(None, Some(path)) => (Some(path.clone()), GroupKind::Notes),
				(None, None) => (None, GroupKind::Unknown),
			};
			FactGroup { key: birth.unwrap_or(UNLABELED).to_owned(), label, kind, facts: Vec::new(), newest_created_at: String::new() }
		});
		if *fact.created_at > *group.newest_created_at {
			group.newest_created_at = fact.created_at.to_string();
		}
		let chain = concluding.get(fact.id.as_ref()).and_then(|own| chain_line(&fact.id, own, &names));
		group.facts.push(FactRow { id: fact.id.to_string(), name: fact.name.to_string(), chain, created_at: fact.created_at.to_string() });
	}
	let mut groups: Vec<FactGroup> = map.into_values().collect();
	groups.sort_by(|a, b| {
		let by_name = a.name().to_lowercase().cmp(&b.name().to_lowercase());
		let by_sort = match sort {
			FactSort::Name => by_name,
			FactSort::Facts => b.facts.len().cmp(&a.facts.len()).then(by_name),
			FactSort::Created => b.newest_created_at.cmp(&a.newest_created_at).then(by_name),
		};
		// Two groups can share a name, so the key keeps their order the same on every read.
		a.label.is_none().cmp(&b.label.is_none()).then(by_sort).then_with(|| cmp16(&a.key, &b.key))
	});
	for group in &mut groups {
		group.facts.sort_by(|a, b| {
			let by_name = a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| cmp16(&a.id, &b.id));
			if sort == FactSort::Created { b.created_at.cmp(&a.created_at).then(by_name) } else { by_name }
		});
	}
	groups
}

/// Facts that a picked fact builds on and that are not picked themselves: deleting the picked
/// one leaves them, and their rows say so.
pub(crate) fn built_on_by_picked(chains: &[GraphChainRecord], picked: &HashSet<String>) -> HashSet<String> {
	if picked.is_empty() {
		return HashSet::new();
	}
	chains
		.iter()
		.filter(|c| picked.contains(c.conclusion.as_ref()))
		.flat_map(|c| c.premises.iter().map(|p| p.to_string()))
		.filter(|p| !picked.contains(p))
		.collect()
}

/// A fact the delete question names, with the space it is deleted in, taken when the question is
/// asked so a later change of what is drawn never sends it elsewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AskedFact {
	pub(crate) id: String,
	pub(crate) name: String,
	pub(crate) space: Option<String>,
}

/// The question's line for each fact about to go: its name, and the facts going with it that
/// build on it, since their link to it goes too.
pub(crate) fn delete_lines(nodes: &[AskedFact], chains: &[GraphChainRecord]) -> Vec<String> {
	let going: HashMap<&str, &str> = nodes.iter().map(|fact| (fact.id.as_str(), fact.name.as_str())).collect();
	// The going facts by what they build on, so a fact reads only its own and never every chain.
	let mut builders: HashMap<&str, Vec<&str>> = HashMap::new();
	for chain in chains {
		let Some(name) = going.get(chain.conclusion.as_ref()).copied() else { continue };
		for premise in &chain.premises {
			builders.entry(premise.as_ref()).or_default().push(name);
		}
	}
	nodes
		.iter()
		.map(|AskedFact { id, name, .. }| {
			let mut on_it = builders.get(id.as_str()).cloned().unwrap_or_default();
			on_it.sort_by_key(|n| n.to_lowercase());
			on_it.dedup();
			match on_it.as_slice() {
				[] => name.clone(),
				[one] => format!("{name}, which {one} builds on"),
				[rest @ .., last] => format!("{name}, which {} and {last} build on", rest.join(", ")),
			}
		})
		.collect()
}

/// The chains in `own`, which all conclude the fact `fact_id`, as one line.
fn chain_line(fact_id: &str, own: &[&GraphChainRecord], names: &HashMap<&str, &str>) -> Option<String> {
	let name_of = |id: &str| names.get(id).copied().unwrap_or(id).to_owned();
	let mut lines: Vec<String> = own
		.iter()
		.filter(|c| !c.premises.is_empty() && c.premises.iter().all(|p| names.contains_key(p.as_ref())))
		.map(|c| {
			let mut premises: Vec<String> = c.premises.iter().map(|p| name_of(p)).collect();
			premises.sort_by_key(|p| p.to_lowercase());
			format!("{} ⟹ {}", premises.join(" ∧ "), name_of(fact_id))
		})
		.collect();
	lines.sort();
	lines.dedup();
	(!lines.is_empty()).then(|| lines.join("; "))
}

/// Whether the fact's name, statement or an alias matches `q` as Search matches a chat's title
/// (`fuzzy_score`), so Find on the Graph and All facts find the same facts.
pub(crate) fn fact_matches(q: &str, fact: &GraphProposition) -> bool {
	[fact.name.as_ref(), fact.statement.as_ref()].into_iter().chain(fact.aliases.iter().map(AsRef::as_ref)).any(|text| fuzzy_score(q, text).is_some())
}

/// Tri-state tick of a group.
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

pub(crate) fn fact_count(n: usize) -> String {
	format!("{n} {}", if n == 1 { "fact" } else { "facts" })
}

/// What a delete that stopped partway says: how many facts went and how many are left, then why.
pub(crate) fn delete_stopped(went: usize, left: usize, why: &str) -> String {
	let (was, is) = (if went == 1 { "was" } else { "were" }, if left == 1 { "is" } else { "are" });
	format!("{} {was} deleted and {} {is} left. {why}", fact_count(went), fact_count(left))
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

	fn chain(premises: &[&str], conclusion: &str) -> GraphChainRecord {
		GraphChainRecord { premises: premises.iter().map(|p| (*p).into()).collect(), conclusion: conclusion.into() }
	}

	/// Ids to names: the chats' titles, or the files' paths.
	type Names = HashMap<String, String>;

	fn fixture() -> (Vec<GraphProposition>, Vec<GraphChainRecord>, Names, Names) {
		let facts = vec![
			prop("cond", "Conditional probability", "P(A|B).", Some("src_1"), "2026-11-18T00:00:00Z"),
			prop("prod", "Product rule", "P(AB) = P(A|B)P(B).", Some("src_1"), "2026-11-18T00:00:00Z"),
			prop("bayes", "Bayes' rule", "Posterior rule.", Some("src_1"), "2026-11-19T00:00:00Z"),
			prop("post", "Posterior odds", "Odds after evidence.", Some("chat_1"), "2026-11-20T00:00:00Z"),
			prop("lone", "Lone", "Standalone fact.", None, "2026-11-17T00:00:00Z"),
		];
		let chains = vec![chain(&["prod", "cond"], "bayes"), chain(&["bayes"], "post")];
		let sessions = HashMap::from([("chat_1".to_owned(), "Bayes in practice".to_owned())]);
		let files = HashMap::from([("src_1".to_owned(), "/notes/Lecture 1 - Bayes Rule.pdf".to_owned())]);
		(facts, chains, sessions, files)
	}

	#[test]
	fn each_fact_is_listed_once_under_the_file_or_chat_it_was_born_in() {
		let (facts, chains, sessions, files) = fixture();
		let groups = group_facts(&facts, &chains, (&sessions, &files), "", FactSort::Name);
		let names: Vec<String> = groups.iter().map(FactGroup::name).collect();
		assert_eq!(names, ["Bayes in practice", "Lecture 1 - Bayes Rule.pdf", "Unlabeled"]);
		assert_eq!(groups[1].ids(), ["bayes", "cond", "prod"], "the file holds the facts born there, the premises included");
		assert_eq!(groups[0].ids(), ["post"], "a chat's group never picks the facts its facts build on");
		assert_eq!(groups[1].facts[0].chain.as_deref(), Some("Conditional probability ∧ Product rule ⟹ Bayes' rule"));
		assert_eq!(groups[1].facts[1].chain, None);
		assert_eq!(groups[0].count_line(), "Chat, 1 fact");
		assert_eq!(groups[1].count_line(), "3 facts");
		let listed: usize = groups.iter().map(|g| g.facts.len()).sum();
		assert_eq!(listed, facts.len());
	}

	#[test]
	fn a_fact_lists_every_chain_it_concludes_whose_facts_all_have_names() {
		let (facts, chains, sessions, files) = fixture();
		// Two chains in either order, one of them twice; then a chain from an unknown fact, and one from none.
		let more = [chains, vec![chain(&["lone"], "bayes"), chain(&["cond", "prod"], "bayes"), chain(&["gone"], "bayes"), chain(&[], "lone")]].concat();
		let groups = group_facts(&facts, &more, (&sessions, &files), "", FactSort::Name);
		let line = |id: &str| groups.iter().flat_map(|g| &g.facts).find(|f| f.id == id).and_then(|f| f.chain.clone());
		assert_eq!(line("bayes").as_deref(), Some("Conditional probability ∧ Product rule ⟹ Bayes' rule; Lone ⟹ Bayes' rule"));
		assert_eq!(line("post").as_deref(), Some("Bayes' rule ⟹ Posterior odds"));
		assert_eq!(line("lone"), None);
	}

	#[test]
	fn groups_with_the_same_name_keep_their_order() {
		let facts = [("a", "src_2"), ("b", "src_1"), ("c", "gone_2"), ("d", "gone_1")].map(|(id, born)| prop(id, id, "s", Some(born), "2026-11-18T00:00:00Z"));
		let files = HashMap::from([("src_1".to_owned(), "week1/notes.md".to_owned()), ("src_2".to_owned(), "week2/notes.md".to_owned())]);
		for sort in [FactSort::Name, FactSort::Facts, FactSort::Created] {
			// Each run builds a new map, whose order is random.
			for _ in 0..50 {
				let keys: Vec<String> = group_facts(&facts, &[], (&HashMap::new(), &files), "", sort).into_iter().map(|g| g.key).collect();
				assert_eq!(keys, ["src_1", "src_2", "gone_1", "gone_2"]);
			}
		}
	}

	#[test]
	fn a_picked_fact_names_what_it_builds_on_without_picking_it() {
		let (_, chains, _, _) = fixture();
		let picked = HashSet::from(["bayes".to_owned()]);
		let left = built_on_by_picked(&chains, &picked);
		assert_eq!(left, HashSet::from(["cond".to_owned(), "prod".to_owned()]));
		let both = HashSet::from(["bayes".to_owned(), "cond".to_owned()]);
		assert_eq!(built_on_by_picked(&chains, &both), HashSet::from(["prod".to_owned()]));
	}

	#[test]
	fn the_question_names_each_fact_and_what_going_with_it_builds_on_it() {
		let (_, chains, _, _) = fixture();
		let nodes = |ids: &[(&str, &str)]| ids.iter().map(|(id, name)| AskedFact { id: (*id).to_owned(), name: (*name).to_owned(), space: None }).collect::<Vec<_>>();
		assert_eq!(delete_lines(&nodes(&[("bayes", "Bayes' rule"), ("cond", "Conditional probability")]), &chains), ["Bayes' rule", "Conditional probability, which Bayes' rule builds on"]);
		assert_eq!(delete_lines(&nodes(&[("cond", "Conditional probability")]), &chains), ["Conditional probability"], "a fact staying is not named");
		let more = [chains.clone(), vec![chain(&["bayes"], "lone")]].concat();
		assert_eq!(delete_lines(&nodes(&[("bayes", "Bayes' rule"), ("post", "Posterior odds"), ("lone", "Lone")]), &more)[0], "Bayes' rule, which Lone and Posterior odds build on");
		let twice = [chain(&["cond", "cond"], "bayes"), chain(&["cond", "prod"], "bayes")];
		assert_eq!(delete_lines(&nodes(&[("cond", "Conditional probability"), ("bayes", "Bayes' rule")]), &twice)[0], "Conditional probability, which Bayes' rule builds on", "two chains to one fact name it once");
	}

	#[test]
	fn a_delete_stopped_partway_counts_what_went_and_what_is_left() {
		assert_eq!(delete_stopped(1, 2, "Try again later."), "1 fact was deleted and 2 facts are left. Try again later.");
		assert_eq!(delete_stopped(3, 1, "Try again later."), "3 facts were deleted and 1 fact is left. Try again later.");
	}

	#[test]
	fn search_sort_and_ticks() {
		let (facts, chains, sessions, files) = fixture();
		let hits = group_facts(&facts, &chains, (&sessions, &files), "posterior", FactSort::Created);
		let ids: Vec<Vec<String>> = hits.iter().map(FactGroup::ids).collect();
		assert_eq!(ids, [vec!["post".to_owned()], vec!["bayes".to_owned()]], "a search lists only matching facts, newest group first");
		// Search's rule, as Find on the Graph: every typed word, in any order; skipped letters do not match.
		let any_order: Vec<String> = group_facts(&facts, &chains, (&sessions, &files), "odds posterior", FactSort::Created).iter().flat_map(FactGroup::ids).collect();
		assert_eq!(any_order, ["post"]);
		assert!(group_facts(&facts, &chains, (&sessions, &files), "pstrior", FactSort::Created).is_empty());
		let by_count = group_facts(&facts, &chains, (&sessions, &files), "", FactSort::Facts);
		assert_eq!(by_count[0].name(), "Lecture 1 - Bayes Rule.pdf");

		let picked = HashSet::from(["cond".to_owned()]);
		assert_eq!(tick_state(&["cond".to_owned(), "prod".to_owned()], &picked), TickMark::Mixed);
		assert_eq!(tick_state(&["cond".to_owned()], &picked), TickMark::Checked);
		assert_eq!(tick_state(&["lone".to_owned()], &picked), TickMark::Empty);
	}
}
