//! The sky behind a chat in a space: its topics, each drawn as the Graph page draws it, in the fog
//! on both sides of the glass, one band on each side, never under the glass. A space with a path
//! shows the path's topics, the map the teacher sketched; one with none shows its Graph topics. A
//! topic learned or studied is lit, with all its stars and its name; the others show two small
//! stars and no name.

use std::collections::{HashMap, HashSet};

use gpui_kit::SharedString;
use gs_core::study::progress::TopicStatus;

use super::graph::Rect;
use super::graph_layout::{CLEAR, Cluster, NAME_GAP, NAME_LINE, NAME_PX, StarTone, approx_text_width, layout_sky};
use crate::records::graph::{GraphFactRecord, GraphTopicLink, GraphTopicRecord, TopicGraph};
use crate::records::space_study::Path;

/// The size of a topic's name in the sky, in points.
pub(crate) const SKY_NAME_PX: f32 = 17.;
/// How much larger than the Graph page's names the sky's are: the sky is laid out at the Graph
/// page's sizes in a room this much smaller, and drawn this much larger.
const GROW: f32 = SKY_NAME_PX / NAME_PX;
/// A band keeps this far from the page's edges, and this far from the glass.
const EDGE: f32 = 16.;
const GLASS_GAP: f32 = 24.;
/// A band narrower than this holds no sky.
pub(crate) const BAND_LEAST: f32 = 120.;
/// The most of a band's width, or height, its edges keep clear for the figures and names there.
const MARGIN_MOST: f32 = 0.3;
/// The figures never shrink past this share of the Graph page's size, so a crowded band still
/// shows its stars.
const FIGURE_LEAST: f32 = 0.6;
/// A link stops this far from a topic's stars.
const LINK_GAP: f32 = 6.;
/// A topic not yet learned shows this many of its stars.
const DIM_STARS: usize = 2;
/// The card a topic not yet learned shows under the pointer, and the gap between it and the star.
const CARD_W: f32 = 200.;
pub(crate) const CARD_H: f32 = 100.;
const CARD_GAP: f32 = 6.;
/// The pointer finds a star this far past its stars' edge.
const HIT_SLOP: f32 = 8.;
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

/// The fog's two bands beside glass `glass_w` wide that stands in the middle of a page `page` big:
/// the left one first. A band is narrower than `BAND_LEAST`, or even empty, when the glass leaves
/// little room.
pub(crate) fn fog_bands((page_w, page_h): (f32, f32), glass_w: f32) -> [Rect; 2] {
	let side = (page_w - glass_w) / 2.;
	let (y0, y1) = (EDGE, page_h - EDGE);
	[Rect { x0: EDGE, x1: side - GLASS_GAP, y0, y1 }, Rect { x0: page_w - side + GLASS_GAP, x1: page_w - EDGE, y0, y1 }]
}

/// Whether `band` is wide enough to hold a sky.
pub(crate) fn holds_sky(band: Rect) -> bool {
	band.x1 - band.x0 >= BAND_LEAST && band.y1 - band.y0 >= BAND_LEAST
}

/// One star of a topic, from the topic's middle.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SkyStar {
	pub(crate) dx: f32,
	pub(crate) dy: f32,
	pub(crate) tone: StarTone,
}

/// One topic as the sky draws it, placed in its band.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SkyTopic {
	pub(crate) id: String,
	pub(crate) name: String,
	/// Its name's lines, wrapped for the band.
	pub(crate) lines: Vec<String>,
	/// It was learned or studied: drawn with all its stars.
	pub(crate) lit: bool,
	/// Lit, with room for its name.
	pub(crate) named: bool,
	/// 0 for the left band, 1 for the right.
	pub(crate) band: usize,
	/// Its middle, from its band's top left.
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

/// One line of a link, in one band, its points from the band's top left.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SkyLink {
	pub(crate) band: usize,
	pub(crate) pts: Vec<(f32, f32)>,
}

/// The sky laid out for two bands `band` big.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SkyPicture {
	pub(crate) band: (f32, f32),
	pub(crate) topics: Vec<SkyTopic>,
	pub(crate) links: Vec<SkyLink>,
}

/// Whether `topic` was learned or studied: answered, or one of its facts was in a lesson.
fn is_lit(topic: &GraphTopicRecord, facts: &HashMap<&str, &GraphFactRecord>) -> bool {
	topic.status != TopicStatus::Untested || topic.members.iter().any(|id| facts.get(id.as_ref()).is_some_and(|fact| fact.in_lessons))
}

/// Lays `graph` out in two bands `band` big: its topics in their order of study, the first half in
/// the left band and the rest in the right, with the links between them. A topic not yet learned
/// keeps two of its stars, so it takes little room.
pub(crate) fn lay_out(graph: &TopicGraph, band: (f32, f32)) -> SkyPicture {
	let facts: HashMap<&str, &GraphFactRecord> = graph.facts.iter().map(|fact| (fact.id.as_ref(), fact)).collect();
	let mut topics: Vec<(&GraphTopicRecord, bool)> = graph.topics.iter().filter(|t| !t.ungrouped && !t.members.is_empty()).map(|t| (t, is_lit(t, &facts))).collect();
	topics.sort_by_key(|(t, _)| t.column);
	let right = topics.split_off(topics.len().div_ceil(2));
	let mut picture = SkyPicture { band, topics: Vec::new(), links: Vec::new() };
	for (side, half) in [topics, right].into_iter().enumerate() {
		lay_out_band(graph, &half, side, &mut picture);
	}
	name_where_room(&mut picture.topics, band);
	picture.links = graph.links.iter().flat_map(|link| links_between(&picture.topics, &link.from, &link.to, band.0)).collect();
	picture
}

/// The lines of the link from topic `from` to topic `to`, in bands `band_w` wide. Within one band
/// it is one straight line between them. Across the glass it is two lines, one from each topic
/// toward the glass at the height between them, so the glass seems to hide the middle of one line.
fn links_between(topics: &[SkyTopic], from: &str, to: &str, band_w: f32) -> Vec<SkyLink> {
	let (Some(a), Some(z)) = (topics.iter().find(|topic| topic.id == from), topics.iter().find(|topic| topic.id == to)) else { return Vec::new() };
	if a.band == z.band {
		return line_from(a, (z.x, z.y), Some(z)).into_iter().collect();
	}
	let y = (a.y + z.y) / 2.;
	[a, z].into_iter().filter_map(|topic| line_from(topic, (if topic.band == 0 { band_w } else { 0. }, y), None)).collect()
}

/// A straight line from topic `a` to `to` that stops short of `a`'s stars and name, and of the
/// stars and name of `z`, the topic at `to` if one stands there.
fn line_from(a: &SkyTopic, to: (f32, f32), z: Option<&SkyTopic>) -> Option<SkyLink> {
	let (dx, dy) = (to.0 - a.x, to.1 - a.y);
	let length = dx.hypot(dy);
	if length < 1. {
		return None;
	}
	// The share of the way the line runs over each end's stars and name.
	let over = |topic: &SkyTopic| {
		let disc = (topic.r + LINK_GAP) / length;
		let name = topic.named.then(|| inside_share((a.x, a.y), (dx, dy), name_box(topic))).flatten();
		(disc, name)
	};
	let (a_disc, a_name) = over(a);
	let start = a_name.map_or(a_disc, |(_, out)| a_disc.max(out + LINK_GAP / length));
	let end = z.map_or(1., |z| {
		let (z_disc, z_name) = over(z);
		z_name.map_or(1. - z_disc, |(inside, _)| (1. - z_disc).min(inside - LINK_GAP / length))
	});
	(end > start).then(|| SkyLink { band: a.band, pts: vec![(a.x + dx * start, a.y + dy * start), (a.x + dx * end, a.y + dy * end)] })
}

/// The shares of the way from `at` along `way` where the line enters and leaves `bounds`, if it
/// crosses it.
fn inside_share(at: (f32, f32), way: (f32, f32), bounds: Rect) -> Option<(f32, f32)> {
	let mut span = (0f32, 1f32);
	for (from, step, low, high) in [(at.0, way.0, bounds.x0, bounds.x1), (at.1, way.1, bounds.y0, bounds.y1)] {
		if step.abs() < 1e-4 {
			if from < low || from > high {
				return None;
			}
			continue;
		}
		let (t0, t1) = ((low - from) / step, (high - from) / step);
		span = (span.0.max(t0.min(t1)), span.1.min(t0.max(t1)));
	}
	(span.0 < span.1).then_some(span)
}

/// The lowest of `values`, and how far the highest is past it.
fn span(values: impl Iterator<Item = f32>) -> (f32, f32) {
	let (low, high) = values.fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), v| (low.min(v), high.max(v)));
	(low, high - low)
}

/// Lays one band's topics out with the Graph page's packing, in a room of the band's shape at the
/// Graph page's sizes, so linked topics stand near each other. The packing keeps its topics close,
/// so their places are then spread to fill the band, while each figure keeps its shape.
fn lay_out_band(graph: &TopicGraph, half: &[(&GraphTopicRecord, bool)], side: usize, picture: &mut SkyPicture) {
	let records: Vec<GraphTopicRecord> = half
		.iter()
		.map(|(t, lit)| if *lit { (*t).clone() } else { GraphTopicRecord { members: t.members.iter().take(DIM_STARS).cloned().collect(), ..(*t).clone() } })
		.collect();
	let ids: HashSet<&str> = half.iter().map(|(t, _)| t.id.as_ref()).collect();
	let links: Vec<GraphTopicLink> = graph.links.iter().filter(|link| ids.contains(link.from.as_ref()) && ids.contains(link.to.as_ref())).cloned().collect();
	let (band_w, band_h) = picture.band;
	let sky = layout_sky(&records, &links, &graph.facts, band_w / GROW, band_h / GROW);
	let placed: Vec<(&Cluster, bool)> = half.iter().filter_map(|(topic, lit)| Some((sky.cluster(&topic.id)?, *lit))).collect();
	// The band's edges keep clear what its figures and lit names take there, at the sky's size.
	let most = |reach: &dyn Fn(&Cluster, bool) -> f32, of: f32| (placed.iter().map(|&(cluster, lit)| reach(cluster, lit)).fold(0., f32::max) * GROW).min(of * MARGIN_MOST);
	let sides = most(&|cluster, lit| if lit { cluster.r.max(cluster.text_w / 2.) } else { cluster.r }, band_w);
	let top = most(&|cluster, _| cluster.r, band_h);
	let bottom = most(&|cluster, lit| cluster.r + if lit { NAME_GAP + cluster.text.len() as f32 * NAME_LINE } else { 0. }, band_h);
	let ((x_low, x_span), (y_low, y_span)) = (span(placed.iter().map(|(cluster, _)| cluster.cx)), span(placed.iter().map(|(cluster, _)| cluster.cy)));
	// How far apart the packing's places stand in the band; a lone place stands in the middle.
	let stretch = |room: f32, span: f32| if span < 1. { None } else { Some(room.max(0.) / span) };
	let (sx, sy) = (stretch(band_w - 2. * sides, x_span), stretch(band_h - top - bottom, y_span));
	let at: Vec<(f32, f32)> = placed
		.iter()
		.map(|(cluster, _)| (sx.map_or(band_w / 2., |sx| sides + (cluster.cx - x_low) * sx), sy.map_or(band_h / 2., |sy| top + (cluster.cy - y_low) * sy)))
		.collect();
	// The figures keep the sky's size, but shrink where two places came close, so they never meet.
	let mut k = GROW;
	for (i, (a, &(ax, ay))) in placed.iter().zip(&at).enumerate() {
		for (z, &(zx, zy)) in placed.iter().zip(&at).skip(i + 1) {
			k = k.min((ax - zx).hypot(ay - zy) / (a.0.r + z.0.r + CLEAR));
		}
	}
	let k = k.max(FIGURE_LEAST);
	for ((cluster, lit), (x, y)) in placed.into_iter().zip(at) {
		let r = cluster.r * k;
		let name_dy = (cluster.r + NAME_GAP) * k;
		let name_h = cluster.text.len() as f32 * NAME_LINE * GROW;
		picture.topics.push(SkyTopic {
			id: cluster.topic_id.clone(),
			name: cluster.name.clone(),
			lines: cluster.text.clone(),
			lit,
			named: false,
			band: side,
			x: x.clamp(r, (band_w - r).max(r)),
			y: y.clamp(r, (band_h - name_dy - name_h).max(r)),
			r,
			name_dy,
			star: sky.s * k,
			stars: cluster.stars.iter().map(|star| SkyStar { dx: (star.cx - cluster.cx) * k, dy: (star.cy - cluster.cy) * k, tone: star.tone }).collect(),
		});
	}
}

/// The box a topic's name takes at the sky's size, from its band's top left.
fn name_box(topic: &SkyTopic) -> Rect {
	let wide = topic.lines.iter().map(|line| approx_text_width(line) * GROW).fold(0., f32::max);
	let top = topic.y + topic.name_dy;
	Rect { x0: topic.x - wide / 2., x1: topic.x + wide / 2., y0: top, y1: top + topic.lines.len() as f32 * NAME_LINE * GROW }
}

/// Names the lit topics whose names have room: the one with the most stars first, and none over
/// another's name or past its band's edges.
fn name_where_room(topics: &mut [SkyTopic], (band_w, band_h): (f32, f32)) {
	let mut order: Vec<usize> = (0..topics.len()).filter(|&at| topics[at].lit).collect();
	order.sort_by(|&a, &b| topics[b].stars.len().cmp(&topics[a].stars.len()).then_with(|| topics[a].id.cmp(&topics[b].id)));
	let mut taken: Vec<(usize, Rect)> = Vec::new();
	for at in order {
		let name = name_box(&topics[at]);
		if name.x0 < 0. || name.x1 > band_w || name.y1 > band_h || taken.iter().any(|&(band, other)| band == topics[at].band && name.collides(other, 4., 2.)) {
			continue;
		}
		taken.push((topics[at].band, name));
		topics[at].named = true;
	}
}

/// Where each topic stood in the page, by its id.
pub(crate) type Stood = HashMap<String, (f32, f32)>;

/// Where each topic of `picture` stands in the page this frame, in `picture`'s order: its place in
/// its band stretched to the band as it stands now (`bands`), while a band glides, and on its way
/// from where it stood (`from`) the share `travel` of the way.
pub(crate) fn places(picture: &SkyPicture, bands: &[Rect; 2], from: Option<(&Stood, f32)>) -> Vec<(f32, f32)> {
	let (laid_w, laid_h) = picture.band;
	picture
		.topics
		.iter()
		.map(|topic| {
			let band = bands[topic.band];
			let to = (band.x0 + topic.x * (band.x1 - band.x0) / laid_w.max(1.), band.y0 + topic.y * (band.y1 - band.y0) / laid_h.max(1.));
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

/// Where the card of a star at `(x, y)` reaching `r` stands in its fog band `band`: over the star,
/// or under it when the band has no room above. It never leaves the band, so it never stands over
/// the glass, and narrows with a band narrower than it.
pub(crate) fn card_zone((x, y): (f32, f32), r: f32, band: Rect) -> Rect {
	let w = CARD_W.min(band.x1 - band.x0).max(0.);
	let x0 = (x - w / 2.).clamp(band.x0, (band.x1 - w).max(band.x0));
	let above = y - r - CARD_GAP - CARD_H;
	let y0 = if above >= band.y0 { above } else { y + r + CARD_GAP };
	Rect { x0, x1: x0 + w, y0, y1: y0 + CARD_H }
}

/// Whether the pointer `(x, y)` is still on the star at `star` reaching `r`, or on its card.
pub(crate) fn keeps_card(star: (f32, f32), r: f32, zone: Rect, (x, y): (f32, f32)) -> bool {
	(x - star.0).hypot(y - star.1) <= r + HIT_SLOP || zone.collides(Rect { x0: x, x1: x, y0: y, y1: y }, CARD_GAP, CARD_GAP)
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

	#[test]
	fn the_bands_stand_beside_the_glass_and_hold_a_sky_only_with_room() {
		let [left, right] = fog_bands((1440., 900.), 724.);
		assert_eq!((left.x0, left.x1, right.x0, right.x1), (EDGE, 358. - GLASS_GAP, 1082. + GLASS_GAP, 1440. - EDGE));
		assert!(holds_sky(left) && holds_sky(right));
		// A page with the right column beside the chat at 1100 has no room beside the pair.
		let [left, _] = fog_bands((1100., 900.), 1108.);
		assert!(!holds_sky(left));
	}

	#[test]
	fn the_topics_split_between_the_bands_in_their_order_and_stay_inside_them() {
		let picture = lay_out(&graph(), (330., 860.));
		assert_eq!(picture.topics.len(), 8);
		for topic in &picture.topics {
			let column: i32 = topic.id[1..].parse().unwrap();
			assert_eq!(topic.band, usize::from(column >= 4), "{} is in the wrong band", topic.id);
			assert!(topic.x - topic.r >= -0.5 && topic.x + topic.r <= 330.5 && topic.y - topic.r >= -0.5 && topic.y + topic.r <= 860.5, "{} leaves its band", topic.id);
		}
		// Each band's three links are drawn, and the one from the left band's last topic to the right
		// band's first is two lines, each from its topic to the glass at the height between them.
		assert_eq!(picture.links.len(), 8);
		let at = |id: &str| picture.topics.iter().find(|topic| topic.id == id).unwrap();
		let between = (at("t03").y + at("t04").y) / 2.;
		let to_glass: Vec<(usize, f32)> = picture.links.iter().filter(|link| link.pts[1].1 == between && (link.pts[1].0 == 0. || link.pts[1].0 == 330.)).map(|link| (link.band, link.pts[1].0)).collect();
		assert_eq!(to_glass, vec![(0, 330.), (1, 0.)], "the link across the glass is not two lines to it");
		// No line runs over the name of a topic it joins, the nearest of its band to each end away
		// from the glass.
		let dist = |topic: &SkyTopic, (x, y): (f32, f32)| (topic.x - x).hypot(topic.y - y);
		for link in &picture.links {
			let (a, z) = (link.pts[0], link.pts[1]);
			for end in [a, z].into_iter().filter(|end| end.0 > 0. && end.0 < 330.) {
				let topic = picture.topics.iter().filter(|topic| topic.band == link.band).min_by(|p, q| dist(p, end).total_cmp(&dist(q, end))).unwrap();
				assert!(!topic.named || inside_share(a, (z.0 - a.0, z.1 - a.1), name_box(topic)).is_none(), "a line crosses the name of {}", topic.id);
			}
		}
	}

	/// The left band of a 1440 wide page beside the chat alone (318 wide) and beside the chat with
	/// its right column (126 wide): its topics scatter over the band, not down one column.
	#[test]
	fn the_topics_scatter_over_the_whole_band_at_the_real_widths() {
		for (glass, count) in [(724., 12), (724., 24), (1108., 12)] {
			let [band, _] = fog_bands((1440., 900.), glass);
			let size = (band.x1 - band.x0, band.y1 - band.y0);
			let picture = lay_out(&graph_of(count), size);
			let left: Vec<&SkyTopic> = picture.topics.iter().filter(|topic| topic.band == 0).collect();
			let (_, wide) = span(left.iter().map(|topic| topic.x));
			let (_, tall) = span(left.iter().map(|topic| topic.y));
			assert!(wide >= size.0 * 0.3, "in a {} wide band the topics stand in a column, {wide} apart", size.0);
			assert!(tall >= size.1 * 0.5, "in a {} tall band the topics keep to a strip, {tall} apart", size.1);
			let mut across: Vec<i32> = left.iter().map(|topic| (topic.x / 4.).round() as i32).collect();
			across.sort_unstable();
			across.dedup();
			assert!(across.len() * 2 > left.len(), "in a {} wide band the topics share their places across, at {across:?}", size.0);
		}
	}

	#[test]
	fn a_topic_not_yet_learned_is_two_small_stars_with_no_name() {
		let picture = lay_out(&graph(), (330., 860.));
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
		assert!(lay_out(&studied, (330., 860.)).topics.iter().any(|t| t.id == "t06" && t.lit));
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
		let picture = lay_out(&sky.graph, (330., 860.));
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
	fn names_never_cover_each_other() {
		let mut crowded = TopicGraph::default();
		for at in 0..30 {
			let (record, facts) = topic(&format!("t{at:02}"), at % 3, TopicStatus::Strong, 4);
			crowded.topics.push(record);
			crowded.facts.extend(facts);
		}
		let picture = lay_out(&crowded, (150., 500.));
		let named: Vec<&SkyTopic> = picture.topics.iter().filter(|t| t.named).collect();
		assert!(!named.is_empty());
		for (at, a) in named.iter().enumerate() {
			for b in &named[at + 1..] {
				assert!(a.band != b.band || !name_box(a).collides(name_box(b), 4., 2.), "{} and {} share their names' room", a.id, b.id);
			}
		}
	}

	#[test]
	fn a_gliding_band_stretches_the_places_and_a_new_layout_travels_from_the_old() {
		let picture = SkyPicture { band: (200., 400.), topics: vec![SkyTopic { id: "t".into(), name: "T".into(), lines: Vec::new(), lit: true, named: true, band: 1, x: 100., y: 200., r: 10., name_dy: 0., star: 4., stars: Vec::new() }], links: Vec::new() };
		let still = Rect { x0: 0., x1: 0., y0: 0., y1: 0. };
		let bands = [still, Rect { x0: 1000., x1: 1100., y0: 16., y1: 416. }];
		assert_eq!(places(&picture, &bands, None), vec![(1050., 216.)]);
		let from = HashMap::from([("t".to_owned(), (950., 216.))]);
		assert_eq!(places(&picture, &bands, Some((&from, 0.5))), vec![(1000., 216.)]);
		assert_eq!(places(&picture, &bands, Some((&from, 1.))), vec![(1050., 216.)]);
	}

	#[test]
	fn the_pointer_finds_only_a_topic_not_yet_learned_and_keeps_its_card() {
		let star = |id: &str, lit: bool| SkyTopic { id: id.into(), name: id.into(), lines: Vec::new(), lit, named: lit, band: 0, x: 0., y: 0., r: 6., name_dy: 0., star: 4., stars: Vec::new() };
		let picture = SkyPicture { band: (200., 400.), topics: vec![star("lit", true), star("dim", false)], links: Vec::new() };
		let placed = [(100., 100.), (100., 300.)];
		assert_eq!(dim_under(&picture, &placed, (102., 302.)), Some(1));
		assert_eq!(dim_under(&picture, &placed, (100., 100.)), None);
		assert_eq!(dim_under(&picture, &placed, (100., 330.)), None);
		let band = Rect { x0: 16., x1: 334., y0: 16., y1: 884. };
		let zone = card_zone((100., 300.), 6., band);
		assert_eq!((zone.x0, zone.y1), (16., 300. - 6. - CARD_GAP));
		assert!(keeps_card((100., 300.), 6., zone, (100., 290.)) && keeps_card((100., 300.), 6., zone, (60., 230.)));
		assert!(!keeps_card((100., 300.), 6., zone, (300., 300.)));
		// A star near the band's top has its card under it.
		assert!(card_zone((200., 40.), 6., band).y0 > 40.);
		// A star by the glass keeps its card in its band, and a band narrower than the card narrows it.
		assert_eq!(card_zone((320., 300.), 6., band).x1, 334.);
		let zone = card_zone((150., 300.), 6., Rect { x1: 166., ..band });
		assert_eq!((zone.x0, zone.x1), (16., 166.));
	}
}
