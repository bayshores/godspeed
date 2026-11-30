//! Deterministic constellation sky layout: every fact a square star, every topic a sunflower
//! cluster with its wrapped name underneath, arranged across columns by dependency level and
//! fitted evenly into the available canvas box.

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
const PAD_TOP: f32 = 14.;
const PAD_BOTTOM: f32 = 10.;
const TARGET_H: f32 = 540.;
const ROOMY_H: f32 = 590.;
pub(crate) const MARK_W: f32 = 14.;
const GAP_Y: f32 = 16.;
pub(crate) const CLEAR: f32 = 14.;
const FIT_STEPS: usize = 7;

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

struct DraftBox<'a> {
	t: &'a GraphTopicRecord,
	r: f32,
	w: f32,
	h: f32,
	text: Vec<String>,
	text_w: f32,
	cx: f32,
	top: f32,
}

fn make_box<'a>(t: &'a GraphTopicRecord, radius: f32, name_max: f32) -> DraftBox<'a> {
	let longest = t.name.split_whitespace().map(approx_text_width).fold(0.0f32, f32::max);
	let max_w = name_max.max((longest.ceil() + 4.).min(132.));
	let mark = if t.status != TopicStatus::Untested && !t.ungrouped { MARK_W } else { 0. };
	let (mut w, mut text) = wrap_name(&t.name, max_w, mark);
	let mut m = max_w + 8.;
	while text.get(1).is_some_and(|l| l.ends_with('…')) && m <= 136. {
		(w, text) = wrap_name(&t.name, m, mark);
		m += 8.;
	}
	let h = 2. * radius + NAME_GAP + text.len() as f32 * NAME_LINE;
	DraftBox { t, r: radius, w: (2. * radius).max(w), h, text, text_w: w, cx: 0., top: 0. }
}

fn record_level_positions(by_lv: &[Vec<&GraphTopicRecord>], pos: &mut HashMap<String, f32>) {
	for lv in by_lv {
		let len = lv.len().max(1) as f32;
		for (i, t) in lv.iter().enumerate() {
			pos.insert(t.id.to_string(), (i as f32 + 0.5) / len);
		}
	}
}

fn barycenter(id: &str, live: &[&GraphTopicLink], pos: &HashMap<String, f32>, incoming: bool) -> f32 {
	let mut sum = 0.0f32;
	let mut n = 0usize;
	for edge in live {
		let neighbor = if incoming && edge.to.as_ref() == id {
			Some(edge.from.as_ref())
		} else if !incoming && edge.from.as_ref() == id {
			Some(edge.to.as_ref())
		} else {
			None
		};
		if let Some(nb) = neighbor
			&& let Some(&p) = pos.get(nb)
		{
			sum += p;
			n += 1;
		}
	}
	if n > 0 { sum / n as f32 } else { *pos.get(id).unwrap_or(&0.5) }
}

fn layout_grid<'a>(grouped: &[&'a GraphTopicRecord], loose: &[&'a GraphTopicRecord], width: f32, room_h: f32, max_r: f32, radius: &impl Fn(usize) -> f32) -> (Vec<DraftBox<'a>>, f32) {
	let mut all: Vec<&'a GraphTopicRecord> = grouped.to_vec();
	all.sort_by(|a, b| a.column.cmp(&b.column).then_with(|| a.name.cmp(&b.name)));
	all.extend(loose.iter().copied());
	let cell0 = (2. * max_r + 28.).max(136.);
	let fits = ((width / cell0).floor() as usize).max(1);
	let cols = (all.len() + usize::from(!loose.is_empty())).min(fits).max(1);
	let cell = if all.len() < fits { cell0 } else { width / cols as f32 };
	let gap = 30.0f32;
	let mut boxes = Vec::with_capacity(all.len());
	let mut rows: Vec<Vec<usize>> = Vec::new();
	let mut slot = 0usize;
	for t in all {
		if t.ungrouped && !slot.is_multiple_of(cols) && slot % cols + 1 < cols {
			slot += 1;
		}
		let mut b = make_box(t, radius(t.members.len()), cell - 16.);
		b.cx = (slot % cols) as f32 * cell + cell / 2.;
		let row_idx = slot / cols;
		if rows.len() <= row_idx {
			rows.resize_with(row_idx + 1, Vec::new);
		}
		rows[row_idx].push(boxes.len());
		boxes.push(b);
		slot += 1;
	}
	let mut y = PAD_TOP;
	for row in &rows {
		if row.is_empty() {
			continue;
		}
		let rr = row.iter().map(|&i| boxes[i].r).fold(0.0f32, f32::max);
		let mut row_h = 0.0f32;
		for &i in row {
			let b = &mut boxes[i];
			let slack = ((cell - b.w) / 2. - 6.).max(0.);
			b.cx += (stable_hash(&b.t.id, 1) - 0.5) * 2. * slack.min(cell * 0.1);
			b.top = y + rr - b.r + ((stable_hash(&b.t.id, 2) - 0.5) * 6.).round();
			row_h = row_h.max(rr - b.r + b.h);
		}
		y += row_h + gap;
	}
	let mut h = (y - gap + PAD_BOTTOM + 3.).max(60.);
	if !boxes.is_empty() {
		let left = boxes.iter().map(|b| b.cx - b.w / 2.).fold(f32::INFINITY, f32::min);
		for b in &mut boxes {
			b.cx -= left;
		}
		if grouped.is_empty() {
			let right = boxes.iter().map(|b| b.cx + b.w / 2.).fold(0.0f32, f32::max);
			let down = ((room_h - h) * 0.42).round().max(0.);
			let dx = ((width - right) / 2.).max(0.);
			for b in &mut boxes {
				b.cx += dx;
				b.top += down;
			}
			h += down;
		}
	}
	(boxes, h)
}

fn resolve_overlaps(boxes: &mut [DraftBox<'_>]) {
	boxes.sort_by(|a, b| a.top.total_cmp(&b.top));
	for i in 0..boxes.len() {
		for _ in 0..8 {
			let (bcx, br, btw, btop, bh) = (boxes[i].cx, boxes[i].r, boxes[i].text_w, boxes[i].top, boxes[i].h);
			let bext = br.max(btw / 2.) + 3.;
			let mut next_top = btop;
			let mut moved = false;
			for a in &boxes[..i] {
				let aext = a.r.max(a.text_w / 2.) + 3.;
				if (a.cx - bcx).abs() < aext + bext && next_top < a.top + a.h + CLEAR && a.top < next_top + bh + CLEAR {
					next_top = a.top + a.h + CLEAR;
					moved = true;
				}
			}
			boxes[i].top = next_top;
			if !moved {
				break;
			}
		}
	}
}

fn place_subcolumn<'a>(
	col: &[&DraftBox<'a>],
	live: &[&GraphTopicLink],
	boxes: &mut Vec<DraftBox<'a>>,
	span: (f32, f32),
	limits: (f32, f32),
	salt_key: &str,
) {
	let (col_x, col_w) = span;
	let (h_target, name_max) = limits;
	if col.is_empty() {
		return;
	}
	let sum: f32 = col.iter().map(|b| b.h).sum();
	let g = ((h_target - sum) / (col.len() + 1) as f32).clamp(GAP_Y, 40.);
	let mut acc = (h_target - sum - g * (col.len() - 1) as f32) / 2.;
	let mut mine: Vec<(usize, f32)> = Vec::with_capacity(col.len());
	for (ci, b) in col.iter().enumerate() {
		let even = acc + b.h / 2.;
		acc += b.h + g;
		let parent_ys: Vec<f32> = live
			.iter()
			.filter(|edge| edge.to == b.t.id)
			.filter_map(|edge| boxes.iter().find(|x| x.t.id == edge.from))
			.map(|x| x.top + x.h / 2. - PAD_TOP)
			.collect();
		let by = if parent_ys.is_empty() { even } else { parent_ys.iter().sum::<f32>() / parent_ys.len() as f32 };
		mine.push((ci, 0.5 * even + 0.5 * by + (stable_hash(&b.t.id, 3) - 0.5) * 16. - b.h / 2.));
	}
	mine.sort_by(|a, b| a.1.total_cmp(&b.1));
	for i in 1..mine.len() {
		mine[i].1 = mine[i].1.max(mine[i - 1].1 + col[mine[i - 1].0].h + g);
	}
	mine[0].1 = mine[0].1.max(0.);
	for i in (0..mine.len()).rev() {
		let limit = if i + 1 < mine.len() { mine[i + 1].1 - g - col[mine[i].0].h } else { h_target - col[mine[i].0].h };
		mine[i].1 = mine[i].1.min(limit);
	}
	let top_y = mine.iter().map(|m| m.1).fold(f32::INFINITY, f32::min);
	let bot_y = mine.iter().map(|m| m.1 + col[m.0].h).fold(0.0f32, f32::max);
	let shift = ((h_target - (bot_y - top_y)) / 2. - top_y + (stable_hash(salt_key, 5) - 0.5) * 24.).clamp(-top_y, h_target - bot_y);
	for (ci, y) in mine {
		let src = col[ci];
		let mut b = make_box(src.t, src.r, name_max);
		let slack = ((col_w - b.w) / 2. - 5.).max(0.);
		b.cx = col_x + (stable_hash(&b.t.id, 1) - 0.5) * 2. * slack.min(col_w * 0.22);
		b.top = PAD_TOP + (y + shift).max(0.);
		boxes.push(b);
	}
}

fn layout_columns<'a>(
	grouped: &[&'a GraphTopicRecord],
	loose: &[&'a GraphTopicRecord],
	live: &[&GraphTopicLink],
	levels: usize,
	width: f32,
	wmin: f32,
	radius: &impl Fn(usize) -> f32,
) -> (Vec<DraftBox<'a>>, f32) {
	let mut by_level: Vec<Vec<&'a GraphTopicRecord>> = vec![Vec::new(); levels];
	for &t in grouped {
		let col = (t.column.max(0) as usize).min(levels - 1);
		by_level[col].push(t);
	}
	for lv in &mut by_level {
		lv.sort_by(|a, b| a.name.cmp(&b.name));
	}
	let mut pos: HashMap<String, f32> = HashMap::new();
	record_level_positions(&by_level, &mut pos);
	for _ in 0..4 {
		for l in 1..levels {
			by_level[l].sort_by(|a, b| barycenter(&a.id, live, &pos, true).total_cmp(&barycenter(&b.id, live, &pos, true)).then_with(|| a.name.cmp(&b.name)));
			record_level_positions(&by_level, &mut pos);
		}
		for l in (0..levels.saturating_sub(1)).rev() {
			by_level[l].sort_by(|a, b| barycenter(&a.id, live, &pos, false).total_cmp(&barycenter(&b.id, live, &pos, false)).then_with(|| a.name.cmp(&b.name)));
			record_level_positions(&by_level, &mut pos);
		}
	}

	let est: Vec<Vec<f32>> = by_level.iter().map(|lv| lv.iter().map(|t| make_box(t, radius(t.members.len()), (wmin - 8.).max(84.)).h).collect()).collect();
	let col_h = |hs: &[f32]| hs.iter().sum::<f32>() + GAP_Y * hs.len().saturating_sub(1) as f32;
	let cols_for = |hs: &[f32], max_h: f32| -> usize {
		for k in 1..=hs.len().max(1) {
			let fits = (0..k).all(|j| {
				let sub: Vec<f32> = hs.iter().enumerate().filter(|(i, _)| i % k == j).map(|(_, &h)| h).collect();
				col_h(&sub) <= max_h
			});
			if fits {
				return k;
			}
		}
		hs.len().max(1)
	};
	let loose_cols = if loose.is_empty() { 0.0f32 } else { 1.6 };
	let allowed = (width / wmin).floor().max(1.);
	let tallest = est.iter().map(|hs| col_h(hs)).fold(0.0f32, f32::max);
	let mut h_target = tallest.min(TARGET_H);
	let mut ks: Vec<usize> = est.iter().map(|hs| cols_for(hs, h_target)).collect();
	while ks.iter().sum::<usize>() as f32 + loose_cols > allowed && h_target < tallest {
		h_target += 12.;
		ks = est.iter().map(|hs| cols_for(hs, h_target)).collect();
	}
	let total_cols = (ks.iter().sum::<usize>() as f32 + loose_cols).max(1.);
	let col_w = (width / total_cols).min(230.);
	let max_box_h = est.iter().flatten().copied().fold(0.0f32, f32::max);
	h_target = h_target.max(ROOMY_H).max(max_box_h);
	let name_max = (col_w - 8.).clamp(84., 170.);

	let mut boxes: Vec<DraftBox<'a>> = Vec::with_capacity(grouped.len() + loose.len());
	let mut x0 = 0.0f32;
	for (l, lv) in by_level.iter().enumerate() {
		let k = ks[l].max(1);
		let lb: Vec<DraftBox<'a>> = lv.iter().map(|t| make_box(t, radius(t.members.len()), name_max)).collect();
		for j in 0..k {
			let col: Vec<&DraftBox<'a>> = lb.iter().enumerate().filter(|(i, _)| i % k == j).map(|(_, b)| b).collect();
			place_subcolumn(&col, live, &mut boxes, (x0 + (j as f32 + 0.5) * col_w, col_w), (h_target, name_max), &format!("{l}:{j}"));
		}
		x0 += k as f32 * col_w;
	}
	x0 += 0.6 * col_w;
	for (i, &t) in loose.iter().enumerate() {
		let mut b = make_box(t, radius(t.members.len()), name_max);
		b.cx = x0 + col_w / 2.;
		b.top = PAD_TOP + (h_target * (i as f32 + 0.5)) / loose.len().max(1) as f32 - b.h / 2.;
		boxes.push(b);
	}
	resolve_overlaps(&mut boxes);
	let height = if boxes.is_empty() {
		60.
	} else {
		let top0 = boxes.iter().map(|b| b.top).fold(f32::INFINITY, f32::min);
		for b in &mut boxes {
			b.top += PAD_TOP - top0;
		}
		boxes.iter().map(|b| b.top + b.h).fold(60.0f32, f32::max) + PAD_BOTTOM
	};
	(boxes, height)
}

/// Lays out the entire constellation sky for `width` and available `room_h`.
pub(crate) fn layout_sky(topics: &[GraphTopicRecord], links: &[GraphTopicLink], facts: &[GraphFactRecord], width: f32, room_h: f32) -> Sky {
	let width = width.max(240.);
	let fact_by_id: HashMap<&str, &GraphFactRecord> = facts.iter().map(|f| (f.id.as_ref(), f)).collect();
	let total: usize = topics.iter().map(|t| t.members.len()).sum();
	let s = star_size(total, width);
	let grouped: Vec<&GraphTopicRecord> = topics.iter().filter(|t| !t.ungrouped).collect();
	let loose: Vec<&GraphTopicRecord> = topics.iter().filter(|t| t.ungrouped).collect();
	let c = s * if grouped.is_empty() { 2.2 } else { 1.1 };
	let radius = |n: usize| c * (n.max(1) as f32).sqrt() + s / 2.;

	let ids: HashSet<&str> = grouped.iter().map(|t| t.id.as_ref()).collect();
	let live: Vec<&GraphTopicLink> = links.iter().filter(|l| ids.contains(l.from.as_ref()) && ids.contains(l.to.as_ref()) && l.from != l.to).collect();
	let levels = grouped.iter().map(|t| t.column.max(0) as usize).max().map_or(0, |m| m + 1);
	let max_r = topics.iter().map(|t| radius(t.members.len())).fold(8.0f32, f32::max);
	let wmin = (2. * max_r + 10.).max(if width < 1000. { 78. } else if width < 1200. { 90. } else { 100. });

	let (boxes, height) = if live.is_empty() || levels < 2 {
		layout_grid(&grouped, &loose, width, room_h, max_r, &radius)
	} else {
		layout_columns(&grouped, &loose, &live, levels, width, wmin, &radius)
	};

	let mut clusters = Vec::with_capacity(boxes.len());
	let mut by_topic = HashMap::with_capacity(boxes.len());
	let mut star_to_cluster = HashMap::with_capacity(total);

	for b in boxes {
		let half = b.r.max(b.text_w / 2.);
		let cx = b.cx.round().clamp(half.ceil(), (width - half).floor().max(half.ceil()));
		let cy = (b.top + b.r).round();
		let mut fs: Vec<&GraphFactRecord> = b.t.members.iter().filter_map(|id| fact_by_id.get(id.as_ref()).copied()).collect();
		fs.sort_by(|a, z| fact_order(a).total_cmp(&fact_order(z)).then_with(|| a.name.cmp(&z.name)));
		let turn = stable_hash(&b.t.id, 4) * std::f32::consts::TAU;
		let ci = clusters.len();
		let mut stars = Vec::with_capacity(fs.len());
		for (i, f) in fs.into_iter().enumerate() {
			let rr = c * (i as f32 + 0.5).sqrt();
			let angle = i as f32 * GOLD + turn;
			let sx = (cx + rr * angle.cos() - s / 2.).round() + s / 2.;
			let sy = (cy + rr * angle.sin() - s / 2.).round() + s / 2.;
			star_to_cluster.insert(f.id.to_string(), (ci, stars.len()));
			stars.push(Star { id: f.id.to_string(), topic_id: b.t.id.to_string(), cx: sx, cy: sy, tone: star_tone(f) });
		}
		by_topic.insert(b.t.id.to_string(), ci);
		clusters.push(Cluster {
			topic_id: b.t.id.to_string(),
			name: b.t.name.to_string(),
			column: b.t.column,
			status: b.t.status,
			rate: b.t.rate,
			cx,
			cy,
			r: b.r,
			stars,
			name_top: (b.top + 2. * b.r + NAME_GAP).round(),
			text_w: b.text_w,
			text: b.text,
			muted: b.t.ungrouped,
		});
	}

	Sky { width, height: height.ceil(), s, clusters, by_topic, star_to_cluster }
}

/// Binary-searches the largest scale <= 1 at which the sky fits `(box_w, box_h)`.
pub(crate) fn fit_picture(topics: &[GraphTopicRecord], links: &[GraphTopicLink], facts: &[GraphFactRecord], box_w: f32, box_h: f32) -> (Sky, f32) {
	let box_w = box_w.max(240.);
	let box_h = box_h.max(160.);
	let mut sky = layout_sky(topics, links, facts, box_w, box_h);
	let mut scale = (box_h / sky.height.max(1.)).min(1.);
	if scale >= 1. {
		return (sky, 1.);
	}
	let mut lo = scale;
	let mut hi = 1.0f32;
	for _ in 0..FIT_STEPS {
		let mid = (lo + hi) / 2.;
		let wide = layout_sky(topics, links, facts, (box_w / mid).floor(), box_h);
		let fit = mid.min(box_h / wide.height.max(1.)).min(box_w / wide.width.max(1.));
		if fit >= scale {
			sky = wide.clone();
			scale = fit;
		}
		if wide.height * mid <= box_h {
			lo = mid;
		} else {
			hi = mid;
		}
	}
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
