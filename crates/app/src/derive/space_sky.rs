//! The sky behind a chat in a space: its topics, each drawn as the Graph page draws it, in the fog
//! on both sides of the glass, one band on each side, never under the glass. A topic learned or
//! studied is lit, with all its stars and its name; the others show two small stars and no name.

use std::collections::HashMap;

use gs_core::study::progress::TopicStatus;

use super::graph::Rect;
use super::graph_layout::{NAME_GAP, NAME_LINE, NAME_PX, StarTone, approx_text_width, layout_sky, stable_hash};
use crate::records::graph::{GraphFactRecord, GraphTopicRecord, TopicGraph};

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
/// A topic's cell is never narrower than this, so its name has room.
const CELL_LEAST_W: f32 = 160.;
/// How far off its cell's middle a topic may sit, as a share of the cell.
const JITTER: f32 = 0.3;
/// The most room the Graph page's layout lays the figures out in: only their own shapes are kept.
const FIGURE_ROOM: f32 = 800.;
/// A link stops this far from a topic's stars.
const LINK_GAP: f32 = 6.;
/// A topic not yet learned shows this many of its stars.
const DIM_STARS: usize = 2;
/// The card a topic not yet learned shows under the pointer, and the gap between it and the star.
pub(crate) const CARD_W: f32 = 200.;
pub(crate) const CARD_H: f32 = 100.;
const CARD_GAP: f32 = 6.;
/// The pointer finds a star this far past its stars' edge.
const HIT_SLOP: f32 = 8.;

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

/// A link between two topics of one band, its points from the band's top left.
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
/// the left band and the rest in the right, each band's with the links between them. A topic not
/// yet learned keeps two of its stars, so it takes little room.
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
	picture.links = graph.links.iter().filter_map(|link| link_between(&picture.topics, &link.from, &link.to)).collect();
	picture
}

/// The link from topic `from` to topic `to` when both stand in one band: a straight line that
/// stops short of their stars and of their names.
fn link_between(topics: &[SkyTopic], from: &str, to: &str) -> Option<SkyLink> {
	let (a, z) = (topics.iter().find(|topic| topic.id == from)?, topics.iter().find(|topic| topic.id == to)?);
	if a.band != z.band {
		return None;
	}
	let (dx, dy) = (z.x - a.x, z.y - a.y);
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
	let ((a_disc, a_name), (z_disc, z_name)) = (over(a), over(z));
	let start = a_name.map_or(a_disc, |(_, out)| a_disc.max(out + LINK_GAP / length));
	let end = z_name.map_or(1. - z_disc, |(inside, _)| (1. - z_disc).min(inside - LINK_GAP / length));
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

fn lay_out_band(graph: &TopicGraph, half: &[(&GraphTopicRecord, bool)], side: usize, picture: &mut SkyPicture) {
	if half.is_empty() {
		return;
	}
	let records: Vec<GraphTopicRecord> = half
		.iter()
		.map(|(t, lit)| if *lit { (*t).clone() } else { GraphTopicRecord { members: t.members.iter().take(DIM_STARS).cloned().collect(), ..(*t).clone() } })
		.collect();
	// Only the figures and the wrapped names of the Graph page's layout are kept: a band is much
	// taller than wide, which its packing does not fill, so the topics stand in a grid of cells.
	let (band_w, band_h) = picture.band;
	// The Graph page wraps a name to a fifth and a half of its room's width.
	let room = (band_w / GROW * 5.5).clamp(240., FIGURE_ROOM);
	let sky = layout_sky(&records, &[], &graph.facts, room, room);
	let cols = ((band_w / CELL_LEAST_W).floor() as usize).clamp(1, half.len());
	let rows = half.len().div_ceil(cols);
	let (cell_w, cell_h) = (band_w / cols as f32, band_h / rows as f32);
	let widest = sky.clusters.iter().map(|cluster| cluster.r).fold(1., f32::max);
	// A figure takes at most a third of its cell's narrower side.
	let k = GROW.min(cell_w.min(cell_h) / 3. / widest);
	for (at, (topic, lit)) in half.iter().enumerate() {
		let Some(cluster) = sky.cluster(&topic.id) else { continue };
		let name_dy = (cluster.r + NAME_GAP) * k;
		let name_h = cluster.text.len() as f32 * NAME_LINE * GROW;
		// Each topic sits off its cell's middle by a steady amount of its own, so the sky reads as
		// stars rather than a table.
		let (jx, jy) = (stable_hash(&topic.id, 1) - 0.5, stable_hash(&topic.id, 2) - 0.5);
		let r = cluster.r * k;
		let x = (((at % cols) as f32 + 0.5) * cell_w + jx * cell_w * JITTER).clamp(r, (band_w - r).max(r));
		let y = (((at / cols) as f32 + 0.5) * cell_h - (name_dy + name_h) / 2. + jy * cell_h * JITTER).clamp(r, (band_h - name_dy - name_h).max(r));
		picture.topics.push(SkyTopic {
			id: cluster.topic_id.clone(),
			name: cluster.name.clone(),
			lines: cluster.text.clone(),
			lit: *lit,
			named: false,
			band: side,
			x,
			y,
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

/// Where the card of a star at `(x, y)` reaching `r` stands in a page `page_w` wide: over the star,
/// or under it when the page has no room above.
pub(crate) fn card_zone((x, y): (f32, f32), r: f32, page_w: f32) -> Rect {
	let x0 = (x - CARD_W / 2.).clamp(0., (page_w - CARD_W).max(0.));
	let above = y - r - CARD_GAP - CARD_H;
	let y0 = if above >= 0. { above } else { y + r + CARD_GAP };
	Rect { x0, x1: x0 + CARD_W, y0, y1: y0 + CARD_H }
}

/// Whether the pointer `(x, y)` is still on the star at `star` reaching `r`, or on its card.
pub(crate) fn keeps_card(star: (f32, f32), r: f32, zone: Rect, (x, y): (f32, f32)) -> bool {
	(x - star.0).hypot(y - star.1) <= r + HIT_SLOP || zone.collides(Rect { x0: x, x1: x, y0: y, y1: y }, CARD_GAP, CARD_GAP)
}

#[cfg(test)]
mod tests {
	use gpui_kit::SharedString;

	use super::*;
	use crate::records::graph::GraphTopicLink;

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

	/// Eight topics, the first four learned, each linked to the next.
	fn graph() -> TopicGraph {
		let mut graph = TopicGraph::default();
		for at in 0..8 {
			let status = if at < 4 { TopicStatus::Shaky } else { TopicStatus::Untested };
			let (record, facts) = topic(&format!("t{at}"), at, status, 6);
			graph.topics.push(record);
			graph.facts.extend(facts);
		}
		graph.links = (0..7).map(|at| GraphTopicLink { from: format!("t{at}").into(), to: format!("t{}", at + 1).into(), weight: 1 }).collect();
		graph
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
		// Each band's three links are drawn; the one from the left band's last topic to the right
		// band's first would cross the glass.
		assert_eq!(picture.links.len(), 6);
		// No line runs over the name of a topic it joins, the nearest of its band to each end.
		let dist = |topic: &SkyTopic, (x, y): (f32, f32)| (topic.x - x).hypot(topic.y - y);
		for link in &picture.links {
			let (a, z) = (link.pts[0], link.pts[1]);
			for end in [a, z] {
				let topic = picture.topics.iter().filter(|topic| topic.band == link.band).min_by(|p, q| dist(p, end).total_cmp(&dist(q, end))).unwrap();
				assert!(!topic.named || inside_share(a, (z.0 - a.0, z.1 - a.1), name_box(topic)).is_none(), "a line crosses the name of {}", topic.id);
			}
		}
	}

	#[test]
	fn a_topic_not_yet_learned_is_two_small_stars_with_no_name() {
		let picture = lay_out(&graph(), (330., 860.));
		for topic in &picture.topics {
			let learned = topic.id.as_str() < "t4";
			assert_eq!(topic.lit, learned, "{}", topic.id);
			assert_eq!(topic.stars.len(), if learned { 6 } else { DIM_STARS }, "{}", topic.id);
			assert!(!topic.named || topic.lit, "{} is named, not learned", topic.id);
		}
		assert!(picture.topics.iter().filter(|t| t.lit).all(|t| t.named), "a learned topic lost its name with room for it");
		// A topic studied in a lesson, never answered, is lit too.
		let mut studied = graph();
		studied.facts.iter_mut().filter(|fact| fact.id.starts_with("t6_")).for_each(|fact| fact.in_lessons = true);
		assert!(lay_out(&studied, (330., 860.)).topics.iter().any(|t| t.id == "t6" && t.lit));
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
		let zone = card_zone((100., 300.), 6., 1440.);
		assert_eq!((zone.x0, zone.y1), (0., 300. - 6. - CARD_GAP));
		assert!(keeps_card((100., 300.), 6., zone, (100., 290.)) && keeps_card((100., 300.), 6., zone, (60., 230.)));
		assert!(!keeps_card((100., 300.), 6., zone, (300., 300.)));
		// A star near the page's top has its card under it.
		assert!(card_zone((700., 40.), 6., 1440.).y0 > 40.);
	}
}
