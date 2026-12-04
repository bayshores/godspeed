//! Deterministic constellation sky layout: every fact a square star, every topic a sunflower
//! cluster with its wrapped name underneath, arranged by a 2D force-directed + bubble-packing
//! simulation with aspect-aware gravity, gentle left-to-right prerequisite flow, and hard
//! circle + label collision resolution.

use std::collections::{HashMap, HashSet};

use gs_core::study::progress::TopicStatus;

use super::graph::Rect;
use crate::records::graph::{GraphFactRecord, GraphTopicLink, GraphTopicRecord};

/// Golden angle for sunflower star spirals.
const GOLD: f32 = std::f32::consts::PI * 0.763_932;
pub(crate) const NAME_LINE: f32 = 17.;
pub(crate) const NAME_GAP: f32 = 7.;
pub(crate) const NAME_PX: f32 = 13.;
const MIN_NAME_PX: f32 = 11.;
pub(super) const PAD_SIDE: f32 = 24.;
pub(super) const PAD_TOP: f32 = 40.;
pub(super) const PAD_BOTTOM: f32 = 28.;
pub(crate) const MARK_W: f32 = 14.;
pub(crate) const CLEAR: f32 = 14.;
const PAD_X: f32 = 12.;
const PAD_Y: f32 = 10.;
const CORE_ITERS: usize = 120;
const PERIMETER_ITERS: usize = 24;
const COLLISION_PASSES: usize = 48;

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
}

impl Sky {
	pub(crate) fn cluster(&self, id: &str) -> Option<&Cluster> {
		self.by_topic.get(id).and_then(|&idx| self.clusters.get(idx))
	}

	pub(crate) fn star(&self, id: &str) -> Option<&Star> {
		let &(ci, si) = self.star_to_cluster.get(id)?;
		self.clusters.get(ci)?.stars.get(si)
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

fn approx_text_width(text: &str) -> f32 {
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
	let mut j = rest.len().saturating_sub(1).max(1);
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
}

fn make_node<'a>(t: &'a GraphTopicRecord, radius: f32, name_max: f32, levels: usize) -> Node<'a> {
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
	let pack_r = half_w.max((radius + bot_ext) / 2.);
	let col_u = if levels >= 2 {
		let c = (t.column.max(0) as usize).min(levels - 1);
		(c as f32 + 0.5) / levels as f32
	} else {
		0.5
	};
	Node { t, r: radius, half_w, bot_ext, pack_r, text, text_w: w, cx: 0., cy: 0., col_u }
}

/// Runs the force-directed simulation on `core` nodes (`nodes[..core_len]`).
fn simulate_core(nodes: &mut [Node<'_>], core_len: usize, edges: &[(usize, usize, u32)], aspect: f32, levels: usize, spread_w: f32, spread_h: f32) {
	if core_len <= 1 {
		return;
	}
	// Deterministic initial placement: column bands when levels >= 2, golden ellipse otherwise.
	for (i, n) in nodes[..core_len].iter_mut().enumerate() {
		if levels >= 2 {
			n.cx = (n.col_u - 0.5) * spread_w * 0.74 + (stable_hash(&n.t.id, 11) - 0.5) * spread_w * 0.22;
			n.cy = (stable_hash(&n.t.id, 12) - 0.5) * spread_h * 0.78;
		} else {
			let frac = ((i as f32 + 0.5) / core_len as f32).sqrt();
			let angle = i as f32 * GOLD + stable_hash(&n.t.id, 13) * 0.4;
			n.cx = frac * angle.cos() * spread_w * 0.44;
			n.cy = frac * angle.sin() * spread_h * 0.44;
		}
	}

	let max_temp = spread_w.max(spread_h) * 0.11;
	let mut fx = vec![0.0f32; core_len];
	let mut fy = vec![0.0f32; core_len];

	for iter in 0..CORE_ITERS {
		fx.fill(0.0);
		fy.fill(0.0);
		let progress = iter as f32 / CORE_ITERS as f32;
		let temp = (max_temp * (1.0 - progress).powf(1.25)).max(1.5);

		// Pairwise repulsion + soft overlap push.
		for i in 0..core_len {
			let (xi, yi, pri) = (nodes[i].cx, nodes[i].cy, nodes[i].pack_r);
			for j in (i + 1)..core_len {
				let mut dx = nodes[j].cx - xi;
				let mut dy = nodes[j].cy - yi;
				if dx.abs() < 1e-3 && dy.abs() < 1e-3 {
					let a = ((i * 31 + j * 17) as f32) * GOLD;
					dx = a.cos();
					dy = a.sin();
				}
				let d = dx.hypot(dy).max(0.5);
				let min_d = pri + nodes[j].pack_r + 18.0;
				let mut rep = (min_d * min_d) / (d + 14.0);
				if d < min_d {
					rep += (min_d - d) * 1.4;
				}
				let ux = dx / d;
				let uy = dy / d;
				fx[i] -= ux * rep;
				fy[i] -= uy * rep;
				fx[j] += ux * rep;
				fy[j] += uy * rep;
			}
		}

		// Strong weighted link attraction pulls linked topics into tight neighborhoods.
		for &(u, v, weight) in edges {
			let dx = nodes[v].cx - nodes[u].cx;
			let dy = nodes[v].cy - nodes[u].cy;
			let d = dx.hypot(dy).max(0.5);
			let rest = nodes[u].pack_r + nodes[v].pack_r + 22.0;
			if d > rest {
				let w_mul = 1.0 + ((weight.max(1) as f32).ln() * 0.85).min(2.4);
				let att = (d - rest) * 0.16 * w_mul;
				let ux = dx / d;
				let uy = dy / d;
				fx[u] += ux * att;
				fy[u] += uy * att;
				fx[v] -= ux * att;
				fy[v] -= uy * att;
			}
		}

		// Aspect-aware elliptical gravity + gentle horizontal prerequisite bias (~25%).
		for i in 0..core_len {
			fx[i] += -nodes[i].cx / aspect * 0.048;
			fy[i] += -nodes[i].cy * aspect * 0.048;
			if levels >= 2 {
				let target_x = (nodes[i].col_u - 0.5) * spread_w * 0.78;
				fx[i] += (target_x - nodes[i].cx) * 0.038;
			}
		}

		for i in 0..core_len {
			let mag = fx[i].hypot(fy[i]);
			if mag > 1e-4 {
				let step = mag.min(temp);
				nodes[i].cx += (fx[i] / mag) * step;
				nodes[i].cy += (fy[i] / mag) * step;
			}
		}
	}
}

/// Packs unlinked / ungrouped topics (`nodes[core_len..]`) cleanly around the core's perimeter.
fn pack_perimeter(nodes: &mut [Node<'_>], core_len: usize, aspect: f32) {
	let perim_len = nodes.len().saturating_sub(core_len);
	if perim_len == 0 {
		return;
	}
	let (mx, my, rx, ry) = if core_len > 0 {
		let min_x = nodes[..core_len].iter().map(|n| n.cx - n.half_w).fold(f32::INFINITY, f32::min);
		let max_x = nodes[..core_len].iter().map(|n| n.cx + n.half_w).fold(f32::NEG_INFINITY, f32::max);
		let min_y = nodes[..core_len].iter().map(|n| n.cy - n.r).fold(f32::INFINITY, f32::min);
		let max_y = nodes[..core_len].iter().map(|n| n.cy + n.bot_ext).fold(f32::NEG_INFINITY, f32::max);
		let cx = (min_x + max_x) / 2.;
		let cy = (min_y + max_y) / 2.;
		let hw = ((max_x - min_x) / 2.).max(60.);
		let hh = ((max_y - min_y) / 2.).max(60.);
		(cx, cy, hw, hh)
	} else {
		(0., 0., 50. * aspect, 50.)
	};

	for idx in 0..perim_len {
		let n = &mut nodes[core_len + idx];
		let angle = (idx as f32 / perim_len as f32) * std::f32::consts::TAU + 0.35;
		let pad = n.pack_r + 26.0;
		n.cx = mx + angle.cos() * (rx + pad);
		n.cy = my + angle.sin() * (ry + pad);
	}

	// Brief local relaxation so perimeter clusters tuck neatly without invading the core.
	let mut fx = vec![0.0f32; perim_len];
	let mut fy = vec![0.0f32; perim_len];
	for iter in 0..PERIMETER_ITERS {
		fx.fill(0.0);
		fy.fill(0.0);
		let temp = 18.0 * (1.0 - iter as f32 / PERIMETER_ITERS as f32).max(0.15);
		for p in 0..perim_len {
			let i = core_len + p;
			let (xi, yi, pri) = (nodes[i].cx, nodes[i].cy, nodes[i].pack_r);
			// Gentle pull toward the perimeter ellipse.
			let ex = (xi - mx) / (rx + pri + 20.0).max(1.0);
			let ey = (yi - my) / (ry + pri + 20.0).max(1.0);
			let r_ell = ex.hypot(ey).max(0.1);
			let pull = (r_ell - 1.0) * 14.0;
			fx[p] -= (ex / r_ell) * pull * aspect;
			fy[p] -= (ey / r_ell) * pull / aspect;

			for (j, other) in nodes.iter().enumerate() {
				if j == i {
					continue;
				}
				let dx = xi - other.cx;
				let dy = yi - other.cy;
				let d = dx.hypot(dy).max(0.5);
				let min_d = pri + other.pack_r + 18.0;
				if d < min_d * 1.4 {
					let push = (min_d * 1.4 - d) * 0.9;
					fx[p] += (dx / d) * push;
					fy[p] += (dy / d) * push;
				}
			}
		}
		for p in 0..perim_len {
			let mag = fx[p].hypot(fy[p]);
			if mag > 1e-4 {
				let step = mag.min(temp);
				nodes[core_len + p].cx += (fx[p] / mag) * step;
				nodes[core_len + p].cy += (fy[p] / mag) * step;
			}
		}
	}
}

/// Pushes two cluster centers apart if their discs or full `(disc + label)` boxes overlap.
/// `weights = (wi, wj)` controls each side's share of the separation (e.g. `(0.52, 0.52)` or `(0.0, 1.0)`).
pub(super) fn separate_pair(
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

/// Hard 2D circle + label-box collision resolution so no two clusters or labels overlap.
fn resolve_2d_collisions(nodes: &mut [Node<'_>], aspect: f32) {
	let n = nodes.len();
	for _ in 0..COLLISION_PASSES {
		let mut any = false;
		for i in 0..n {
			for j in (i + 1)..n {
				let mut pa = (nodes[i].cx, nodes[i].cy);
				let mut pb = (nodes[j].cx, nodes[j].cy);
				let ea = (nodes[i].r, nodes[i].half_w, nodes[i].bot_ext);
				let eb = (nodes[j].r, nodes[j].half_w, nodes[j].bot_ext);
				if separate_pair(&mut pa, &mut pb, (ea, eb), (0.52, 0.52), aspect, i * 29 + j * 13) {
					nodes[i].cx = pa.0;
					nodes[i].cy = pa.1;
					nodes[j].cx = pb.0;
					nodes[j].cy = pb.1;
					any = true;
				}
			}
		}
		if !any {
			break;
		}
	}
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

	Sky { width: sky_w, height: sky_h, s, clusters, by_topic, star_to_cluster }
}

/// Lays out the entire constellation sky for `width` and available `room_h`.
pub(crate) fn layout_sky(topics: &[GraphTopicRecord], links: &[GraphTopicLink], facts: &[GraphFactRecord], width: f32, room_h: f32) -> Sky {
	let width = width.max(240.);
	let room_h = room_h.max(160.);
	let fact_by_id: HashMap<&str, &GraphFactRecord> = facts.iter().map(|f| (f.id.as_ref(), f)).collect();
	let total: usize = topics.iter().map(|t| t.members.len()).sum();
	let s = star_size(total, width);
	if topics.is_empty() {
		return Sky { width, height: room_h, s, clusters: Vec::new(), by_topic: HashMap::new(), star_to_cluster: HashMap::new() };
	}

	let grouped: Vec<&GraphTopicRecord> = topics.iter().filter(|t| !t.ungrouped).collect();
	let loose: Vec<&GraphTopicRecord> = topics.iter().filter(|t| t.ungrouped).collect();
	let c = s * if grouped.is_empty() { 2.2 } else { 1.1 };
	let radius = |n: usize| c * (n.max(1) as f32).sqrt() + s / 2.;

	let ids: HashSet<&str> = grouped.iter().map(|t| t.id.as_ref()).collect();
	let live: Vec<&GraphTopicLink> = links.iter().filter(|l| ids.contains(l.from.as_ref()) && ids.contains(l.to.as_ref()) && l.from != l.to).collect();
	let levels = grouped.iter().map(|t| t.column.max(0) as usize).max().map_or(0, |m| m + 1);
	let name_max = (width / 5.5).clamp(96., 144.);

	let mut degree: HashMap<&str, usize> = HashMap::new();
	for l in &live {
		*degree.entry(l.from.as_ref()).or_insert(0) += 1;
		*degree.entry(l.to.as_ref()).or_insert(0) += 1;
	}

	let mut core_topics: Vec<&GraphTopicRecord> = Vec::new();
	let mut perim_topics: Vec<&GraphTopicRecord> = Vec::new();
	if live.is_empty() {
		core_topics.extend(grouped.iter().copied());
	} else {
		for &t in &grouped {
			if degree.get(t.id.as_ref()).copied().unwrap_or(0) > 0 {
				core_topics.push(t);
			} else {
				perim_topics.push(t);
			}
		}
	}
	core_topics.sort_by(|a, b| a.column.cmp(&b.column).then_with(|| a.id.cmp(&b.id)));
	perim_topics.sort_by(|a, b| a.column.cmp(&b.column).then_with(|| a.id.cmp(&b.id)));
	let mut loose_sorted = loose;
	loose_sorted.sort_by(|a, b| a.id.cmp(&b.id));
	perim_topics.extend(loose_sorted);

	let core_len = core_topics.len();
	let mut nodes: Vec<Node<'_>> = core_topics.into_iter().chain(perim_topics).map(|t| make_node(t, radius(t.members.len()), name_max, levels)).collect();

	let aspect = (width / room_h).clamp(0.55, 2.8);
	if nodes.len() > 1 {
		let index_by_id: HashMap<&str, usize> = nodes[..core_len].iter().enumerate().map(|(i, n)| (n.t.id.as_ref(), i)).collect();
		let edges: Vec<(usize, usize, u32)> = live
			.iter()
			.filter_map(|l| Some((*index_by_id.get(l.from.as_ref())?, *index_by_id.get(l.to.as_ref())?, l.weight)))
			.collect();
		let core_area: f32 = nodes[..core_len].iter().map(|n| std::f32::consts::PI * (n.pack_r + 14.0).powi(2)).sum();
		let natural_h = (core_area * 2.6 / (std::f32::consts::PI * aspect)).sqrt();
		let spread_h = if core_len <= 6 { natural_h.max(140.).min(room_h * 0.72) } else { natural_h.max(room_h * 0.74) };
		let spread_w = spread_h * aspect;

		simulate_core(&mut nodes, core_len, &edges, aspect, levels, spread_w, spread_h);
		pack_perimeter(&mut nodes, core_len, aspect);
		resolve_2d_collisions(&mut nodes, aspect);
	}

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

/// True when topic names would shrink below 11pt at rest and wait for hover/pick/Find.
pub(crate) fn names_hidden(scale: f32) -> bool {
	NAME_PX * scale < MIN_NAME_PX
}

/// Median distance from a star to its nearest neighbor inside its cluster.
pub(crate) fn star_pitch(sky: &Sky) -> f32 {
	let mut gaps = Vec::new();
	for k in &sky.clusters {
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
		return sky.s * 2.;
	}
	gaps.sort_by(f32::total_cmp);
	gaps[gaps.len() / 2]
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::records::graph::GraphAnswer;
	use crate::records::space_study::Outcome;

	fn make_graph(n_topics: usize) -> (Vec<GraphTopicRecord>, Vec<GraphTopicLink>, Vec<GraphFactRecord>) {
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
}
