//! The sky behind a chat in a space: its topics, each drawn as the Graph page draws it, in the fog
//! around the glass (`sky_place`), never under it. A space with a path shows the path's topics,
//! the map the teacher sketched; one with none shows its Graph topics. A topic learned or studied
//! is lit, with all its stars and its name where it has room; the others show two small stars and
//! no name.

use std::collections::{HashMap, HashSet};

use gpui_kit::SharedString;
use gs_core::study::progress::TopicStatus;

use super::graph::Rect;
use super::graph_layout::{NAME_GAP, NAME_LINE, NAME_PX, StarTone, approx_text_width, layout_sky};
use super::sky_place::{EDGE, Figure, HIT_SLOP, NameBox, SkyRoom, Spot, in_fog, inside_share, place, runs_over, stars_box};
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

/// What the sky draws: a space's topics with their links and facts, and for each of its path's
/// topics the Graph topic of its name, if any, so Teach me knows which lesson to start.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SkyTopics {
	pub(crate) graph: TopicGraph,
	pub(crate) path: HashMap<SharedString, Option<SharedString>>,
}

/// The lesson Teach me starts on a topic of the sky.
#[derive(Debug, PartialEq)]
pub(crate) enum Teach {
	/// A lesson on this Graph topic.
	Topic(SharedString),
	/// A lesson on this path topic, which has no Graph topic of its name.
	PathTopic(SharedString),
}

impl SkyTopics {
	/// The lesson Teach me starts on the sky's topic `id`: on the Graph topic, the one of a path
	/// topic's name, and on the path only for a path topic with none.
	pub(crate) fn teach(&self, id: &str) -> Teach {
		match self.path.get(id) {
			Some(None) => Teach::PathTopic(id.to_owned().into()),
			Some(Some(graph_topic)) => Teach::Topic(graph_topic.clone()),
			None => Teach::Topic(id.to_owned().into()),
		}
	}
}

/// The topics of the space's `path`, or of its `graph` when it has no path. A path topic stands in
/// the path's order, linked from each topic it builds on. The Graph topic of its name lends it its
/// facts once one of them was answered or studied, so they show its progress; otherwise it gets
/// `PATH_STARS` stars, toned by the answers given on the path.
pub(crate) fn sky_topics(path: Option<&Path>, graph: TopicGraph) -> SkyTopics {
	let Some(path) = path.filter(|path| !path.topics.is_empty()) else { return SkyTopics { graph, path: HashMap::new() } };
	let by_id: HashMap<&str, &GraphTopicRecord> = graph.topics.iter().map(|topic| (topic.id.as_ref(), topic)).collect();
	let facts: HashMap<&str, &GraphFactRecord> = graph.facts.iter().map(|fact| (fact.id.as_ref(), fact)).collect();
	let mut sky = TopicGraph::default();
	let mut graph_of = HashMap::new();
	for (at, topic) in path.topics.iter().enumerate() {
		let graph_topic = topic.graph_topic.as_ref().and_then(|id| by_id.get(id.as_ref()));
		graph_of.insert(topic.id.clone(), graph_topic.map(|graph_topic| graph_topic.id.clone()));
		let lent: Vec<GraphFactRecord> = graph_topic.map(|graph_topic| graph_topic.members.iter().filter_map(|id| facts.get(id.as_ref()).map(|fact| (*fact).clone())).collect()).unwrap_or_default();
		let members: Vec<GraphFactRecord> = if lent.iter().any(|fact| fact.rate.is_some() || fact.in_lessons) {
			lent
		} else {
			(0..PATH_STARS)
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
				.collect()
		};
		sky.topics.push(GraphTopicRecord {
			id: topic.id.clone(),
			name: topic.name.clone(),
			members: members.iter().map(|fact| fact.id.clone()).collect(),
			ungrouped: false,
			column: i32::try_from(at).unwrap_or(i32::MAX),
			status: topic.status,
			rate: topic.rate,
			right: 0,
			hinted: 0,
			answered: 0,
			sure_misses: 0,
		});
		sky.facts.extend(members);
		sky.links.extend(topic.after.iter().map(|on| GraphTopicLink { from: on.clone(), to: topic.id.clone(), weight: 1 }));
	}
	SkyTopics { graph: sky, path: graph_of }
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
	/// It was learned or studied: drawn with all its stars.
	pub(crate) lit: bool,
	/// Lit, with room for its name.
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

	fn name_box(&self) -> NameBox {
		let w = self.lines.iter().map(|line| approx_text_width(line) * GROW).fold(0., f32::max);
		NameBox { w, h: self.lines.len() as f32 * NAME_LINE * GROW, dy: self.name_dy }
	}
}

/// A piece of a link, from one point of the page to another.
pub(crate) type SkyLink = ((f32, f32), (f32, f32));

/// The sky laid out in `room`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SkyPicture {
	pub(crate) room: SkyRoom,
	pub(crate) topics: Vec<SkyTopic>,
	pub(crate) links: Vec<SkyLink>,
}

/// Whether `topic` was learned or studied: answered, or one of its facts was in a lesson.
fn is_lit(topic: &GraphTopicRecord, facts: &HashMap<&str, &GraphFactRecord>) -> bool {
	topic.status != TopicStatus::Untested || topic.members.iter().any(|id| facts.get(id.as_ref()).is_some_and(|fact| fact.in_lessons))
}

/// Lays `graph` out in `room`'s fog. Each topic's figure and name are the Graph page's, grown to
/// the sky's size; a topic not yet learned keeps two of its stars, so it takes little room. The
/// Graph page's packing, in a room of the page's shape, gives where each topic would like to
/// stand, and `sky_place` finds it a place in the fog.
pub(crate) fn lay_out(graph: &TopicGraph, room: &SkyRoom) -> SkyPicture {
	let facts: HashMap<&str, &GraphFactRecord> = graph.facts.iter().map(|fact| (fact.id.as_ref(), fact)).collect();
	let mut topics: Vec<(&GraphTopicRecord, bool)> = graph.topics.iter().filter(|t| !t.ungrouped && !t.members.is_empty()).map(|t| (t, is_lit(t, &facts))).collect();
	topics.sort_by_key(|(t, _)| t.column);
	let records: Vec<GraphTopicRecord> = topics
		.iter()
		.map(|(t, lit)| if *lit { (*t).clone() } else { GraphTopicRecord { members: t.members.iter().take(DIM_STARS).cloned().collect(), ..(*t).clone() } })
		.collect();
	let ids: HashSet<&str> = topics.iter().map(|(t, _)| t.id.as_ref()).collect();
	let links: Vec<&GraphTopicLink> = graph.links.iter().filter(|link| ids.contains(link.from.as_ref()) && ids.contains(link.to.as_ref())).collect();
	// Names wrap to the widest fog beside the glass, and the figures keep the Graph page's sizes.
	let (page_w, page_h) = room.page;
	let side = room.glass.iter().map(|g| g.x0).fold(page_w, f32::min).max(page_w - room.glass.iter().map(|g| g.x1).fold(0., f32::max));
	let figure_w = ((side - 2. * EDGE) / GROW * 5.5).clamp(240., FIGURE_ROOM_MOST);
	let owned: Vec<GraphTopicLink> = links.iter().map(|link| (*link).clone()).collect();
	let sky = layout_sky(&records, &owned, &graph.facts, figure_w, figure_w * page_h / page_w.max(1.));
	let made: Vec<(&GraphTopicRecord, bool, &super::graph_layout::Cluster)> = topics.iter().filter_map(|&(t, lit)| Some((t, lit, sky.cluster(&t.id)?))).collect();
	let figures: Vec<Figure> = made
		.iter()
		.map(|&(_, lit, cluster)| Figure {
			r: cluster.r * GROW,
			name: lit.then(|| NameBox {
				w: cluster.text.iter().map(|line| approx_text_width(line) * GROW).fold(0., f32::max),
				h: cluster.text.len() as f32 * NAME_LINE * GROW,
				dy: (cluster.r + NAME_GAP) * GROW,
			}),
			seed: (cluster.cx / sky.width.max(1.), cluster.cy / sky.height.max(1.)),
		})
		.collect();
	let at: HashMap<&str, usize> = made.iter().enumerate().map(|(i, (t, ..))| (t.id.as_ref(), i)).collect();
	let pairs: Vec<(usize, usize)> = links.iter().filter_map(|link| Some((*at.get(link.from.as_ref())?, *at.get(link.to.as_ref())?))).collect();
	let spots = place(room, &figures, &pairs);
	let mut placed: Vec<Option<usize>> = vec![None; made.len()];
	let mut picture = SkyPicture { room: room.clone(), topics: Vec::new(), links: Vec::new() };
	for (i, ((topic, lit, cluster), spot)) in made.iter().zip(&spots).enumerate() {
		let Some(Spot { at: (x, y), named }) = *spot else { continue };
		placed[i] = Some(picture.topics.len());
		picture.topics.push(SkyTopic {
			id: topic.id.to_string(),
			name: cluster.name.clone(),
			lines: cluster.text.clone(),
			lit: *lit,
			named,
			x,
			y,
			r: cluster.r * GROW,
			name_dy: (cluster.r + NAME_GAP) * GROW,
			star: sky.s * GROW,
			stars: cluster.stars.iter().map(|star| SkyStar { dx: (star.cx - cluster.cx) * GROW, dy: (star.cy - cluster.cy) * GROW, tone: star.tone }).collect(),
		});
	}
	let links: Vec<SkyLink> = pairs.iter().filter_map(|&(a, z)| Some((placed[a]?, placed[z]?))).flat_map(|(a, z)| link_pieces(&picture, a, z)).collect();
	picture.links = links;
	picture
}

/// The pieces of the link between topics `a` and `z` that show: a straight line that stops short
/// of their stars and names, less what the glass hides. None where a piece would run over another
/// topic's stars or name.
fn link_pieces(picture: &SkyPicture, a: usize, z: usize) -> Vec<SkyLink> {
	let (from, to) = (&picture.topics[a], &picture.topics[z]);
	let Some((start, end)) = trimmed(from, to) else { return Vec::new() };
	let pieces = in_fog(&picture.room, start, end);
	let parts: Vec<Rect> = picture.topics.iter().enumerate().filter(|&(at, _)| at != a && at != z).flat_map(|(_, topic)| topic.takes((topic.x, topic.y))).flatten().collect();
	if pieces.iter().any(|piece| parts.iter().any(|part| runs_over(*piece, *part))) {
		return Vec::new();
	}
	pieces
}

/// The line from topic `a` to topic `z`, stopped short of each one's stars and name.
fn trimmed(a: &SkyTopic, z: &SkyTopic) -> Option<SkyLink> {
	let (dx, dy) = (z.x - a.x, z.y - a.y);
	let length = dx.hypot(dy);
	if length < 1. {
		return None;
	}
	// The shares of the way the line runs over each end's stars, and over its name.
	let over = |topic: &SkyTopic| ((topic.r + LINK_GAP) / length, topic.named.then(|| inside_share((a.x, a.y), (dx, dy), topic.name_box().at((topic.x, topic.y)))).flatten());
	let (a_disc, a_name) = over(a);
	let (z_disc, z_name) = over(z);
	let start = a_name.map_or(a_disc, |(_, out)| a_disc.max(out + LINK_GAP / length));
	let end = z_name.map_or(1. - z_disc, |(inside, _)| (1. - z_disc).min(inside - LINK_GAP / length));
	(end > start).then_some(((a.x + dx * start, a.y + dy * start), (a.x + dx * end, a.y + dy * end)))
}

/// `picture` carried into `now`, the same page with its glass moved, while every topic and link
/// still stands in the fog there: so a pair that grows with its chat keeps its sky, and only a new
/// page or a glass that came over the sky lays it out anew.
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
	let links: Vec<SkyLink> = picture.links.iter().map(|&(a, z)| (picture.room.carry(now, a), picture.room.carry(now, z))).collect();
	let length = |(a, z): SkyLink| (z.0 - a.0).hypot(z.1 - a.1);
	let topics_in_fog = topics.iter().all(|topic| topic.takes((topic.x, topic.y)).into_iter().flatten().all(|part| now.fog_holds(part)));
	let links_in_fog = links.iter().all(|&link| matches!(in_fog(now, link.0, link.1).as_slice(), [piece] if (length(*piece) - length(link)).abs() < 0.5));
	(topics_in_fog && links_in_fog).then(|| SkyPicture { room: now.clone(), topics, links })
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

/// The topic not yet learned under the pointer `(x, y)`, by its place in `picture` and `placed`.
pub(crate) fn dim_under(picture: &SkyPicture, placed: &[(f32, f32)], (x, y): (f32, f32)) -> Option<usize> {
	picture
		.topics
		.iter()
		.zip(placed)
		.enumerate()
		.filter(|(_, (topic, (tx, ty)))| !topic.lit && (x - tx).hypot(y - ty) <= topic.r + HIT_SLOP)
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

	#[test]
	fn the_topics_stand_in_the_fog_and_no_link_runs_over_a_name_or_a_star() {
		for (label, room) in rooms() {
			for count in [12, 24] {
				let picture = lay_out(&graph_of(count), &room);
				assert!(picture.topics.len() * 10 >= count as usize * 9, "{label}: only {} of {count} topics found room", picture.topics.len());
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
					for topic in &picture.topics {
						assert!(from_line((topic.x, topic.y), *piece) >= topic.r, "{label}: a link runs over the stars of {}", topic.id);
						assert!(!topic.named || !runs_over(*piece, topic.name_box().at((topic.x, topic.y))), "{label}: a link runs over the name of {}", topic.id);
					}
					for glass in &room.glass {
						assert!(!runs_over(*piece, *glass), "{label}: a link runs under the glass");
					}
				}
				assert!(picture.topics.iter().filter(|t| t.lit).filter(|t| t.named).count() * 2 >= picture.topics.iter().filter(|t| t.lit).count(), "{label}: most lit topics lost their names");
			}
		}
	}

	#[test]
	fn the_topics_spread_over_all_the_fog_with_few_crossings() {
		for (label, room) in rooms() {
			for count in [12, 24] {
				let picture = lay_out(&graph_of(count), &room);
				let pair_x = (room.glass.iter().map(|g| g.x0).fold(f32::INFINITY, f32::min), room.glass.iter().map(|g| g.x1).fold(0., f32::max));
				for side in [0, 1] {
					let on: Vec<&SkyTopic> = picture.topics.iter().filter(|t| if side == 0 { t.x < pair_x.0 } else { t.x > pair_x.1 }).collect();
					assert!(on.len() >= 3, "{label}, {count} topics: side {side} holds {} topics", on.len());
					let width = if side == 0 { pair_x.0 } else { room.page.0 - pair_x.1 } - 2. * EDGE;
					let (_, wide) = span(on.iter().map(|t| t.x));
					let (_, tall) = span(on.iter().map(|t| t.y));
					assert!(wide >= width * 0.3, "{label}, {count} topics: side {side} stands in a column, {wide} of {width} across");
					assert!(tall >= room.page.1 * 0.4, "{label}, {count} topics: side {side} keeps to a strip, {tall} tall");
				}
				let mut crossings = 0;
				for (i, a) in picture.links.iter().enumerate() {
					crossings += picture.links[i + 1..].iter().filter(|b| crossing_point(*a, **b)).count();
				}
				assert!(crossings <= 1, "{label}, {count} topics: {crossings} links cross");
			}
		}
		// The fog under a short right column, and above and below a pair floating in a tall page,
		// hold stars too.
		let picture = lay_out(&graph_of(24), &rooms()[2].1);
		assert!(picture.topics.iter().any(|t| t.x > 906. && t.x < 1274. && t.y > 400.), "no topic stands under the short right column");
		let picture = lay_out(&graph_of(24), &rooms()[3].1);
		assert!(picture.topics.iter().any(|t| t.x > 546. && t.x < 1654. && (t.y < 146. || t.y > 1106.)), "no topic stands above or below the floating pair");
	}

	/// How far `p` is from the nearest point of the piece.
	fn from_line(p: (f32, f32), (a, z): SkyLink) -> f32 {
		let (dx, dy) = (z.0 - a.0, z.1 - a.1);
		let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0., 1.);
		(p.0 - a.0 - dx * t).hypot(p.1 - a.1 - dy * t)
	}

	/// Whether the two pieces cross.
	fn crossing_point((p, q): SkyLink, (r, t): SkyLink) -> bool {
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
		let picture = lay_out(&graph_of(12), &chat_room());
		let at = |id: String| picture.topics.iter().find(|topic| topic.id == id).map(|topic| (topic.x, topic.y));
		let mut linked: Vec<f32> = (0..11).filter_map(|i| Some((at(format!("t{i:02}"))?, at(format!("t{:02}", i + 1))?))).map(|(a, z)| (a.0 - z.0).hypot(a.1 - z.1)).collect();
		let mut every: Vec<f32> = picture.topics.iter().enumerate().flat_map(|(i, a)| picture.topics[i + 1..].iter().map(move |z| (a.x - z.x).hypot(a.y - z.y))).collect();
		linked.sort_by(f32::total_cmp);
		every.sort_by(f32::total_cmp);
		assert!(linked[linked.len() / 2] * 2. <= every[every.len() / 2], "linked topics stand as far apart as any two: {linked:?}");
	}

	#[test]
	fn a_topic_not_yet_learned_is_two_small_stars_with_no_name() {
		let picture = lay_out(&graph(), &chat_room());
		assert_eq!(picture.topics.len(), 8);
		for topic in &picture.topics {
			let learned = topic.id.as_str() < "t04";
			assert_eq!(topic.lit, learned, "{}", topic.id);
			assert_eq!(topic.stars.len(), if learned { 6 } else { DIM_STARS }, "{}", topic.id);
			assert!(!topic.named || topic.lit, "{} is named, not learned", topic.id);
		}
		assert!(picture.topics.iter().filter(|t| t.lit).all(|t| t.named), "a learned topic lost its name with room for it");
		// A topic studied in a lesson, never answered, is lit too.
		let mut studied = graph();
		studied.facts.iter_mut().filter(|fact| fact.id.starts_with("t06_")).for_each(|fact| fact.in_lessons = true);
		assert!(lay_out(&studied, &chat_room()).topics.iter().any(|t| t.id == "t06" && t.lit));
	}

	fn path_topic(id: &str, status: TopicStatus, rate: Option<f64>, after: &[&str], graph_topic: Option<&str>) -> PathTopic {
		PathTopic {
			id: id.to_owned().into(),
			name: format!("Path {id}").into(),
			covers: "What it covers.".into(),
			status,
			rate,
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
		let picture = lay_out(&sky.graph, &chat_room());
		let at = |id: &str| picture.topics.iter().find(|topic| topic.id == id).unwrap();
		assert!(at("p_a").lit && at("p_a").stars.len() == 6, "the studied Graph topic of its name lights it with its facts");
		assert!(at("p_b").lit && at("p_b").stars.len() == PATH_STARS, "a topic answered on the path is lit with its own stars");
		assert!(!at("p_c").lit && at("p_c").stars.len() == DIM_STARS, "a topic not yet learned stays dim");
		assert!(at("p_d").lit && at("p_d").stars.len() == PATH_STARS, "a Graph topic whose facts were never answered or studied lends none");
		assert!(at("p_d").stars.iter().all(|star| star.tone != StarTone::NotStudied), "a lit topic's stars read as not studied");
		assert_eq!(sky.teach("p_a"), Teach::Topic("t06".into()), "Teach me on a path topic with a Graph topic of its name starts a lesson on that topic");
		assert_eq!(sky.teach("p_b"), Teach::PathTopic("p_b".into()), "one with none starts a lesson on the path");
		assert_eq!(sky.teach("p_c"), Teach::PathTopic("p_c".into()), "a Graph topic that is gone is none");
		assert_eq!(sky_topics(None, graph()).teach("t01"), Teach::Topic("t01".into()));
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
		let picture = lay_out(&crowded, &room);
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
		let topic = SkyTopic { id: "t".into(), name: "T".into(), lines: Vec::new(), lit: true, named: true, x: 179., y: 200., r: 10., name_dy: 0., star: 4., stars: Vec::new() };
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
		let picture = lay_out(&graph_of(24), &room(146., 1106., 2200.));
		// A shorter chat leaves more fog: every star keeps its place.
		let kept = carried(&picture, &room(146., 1000., 2200.)).expect("a shorter pair lays its sky out anew");
		assert_eq!(kept.topics.len(), picture.topics.len());
		for (before, after) in picture.topics.iter().zip(&kept.topics) {
			assert_eq!((before.id.as_str(), before.x, before.y), (after.id.as_str(), after.x, after.y), "a star moved as the pair changed height");
		}
		assert!(carried(&picture, &room(146., 1106., 2100.)).is_none(), "a narrower page keeps the old sky");
		// A pair grown over the stars above or below it lays the sky out anew.
		if picture.topics.iter().any(|t| t.x > 522. && t.x < 1678.) {
			assert!(carried(&picture, &room(24., 1228., 2200.)).is_none(), "a pair over its stars keeps them");
		}
	}

	#[test]
	fn the_pointer_finds_only_a_topic_not_yet_learned() {
		let star = |id: &str, lit: bool| SkyTopic { id: id.into(), name: id.into(), lines: Vec::new(), lit, named: lit, x: 0., y: 0., r: 6., name_dy: 0., star: 4., stars: Vec::new() };
		let picture = SkyPicture { room: chat_room(), topics: vec![star("lit", true), star("dim", false)], links: Vec::new() };
		let placed = [(100., 100.), (100., 300.)];
		assert_eq!(dim_under(&picture, &placed, (102., 302.)), Some(1));
		assert_eq!(dim_under(&picture, &placed, (100., 100.)), None);
		assert_eq!(dim_under(&picture, &placed, (100., 330.)), None);
	}
}
