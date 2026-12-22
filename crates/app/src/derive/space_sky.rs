//! Path-to-Graph merge helpers for the unified Space Sky and Knowledge Graph: merges a space's
//! teacher-sketched path with matching real Graph topics while preserving every real Graph topic
//! and fact, and re-exports live lesson topic matching from `sky_match`.

use std::collections::{HashMap, HashSet};

use gpui_kit::SharedString;

pub(crate) use super::sky_match::{LessonFocus, SkyHighlight};
use crate::records::graph::{GraphFactRecord, GraphTopicLink, GraphTopicRecord, TopicGraph};
use crate::records::space_study::Path;

/// The stars of a path topic no Graph topic of its name gives facts to.
const PATH_STARS: usize = 5;

/// The lesson Teach me starts on a topic of the Graph page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Teach {
	/// A lesson on this Graph topic.
	Topic(SharedString),
	/// A lesson on this path topic, which has no Graph topic of its name.
	PathTopic(SharedString),
}

/// What a path topic carries beyond its stars and links: its one-line description, which lesson
/// Teach me starts, and whether its stars are sketched placeholders rather than real Graph facts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PathTopicMeta {
	pub(crate) covers: SharedString,
	pub(crate) teach: Teach,
	pub(crate) sketched_stars: bool,
}

/// What the unified Space Sky and Graph page draw for a space: its path topics merged with
/// matching Graph topics plus any real Graph topics not on the path, per-topic path metadata,
/// and absorbed Graph topic ids (`graph_topic_id -> path_topic_id`) for remapping linked notes
/// and files.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct GraphTopics {
	pub(crate) graph: TopicGraph,
	pub(crate) path_topics: HashMap<SharedString, PathTopicMeta>,
	pub(crate) absorbed: HashMap<SharedString, SharedString>,
}

/// The unified constellation's topics for a space: merges the teacher-sketched `path` with
/// matching real Graph topics, lending any real Graph facts of a matching topic and keeping
/// every real Graph topic not on the path so zero studied or extracted facts disappear.
pub(crate) fn graph_topics(path: Option<&Path>, graph: TopicGraph) -> GraphTopics {
	let Some(path) = path.filter(|path| !path.topics.is_empty()) else {
		return GraphTopics { graph, path_topics: HashMap::new(), absorbed: HashMap::new() };
	};
	let by_id: HashMap<&str, &GraphTopicRecord> = graph.topics.iter().map(|topic| (topic.id.as_ref(), topic)).collect();
	let facts: HashMap<&str, &GraphFactRecord> = graph.facts.iter().map(|fact| (fact.id.as_ref(), fact)).collect();
	let mut sky = TopicGraph::default();
	let mut path_topics = HashMap::new();
	let mut absorbed: HashMap<SharedString, SharedString> = HashMap::new();
	let mut seen_links: HashSet<(SharedString, SharedString)> = HashSet::new();
	let mut included_facts: HashSet<SharedString> = HashSet::new();
	for (at, topic) in path.topics.iter().enumerate() {
		let graph_topic = topic.graph_topic.as_ref().and_then(|id| by_id.get(id.as_ref())).copied().filter(|gt| !absorbed.contains_key(&gt.id));
		let teach = match graph_topic {
			Some(gt) => {
				absorbed.insert(gt.id.clone(), topic.id.clone());
				Teach::Topic(gt.id.clone())
			}
			None => Teach::PathTopic(topic.id.clone()),
		};
		let lent: Vec<GraphFactRecord> = graph_topic
			.map(|gt| {
				gt.members
					.iter()
					.filter_map(|id| {
						let mut fact = (*facts.get(id.as_ref())?).clone();
						fact.topic_id = Some(topic.id.clone());
						Some(fact)
					})
					.collect()
			})
			.unwrap_or_default();
		let use_lent = !lent.is_empty();
		let (members, sketched_stars) = if use_lent {
			(lent, false)
		} else {
			let stars = (0..PATH_STARS)
				.map(|star| GraphFactRecord {
					id: format!("{}#{star}", topic.id).into(),
					name: topic.name.clone(),
					statement: topic.covers.clone(),
					topic_id: Some(topic.id.clone()),
					born: None,
					in_lessons: false,
					answers: Vec::new(),
					right: 0,
					hinted: 0,
					partial: 0,
					answered: usize::from(topic.rate.is_some()),
					rate: topic.rate,
					latest: None,
					moon_phase: 0,
				})
				.collect();
			(stars, true)
		};
		let (status, rate, right, hinted, partial, answered, sure_misses) = match graph_topic.filter(|_| use_lent) {
			Some(gt) => (
				if topic.answered > 0 { topic.status } else { gt.status },
				topic.rate.or(gt.rate),
				topic.right.max(gt.right),
				topic.hinted.max(gt.hinted),
				topic.partial.max(gt.partial),
				topic.answered.max(gt.answered),
				gt.sure_misses,
			),
			None => (topic.status, topic.rate, topic.right, topic.hinted, topic.partial, topic.answered, 0),
		};
		sky.topics.push(GraphTopicRecord {
			id: topic.id.clone(),
			name: topic.name.clone(),
			members: members.iter().map(|fact| fact.id.clone()).collect(),
			ungrouped: false,
			column: i32::try_from(at).unwrap_or(i32::MAX),
			status,
			rate,
			right,
			hinted,
			partial,
			answered,
			sure_misses,
		});
		included_facts.extend(members.iter().map(|fact| fact.id.clone()));
		sky.facts.extend(members);
		for on in &topic.after {
			if seen_links.insert((on.clone(), topic.id.clone())) {
				sky.links.push(GraphTopicLink { from: on.clone(), to: topic.id.clone(), weight: 1 });
			}
		}
		path_topics.insert(topic.id.clone(), PathTopicMeta { covers: topic.covers.clone(), teach, sketched_stars });
	}
	append_unmatched_graph_topics(path.topics.len(), &graph, &facts, &absorbed, &mut included_facts, &mut seen_links, &mut sky);
	GraphTopics { graph: sky, path_topics, absorbed }
}

/// Keeps every real Graph topic not absorbed by a path topic (and its remapped links) so zero
/// studied or extracted facts disappear from the Graph page.
fn append_unmatched_graph_topics(
	path_len: usize,
	graph: &TopicGraph,
	facts: &HashMap<&str, &GraphFactRecord>,
	absorbed: &HashMap<SharedString, SharedString>,
	included_facts: &mut HashSet<SharedString>,
	seen_links: &mut HashSet<(SharedString, SharedString)>,
	sky: &mut TopicGraph,
) {
	let col_offset = i32::try_from(path_len).unwrap_or(0);
	for gt in &graph.topics {
		if absorbed.contains_key(&gt.id) {
			continue;
		}
		let mut kept = gt.clone();
		kept.column = col_offset.saturating_add(gt.column);
		sky.topics.push(kept);
		for fid in &gt.members {
			if included_facts.insert(fid.clone())
				&& let Some(fact) = facts.get(fid.as_ref())
			{
				sky.facts.push((*fact).clone());
			}
		}
	}
	let topic_ids: HashSet<&str> = sky.topics.iter().map(|t| t.id.as_ref()).collect();
	for link in &graph.links {
		let from = absorbed.get(&link.from).cloned().unwrap_or_else(|| link.from.clone());
		let to = absorbed.get(&link.to).cloned().unwrap_or_else(|| link.to.clone());
		if from != to && topic_ids.contains(from.as_ref()) && topic_ids.contains(to.as_ref()) && seen_links.insert((from.clone(), to.clone())) {
			sky.links.push(GraphTopicLink { from, to, weight: link.weight });
		}
	}
}

#[cfg(test)]
mod tests {
	use gs_core::study::progress::TopicStatus;

	use super::*;
	use crate::records::space_study::PathTopic;

	fn topic(id: &str, column: i32, status: TopicStatus, facts: usize) -> (GraphTopicRecord, Vec<GraphFactRecord>) {
		let members: Vec<SharedString> = (0..facts).map(|at| format!("{id}_f{at}").into()).collect();
		let facts = members
			.iter()
			.map(|fact| GraphFactRecord {
				id: fact.clone(),
				name: "Fact".into(),
				statement: "Holds.".into(),
				topic_id: Some(id.to_owned().into()),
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
			})
			.collect();
		let record = GraphTopicRecord {
			id: id.to_owned().into(),
			name: format!("Topic {id}").into(),
			members,
			ungrouped: false,
			column,
			status,
			rate: None,
			right: 0,
			hinted: 0,
			partial: 0,
			answered: 0,
			sure_misses: 0,
		};
		(record, facts)
	}

	fn graph_of(count: i32) -> TopicGraph {
		let mut graph = TopicGraph::default();
		for at in 0..count {
			let status = if at < count / 2 { TopicStatus::Shaky } else { TopicStatus::Untested };
			let (record, facts) = topic(&format!("t{at:02}"), at, status, 6);
			graph.topics.push(record);
			graph.facts.extend(facts);
		}
		graph.links = (0..count - 1).map(|at| GraphTopicLink { from: format!("t{at:02}").into(), to: format!("t{:02}", at + 1).into(), weight: 1 }).collect();
		graph
	}

	fn graph() -> TopicGraph {
		graph_of(8)
	}

	fn path_topic(id: &str, status: TopicStatus, rate: Option<f64>, after: &[&str], graph_topic: Option<&str>) -> PathTopic {
		PathTopic {
			id: id.to_owned().into(),
			name: format!("Path {id}").into(),
			covers: "What it covers.".into(),
			status,
			rate,
			right: 0,
			hinted: 0,
			partial: 0,
			answered: usize::from(rate.is_some()),
			after: after.iter().map(|on| (*on).to_owned().into()).collect(),
			graph_topic: graph_topic.map(|id| id.to_owned().into()),
		}
	}

	#[test]
	fn graph_topics_merges_sketched_path_while_keeping_every_real_graph_topic_and_fact() {
		// 1. Sketched-only path with zero real Graph facts.
		let calc_path = Path {
			goal: "Calculus 1".into(),
			topics: vec![
				path_topic("pth_lim", TopicStatus::Untested, None, &[], None),
				path_topic("pth_der", TopicStatus::Shaky, Some(0.7), &["pth_lim"], None),
			],
			next_id: Some("pth_lim".into()),
		};
		let only_path = graph_topics(Some(&calc_path), TopicGraph::default());
		assert_eq!(only_path.graph.topics.len(), 2);
		assert_eq!(only_path.graph.facts.len(), 2 * PATH_STARS);
		assert_eq!(only_path.graph.links.len(), 1);
		assert!(only_path.path_topics["pth_lim"].sketched_stars);
		assert_eq!(only_path.path_topics["pth_lim"].teach, Teach::PathTopic("pth_lim".into()));
		assert_eq!(only_path.path_topics["pth_der"].covers.as_ref(), "What it covers.");

		// 2. Mixed: path matches one studied Graph topic (t00) and one untested extracted Graph
		// topic (t05), while another real Graph topic (t07) is NOT on the sketched path.
		let mut mixed_graph = graph();
		mixed_graph.topics[0].right = 4;
		mixed_graph.topics[0].answered = 5;
		mixed_graph.topics[0].sure_misses = 1;
		mixed_graph.links.push(GraphTopicLink { from: "t00".into(), to: "t07".into(), weight: 2 });
		let mixed_path = Path {
			goal: "Mixed".into(),
			topics: vec![
				path_topic("p_studied", TopicStatus::Shaky, Some(0.8), &[], Some("t00")),
				path_topic("p_extracted", TopicStatus::Untested, None, &["p_studied"], Some("t05")),
				path_topic("p_sketch", TopicStatus::Untested, None, &["p_extracted"], None),
			],
			next_id: Some("p_extracted".into()),
		};
		let merged = graph_topics(Some(&mixed_path), mixed_graph);
		assert!(!merged.path_topics["p_studied"].sketched_stars);
		assert!(!merged.path_topics["p_extracted"].sketched_stars, "extracted real facts stay real on the Graph page");
		assert!(merged.path_topics["p_sketch"].sketched_stars);
		assert_eq!(merged.path_topics["p_studied"].teach, Teach::Topic("t00".into()));
		assert_eq!(merged.path_topics["p_extracted"].teach, Teach::Topic("t05".into()));
		assert_eq!(merged.path_topics["p_sketch"].teach, Teach::PathTopic("p_sketch".into()));
		assert_eq!(merged.absorbed.get("t00").map(AsRef::as_ref), Some("p_studied"));
		assert_eq!(merged.absorbed.get("t05").map(AsRef::as_ref), Some("p_extracted"));
		assert!(merged.graph.facts.iter().filter(|f| f.id.starts_with("t00_")).all(|f| f.topic_id.as_deref() == Some("p_studied")));
		let studied_rec = merged.graph.topics.iter().find(|t| t.id.as_ref() == "p_studied").unwrap();
		assert_eq!((studied_rec.right, studied_rec.answered, studied_rec.sure_misses), (4, 5, 1));
		assert!(merged.graph.topics.iter().any(|t| t.id.as_ref() == "t07"), "unmatched real Graph topic vanished");
		assert!(merged.graph.facts.iter().any(|f| f.id.as_ref() == "t07_f0"), "unmatched real Graph facts vanished");
		assert!(merged.graph.links.iter().any(|l| l.from.as_ref() == "p_studied" && l.to.as_ref() == "t07"));
	}

	fn calc1_graph() -> TopicGraph {
		let names = [
			("c_fn", "Functions and graphs"),
			("c_lim", "Limits and limit laws"),
			("c_cont", "Continuity"),
			("c_der", "Derivatives and tangent lines"),
			("c_chain", "Chain rule"),
			("c_mvt", "Mean value theorem"),
			("c_opt", "Optimization"),
			("c_int", "Definite integrals"),
		];
		let mut graph = TopicGraph::default();
		for (at, (id, name)) in names.iter().enumerate() {
			let (mut rec, facts) = topic(id, at as i32, TopicStatus::Untested, 5);
			rec.name = (*name).into();
			graph.topics.push(rec);
			graph.facts.extend(facts);
		}
		for pair in names.windows(2) {
			graph.links.push(GraphTopicLink { from: pair[0].0.into(), to: pair[1].0.into(), weight: 1 });
		}
		graph
	}

	#[test]
	fn lesson_matching_lights_active_and_done_steps_and_avoids_false_positives() {
		use super::super::sky_match::match_lesson_topics_slice;
		let calc = calc1_graph();

		let plan_focus = LessonFocus {
			active_step: Some("Limits and limit laws".into()),
			done_steps: vec!["Functions and graphs".into()],
			lesson_title: Some("Calculus 1: Functions and limits".into()),
		};
		let hi = match_lesson_topics_slice(&calc.topics, &plan_focus);
		assert_eq!(hi.active, HashSet::from(["c_lim".to_owned()]));
		assert_eq!(hi.done, HashSet::from(["c_fn".to_owned()]));

		let noisy = LessonFocus {
			active_step: Some("Step 2: LIMITS & Limit Laws!".into()),
			done_steps: vec!["Step 1 - functions & graphs".into()],
			lesson_title: None,
		};
		let hi_noisy = match_lesson_topics_slice(&calc.topics, &noisy);
		assert_eq!(hi_noisy.active, HashSet::from(["c_lim".to_owned()]));
		assert_eq!(hi_noisy.done, HashSet::from(["c_fn".to_owned()]));

		let plain_chat = LessonFocus { active_step: None, done_steps: Vec::new(), lesson_title: Some("Limits".into()) };
		assert_eq!(match_lesson_topics_slice(&calc.topics, &plain_chat).active, HashSet::from(["c_lim".to_owned()]));

		let bayesian = LessonFocus { active_step: None, done_steps: Vec::new(), lesson_title: Some("Understanding the Chain rule in depth".into()) };
		assert_eq!(match_lesson_topics_slice(&calc.topics, &bayesian).active, HashSet::from(["c_chain".to_owned()]));

		let accented = LessonFocus { active_step: None, done_steps: Vec::new(), lesson_title: Some("Re\u{301}visions".into()) };
		let mut french = calc1_graph();
		french.topics[0].name = "R\u{e9}visions".into();
		assert_eq!(match_lesson_topics_slice(&french.topics, &accented).active, HashSet::from(["c_fn".to_owned()]), "an accent kept apart from its letter");

		let by_id = LessonFocus { active_step: Some("c_mvt".into()), done_steps: Vec::new(), lesson_title: None };
		assert_eq!(match_lesson_topics_slice(&calc.topics, &by_id).active, HashSet::from(["c_mvt".to_owned()]));

		for title in ["Quick question", "Homework help", "Exam prep", "Review", "Lesson", "Chapter 1", "Help with problem 3", "General math"] {
			let focus = LessonFocus { active_step: None, done_steps: Vec::new(), lesson_title: Some(title.into()) };
			let hi = match_lesson_topics_slice(&calc.topics, &focus);
			assert!(hi.active.is_empty() && hi.done.is_empty(), "generic title {title:?} wrongly highlighted {hi:?}");
		}
	}
}
