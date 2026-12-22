//! Deterministic constellation sky layout: every fact a square star, every topic a sunflower
//! cluster with its wrapped name underneath, arranged per connected component with locally
//! bounded forces, aspect-aware spiral packing, and hard circle + label collision resolution.

mod pack;
mod spaces;

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use gs_core::study::progress::TopicStatus;

use super::graph::Rect;
use crate::records::graph::{GraphFactRecord, GraphTopicLink, GraphTopicRecord};
use pack::{arrange_components, split_components};
pub(crate) use spaces::{fit_spaces, open_space_fit, open_space_top};

/// Golden angle for sunflower star spirals.
pub(super) const GOLD: f32 = std::f32::consts::PI * 0.763_932;
pub(crate) const NAME_LINE: f32 = 17.;
pub(crate) const NAME_GAP: f32 = 7.;
pub(crate) const NAME_PX: f32 = 13.;
pub(super) const PAD_SIDE: f32 = 24.;
pub(super) const PAD_TOP: f32 = 40.;
pub(super) const PAD_BOTTOM: f32 = 28.;
pub(crate) const MARK_W: f32 = 14.;
pub(crate) const CLEAR: f32 = 14.;
const PAD_X: f32 = 12.;
const PAD_Y: f32 = 10.;

/// Visual color category for a fact star in the constellation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StarTone {
	/// Answered fact mapped to the five-step ramp (`0..=4`).
	Ramp(usize),
	/// Studied in a lesson, not yet answered.
	Studied,
	/// Only read from files, never studied.
	NotStudied,
}

/// One fact star placed inside a topic cluster.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Star {
	pub(crate) id: String,
	pub(crate) topic_id: String,
	pub(crate) cx: f32,
	pub(crate) cy: f32,
	pub(crate) tone: StarTone,
}

/// One topic cluster with its sunflower stars and wrapped label lines.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cluster {
	pub(crate) topic_id: String,
	pub(crate) name: String,
	pub(crate) column: i32,
	pub(crate) status: TopicStatus,
	pub(crate) rate: Option<f64>,
	pub(crate) cx: f32,
	pub(crate) cy: f32,
	pub(crate) r: f32,
	pub(crate) stars: Vec<Star>,
	pub(crate) name_top: f32,
	pub(crate) text_w: f32,
	pub(crate) text: Vec<String>,
	pub(crate) muted: bool,
}

/// Whole laid-out sky of clusters and stars.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sky {
	pub(crate) width: f32,
	pub(crate) height: f32,
	pub(crate) s: f32,
	pub(crate) clusters: Vec<Cluster>,
	pub(crate) by_topic: HashMap<String, usize>,
	pub(crate) star_to_cluster: HashMap<String, (usize, usize)>,
	/// All spaces only: each space's part, the open space's first.
	pub(crate) blocks: Vec<SkyBlock>,
}

/// One space's part of the All spaces picture.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SkyBlock {
	/// The space, `None` being Unsorted, the facts in no space.
	pub(crate) space: Option<String>,
	/// The corner and size of the room its topics take.
	pub(crate) x: f32,
	pub(crate) y: f32,
	pub(crate) w: f32,
	pub(crate) h: f32,
	/// Where the space's own Graph picture lies, as `(x, y, w, h)`: for the open space, laid out
	/// for the whole canvas, more than the room its topics take.
	pub(crate) page: (f32, f32, f32, f32),
	/// The top left of its topics, which its name sits over.
	pub(crate) name_at: (f32, f32),
	/// Its clusters, by place in the sky's list.
	pub(crate) clusters: Range<usize>,
}

impl Sky {
	pub(crate) fn cluster(&self, id: &str) -> Option<&Cluster> {
		self.by_topic.get(id).and_then(|&idx| self.clusters.get(idx))
	}

	pub(crate) fn star(&self, id: &str) -> Option<&Star> {
		let &(ci, si) = self.star_to_cluster.get(id)?;
		self.clusters.get(ci)?.stars.get(si)
	}

	/// The open space's part when All spaces shows `scope` first.
	pub(crate) fn anchor(&self, scope: Option<&str>) -> Option<&SkyBlock> {
		self.blocks.first().filter(|block| block.space.as_deref() == scope)
	}

	/// False for a topic of another space than the open one while All spaces shows them.
	pub(crate) fn in_anchor(&self, scope: Option<&str>, topic_id: &str) -> bool {
		self.blocks.is_empty() || self.by_topic.get(topic_id).is_some_and(|at| self.anchor(scope).is_some_and(|block| block.clusters.contains(at)))
	}
}

/// Which side of its squares a topic's name is on: under them, or over them where another name
/// takes the room under them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum NameSide {
	#[default]
	Below,
	Above,
}

impl NameSide {
	/// The box of a name on this side of squares centered at `mid_y`, from its box `below` them.
	pub(crate) fn place(self, below: Rect, mid_y: f32) -> Rect {
		match self {
			NameSide::Below => below,
			NameSide::Above => Rect { y0: 2. * mid_y - below.y1, y1: 2. * mid_y - below.y0, ..below },
		}
	}
}

/// Bounding rectangle of a cluster's label centered under the disc.
pub(crate) fn name_box(k: &Cluster) -> Rect {
	Rect { x0: k.cx - k.text_w / 2., x1: k.cx + k.text_w / 2., y0: k.name_top, y1: k.name_top + k.text.len() as f32 * NAME_LINE }
}

/// Deterministic 0..1 hash for organic sky offsets.
pub(crate) fn stable_hash(s: &str, salt: u32) -> f32 {
	let mut h: u32 = 2_166_136_261 ^ salt;
	for b in s.bytes() {
		h = (h ^ b as u32).wrapping_mul(16_777_619);
	}
	h ^= h >> 13;
	h = h.wrapping_mul(0x5bd1_e995);
	h ^= h >> 15;
	(h as f64 / 4_294_967_296.0) as f32
}

/// About how wide `text` is at `NAME_PX`.
pub(crate) fn approx_text_width(text: &str) -> f32 {
	let mut w = 0.0f32;
	for ch in text.chars() {
		w += match ch {
			'i' | 'l' | 'I' | '!' | '.' | ',' | ':' | ';' | '\'' | '|' => 4.2,
			' ' | '-' | 'r' | 't' | 'f' | 'j' => 5.2,
			'm' | 'w' | 'M' | 'W' => 10.2,
			'A'..='Z' => 8.2,
			_ => 7.0,
		};
	}
	w
}

fn star_tone(f: &GraphFactRecord) -> StarTone {
	if let Some(step) = gs_core::study::progress::ramp_step(f.rate) {
		StarTone::Ramp(step)
	} else if f.in_lessons {
		StarTone::Studied
	} else {
		StarTone::NotStudied
	}
}

fn fact_order(f: &GraphFactRecord) -> f64 {
	if f.answered > 0 {
		-f.rate.unwrap_or(0.)
	} else if f.in_lessons {
		1.0
	} else {
		2.0
	}
}

fn star_size(n: usize, width: f32) -> f32 {
	let mut s: f32 = if n <= 40 {
		10.
	} else if n <= 120 {
		8.
	} else if n <= 450 {
		7.
	} else if n <= 650 {
		6.
	} else if n <= 850 {
		5.
	} else {
		4.
	};
	if width < 1150. {
		s = s.min(6.);
	}
	if width < 760. {
		s = s.min(5.);
	}
	s
}

fn wrap_name(name: &str, max_w: f32, mark: f32) -> (f32, Vec<String>) {
	let words: Vec<&str> = name.split_whitespace().collect();
	if words.is_empty() {
		return (mark, vec![String::new()]);
	}
	let full = words.join(" ");
	let fw = approx_text_width(&full) + mark;
	if fw <= max_w || words.len() == 1 {
		return (fw.ceil(), vec![full]);
	}
	let mut best: Option<(f32, Vec<String>)> = None;
	for i in 1..words.len() {
		let a = words[..i].join(" ");
		let z = words[i..].join(" ");
		let wide = (approx_text_width(&a) + mark).max(approx_text_width(&z));
		if wide <= max_w && best.as_ref().is_none_or(|(bw, _)| wide < *bw) {
			best = Some((wide.ceil(), vec![a, z]));
		}
	}
	if let Some(hit) = best {
		return hit;
	}
	let mut i = 1;
	while i + 1 < words.len() && approx_text_width(&words[..=i].join(" ")) + mark <= max_w {
		i += 1;
	}
	let first = words[..i].join(" ");
	let rest = &words[i..];
	// Only the first line is too long, or the rest is one word: nothing is left out, so no "…".
	let whole = rest.join(" ");
	if rest.len() == 1 || approx_text_width(&whole) <= max_w {
		let w = (approx_text_width(&first) + mark).max(approx_text_width(&whole)).ceil();
		return (w, vec![first, whole]);
	}
	let mut j = rest.len() - 1;
	let mut second = format!("{}…", rest[..j].join(" "));
	while j > 1 && approx_text_width(&second) > max_w {
		j -= 1;
		second = format!("{}…", rest[..j].join(" "));
	}
	let w = (approx_text_width(&first) + mark).max(approx_text_width(&second)).ceil();
	(w, vec![first, second])
}

struct Node<'a> {
	t: &'a GraphTopicRecord,
	r: f32,
	half_w: f32,
	bot_ext: f32,
	pack_r: f32,
	text: Vec<String>,
	text_w: f32,
	cx: f32,
	cy: f32,
	col_u: f32,
	c_levels: usize,
}

fn make_node<'a>(t: &'a GraphTopicRecord, radius: f32, name_max: f32, col_u: f32, c_levels: usize) -> Node<'a> {
	let longest = t.name.split_whitespace().map(approx_text_width).fold(0.0f32, f32::max);
	let max_w = name_max.max((longest.ceil() + 4.).min(132.));
	let mark = if t.status != TopicStatus::Untested && !t.ungrouped { MARK_W } else { 0. };
	let (mut w, mut text) = wrap_name(&t.name, max_w, mark);
	let mut m = max_w + 8.;
	while text.get(1).is_some_and(|l| l.ends_with('…')) && m <= 136. {
		(w, text) = wrap_name(&t.name, m, mark);
		m += 8.;
	}
	let label_h = if t.ungrouped { 0. } else { NAME_GAP + text.len() as f32 * NAME_LINE };
	let half_w = radius.max(w / 2.);
	let bot_ext = radius + label_h;
	// Disc-centric packing radius keeps linked clusters close without 2.4x label bloat; hard
	// collision resolution still enforces non-overlapping disc + label bounds.
	let pack_r = (radius + 12.).max(half_w * 0.78).max((radius + bot_ext) * 0.46);
	Node { t, r: radius, half_w, bot_ext, pack_r, text, text_w: w, cx: 0., cy: 0., col_u, c_levels }
}

/// Pushes two cluster centers apart if their discs or full `(disc + label)` boxes overlap.
/// `weights = (wi, wj)` controls each side's share of the separation (e.g. `(0.52, 0.52)` or `(0.0, 1.0)`).
fn separate_pair(
	a: &mut (f32, f32),
	b: &mut (f32, f32),
	exts: ((f32, f32, f32), (f32, f32, f32)),
	weights: (f32, f32),
	aspect: f32,
	seed: usize,
) -> bool {
	let ((ra, hwa, bea), (rb, hwb, beb)) = exts;
	let (wi, wj) = weights;
	let mut moved = false;

	// 1. Disc-vs-disc clearance.
	let mut dx = b.0 - a.0;
	let mut dy = b.1 - a.1;
	let dist = dx.hypot(dy);
	let min_disc = ra + rb + CLEAR;
	if dist < min_disc {
		if dist < 1e-3 {
			let angle = (seed as f32) * GOLD;
			dx = angle.cos();
			dy = angle.sin();
		}
		let d = dist.max(1e-3);
		let push = min_disc - dist;
		let (ux, uy) = (dx / d, dy / d);
		a.0 -= ux * push * wi;
		a.1 -= uy * push * wi;
		b.0 += ux * push * wj;
		b.1 += uy * push * wj;
		moved = true;
	}

	// 2. Full (disc + label) AABB clearance.
	let ox = ((a.0 + hwa).min(b.0 + hwb) - (a.0 - hwa).max(b.0 - hwb)) + PAD_X;
	let oy = ((a.1 + bea).min(b.1 + beb) - (a.1 - ra).max(b.1 - rb)) + PAD_Y;
	if ox > 0. && oy > 0. {
		if ox / aspect <= oy {
			let dir = if b.0 >= a.0 { 1. } else { -1. };
			a.0 -= dir * ox * wi;
			b.0 += dir * ox * wj;
		} else {
			let dir = if b.1 >= a.1 { 1. } else { -1. };
			a.1 -= dir * oy * wi;
			b.1 += dir * oy * wj;
		}
		moved = true;
	}
	moved
}

fn build_sky(nodes: Vec<Node<'_>>, fact_by_id: &HashMap<&str, &GraphFactRecord>, total: usize, s: f32, c: f32, room: (f32, f32)) -> Sky {
	let (width, room_h) = room;
	let min_x = nodes.iter().map(|n| n.cx - n.half_w).fold(f32::INFINITY, f32::min);
	let max_x = nodes.iter().map(|n| n.cx + n.half_w).fold(f32::NEG_INFINITY, f32::max);
	let min_y = nodes.iter().map(|n| n.cy - n.r).fold(f32::INFINITY, f32::min);
	let max_y = nodes.iter().map(|n| n.cy + n.bot_ext).fold(f32::NEG_INFINITY, f32::max);

	let content_w = ((max_x - min_x) + PAD_SIDE * 2.).ceil().max(60.);
	let content_h = ((max_y - min_y) + PAD_TOP + PAD_BOTTOM).ceil().max(60.);
	let sky_w = content_w.max(width);
	let sky_h = content_h.max(room_h);
	let shift_x = PAD_SIDE - min_x + (sky_w - content_w) / 2.;
	let shift_y = PAD_TOP - min_y + (sky_h - content_h) / 2.;

	let mut clusters = Vec::with_capacity(nodes.len());
	let mut by_topic = HashMap::with_capacity(nodes.len());
	let mut star_to_cluster = HashMap::with_capacity(total);

	for n in nodes {
		let cx = (n.cx + shift_x).round();
		let cy = (n.cy + shift_y).round();
		let mut fs: Vec<&GraphFactRecord> = n.t.members.iter().filter_map(|id| fact_by_id.get(id.as_ref()).copied()).collect();
		fs.sort_by(|a, z| fact_order(a).total_cmp(&fact_order(z)).then_with(|| a.name.cmp(&z.name)));
		let turn = stable_hash(&n.t.id, 4) * std::f32::consts::TAU;
		let ci = clusters.len();
		let mut stars = Vec::with_capacity(fs.len());
		for (i, f) in fs.into_iter().enumerate() {
			let rr = c * (i as f32 + 0.5).sqrt();
			let angle = i as f32 * GOLD + turn;
			let sx = (cx + rr * angle.cos() - s / 2.).round() + s / 2.;
			let sy = (cy + rr * angle.sin() - s / 2.).round() + s / 2.;
			star_to_cluster.insert(f.id.to_string(), (ci, stars.len()));
			stars.push(Star { id: f.id.to_string(), topic_id: n.t.id.to_string(), cx: sx, cy: sy, tone: star_tone(f) });
		}
		by_topic.insert(n.t.id.to_string(), ci);
		clusters.push(Cluster {
			topic_id: n.t.id.to_string(),
			name: n.t.name.to_string(),
			column: n.t.column,
			status: n.t.status,
			rate: n.t.rate,
			cx,
			cy,
			r: n.r,
			stars,
			name_top: (cy + n.r + NAME_GAP).round(),
			text_w: n.text_w,
			text: n.text,
			muted: n.t.ungrouped,
		});
	}

	Sky { width: sky_w, height: sky_h, s, clusters, by_topic, star_to_cluster, blocks: Vec::new() }
}

/// Lays out the entire constellation sky for `width` and available `room_h`.
pub(crate) fn layout_sky(topics: &[GraphTopicRecord], links: &[GraphTopicLink], facts: &[GraphFactRecord], width: f32, room_h: f32) -> Sky {
	let total: usize = topics.iter().map(|t| t.members.len()).sum();
	layout_sky_at(topics, links, facts, (width, room_h), star_size(total, width.max(240.)))
}

/// `layout_sky` with stars of side `s`.
fn layout_sky_at(topics: &[GraphTopicRecord], links: &[GraphTopicLink], facts: &[GraphFactRecord], (width, room_h): (f32, f32), s: f32) -> Sky {
	let width = width.max(240.);
	let room_h = room_h.max(160.);
	let fact_by_id: HashMap<&str, &GraphFactRecord> = facts.iter().map(|f| (f.id.as_ref(), f)).collect();
	let total: usize = topics.iter().map(|t| t.members.len()).sum();
	if topics.is_empty() {
		return Sky { width, height: room_h, s, clusters: Vec::new(), by_topic: HashMap::new(), star_to_cluster: HashMap::new(), blocks: Vec::new() };
	}

	let grouped: Vec<&GraphTopicRecord> = topics.iter().filter(|t| !t.ungrouped).collect();
	let loose: Vec<&GraphTopicRecord> = topics.iter().filter(|t| t.ungrouped).collect();
	let c = s * if grouped.is_empty() { 2.2 } else { 1.1 };
	let radius = |n: usize| c * (n.max(1) as f32).sqrt() + s / 2.;

	let ids: HashSet<&str> = grouped.iter().map(|t| t.id.as_ref()).collect();
	let live: Vec<&GraphTopicLink> = links.iter().filter(|l| ids.contains(l.from.as_ref()) && ids.contains(l.to.as_ref()) && l.from != l.to).collect();
	let name_max = (width / 5.5).clamp(96., 144.);
	let comps = split_components(&grouped, &loose, &live);

	let mut nodes: Vec<Node<'_>> = Vec::with_capacity(topics.len());
	let mut comp_ranges: Vec<(usize, usize)> = Vec::with_capacity(comps.len());
	for comp in comps {
		let mut cols: Vec<i32> = comp.iter().map(|t| t.column.max(0)).collect();
		cols.sort_unstable();
		cols.dedup();
		let c_levels = cols.len();
		let start = nodes.len();
		for t in comp {
			let col_u = if c_levels >= 2 {
				let idx = cols.binary_search(&t.column.max(0)).unwrap_or(0);
				(idx as f32 + 0.5) / c_levels as f32
			} else {
				0.5
			};
			nodes.push(make_node(t, radius(t.members.len()), name_max, col_u, c_levels));
		}
		comp_ranges.push((start, nodes.len()));
	}

	let aspect = (width / room_h).clamp(0.55, 2.8);
	arrange_components(&mut nodes, &comp_ranges, &live, aspect, room_h);

	build_sky(nodes, &fact_by_id, total, s, c, (width, room_h))
}

/// Computes the aspect-aware sky and largest scale <= 1 at which it fits `(box_w, box_h)`.
pub(crate) fn fit_picture(topics: &[GraphTopicRecord], links: &[GraphTopicLink], facts: &[GraphFactRecord], box_w: f32, box_h: f32) -> (Sky, f32) {
	let box_w = box_w.max(240.);
	let box_h = box_h.max(160.);
	let sky = layout_sky(topics, links, facts, box_w, box_h);
	let scale = (box_w / sky.width.max(1.)).min(box_h / sky.height.max(1.)).min(1.);
	(sky, scale)
}

/// Median distance from a star to its nearest neighbor inside its cluster.
pub(crate) fn star_pitch(sky: &Sky) -> f32 {
	clusters_pitch(&sky.clusters, sky.s)
}

/// `star_pitch` of `clusters` alone, whose stars are `s` wide.
fn clusters_pitch(clusters: &[Cluster], s: f32) -> f32 {
	let mut gaps = Vec::new();
	for k in clusters {
		let step = (k.stars.len() / 64).max(1);
		for i in (0..k.stars.len()).step_by(step) {
			let a = &k.stars[i];
			let mut best = f32::INFINITY;
			for (j, b) in k.stars.iter().enumerate() {
				if j != i {
					best = best.min((a.cx - b.cx).hypot(a.cy - b.cy));
				}
			}
			if best.is_finite() {
				gaps.push(best);
			}
		}
	}
	if gaps.is_empty() {
		return s * 2.;
	}
	gaps.sort_by(f32::total_cmp);
	gaps[gaps.len() / 2]
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::records::graph::GraphAnswer;
	use crate::records::space_study::Outcome;

	#[test]
	fn a_name_ends_in_an_ellipsis_only_when_words_are_left_out() {
		let lines = |name: &str| wrap_name(name, 144., MARK_W).1;
		assert_eq!(lines("Immunohistochemistry basics"), ["Immunohistochemistry", "basics"]);
		assert_eq!(lines("Compartmentalization in cells"), ["Compartmentalization", "in cells"]);
		let long = lines("Compartmentalization in eukaryotic cells and their many organelles");
		assert_eq!(long.len(), 2);
		assert!(long[1].ends_with('…'), "words were left out and nothing says so: {long:?}");
	}

	pub(super) fn make_graph(n_topics: usize) -> (Vec<GraphTopicRecord>, Vec<GraphTopicLink>, Vec<GraphFactRecord>) {
		let mut topics = Vec::with_capacity(n_topics);
		let mut links = Vec::new();
		let mut facts = Vec::new();
		for i in 0..n_topics {
			let tid = format!("t_{i:02}");
			let mut members = Vec::new();
			let count = 3 + (i % 5);
			for m in 0..count {
				let fid = format!("f_{i:02}_{m}");
				members.push(fid.clone().into());
				facts.push(GraphFactRecord {
					id: fid.into(),
					name: format!("Fact {i}-{m}").into(),
					statement: "Statement.".into(),
					topic_id: Some(tid.clone().into()),
					born: None,
					in_lessons: true,
					answers: vec![GraphAnswer { outcome: Outcome::Right, answered_at: None, level: None }],
					right: 1,
					hinted: 0,
					partial: 0,
					answered: 1,
					rate: Some(1.0),
					latest: Some(Outcome::Right),
					moon_phase: 1,
				});
			}
			topics.push(GraphTopicRecord {
				id: tid.into(),
				name: format!("Topic Number {i} Concept").into(),
				members,
				ungrouped: i + 1 == n_topics && n_topics > 6,
				column: (i % 4) as i32,
				status: TopicStatus::Shaky,
				rate: Some(0.7),
				right: 2,
				hinted: 0,
				partial: 0,
				answered: 3,
				sure_misses: 0,
			});
		}
		// Connect clusters into neighborhoods with varying link weights.
		for i in 0..n_topics.saturating_sub(2) {
			if i % 5 != 4 {
				links.push(GraphTopicLink { from: format!("t_{i:02}").into(), to: format!("t_{:02}", i + 1).into(), weight: 1 + (i % 3) as u32 });
			}
		}
		(topics, links, facts)
	}

	fn assert_no_overlaps(sky: &Sky) {
		for i in 0..sky.clusters.len() {
			for j in (i + 1)..sky.clusters.len() {
				let a = &sky.clusters[i];
				let b = &sky.clusters[j];
				let dist = (a.cx - b.cx).hypot(a.cy - b.cy);
				assert!(dist >= a.r + b.r, "discs overlap: {} and {} (dist={dist}, sum_r={})", a.topic_id, b.topic_id, a.r + b.r);
				if !a.muted && !b.muted {
					let na = name_box(a);
					let nb = name_box(b);
					let x_overlap = na.x0 < nb.x1 && nb.x0 < na.x1;
					let y_overlap = na.y0 < nb.y1 && nb.y0 < na.y1;
					assert!(!(x_overlap && y_overlap), "labels overlap: {} ({na:?}) and {} ({nb:?})", a.topic_id, b.topic_id);
				}
			}
		}
	}

	#[test]
	fn force_layout_is_deterministic_and_non_overlapping() {
		let (topics, links, facts) = make_graph(36);
		let (sky1, scale1) = fit_picture(&topics, &links, &facts, 1280., 720.);
		let (sky2, scale2) = fit_picture(&topics, &links, &facts, 1280., 720.);
		assert_eq!(sky1, sky2);
		assert_eq!(scale1, scale2);
		assert_eq!(sky1.clusters.len(), 36);
		assert_no_overlaps(&sky1);
	}

	#[test]
	fn force_layout_fills_canvas_aspect_without_bottom_dead_space() {
		let (topics, links, facts) = make_graph(28);
		let (box_w, box_h) = (1200.0f32, 720.0f32);
		let (sky, scale) = fit_picture(&topics, &links, &facts, box_w, box_h);
		let min_x = sky.clusters.iter().map(|k| k.cx - k.r.max(k.text_w / 2.)).fold(f32::INFINITY, f32::min);
		let max_x = sky.clusters.iter().map(|k| k.cx + k.r.max(k.text_w / 2.)).fold(f32::NEG_INFINITY, f32::max);
		let min_y = sky.clusters.iter().map(|k| k.cy - k.r).fold(f32::INFINITY, f32::min);
		let max_y = sky.clusters.iter().map(|k| k.name_top + k.text.len() as f32 * NAME_LINE).fold(f32::NEG_INFINITY, f32::max);
		let used_w = (max_x - min_x) * scale;
		let used_h = (max_y - min_y) * scale;
		// Both width and height of actual cluster bounds fill a substantial share of the canvas.
		assert!(used_w >= box_w * 0.65, "used_w={used_w} too narrow for box_w={box_w}");
		assert!(used_h >= box_h * 0.65, "used_h={used_h} too short for box_h={box_h} (bottom dead space)");
		assert_no_overlaps(&sky);
	}

	#[test]
	fn force_layout_keeps_large_multi_component_graph_compact_and_readable() {
		let mut topics = Vec::with_capacity(45);
		let mut facts = Vec::with_capacity(538);
		for i in 0..45 {
			let tid = format!("t_{i:02}");
			let count = if i < 44 { 12 } else { 10 };
			let mut members = Vec::with_capacity(count);
			for m in 0..count {
				let fid = format!("f_{i:02}_{m}");
				members.push(fid.clone().into());
				facts.push(GraphFactRecord {
					id: fid.into(),
					name: format!("Fact {i}-{m}").into(),
					statement: "Statement.".into(),
					topic_id: Some(tid.clone().into()),
					born: None,
					in_lessons: true,
					answers: vec![GraphAnswer { outcome: Outcome::Right, answered_at: None, level: None }],
					right: 1,
					hinted: 0,
					partial: 0,
					answered: 1,
					rate: Some(1.0),
					latest: Some(Outcome::Right),
					moon_phase: 1,
				});
			}
			topics.push(GraphTopicRecord {
				id: tid.into(),
				name: format!("Topic {i} Systems").into(),
				members,
				ungrouped: false,
				column: i % 4,
				status: TopicStatus::Shaky,
				rate: Some(0.7),
				right: 2,
				hinted: 0,
				partial: 0,
				answered: 3,
				sure_misses: 0,
			});
		}
		// 25-topic main component + 4 disconnected pairs + 12 unlinked singletons.
		let mut links: Vec<GraphTopicLink> = (0..24)
			.map(|i| GraphTopicLink { from: format!("t_{i:02}").into(), to: format!("t_{:02}", i + 1).into(), weight: 2 })
			.collect();
		for p in [25, 27, 29, 31] {
			links.push(GraphTopicLink { from: format!("t_{p:02}").into(), to: format!("t_{:02}", p + 1).into(), weight: 1 });
		}
		let (sky, scale) = fit_picture(&topics, &links, &facts, 1400., 720.);
		assert_eq!(sky.clusters.len(), 45);
		assert!(scale >= 0.50, "45-topic scale collapsed to {scale:.3} (sky={}x{})", sky.width, sky.height);
		let avg_diam = (sky.clusters.iter().map(|k| 2. * k.r).sum::<f32>() / sky.clusters.len() as f32) * scale;
		assert!(avg_diam >= 25.0, "average topic cluster diameter on screen too small: {avg_diam:.1}px");
		assert_no_overlaps(&sky);

		// Narrow multi-component layout keeps every cluster and label cleanly separated even on a tight viewport.
		let (narrow_sky, _) = fit_picture(&topics, &links, &facts, 360., 520.);
		assert_eq!(narrow_sky.clusters.len(), 45);
		assert_no_overlaps(&narrow_sky);
	}
}
