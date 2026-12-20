//! The sky behind a chat in a space: its topics, each drawn as the Graph page draws it, in the fog
//! around the glass (`sky_place`), never under it. A space with a path shows the path's topics,
//! the map the teacher sketched; one with none shows its Graph topics. The topic currently being
//! learned lights up in the space's accent color with its connected links brightened, completed
//! plan steps and studied Graph topics light gently as done, and the rest stay a quiet constellation
//! of two small stars with no name at rest.

use std::collections::{HashMap, HashSet};

use gpui_kit::SharedString;
use gs_core::study::progress::TopicStatus;

use super::graph::Rect;
use super::graph_layout::{NAME_GAP, NAME_LINE, NAME_PX, StarTone, approx_text_width, layout_sky};
pub(crate) use super::sky_match::{LessonFocus, SkyHighlight, match_lesson_topics};
use super::sky_place::{EDGE, Figure, HIT_SLOP, LINK_CLEAR, NameBox, SIDE_LEAST, SkyRoom, Spot, crossing, in_fog, inside_share, place, runs_over, stars_box};
use crate::records::graph::{GraphFactRecord, GraphTopicLink, GraphTopicRecord, TopicGraph};
use crate::records::space_study::Path;

/// The size of a topic's name in the sky, in points.
pub(crate) const SKY_NAME_PX: f32 = 17.;
/// How much larger than the Graph page's names the sky's are: the figures are made at the Graph
/// page's sizes, and drawn this much larger.
const GROW: f32 = SKY_NAME_PX / NAME_PX;
/// The figures are made in a room this wide at most, so their stars keep the Graph page's least
/// size at every window size.
const FIGURE_ROOM_MOST: f32 = 759.;
/// A link stops this far from a topic's stars.
const LINK_GAP: f32 = 6.;
/// A topic not yet learned shows this many of its stars.
const DIM_STARS: usize = 2;
/// The stars of a path topic no Graph topic of its name gives facts to.
const PATH_STARS: usize = 5;
/// Extra hit padding around a named topic's label so clicking its title opens it in Graph too.
const NAME_HIT_PAD: f32 = 4.;

/// What the sky draws: a space's topics with their links and facts, and for each of its path's
/// topics the Graph topic of its name, if any, so clicking a sky star opens that topic in Graph.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SkyTopics {
	pub(crate) graph: TopicGraph,
	pub(crate) path: HashMap<SharedString, Option<SharedString>>,
}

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

/// What the Graph page draws for a space: its path topics merged with matching Graph topics plus
/// any real Graph topics not on the path, per-topic path metadata, and absorbed Graph topic ids
/// (`graph_topic_id -> path_topic_id`) for remapping linked notes and files.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct GraphTopics {
	pub(crate) graph: TopicGraph,
	pub(crate) path_topics: HashMap<SharedString, PathTopicMeta>,
	pub(crate) absorbed: HashMap<SharedString, SharedString>,
}
impl SkyTopics {
	/// Primary and optional fallback Graph topic id to focus when clicking sky topic `id`: prefers
	/// the linked Graph topic when a path topic has one, with `id` itself as fallback so absorbed
	/// path topics focus cleanly too.
	pub(crate) fn graph_targets(&self, id: &str) -> (SharedString, Option<SharedString>) {
		match self.path.get(id) {
			Some(Some(graph_topic)) if graph_topic.as_ref() != id => (graph_topic.clone(), Some(id.to_owned().into())),
			_ => (id.to_owned().into(), None),
		}
	}
}

/// How a topic stands in the sky right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TopicState {
	/// Not yet studied in the Graph or current lesson: quiet dim background stars, no name at rest.
	Dim,
	/// Studied in the Graph or completed in the current lesson's study plan.
	Done,
	/// Currently being learned in this active lesson: highlighted in the space's accent color.
	Active,
}

/// The topics of the space's `path`, or of its `graph` when it has no path. A path topic stands in
/// the path's order, linked from each topic it builds on. The Graph topic of its name lends it its
/// facts once one of them was answered or studied, so they show its progress; otherwise it gets
/// `PATH_STARS` stars, toned by the answers given on the path.
pub(crate) fn sky_topics(path: Option<&Path>, graph: TopicGraph) -> SkyTopics {
	let merged = merge_path_topics(path, graph, false);
	let path = merged
		.path_topics
		.into_iter()
		.map(|(id, meta)| {
			let graph_topic = match meta.teach {
				Teach::Topic(gt) => Some(gt),
				Teach::PathTopic(_) => None,
			};
			(id, graph_topic)
		})
		.collect();
	SkyTopics { graph: merged.graph, path }
}

/// The Graph page's topics for a space: reuses the exact same path merge as `sky_topics`, while
/// lending any real Graph facts of a matching topic and keeping every real Graph topic not on the
/// path so zero studied or extracted facts disappear from the Graph page.
pub(crate) fn graph_topics(path: Option<&Path>, graph: TopicGraph) -> GraphTopics {
	merge_path_topics(path, graph, true)
}

fn merge_path_topics(path: Option<&Path>, graph: TopicGraph, keep_all_graph: bool) -> GraphTopics {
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
		let use_lent = if keep_all_graph { !lent.is_empty() } else { lent.iter().any(|fact| fact.rate.is_some() || fact.in_lessons) };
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
					answered: usize::from(topic.rate.is_some()),
					rate: topic.rate,
					latest: None,
					moon_phase: 0,
				})
				.collect();
			(stars, true)
		};
		let (status, rate, right, hinted, answered, sure_misses) = match graph_topic.filter(|_| keep_all_graph && use_lent) {
			Some(gt) => (
				if topic.answered > 0 { topic.status } else { gt.status },
				topic.rate.or(gt.rate),
				topic.right.max(gt.right),
				topic.hinted.max(gt.hinted),
				topic.answered.max(gt.answered),
				gt.sure_misses,
			),
			None => (topic.status, topic.rate, topic.right, topic.hinted, topic.answered, 0),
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
	if keep_all_graph {
		append_unmatched_graph_topics(path.topics.len(), &graph, &facts, &absorbed, &mut included_facts, &mut seen_links, &mut sky);
	}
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

/// One star of a topic, from the topic's middle.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SkyStar {
	pub(crate) dx: f32,
	pub(crate) dy: f32,
	pub(crate) tone: StarTone,
}

/// One topic as the sky draws it, placed in the page.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SkyTopic {
	pub(crate) id: String,
	pub(crate) name: String,
	/// Its name's lines, wrapped as the Graph page wraps them.
	pub(crate) lines: Vec<String>,
	/// Whether this topic is currently being learned (`Active`), done/studied (`Done`), or unstudied (`Dim`).
	pub(crate) state: TopicState,
	/// Lit (`Active` or `Done`), with room for its name.
	pub(crate) named: bool,
	/// Its middle, from the page's top left.
	pub(crate) x: f32,
	pub(crate) y: f32,
	/// How far its stars reach from its middle.
	pub(crate) r: f32,
	/// How far under its middle its name starts.
	pub(crate) name_dy: f32,
	/// The side of each of its stars.
	pub(crate) star: f32,
	pub(crate) stars: Vec<SkyStar>,
}

impl SkyTopic {
	/// What it takes at `at`: its stars' box, and its name's while named.
	pub(crate) fn takes(&self, at: (f32, f32)) -> [Option<Rect>; 2] {
		[Some(stars_box(at, self.r)), self.named.then(|| self.name_box().at(at))]
	}

	pub(crate) fn name_box(&self) -> NameBox {
		let w = self.lines.iter().map(|line| approx_text_width(line) * GROW).fold(0., f32::max);
		NameBox { w, h: self.lines.len() as f32 * NAME_LINE * GROW, dy: self.name_dy }
	}
}

/// A piece of a link, from one point of the page to another, and whether it touches an active topic.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SkyLink {
	pub(crate) from: (f32, f32),
	pub(crate) to: (f32, f32),
	pub(crate) active: bool,
}

/// The sky laid out in `room`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SkyPicture {
	pub(crate) room: SkyRoom,
	pub(crate) topics: Vec<SkyTopic>,
	pub(crate) links: Vec<SkyLink>,
}

/// Whether `topic` was learned or studied in the Graph: answered, or one of its facts was in a lesson.
fn is_studied(topic: &GraphTopicRecord, facts: &HashMap<&str, &GraphFactRecord>) -> bool {
	topic.status != TopicStatus::Untested || topic.members.iter().any(|id| facts.get(id.as_ref()).is_some_and(|fact| fact.in_lessons))
}

/// Determines `topic`'s sky state from the live lesson highlight and its Graph study status.
fn topic_state(topic: &GraphTopicRecord, facts: &HashMap<&str, &GraphFactRecord>, highlight: &SkyHighlight) -> TopicState {
	if highlight.active.contains(topic.id.as_ref()) {
		TopicState::Active
	} else if highlight.done.contains(topic.id.as_ref()) || is_studied(topic, facts) {
		TopicState::Done
	} else {
		TopicState::Dim
	}
}

/// Lays `graph` out in `room`'s fog with `highlight` applied. Each topic's figure and name are the
/// Graph page's, grown to the sky's size; a topic not yet learned keeps two of its stars, so it
/// takes little room, while `Active` and `Done` topics keep all their stars and `Active` topics
/// take highest placement and link priority.
pub(crate) fn lay_out(graph: &TopicGraph, room: &SkyRoom, highlight: &SkyHighlight) -> SkyPicture {
	let facts: HashMap<&str, &GraphFactRecord> = graph.facts.iter().map(|fact| (fact.id.as_ref(), fact)).collect();
	let mut topics: Vec<(&GraphTopicRecord, TopicState)> =
		graph.topics.iter().filter(|t| !t.ungrouped && !t.members.is_empty()).map(|t| (t, topic_state(t, &facts, highlight))).collect();
	topics.sort_by_key(|(t, _)| t.column);
	let records: Vec<GraphTopicRecord> = topics
		.iter()
		.map(|(t, state)| if *state != TopicState::Dim { (*t).clone() } else { GraphTopicRecord { members: t.members.iter().take(DIM_STARS).cloned().collect(), ..(*t).clone() } })
		.collect();
	let ids: HashSet<&str> = topics.iter().map(|(t, _)| t.id.as_ref()).collect();
	let links: Vec<&GraphTopicLink> = graph.links.iter().filter(|link| ids.contains(link.from.as_ref()) && ids.contains(link.to.as_ref())).collect();
	// Names wrap to the narrower side holding a sky so both sides fit named topics, and the figures
	// keep the Graph page's sizes.
	let (page_w, page_h) = room.page;
	let left_side = room.glass.iter().map(|g| g.x0).fold(page_w, f32::min);
	let right_side = page_w - room.glass.iter().map(|g| g.x1).fold(0., f32::max);
	let side = if left_side >= SIDE_LEAST && right_side >= SIDE_LEAST { left_side.min(right_side) } else { left_side.max(right_side) };
	let figure_w = ((side - 2. * EDGE) / GROW * 5.5).clamp(240., FIGURE_ROOM_MOST);
	let owned: Vec<GraphTopicLink> = links.iter().map(|link| (*link).clone()).collect();
	let sky = layout_sky(&records, &owned, &graph.facts, figure_w, figure_w * page_h / page_w.max(1.));
	let made: Vec<(&GraphTopicRecord, TopicState, &super::graph_layout::Cluster)> = topics.iter().filter_map(|&(t, state)| Some((t, state, sky.cluster(&t.id)?))).collect();
	let figures: Vec<Figure> = made
		.iter()
		.map(|&(_, state, cluster)| {
			let lit = state != TopicState::Dim;
			Figure {
				r: cluster.r * GROW,
				name: lit.then(|| NameBox {
					w: cluster.text.iter().map(|line| approx_text_width(line) * GROW).fold(0., f32::max),
					h: cluster.text.len() as f32 * NAME_LINE * GROW,
					dy: (cluster.r + NAME_GAP) * GROW,
				}),
				priority: match state {
					TopicState::Active => 2,
					TopicState::Done => 1,
					TopicState::Dim => 0,
				},
				seed: (cluster.cx / sky.width.max(1.), cluster.cy / sky.height.max(1.)),
			}
		})
		.collect();
	let at: HashMap<&str, usize> = made.iter().enumerate().map(|(i, (t, ..))| (t.id.as_ref(), i)).collect();
	let pairs: Vec<(usize, usize)> = links.iter().filter_map(|link| Some((*at.get(link.from.as_ref())?, *at.get(link.to.as_ref())?))).collect();
	let spots = place(room, &figures, &pairs);
	let mut placed: Vec<Option<usize>> = vec![None; made.len()];
	let mut picture = SkyPicture { room: room.clone(), topics: Vec::new(), links: Vec::new() };
	for (i, ((topic, state, cluster), spot)) in made.iter().zip(&spots).enumerate() {
		let Some(Spot { at: (x, y), named }) = *spot else { continue };
		placed[i] = Some(picture.topics.len());
		picture.topics.push(SkyTopic {
			id: topic.id.to_string(),
			name: cluster.name.clone(),
			lines: cluster.text.clone(),
			state: *state,
			named,
			x,
			y,
			r: cluster.r * GROW,
			name_dy: (cluster.r + NAME_GAP) * GROW,
			star: sky.s * GROW,
			stars: cluster
				.stars
				.iter()
				.map(|star| {
					// A completed plan step with 0 graded Graph facts yet lifts from dim gray to studied tone.
					let tone = if *state == TopicState::Done && star.tone == StarTone::NotStudied { StarTone::Studied } else { star.tone };
					SkyStar { dx: (star.cx - cluster.cx) * GROW, dy: (star.cy - cluster.cy) * GROW, tone }
				})
				.collect(),
		});
	}
	picture.links = kept_links(&picture, &pairs, &placed);
	picture
}

/// Resolves non-crossing link pieces: links touching an active topic come first, then lit-to-lit
/// and shorter links, so prerequisites and unlocks-next around the current lesson never drop for
/// a distant background link.
fn kept_links(picture: &SkyPicture, pairs: &[(usize, usize)], placed: &[Option<usize>]) -> Vec<SkyLink> {
	let mut edges: Vec<(usize, usize)> = pairs.iter().filter_map(|&(a, z)| Some((placed[a]?, placed[z]?))).collect();
	edges.sort_by(|&(a0, z0), &(a1, z1)| {
		let rank = |a: usize, z: usize| {
			let (sa, sz) = (picture.topics[a].state, picture.topics[z].state);
			if sa == TopicState::Active || sz == TopicState::Active {
				0
			} else {
				3 - usize::from(sa != TopicState::Dim) - usize::from(sz != TopicState::Dim)
			}
		};
		let dist = |a: usize, z: usize| (picture.topics[z].x - picture.topics[a].x).hypot(picture.topics[z].y - picture.topics[a].y);
		rank(a0, z0).cmp(&rank(a1, z1)).then(dist(a0, z0).total_cmp(&dist(a1, z1)))
	});
	let mut links: Vec<SkyLink> = Vec::new();
	for (a, z) in edges {
		let pieces = link_pieces(picture, a, z);
		if !pieces.is_empty() && pieces.iter().all(|piece| !links.iter().any(|kept| crossing((piece.from, piece.to), (kept.from, kept.to)).is_some())) {
			links.extend(pieces);
		}
	}
	links
}

/// The pieces of the link between topics `a` and `z` that show: a straight line that stops short
/// of their stars and names, less what the glass hides. None where a piece would run over another
/// topic's stars or name, where the glass only clips the line, or where a cross-glass link would
/// leave a steep or one-sided stub stopping mid-air against the glass.
fn link_pieces(picture: &SkyPicture, a: usize, z: usize) -> Vec<SkyLink> {
	let (from, to) = (&picture.topics[a], &picture.topics[z]);
	if picture.room.clips((from.x, from.y), (to.x, to.y)) {
		return Vec::new();
	}
	let Some((start, end)) = trimmed(from, to) else { return Vec::new() };
	// A piece between two stretches of glass touches neither topic, so it would float in the fog.
	let pieces: Vec<((f32, f32), (f32, f32))> = in_fog(&picture.room, start, end).into_iter().filter(|&(from, to)| from == start || to == end).collect();
	let crosses_glass = pieces.as_slice() != [(start, end)];
	if crosses_glass && (pieces.len() != 2 || (to.y - from.y).abs() > 0.35 * (to.x - from.x).abs()) {
		return Vec::new();
	}
	let parts: Vec<Rect> = picture.topics.iter().enumerate().filter(|&(at, _)| at != a && at != z).flat_map(|(_, topic)| topic.takes((topic.x, topic.y))).flatten().collect();
	let own_names: Vec<Rect> = [from, to].into_iter().filter(|topic| topic.named).map(|topic| topic.name_box().at((topic.x, topic.y))).collect();
	if pieces.iter().any(|piece| parts.iter().chain(&own_names).any(|part| runs_over(*piece, *part))) {
		return Vec::new();
	}
	let active = from.state == TopicState::Active || to.state == TopicState::Active;
	pieces.into_iter().map(|(from, to)| SkyLink { from, to, active }).collect()
}

/// The line from topic `a` to topic `z`, stopped short of each one's stars and name (kept
/// `LINK_CLEAR` clear of each name).
fn trimmed(a: &SkyTopic, z: &SkyTopic) -> Option<((f32, f32), (f32, f32))> {
	let (dx, dy) = (z.x - a.x, z.y - a.y);
	let length = dx.hypot(dy);
	if length < 1. {
		return None;
	}
	let clear = |r: Rect| Rect { x0: r.x0 - LINK_CLEAR, x1: r.x1 + LINK_CLEAR, y0: r.y0 - LINK_CLEAR, y1: r.y1 + LINK_CLEAR };
	// The shares of the way the line runs over each end's stars, and over its name.
	let over = |topic: &SkyTopic| ((topic.r + LINK_GAP) / length, topic.named.then(|| inside_share((a.x, a.y), (dx, dy), clear(topic.name_box().at((topic.x, topic.y))))).flatten());
	let (a_disc, a_name) = over(a);
	let (z_disc, z_name) = over(z);
	let start = a_name.map_or(a_disc, |(_, out)| a_disc.max(out + LINK_GAP / length));
	let end = z_name.map_or(1. - z_disc, |(inside, _)| (1. - z_disc).min(inside - LINK_GAP / length));
	(end > start).then_some(((a.x + dx * start, a.y + dy * start), (a.x + dx * end, a.y + dy * end)))
}

/// `picture` carried into `now`, the same page with its glass moved, while every topic and link
/// still stands in the fog there and every stretch of fog large enough for stars holds some: so a
/// pair that grows with its chat keeps its sky, and only a new page, a glass that came over the
/// sky, or fog that opened where the sky has no stars lays it out anew.
pub(crate) fn carried(picture: &SkyPicture, now: &SkyRoom) -> Option<SkyPicture> {
	if picture.room.page != now.page {
		return None;
	}
	let topics: Vec<SkyTopic> = picture
		.topics
		.iter()
		.map(|topic| {
			let (x, y) = picture.room.carry(now, (topic.x, topic.y));
			SkyTopic { x, y, ..topic.clone() }
		})
		.collect();
	let links: Vec<SkyLink> = picture
		.links
		.iter()
		.map(|link| SkyLink { from: picture.room.carry(now, link.from), to: picture.room.carry(now, link.to), active: link.active })
		.collect();
	let length = |a: (f32, f32), z: (f32, f32)| (z.0 - a.0).hypot(z.1 - a.1);
	let topics_in_fog = topics.iter().all(|topic| {
		let [stars, name] = topic.takes((topic.x, topic.y));
		stars.is_none_or(|r| now.fog_holds(r)) && name.is_none_or(|r| now.name_holds(r))
	});
	let links_in_fog = links.iter().all(|link| matches!(in_fog(now, link.from, link.to).as_slice(), [piece] if (length(piece.0, piece.1) - length(link.from, link.to)).abs() < 0.5));
	// A stretch of fog that grew big enough to hold stars lays the sky out anew, so it holds some.
	let least = topics.iter().map(|topic| topic.r).fold(f32::INFINITY, f32::min);
	let bare = now.leaves_bare(&topics.iter().map(|topic| (topic.x, topic.y)).collect::<Vec<_>>(), least);
	(topics_in_fog && links_in_fog && !bare).then(|| SkyPicture { room: now.clone(), topics, links })
}

/// Where each topic stood in the page, by its id.
pub(crate) type Stood = HashMap<String, (f32, f32)>;

/// Where each topic of `picture` stands in the page this frame, in `picture`'s order: its place
/// carried into the room as it stands now (`now`) while the glass glides, and on its way from where
/// it stood (`from`) the share `travel` of the way.
pub(crate) fn places(picture: &SkyPicture, now: &SkyRoom, from: Option<(&Stood, f32)>) -> Vec<(f32, f32)> {
	picture
		.topics
		.iter()
		.map(|topic| {
			let to = picture.room.carry(now, (topic.x, topic.y));
			match from.and_then(|(from, share)| Some((*from.get(&topic.id)?, share))) {
				Some(((x, y), share)) => (x + (to.0 - x) * share, y + (to.1 - y) * share),
				None => to,
			}
		})
		.collect()
}

/// Any topic (active, done, or dim) under the pointer `(x, y)`, by its index in `picture` and
/// `placed`. Hits a topic's stars cluster (with `HIT_SLOP`) or its visible name box when named.
pub(crate) fn topic_under(picture: &SkyPicture, placed: &[(f32, f32)], (x, y): (f32, f32)) -> Option<usize> {
	picture
		.topics
		.iter()
		.zip(placed)
		.enumerate()
		.filter(|(_, (topic, (tx, ty)))| {
			let (tx, ty) = (*tx, *ty);
			let on_stars = (x - tx).hypot(y - ty) <= topic.r + HIT_SLOP;
			let on_name = topic.named && {
				let r = topic.name_box().at((tx, ty));
				x >= r.x0 - NAME_HIT_PAD && x <= r.x1 + NAME_HIT_PAD && y >= r.y0 - NAME_HIT_PAD && y <= r.y1 + NAME_HIT_PAD
			};
			on_stars || on_name
		})
		.min_by(|(_, (_, a)), (_, (_, b))| (x - a.0).hypot(y - a.1).total_cmp(&(x - b.0).hypot(y - b.1)))
		.map(|(at, _)| at)
}

#[cfg(test)]
mod tests {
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
			answered: 0,
			sure_misses: 0,
		};
		(record, facts)
	}

	/// `count` topics, the first half learned, each linked to the next.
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

	/// A 1440 by 852 page with the chat's column alone in its middle.
	fn chat_room() -> SkyRoom {
		SkyRoom::new((1440., 852.), [Rect { x0: 358., x1: 1082., y0: 12., y1: 840. }])
	}

	/// The pages the sky stands in at the real sizes: the chat alone at 1440 and 1100, the chat
	/// with its right column (its cards ending at 400) at 1440, and the two floating in the middle
	/// of a 2200 by 1252 page.
	fn rooms() -> Vec<(&'static str, SkyRoom)> {
		vec![
			("chat 1440", chat_room()),
			("chat 1100", SkyRoom::new((1100., 712.), [Rect { x0: 188., x1: 912., y0: 12., y1: 700. }])),
			("lesson 1440", SkyRoom::new((1440., 852.), [Rect { x0: 166., x1: 890., y0: 12., y1: 840. }, Rect { x0: 906., x1: 1274., y0: 12., y1: 400. }])),
			("lesson 2200", SkyRoom::new((2200., 1252.), [Rect { x0: 546., x1: 1270., y0: 146., y1: 1106. }, Rect { x0: 1286., x1: 1654., y0: 146., y1: 700. }])),
		]
	}

	/// Each part a laid out topic takes: its stars' box, and its name's while named.
	fn parts(picture: &SkyPicture) -> Vec<(usize, Rect)> {
		picture.topics.iter().enumerate().flat_map(|(at, topic)| topic.takes((topic.x, topic.y)).into_iter().flatten().map(move |part| (at, part))).collect()
	}

	fn plain() -> SkyHighlight {
		SkyHighlight::default()
	}

	#[test]
	fn the_topics_stand_in_the_fog_and_no_link_runs_over_a_name_or_a_star() {
		for (label, room) in rooms() {
			for count in [12, 24] {
				let picture = lay_out(&graph_of(count), &room, &plain());
				let dim = picture.topics.iter().filter(|t| t.state == TopicState::Dim).count();
				assert!(dim * 10 >= count as usize / 2 * 9, "{label}: only {dim} of {} topics not yet learned found room", count / 2);
				let all = parts(&picture);
				for (at, part) in &all {
					assert!(room.fog_holds(*part), "{label}: {} stands out of the fog at {part:?}", picture.topics[*at].id);
				}
				for (i, (a, one)) in all.iter().enumerate() {
					for (z, other) in &all[i + 1..] {
						assert!(a == z || !one.collides(*other, 0., 0.), "{label}: {} and {} meet", picture.topics[*a].id, picture.topics[*z].id);
					}
				}
				for piece in &picture.links {
					let seg = (piece.from, piece.to);
					for topic in &picture.topics {
						assert!(from_line((topic.x, topic.y), seg) >= topic.r, "{label}: a link runs over the stars of {}", topic.id);
						assert!(!topic.named || !runs_over(seg, topic.name_box().at((topic.x, topic.y))), "{label}: a link runs over the name of {}", topic.id);
					}
					for glass in &room.glass {
						assert!(!runs_over(seg, *glass), "{label}: a link runs under the glass");
					}
				}
				assert!(picture.topics.iter().filter(|t| t.state != TopicState::Dim && t.named).count() >= 2, "{label}: too few learned topics kept their names");
			}
		}
	}

	#[test]
	fn the_topics_spread_over_all_the_fog_with_few_crossings() {
		for (label, room) in rooms() {
			for count in [12, 24] {
				let picture = lay_out(&graph_of(count), &room, &plain());
				let pair_x = (room.glass.iter().map(|g| g.x0).fold(f32::INFINITY, f32::min), room.glass.iter().map(|g| g.x1).fold(0., f32::max));
				for side in [0, 1] {
					let on: Vec<&SkyTopic> = picture.topics.iter().filter(|t| if side == 0 { t.x < pair_x.0 } else { t.x > pair_x.1 }).collect();
					assert!(on.len() >= 2, "{label}, {count} topics: side {side} holds {} topics", on.len());
					let width = if side == 0 { pair_x.0 } else { room.page.0 - pair_x.1 } - 2. * EDGE;
					let (_, wide) = span(on.iter().map(|t| t.x));
					let (_, tall) = span(on.iter().map(|t| t.y));
					// A side too narrow for two names abreast names about two topics and is a column.
					assert!(width < 200. || wide >= width * 0.3, "{label}, {count} topics: side {side} stands in a column, {wide} of {width} across");
					assert!(width >= 200. || on.iter().filter(|t| t.named).count() <= 3, "{label}, {count} topics: side {side} names too many topics for its width");
					assert!(tall >= room.page.1 * 0.4, "{label}, {count} topics: side {side} keeps to a strip, {tall} tall");
				}
				let mut crossings = 0;
				for (i, a) in picture.links.iter().enumerate() {
					crossings += picture.links[i + 1..].iter().filter(|b| crossing_point((a.from, a.to), (b.from, b.to))).count();
				}
				assert_eq!(crossings, 0, "{label}, {count} topics: {crossings} links cross");
			}
		}
		// The fog under a short right column, and above and below a pair floating in a tall page,
		// hold stars too.
		let picture = lay_out(&graph_of(24), &rooms()[2].1, &plain());
		assert!(picture.topics.iter().any(|t| t.x > 906. && t.x < 1274. && t.y > 400.), "no topic stands under the short right column");
		let picture = lay_out(&graph_of(24), &rooms()[3].1, &plain());
		assert!(picture.topics.iter().any(|t| t.x > 546. && t.x < 1654. && t.y < 146.), "no topic stands above the floating pair");
		assert!(picture.topics.iter().any(|t| t.x > 546. && t.x < 1654. && t.y > 1106.), "no topic stands below the floating pair");
		assert!(picture.topics.iter().any(|t| t.x > 1286. && t.x < 1654. && t.y > 700. && t.y < 1106.), "no topic stands under the floating pair's short right column");
		// Each side of a chat alone holds about as many topics.
		let picture = lay_out(&graph_of(12), &SkyRoom::new((2200., 1252.), [Rect { x0: 738., x1: 1462., y0: 12., y1: 1240. }]), &plain());
		let left = picture.topics.iter().filter(|t| t.x < 738.).count();
		assert!(left.abs_diff(picture.topics.len() - left) <= 1, "{left} of {} topics stand left of the chat", picture.topics.len());
	}

	/// How far `p` is from the nearest point of the piece.
	fn from_line(p: (f32, f32), (a, z): ((f32, f32), (f32, f32))) -> f32 {
		let (dx, dy) = (z.0 - a.0, z.1 - a.1);
		let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0., 1.);
		(p.0 - a.0 - dx * t).hypot(p.1 - a.1 - dy * t)
	}

	/// Whether the two pieces cross.
	fn crossing_point((p, q): ((f32, f32), (f32, f32)), (r, t): ((f32, f32), (f32, f32))) -> bool {
		let side = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
		side(p, q, r) * side(p, q, t) < 0. && side(r, t, p) * side(r, t, q) < 0.
	}

	/// The lowest of `values`, and how far the highest is past it.
	fn span(values: impl Iterator<Item = f32>) -> (f32, f32) {
		let (low, high) = values.fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), v| (low.min(v), high.max(v)));
		(low, high - low)
	}

	#[test]
	fn linked_topics_stand_near_each_other() {
		let picture = lay_out(&graph_of(12), &chat_room(), &plain());
		let at = |id: String| picture.topics.iter().find(|topic| topic.id == id).map(|topic| (topic.x, topic.y));
		let mut linked: Vec<f32> = (0..11).filter_map(|i| Some((at(format!("t{i:02}"))?, at(format!("t{:02}", i + 1))?))).map(|(a, z)| (a.0 - z.0).hypot(a.1 - z.1)).collect();
		let mut every: Vec<f32> = picture.topics.iter().enumerate().flat_map(|(i, a)| picture.topics[i + 1..].iter().map(move |z| (a.x - z.x).hypot(a.y - z.y))).collect();
		linked.sort_by(f32::total_cmp);
		every.sort_by(f32::total_cmp);
		assert!(linked[linked.len() / 2] * 2. <= every[every.len() / 2], "linked topics stand as far apart as any two: {linked:?}");
	}

	#[test]
	fn a_topic_not_yet_learned_is_two_small_stars_with_no_name() {
		let picture = lay_out(&graph(), &chat_room(), &plain());
		assert_eq!(picture.topics.len(), 8);
		for topic in &picture.topics {
			let learned = topic.id.as_str() < "t04";
			assert_eq!(topic.state != TopicState::Dim, learned, "{}", topic.id);
			assert_eq!(topic.stars.len(), if learned { 6 } else { DIM_STARS }, "{}", topic.id);
			assert!(!topic.named || topic.state != TopicState::Dim, "{} is named, not learned", topic.id);
		}
		assert!(picture.topics.iter().filter(|t| t.state != TopicState::Dim).all(|t| t.named), "a learned topic lost its name with room for it");
		// A topic studied in a lesson, never answered, is lit too.
		let mut studied = graph();
		studied.facts.iter_mut().filter(|fact| fact.id.starts_with("t06_")).for_each(|fact| fact.in_lessons = true);
		assert!(lay_out(&studied, &chat_room(), &plain()).topics.iter().any(|t| t.id == "t06" && t.state != TopicState::Dim));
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
			answered: usize::from(rate.is_some()),
			after: after.iter().map(|on| (*on).to_owned().into()).collect(),
			graph_topic: graph_topic.map(|id| id.to_owned().into()),
		}
	}

	#[test]
	fn a_space_with_a_path_draws_its_path_topics_linked_by_what_they_build_on() {
		assert_eq!(sky_topics(None, graph()), SkyTopics { graph: graph(), path: HashMap::new() }, "a space with no path draws its Graph topics");
		let mut studied = graph();
		studied.facts.iter_mut().filter(|fact| fact.id.starts_with("t06_")).for_each(|fact| fact.in_lessons = true);
		let path = Path {
			goal: "probability".into(),
			topics: vec![
				path_topic("p_a", TopicStatus::Untested, None, &[], Some("t06")),
				path_topic("p_b", TopicStatus::Shaky, Some(0.6), &["p_a"], None),
				path_topic("p_c", TopicStatus::Untested, None, &["p_a", "p_b"], Some("t_gone")),
				path_topic("p_d", TopicStatus::Shaky, Some(0.6), &[], Some("t05")),
			],
			next_id: None,
		};
		let sky = sky_topics(Some(&path), studied);
		let ids: Vec<(&str, i32)> = sky.graph.topics.iter().map(|topic| (topic.id.as_ref(), topic.column)).collect();
		assert_eq!(ids, [("p_a", 0), ("p_b", 1), ("p_c", 2), ("p_d", 3)], "only the path's topics, in its order");
		let links: Vec<(&str, &str)> = sky.graph.links.iter().map(|link| (link.from.as_ref(), link.to.as_ref())).collect();
		assert_eq!(links, [("p_a", "p_b"), ("p_a", "p_c"), ("p_b", "p_c")]);
		let picture = lay_out(&sky.graph, &chat_room(), &plain());
		let at = |id: &str| picture.topics.iter().find(|topic| topic.id == id).unwrap();
		assert!(at("p_a").state != TopicState::Dim && at("p_a").stars.len() == 6, "the studied Graph topic of its name lights it with its facts");
		assert!(at("p_b").state != TopicState::Dim && at("p_b").stars.len() == PATH_STARS, "a topic answered on the path is lit with its own stars");
		assert!(at("p_c").state == TopicState::Dim && at("p_c").stars.len() == DIM_STARS, "a topic not yet learned stays dim");
		assert!(at("p_d").state != TopicState::Dim && at("p_d").stars.len() == PATH_STARS, "a Graph topic whose facts were never answered or studied lends none");
		assert!(at("p_d").stars.iter().all(|star| star.tone != StarTone::NotStudied), "a lit topic's stars read as not studied");
		assert_eq!(sky.graph_targets("p_a"), (SharedString::from("t06"), Some(SharedString::from("p_a"))), "clicking a path topic with a linked Graph topic targets that Graph topic with path id fallback");
		assert_eq!(sky.graph_targets("p_b"), (SharedString::from("p_b"), None), "one with no linked Graph topic targets its own path topic id");
		assert_eq!(sky.graph_targets("p_c"), (SharedString::from("p_c"), None), "a gone Graph topic falls back to its own path topic id");
		assert_eq!(sky_topics(None, graph()).graph_targets("t01"), (SharedString::from("t01"), None));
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
		// Matched Graph topics (t00, t05) lend their real facts with topic_id remapped to the path id.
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
		// Unmatched real Graph topics (t01..t04, t06, t07) and their facts are never dropped.
		assert!(merged.graph.topics.iter().any(|t| t.id.as_ref() == "t07"), "unmatched real Graph topic vanished");
		assert!(merged.graph.facts.iter().any(|f| f.id.as_ref() == "t07_f0"), "unmatched real Graph facts vanished");
		// Link from absorbed t00 to kept t07 is remapped to p_studied -> t07.
		assert!(merged.graph.links.iter().any(|l| l.from.as_ref() == "p_studied" && l.to.as_ref() == "t07"));
	}

	#[test]
	fn a_crowded_fog_names_fewer_topics_and_never_one_over_another() {
		let mut crowded = TopicGraph::default();
		for at in 0..30 {
			let (record, facts) = topic(&format!("t{at:02}"), at % 3, TopicStatus::Strong, 4);
			crowded.topics.push(record);
			crowded.facts.extend(facts);
		}
		let room = SkyRoom::new((1250., 852.), [Rect { x0: 160., x1: 1090., y0: 12., y1: 840. }]);
		let picture = lay_out(&crowded, &room, &plain());
		let named: Vec<&SkyTopic> = picture.topics.iter().filter(|t| t.named).collect();
		assert!(!named.is_empty() && named.len() < 30, "{} of 30 named in a narrow fog", named.len());
		for (at, a) in named.iter().enumerate() {
			for b in &named[at + 1..] {
				assert!(!a.name_box().at((a.x, a.y)).collides(b.name_box().at((b.x, b.y)), 4., 2.), "{} and {} share their names' room", a.id, b.id);
			}
		}
	}

	#[test]
	fn a_gliding_glass_carries_the_places_and_a_new_layout_travels_from_the_old() {
		let topic = SkyTopic { id: "t".into(), name: "T".into(), lines: Vec::new(), state: TopicState::Done, named: true, x: 179., y: 200., r: 10., name_dy: 0., star: 4., stars: Vec::new() };
		let picture = SkyPicture { room: chat_room(), topics: vec![topic], links: Vec::new() };
		let wider = SkyRoom::new((1640., 852.), [Rect { x0: 458., x1: 1182., y0: 12., y1: 840. }]);
		assert_eq!(places(&picture, &wider, None), vec![(229., 200.)]);
		let from = HashMap::from([("t".to_owned(), (129., 200.))]);
		assert_eq!(places(&picture, &wider, Some((&from, 0.5))), vec![(179., 200.)]);
		assert_eq!(places(&picture, &wider, Some((&from, 1.))), vec![(229., 200.)]);
	}

	#[test]
	fn a_pair_whose_glass_moves_in_the_same_page_keeps_its_sky_while_the_fog_holds_it() {
		let room = |top: f32, bottom: f32, width: f32| SkyRoom::new((width, 1252.), [Rect { x0: 546., x1: 1270., y0: top, y1: bottom }, Rect { x0: 1286., x1: 1654., y0: top, y1: 700. }]);
		let picture = lay_out(&graph_of(24), &room(146., 1106., 2200.), &plain());
		// A shorter chat leaves more fog: every star keeps its place.
		let kept = carried(&picture, &room(146., 1000., 2200.)).expect("a shorter pair lays its sky out anew");
		assert_eq!(kept.topics.len(), picture.topics.len());
		for (before, after) in picture.topics.iter().zip(&kept.topics) {
			assert_eq!((before.id.as_str(), before.x, before.y), (after.id.as_str(), after.x, after.y), "a star moved as the pair changed height");
		}
		assert!(carried(&picture, &room(146., 1106., 2100.)).is_none(), "a narrower page keeps the old sky");
		// The right column's cards measured shorter than the room it first had open fog under it,
		// which the sky fills anew.
		let tall = SkyRoom::new((2200., 1252.), [Rect { x0: 546., x1: 1270., y0: 146., y1: 1106. }, Rect { x0: 1286., x1: 1654., y0: 146., y1: 1106. }]);
		let first = lay_out(&graph_of(24), &tall, &plain());
		assert!(carried(&first, &room(146., 1106., 2200.)).is_none(), "the fog opened under the right column stays bare");
		// A pair grown over the stars above or below it lays the sky out anew.
		if picture.topics.iter().any(|t| t.x > 522. && t.x < 1678.) {
			assert!(carried(&picture, &room(24., 1228., 2200.)).is_none(), "a pair over its stars keeps them");
		}
	}

	#[test]
	fn the_pointer_finds_any_star_and_named_label_in_the_sky() {
		let star = |id: &str, state: TopicState, named: bool| SkyTopic {
			id: id.into(),
			name: id.into(),
			lines: vec![id.into()],
			state,
			named,
			x: 0.,
			y: 0.,
			r: 6.,
			name_dy: 10.,
			star: 4.,
			stars: Vec::new(),
		};
		let picture = SkyPicture {
			room: chat_room(),
			topics: vec![star("active", TopicState::Active, true), star("done", TopicState::Done, true), star("dim", TopicState::Dim, false)],
			links: Vec::new(),
		};
		let placed = [(100., 100.), (100., 200.), (100., 300.)];
		assert_eq!(topic_under(&picture, &placed, (100., 100.)), Some(0));
		assert_eq!(topic_under(&picture, &placed, (100., 118.)), Some(0), "clicking a named topic's label hits it too");
		assert_eq!(topic_under(&picture, &placed, (100., 200.)), Some(1));
		assert_eq!(topic_under(&picture, &placed, (102., 302.)), Some(2));
		assert_eq!(topic_under(&picture, &placed, (100., 340.)), None);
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
		let calc = calc1_graph();

		// Calc 1 study plan: Step 1 done ("Functions and graphs"), Step 2 active ("Limits and limit laws").
		let plan_focus = LessonFocus {
			active_step: Some("Limits and limit laws".into()),
			done_steps: vec!["Functions and graphs".into()],
			lesson_title: Some("Calculus 1: Functions and limits".into()),
		};
		let hi = match_lesson_topics(&calc, &plan_focus);
		assert_eq!(hi.active, HashSet::from(["c_lim".to_owned()]));
		assert_eq!(hi.done, HashSet::from(["c_fn".to_owned()]));

		// Case-insensitive, punctuation-tolerant, and "Step N:" prefix stripping.
		let noisy = LessonFocus {
			active_step: Some("Step 2: LIMITS & Limit Laws!".into()),
			done_steps: vec!["Step 1 - functions & graphs".into()],
			lesson_title: None,
		};
		let hi_noisy = match_lesson_topics(&calc, &noisy);
		assert_eq!(hi_noisy.active, HashSet::from(["c_lim".to_owned()]));
		assert_eq!(hi_noisy.done, HashSet::from(["c_fn".to_owned()]));

		// Plain chat with NO study plan: falls back to lesson_title cleanly.
		let plain_chat = LessonFocus { active_step: None, done_steps: Vec::new(), lesson_title: Some("Limits".into()) };
		assert_eq!(match_lesson_topics(&calc, &plain_chat).active, HashSet::from(["c_lim".to_owned()]));

		let bayesian = LessonFocus { active_step: None, done_steps: Vec::new(), lesson_title: Some("Understanding the Chain rule in depth".into()) };
		assert_eq!(match_lesson_topics(&calc, &bayesian).active, HashSet::from(["c_chain".to_owned()]));

		// Direct topic id match works too.
		let by_id = LessonFocus { active_step: Some("c_mvt".into()), done_steps: Vec::new(), lesson_title: None };
		assert_eq!(match_lesson_topics(&calc, &by_id).active, HashSet::from(["c_mvt".to_owned()]));

		// Generic or unrelated chat titles must NEVER false-positive highlight random topics.
		for title in ["Quick question", "Homework help", "Exam prep", "Review", "Lesson", "Chapter 1", "Help with problem 3", "General math"] {
			let focus = LessonFocus { active_step: None, done_steps: Vec::new(), lesson_title: Some(title.into()) };
			let hi = match_lesson_topics(&calc, &focus);
			assert!(hi.active.is_empty() && hi.done.is_empty(), "generic title {title:?} wrongly highlighted {hi:?}");
		}
	}

	#[test]
	fn live_lesson_highlight_lights_untested_calc_topics_active_links_and_narrow_band_priority() {
		let calc = calc1_graph();
		let focus = LessonFocus {
			active_step: Some("Limits and limit laws".into()),
			done_steps: vec!["Functions and graphs".into()],
			lesson_title: Some("Calculus 1".into()),
		};
		let hi = match_lesson_topics(&calc, &focus);
		let picture = lay_out(&calc, &rooms()[2].1, &hi);
		let active = picture.topics.iter().find(|t| t.id == "c_lim").expect("active topic placed");
		let done = picture.topics.iter().find(|t| t.id == "c_fn").expect("done topic placed");
		let dim = picture.topics.iter().find(|t| t.id == "c_mvt").expect("dim topic placed");
		assert_eq!(active.state, TopicState::Active);
		assert!(active.named && active.stars.len() == 5, "active topic shows all stars and its name even with 0 graded facts");
		assert_eq!(done.state, TopicState::Done);
		assert!(done.named && done.stars.len() == 5, "done plan step shows all stars and its name");
		assert!(done.stars.iter().all(|s| s.tone == StarTone::Studied), "untested done plan step promotes dim gray stars to studied tone");
		assert_eq!(dim.state, TopicState::Dim);
		assert!(!dim.named && dim.stars.len() == DIM_STARS, "unstudied topic stays 2 dim stars with no name");
		assert!(picture.links.iter().any(|l| l.active), "connected links around the active topic are marked active");

		// Narrow 100 px side bands with many mastered topics still prioritize the active topic with its name.
		let mut crowded = graph_of(12);
		crowded.topics[11].name = "Limits and limit laws".into();
		for t in &mut crowded.topics[..10] {
			t.status = TopicStatus::Strong;
		}
		let hi_crowded = SkyHighlight { active: HashSet::from(["t11".to_owned()]), done: HashSet::new() };
		let narrow = SkyRoom::new((1134., 852.), [Rect { x0: 100., x1: 650., y0: 12., y1: 840. }, Rect { x0: 666., x1: 1034., y0: 12., y1: 666. }]);
		let pic = lay_out(&crowded, &narrow, &hi_crowded);
		let placed_active = pic.topics.iter().find(|t| t.id == "t11").expect("active topic kept in narrow band");
		assert_eq!(placed_active.state, TopicState::Active);
		assert!(placed_active.named, "active topic prioritized to keep its name in narrow 100 px bands");
	}

	#[test]
	fn messy_real_spaces_stay_clean_without_collapsing_or_going_blank() {
		// 0 topics: empty sky, no panic.
		assert!(lay_out(&TopicGraph::default(), &chat_room(), &plain()).topics.is_empty());

		// 1 topic: placed cleanly in the fog with its name.
		let mut single = TopicGraph::default();
		let (rec, facts) = topic("only", 0, TopicStatus::Strong, 5);
		single.topics.push(rec);
		single.facts.extend(facts);
		let one = lay_out(&single, &chat_room(), &plain());
		assert_eq!(one.topics.len(), 1);
		assert!(one.topics[0].named && chat_room().fog_holds(one.topics[0].name_box().at((one.topics[0].x, one.topics[0].y))));

		// 30 topics with long 6-10 word names and disconnected pieces: zero overlaps, zero links
		// over names or stars, all inside the fog.
		let mut long = TopicGraph::default();
		for at in 0..30 {
			let status = if at < 15 { TopicStatus::Strong } else { TopicStatus::Untested };
			let (mut rec, facts) = topic(&format!("l{at:02}"), at, status, 5);
			rec.name = format!("Conditional probability and Bayes theorem for rare events part {at}").into();
			long.topics.push(rec);
			long.facts.extend(facts);
			if at % 4 != 0 {
				long.links.push(GraphTopicLink { from: format!("l{:02}", at - 1).into(), to: format!("l{at:02}").into(), weight: 1 });
			}
		}
		let messy = lay_out(&long, &chat_room(), &plain());
		assert!(messy.topics.len() >= 18, "only {} of 30 long-named topics found room", messy.topics.len());
		assert!(messy.topics.iter().filter(|t| t.state != TopicState::Dim && t.named).count() >= 4, "too few long-named learned topics kept names");
		let all = parts(&messy);
		for (i, (a, one)) in all.iter().enumerate() {
			assert!(chat_room().fog_holds(*one), "long-named topic {} left the fog", messy.topics[*a].id);
			for (z, other) in &all[i + 1..] {
				assert!(a == z || !one.collides(*other, 0., 0.), "long-named topics {} and {} overlap", messy.topics[*a].id, messy.topics[*z].id);
			}
		}
		for piece in &messy.links {
			let seg = (piece.from, piece.to);
			for topic in &messy.topics {
				assert!(from_line((topic.x, topic.y), seg) >= topic.r, "a link runs over {}", topic.id);
				assert!(!topic.named || !runs_over(seg, topic.name_box().at((topic.x, topic.y))), "a link runs over the name of {}", topic.id);
			}
		}

		// 100% mastered space beside 100 px side bands and a full-height right column: lit topics
		// fall back to stars without names so both sides still hold stars instead of a blank sky.
		let mut mastered = TopicGraph::default();
		for at in 0..10 {
			let (rec, facts) = topic(&format!("m{at:02}"), at, TopicStatus::Strong, 5);
			mastered.topics.push(rec);
			mastered.facts.extend(facts);
		}
		let tight = SkyRoom::new((1134., 852.), [Rect { x0: 100., x1: 650., y0: 12., y1: 840. }, Rect { x0: 666., x1: 1034., y0: 12., y1: 840. }]);
		let drawn = lay_out(&mastered, &tight, &plain());
		assert!(drawn.topics.iter().any(|t| t.x < 100.), "no mastered star stood in the left 100 px band");
		assert!(drawn.topics.iter().any(|t| t.x > 1034.), "no mastered star stood in the right 100 px band");

		// Narrow 100 px side bands beside an open sidebar at 1440 hold a cleanly wrapped named
		// topic on each side rather than stacking bare orange clusters in one column.
		let mut sidebar_graph = graph_of(12);
		for (topic, name) in sidebar_graph.topics.iter_mut().zip([
			"Sample spaces", "Counting rules", "Conditional probability", "Independence", "Bayes' rule", "Random variables",
			"Expectation", "Variance", "Binomial", "Poisson", "Normal", "Central limit theorem",
		]) {
			topic.name = name.into();
		}
		let sidebar_room = SkyRoom::new((1134., 852.), [Rect { x0: 100., x1: 650., y0: 12., y1: 840. }, Rect { x0: 666., x1: 1034., y0: 12., y1: 666. }]);
		let sidebar_pic = lay_out(&sidebar_graph, &sidebar_room, &plain());
		assert!(sidebar_pic.topics.iter().any(|t| t.x < 100. && t.named), "left 100 px band held no named topic");
		assert!(sidebar_pic.topics.iter().any(|t| t.x > 1034. && t.named), "right 100 px band held no named topic");
		for topic in &sidebar_pic.topics {
			assert!(sidebar_room.fog_holds(stars_box((topic.x, topic.y), topic.r)), "stars left 24 px fog margin");
			assert!(!topic.named || sidebar_room.name_holds(topic.name_box().at((topic.x, topic.y))), "name left margin");
		}
	}
}
