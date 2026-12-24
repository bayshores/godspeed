//! Curved topic link routing, near-view layered topic figures, in-view counting, and pointer
//! hit-testing for the Knowledge Graph constellation canvas.

use std::collections::{HashMap, HashSet, VecDeque};

use super::graph::{InView, Proj, Rect, fact_is_lit};
use super::graph_layout::{Cluster, Sky, Star, name_box, stable_hash};
use crate::records::graph::{GraphChainRecord, GraphFactRecord, GraphTopicLink};

/// A routed edge as sampled `(x, y)` points, arrival unit direction `(ux, uy)`, and curve sign.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EdgeSeg {
	pub(crate) from: String,
	pub(crate) to: String,
	pub(crate) pts: Vec<(f32, f32)>,
	pub(crate) ux: f32,
	pub(crate) uy: f32,
	pub(crate) bow_sign: f32,
}

/// Shared geometry for a quadratic arc trimmed to two clusters' discs and names.
#[derive(Clone, Copy)]
struct ArcGeom<'a> {
	a: &'a Cluster,
	z: &'a Cluster,
	trim: (f32, f32),
	nx: f32,
	ny: f32,
	bow: f32,
	dist: f32,
}

impl<'a> ArcGeom<'a> {
	fn between(a: &'a Cluster, z: &'a Cluster) -> Option<Self> {
		let dx = z.cx - a.cx;
		let dy = z.cy - a.cy;
		let dist = dx.hypot(dy);
		let ga = a.r + 5.;
		let gz = z.r + 7.;
		if dist <= ga + gz + 2. {
			return None;
		}
		Some(Self { a, z, trim: (ga, gz), nx: -dy / dist, ny: dx / dist, bow: (dist * 0.12).min(36.), dist })
	}

	fn sample(self, bow_sign: f32) -> Vec<(f32, f32)> {
		let (a, z) = (self.a, self.z);
		let mx = (a.cx + z.cx) / 2. + self.nx * self.bow * bow_sign;
		let my = (a.cy + z.cy) / 2. + self.ny * self.bow * bow_sign;
		let steps = ((self.dist / 8.).ceil() as usize).clamp(8, 32);
		let mut pts = Vec::with_capacity(steps + 1);
		for i in 0..=steps {
			let t = i as f32 / steps as f32;
			let u = 1. - t;
			let x = u * u * a.cx + 2. * u * t * mx + t * t * z.cx;
			let y = u * u * a.cy + 2. * u * t * my + t * t * z.cy;
			if (x - a.cx).hypot(y - a.cy) < self.trim.0 || (x - z.cx).hypot(y - z.cy) < self.trim.1 {
				continue;
			}
			pts.push((x, y));
		}
		// The line starts past its first topic's name and stops before its last one's, with no stub
		// between a topic's squares and its name. Two points always stay, so topics set close
		// together keep their link.
		let len = pts.len();
		if len > 2 {
			let from = pts.iter().rposition(|p| on_name(a, *p)).map_or(0, |at| at + 1).min(len - 2);
			let to = pts.iter().position(|p| on_name(z, *p)).unwrap_or(len).clamp(from + 2, len);
			pts.truncate(to);
			pts.drain(..from);
		}
		pts
	}
}

/// Whether a line through `(x, y)` would touch the name under `k`.
fn on_name(k: &Cluster, (x, y): (f32, f32)) -> bool {
	let nb = name_box(k);
	x >= nb.x0 - 4. && x <= nb.x1 + 4. && y >= nb.y0 - 2. && y <= nb.y1 + 2.
}

/// Samples a single smooth quadratic arc between `from` and `to` using a fixed `bow_sign`,
/// avoiding obstacle-scanning and discrete curve-direction flips during live dragging.
pub(crate) fn route_topic_link_with_bow(sky: &Sky, from: &str, to: &str, bow_sign: f32) -> Option<EdgeSeg> {
	let geom = ArcGeom::between(sky.cluster(from)?, sky.cluster(to)?)?;
	build_edge_seg(from, to, geom.sample(bow_sign), bow_sign)
}

/// Updates resting edges after clusters move, keeping the same link set and curve signs while
/// resampling only edges whose endpoints actually shifted.
pub(crate) fn update_rest_edges(base: &Sky, moved: &Sky, base_edges: &[EdgeSeg]) -> Vec<EdgeSeg> {
	let mut out = Vec::with_capacity(base_edges.len());
	for seg in base_edges {
		let moved_end = |id: &str| match (base.cluster(id), moved.cluster(id)) {
			(Some(a), Some(b)) => (a.cx - b.cx).abs() > 0.05 || (a.cy - b.cy).abs() > 0.05,
			_ => true,
		};
		if !moved_end(&seg.from) && !moved_end(&seg.to) {
			out.push(seg.clone());
		} else if let Some(next) = route_topic_link_with_bow(moved, &seg.from, &seg.to, seg.bow_sign) {
			out.push(next);
		}
	}
	out
}

/// Routes a smooth curved edge between two clusters, trimmed to their discs and names.
pub(crate) fn route_topic_link(sky: &Sky, from: &str, to: &str) -> Option<EdgeSeg> {
	let a = sky.cluster(from)?;
	let z = sky.cluster(to)?;
	let geom = ArcGeom::between(a, z)?;
	let mut best_pts = Vec::new();
	let mut best_cost = f32::INFINITY;
	let mut best_sign = 0.0f32;
	for sign in [0.0f32, 1., -1., 1.8, -1.8] {
		let pts = geom.sample(sign);
		let cost = score_arc(sky, (a, z), &pts, sign.abs() * 2.);
		if pts.len() >= 2 && cost < best_cost {
			best_cost = cost;
			best_pts = pts;
			best_sign = sign;
		}
	}
	build_edge_seg(from, to, best_pts, best_sign)
}

fn build_edge_seg(from: &str, to: &str, pts: Vec<(f32, f32)>, bow_sign: f32) -> Option<EdgeSeg> {
	if pts.len() < 2 {
		return None;
	}
	let last = pts[pts.len() - 1];
	let prev = pts[pts.len().saturating_sub(2)];
	let ex = last.0 - prev.0;
	let ey = last.1 - prev.1;
	let len = ex.hypot(ey).max(1e-4);
	Some(EdgeSeg { from: from.to_owned(), to: to.to_owned(), pts, ux: ex / len, uy: ey / len, bow_sign })
}

fn score_arc(sky: &Sky, ends: (&Cluster, &Cluster), pts: &[(f32, f32)], base_cost: f32) -> f32 {
	let (a, z) = ends;
	let mut cost = base_cost;
	for &(x, y) in pts {
		for other in &sky.clusters {
			let is_end = other.topic_id == a.topic_id || other.topic_id == z.topic_id;
			if !is_end && (x - other.cx).hypot(y - other.cy) < other.r + 6. {
				cost += 100.;
			}
			if on_name(other, (x, y)) {
				cost += 60.;
			}
		}
	}
	cost
}

fn gap_len(sky: &Sky, l: &GraphTopicLink) -> f32 {
	match (sky.cluster(&l.from), sky.cluster(&l.to)) {
		(Some(a), Some(z)) => (z.cx - a.cx).hypot(z.cy - a.cy) - a.r - z.r,
		_ => f32::INFINITY,
	}
}

fn try_add_rest_line(
	sky: &Sky,
	mut candidates: Vec<&GraphTopicLink>,
	pairs: &mut HashSet<(String, String)>,
	shown: &mut HashSet<String>,
	out: &mut Vec<EdgeSeg>,
) {
	candidates.sort_by(|a, b| b.weight.cmp(&a.weight).then_with(|| gap_len(sky, a).total_cmp(&gap_len(sky, b))));
	for l in candidates {
		let key = if l.from < l.to { (l.from.to_string(), l.to.to_string()) } else { (l.to.to_string(), l.from.to_string()) };
		if gap_len(sky, l) > sky.width / 3. || pairs.contains(&key) {
			continue;
		}
		if let Some(seg) = route_topic_link(sky, &l.from, &l.to) {
			pairs.insert(key);
			shown.insert(l.from.to_string());
			shown.insert(l.to.to_string());
			out.push(seg);
			return;
		}
	}
}

/// Rest lines drawn subtly across the sky: each topic's strongest incoming or nearest link.
pub(crate) fn rest_lines(sky: &Sky, links: &[GraphTopicLink]) -> Vec<EdgeSeg> {
	let live: Vec<&GraphTopicLink> = links
		.iter()
		.filter(|l| l.from != l.to && sky.cluster(&l.from).is_some_and(|k| !k.muted) && sky.cluster(&l.to).is_some_and(|k| !k.muted))
		.collect();
	let mut out = Vec::new();
	let mut pairs: HashSet<(String, String)> = HashSet::new();
	let mut shown: HashSet<String> = HashSet::new();
	let grouped: Vec<String> = sky.clusters.iter().filter(|k| !k.muted).map(|k| k.topic_id.clone()).collect();
	for id in &grouped {
		let incoming = live.iter().copied().filter(|l| l.to.as_ref() == id).collect();
		try_add_rest_line(sky, incoming, &mut pairs, &mut shown, &mut out);
	}
	for id in &grouped {
		if !shown.contains(id) {
			let any_side = live.iter().copied().filter(|l| l.to.as_ref() == id || l.from.as_ref() == id).collect();
			try_add_rest_line(sky, any_side, &mut pairs, &mut shown, &mut out);
		}
	}
	out
}

/// Intra-topic derivation edge (`from` is needed before `to`) for near-view figures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FigureLine {
	pub(crate) from: String,
	pub(crate) to: String,
}

/// All topics' near-view layered figures.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Figures {
	pub(crate) lines: HashMap<String, Vec<FigureLine>>,
	pub(crate) places: HashMap<String, (f32, f32)>,
}

/// Computes layered near-view positions for every grouped topic's facts (basics at bottom).
/// Topics in `sketched` keep their organic sunflower star positions instead of a flat grid.
pub(crate) fn figures_of(sky: &Sky, chains: &[GraphChainRecord], nn: f32, sketched: &HashSet<String>) -> Figures {
	let mut lines_by_topic: HashMap<String, Vec<FigureLine>> = HashMap::new();
	let mut seen: HashSet<(String, String)> = HashSet::new();
	for c in chains {
		for p in &c.premises {
			let (Some(a), Some(z)) = (sky.star(p), sky.star(&c.conclusion)) else { continue };
			if a.id == z.id || a.topic_id != z.topic_id || sky.cluster(&a.topic_id).is_none_or(|k| k.muted) || sketched.contains(&a.topic_id) {
				continue;
			}
			if seen.insert((p.to_string(), c.conclusion.to_string())) {
				lines_by_topic.entry(a.topic_id.clone()).or_default().push(FigureLine { from: p.to_string(), to: c.conclusion.to_string() });
			}
		}
	}
	let mut places = HashMap::new();
	for k in &sky.clusters {
		if k.muted || k.stars.is_empty() || sketched.contains(&k.topic_id) {
			continue;
		}
		let mine = lines_by_topic.get(&k.topic_id).map_or(&[][..], Vec::as_slice);
		place_cluster_figure(k, mine, nn, &mut places);
	}
	Figures { lines: lines_by_topic, places }
}

fn place_cluster_figure(k: &Cluster, mine: &[FigureLine], nn: f32, places: &mut HashMap<String, (f32, f32)>) {
	let step = steps_of(mine);
	let top = step.values().copied().max().unwrap_or(0);
	let mut rows: Vec<Vec<&Star>> = vec![Vec::new(); top + 1];
	let mut loose: Vec<&Star> = Vec::new();
	for st in &k.stars {
		if let Some(&lv) = step.get(&st.id) {
			rows[lv].push(st);
		} else {
			loose.push(st);
		}
	}
	let mut local: Vec<(String, f32, f32)> = Vec::with_capacity(k.stars.len());
	let dy = if top > 0 { (2. * k.r / top as f32).clamp(0.6 * nn, 1.05 * nn) } else { 1.05 * nn };
	let mut linked_count = 0usize;
	for (lv, row) in rows.iter().enumerate() {
		let n = row.len();
		for (i, st) in row.iter().enumerate() {
			let x = (i as f32 - (n as f32 - 1.) / 2.) * 1.15 * nn + (stable_hash(&st.id, 7) - 0.5) * 0.3 * nn;
			let y = (top - lv) as f32 * dy + (stable_hash(&st.id, 8) - 0.5) * 0.2 * dy;
			local.push((st.id.clone(), x, y));
			linked_count += 1;
		}
	}
	let per = ((2. * loose.len() as f32).sqrt().ceil() as usize).max(3);
	let y0 = if linked_count > 0 { top as f32 * dy + 1.3 * nn } else { 0. };
	for (i, st) in loose.iter().enumerate() {
		let r_idx = i / per;
		let count = per.min(loose.len() - r_idx * per);
		let x = ((i - r_idx * per) as f32 - (count as f32 - 1.) / 2. + (r_idx % 2) as f32 * 0.5) * 0.95 * nn;
		let y = y0 + r_idx as f32 * 0.8 * nn;
		local.push((st.id.clone(), x, y));
	}
	let min_x = local.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
	let max_x = local.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
	let min_y = local.iter().map(|p| p.2).fold(f32::INFINITY, f32::min);
	let max_y = local.iter().map(|p| p.2).fold(f32::NEG_INFINITY, f32::max);
	let (mx, my) = ((min_x + max_x) / 2., (min_y + max_y) / 2.);
	let half = (max_x - mx).max(max_y - my).max(1e-4);
	let fit = ((k.r * 1.2) / half).clamp(0.75, 1.0);
	for (id, px, py) in local {
		places.insert(id, (k.cx + (px - mx) * fit, k.cy + (py - my) * fit));
	}
}

/// Topological layer step for each fact in `lines` (0 = basics, higher = derived).
pub(crate) fn steps_of(lines: &[FigureLine]) -> HashMap<String, usize> {
	let mut left: HashMap<&str, usize> = HashMap::new();
	let mut outs: HashMap<&str, Vec<&str>> = HashMap::new();
	for l in lines {
		left.entry(l.from.as_str()).or_insert(0);
		*left.entry(l.to.as_str()).or_insert(0) += 1;
		outs.entry(l.from.as_str()).or_default().push(l.to.as_str());
	}
	let mut step: HashMap<String, usize> = HashMap::new();
	let mut queued: HashSet<&str> = HashSet::new();
	let mut queue: VecDeque<&str> = VecDeque::new();
	for (&id, &n) in &left {
		if n == 0 {
			queued.insert(id);
			queue.push_back(id);
			step.entry(id.to_owned()).or_insert(0);
		}
	}
	for _ in 0..left.len() {
		if queue.is_empty()
			&& let Some((&pick, _)) = left.iter().filter(|(id, _)| !queued.contains(*id)).min_by(|a, b| a.1.cmp(b.1).then_with(|| a.0.cmp(b.0)))
		{
			queued.insert(pick);
			queue.push_back(pick);
			step.entry(pick.to_owned()).or_insert(0);
		}
		let Some(id) = queue.pop_front() else { break };
		let cur = *step.get(id).unwrap_or(&0);
		let Some(nexts) = outs.get(id) else { continue };
		for &n in nexts {
			if queued.contains(n) {
				continue;
			}
			let entry = step.entry(n.to_owned()).or_insert(0);
			*entry = (*entry).max(cur + 1);
			if let Some(rem) = left.get_mut(n) {
				*rem = rem.saturating_sub(1);
				if *rem == 0 {
					queued.insert(n);
					queue.push_back(n);
				}
			}
		}
	}
	step
}

/// Ancestors (prerequisites) and descendants (follow-ups) of `fact_id` inside its topic figure.
pub(crate) fn fact_path(lines: &[FigureLine], fact_id: &str) -> (HashSet<String>, HashSet<String>) {
	let walk = |back: bool| -> HashSet<String> {
		let mut out = HashSet::new();
		let mut q = VecDeque::from([fact_id.to_owned()]);
		while let Some(at) = q.pop_front() {
			for l in lines {
				let (a, z) = if back { (&l.to, &l.from) } else { (&l.from, &l.to) };
				if a == &at && z != fact_id && out.insert(z.clone()) {
					q.push_back(z.clone());
				}
			}
		}
		out
	};
	(walk(true), walk(false))
}

/// Counts topics, facts, and lit facts currently inside `view`. Facts in no topic yet count only
/// when no topic has a fact in view.
pub(crate) fn count_in_view(sky: &Sky, view: Rect, fact_by_id: &HashMap<&str, &GraphFactRecord>, places: Option<&HashMap<String, (f32, f32)>>) -> InView {
	let inside = |st: &Star| {
		let (x, y) = places.and_then(|p| p.get(&st.id).copied()).unwrap_or((st.cx, st.cy));
		x >= view.x0 && x <= view.x1 && y >= view.y0 && y <= view.y1
	};
	let mut seen: Vec<(&Cluster, usize)> = Vec::new();
	for k in sky.clusters.iter().filter(|k| !k.muted) {
		let n = k.stars.iter().filter(|st| inside(st)).count();
		if n > 0 {
			seen.push((k, n));
		}
	}
	if seen.is_empty() {
		let loose: Vec<&GraphFactRecord> = sky
			.clusters
			.iter()
			.filter(|k| k.muted)
			.flat_map(|k| k.stars.iter())
			.filter(|st| inside(st))
			.filter_map(|st| fact_by_id.get(st.id.as_str()).copied())
			.collect();
		return InView { topics: 0, facts: loose.len(), lit: loose.iter().filter(|f| fact_is_lit(f)).count(), name: None };
	}
	let half: Vec<&Cluster> = seen.iter().filter(|(k, n)| 2 * n >= k.stars.len()).map(|(k, _)| *k).collect();
	let counted: Vec<&Cluster> = if !half.is_empty() {
		half
	} else {
		seen.into_iter().max_by_key(|(_, n)| *n).map(|(k, _)| vec![k]).unwrap_or_default()
	};
	let facts: usize = counted.iter().flat_map(|k| k.stars.iter()).filter(|st| fact_by_id.contains_key(st.id.as_str())).count();
	let lit: usize = counted
		.iter()
		.flat_map(|k| k.stars.iter())
		.filter(|st| fact_by_id.get(st.id.as_str()).is_some_and(|f| fact_is_lit(f)))
		.count();
	let name = (counted.len() == 1).then(|| counted[0].name.clone());
	InView { topics: counted.len(), facts, lit, name }
}

/// Result of hit-testing a canvas screen point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CanvasHit {
	Fact(String),
	Topic(String),
}

/// Hit-tests a screen point `(sx, sy)` against stars first (when near or ungrouped), then every
/// topic's squares, then the names where `name_drawn` tells they are drawn: a name can lie over the
/// squares of another topic, and a press there means the squares.
pub(crate) fn hit_test(
	sky: &Sky,
	proj: Proj,
	near: bool,
	places: &HashMap<String, (f32, f32)>,
	name_drawn: impl Fn(&str) -> Option<Rect>,
	sx: f32,
	sy: f32,
) -> Option<CanvasHit> {
	let star_r = if near { 11.0f32 } else { (sky.s * proj.k * 0.5).clamp(4.5, 9.0) };
	let mut best_star: Option<(f32, &str)> = None;
	for k in &sky.clusters {
		for st in &k.stars {
			let (lx, ly) = if near { places.get(&st.id).copied().unwrap_or((st.cx, st.cy)) } else { (st.cx, st.cy) };
			let (px, py) = proj.screen(lx, ly);
			let d = (sx - px).hypot(sy - py);
			if d <= star_r && best_star.is_none_or(|(bd, _)| d < bd) {
				best_star = Some((d, st.id.as_str()));
			}
		}
	}
	if let Some((_, id)) = best_star
		&& (near || sky.clusters.iter().all(|k| k.muted))
	{
		return Some(CanvasHit::Fact(id.to_owned()));
	}
	let topics = || sky.clusters.iter().filter(|k| !k.muted);
	let in_squares = |k: &&Cluster| {
		let (cx, cy) = proj.screen(k.cx, k.cy);
		(sx - cx).hypot(sy - cy) <= k.r * proj.k + 8.
	};
	let in_name = |k: &&Cluster| name_drawn(&k.topic_id).is_some_and(|at| sx >= at.x0 - 6. && sx <= at.x1 + 6. && sy >= at.y0 - 4. && sy <= at.y1 + 4.);
	if let Some(k) = topics().find(in_squares).or_else(|| topics().find(in_name)) {
		return Some(CanvasHit::Topic(k.topic_id.clone()));
	}
	best_star.map(|(_, id)| CanvasHit::Fact(id.to_owned()))
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::derive::graph::{CamFrame, home_cam, project};
	use crate::derive::graph_layout::{fit_picture, star_pitch};
	use crate::records::graph::{GraphAnswer, GraphTopicRecord};
	use crate::records::space_study::Outcome;
	use gs_core::study::progress::TopicStatus;

	fn mk_fixture() -> (Vec<GraphTopicRecord>, Vec<GraphTopicLink>, Vec<GraphFactRecord>, Vec<GraphChainRecord>) {
		let topics = vec![
			GraphTopicRecord { id: "t_prob".into(), name: "Probability".into(), members: vec!["f1".into(), "f2".into()], ungrouped: false, column: 0, status: TopicStatus::Strong, rate: Some(0.9), right: 9, hinted: 0, partial: 0, answered: 10, sure_misses: 0 },
			GraphTopicRecord { id: "t_bayes".into(), name: "Bayes' Theorem".into(), members: vec!["f3".into(), "f4".into()], ungrouped: false, column: 1, status: TopicStatus::Shaky, rate: Some(0.6), right: 3, hinted: 0, partial: 0, answered: 5, sure_misses: 1 },
		];
		let links = vec![GraphTopicLink { from: "t_prob".into(), to: "t_bayes".into(), weight: 2 }];
		let facts = vec![
			GraphFactRecord { id: "f1".into(), name: "Sample space".into(), statement: "Set of all outcomes.".into(), topic_id: Some("t_prob".into()), born: None, in_lessons: true, answers: vec![GraphAnswer { outcome: Outcome::Right, answered_at: None, level: None }], right: 1, hinted: 0, partial: 0, answered: 1, rate: Some(1.0), latest: Some(Outcome::Right), moon_phase: 1 },
			GraphFactRecord { id: "f2".into(), name: "Event".into(), statement: "Subset of sample space.".into(), topic_id: Some("t_prob".into()), born: None, in_lessons: true, answers: vec![], right: 0, hinted: 0, partial: 0, answered: 0, rate: None, latest: None, moon_phase: 0 },
			GraphFactRecord { id: "f3".into(), name: "Conditional".into(), statement: "P(A|B) = P(A and B) / P(B).".into(), topic_id: Some("t_bayes".into()), born: None, in_lessons: true, answers: vec![], right: 0, hinted: 0, partial: 0, answered: 0, rate: None, latest: None, moon_phase: 0 },
			GraphFactRecord { id: "f4".into(), name: "Bayes".into(), statement: "Inverts conditional probability.".into(), topic_id: Some("t_bayes".into()), born: None, in_lessons: false, answers: vec![], right: 0, hinted: 0, partial: 0, answered: 0, rate: None, latest: None, moon_phase: 0 },
		];
		let chains = vec![GraphChainRecord { premises: vec!["f3".into()], conclusion: "f4".into() }];
		(topics, links, facts, chains)
	}

	#[test]
	fn layout_is_deterministic_routes_edges_and_hits_clusters() {
		let (topics, links, facts, chains) = mk_fixture();
		let (sky1, scale1) = fit_picture(&topics, &links, &facts, 1000., 600.);
		let (sky2, scale2) = fit_picture(&topics, &links, &facts, 1000., 600.);
		assert_eq!(sky1, sky2);
		assert_eq!(scale1, scale2);
		assert_eq!(sky1.clusters.len(), 2);

		let lines = rest_lines(&sky1, &links);
		assert_eq!(lines.len(), 1);
		assert_eq!(lines[0].from, "t_prob");
		assert_eq!(lines[0].to, "t_bayes");

		let figs = figures_of(&sky1, &chains, star_pitch(&sky1), &HashSet::new());
		assert_eq!(figs.lines.get("t_bayes").map(Vec::len), Some(1));
		let (needs, leads) = fact_path(&figs.lines["t_bayes"], "f4");
		assert!(needs.contains("f3"));
		assert!(leads.is_empty());

		let frame = CamFrame::new((1000., 600.), scale1, (sky1.width, sky1.height));
		let proj = project(home_cam(frame), frame);
		let k = sky1.cluster("t_prob").unwrap();
		let (sx, sy) = proj.screen(k.cx, k.cy);
		let hit = |name: Option<Rect>, sx: f32, sy: f32| hit_test(&sky1, proj, false, &figs.places, |id| name.filter(|_| id == "t_prob"), sx, sy);
		assert_eq!(hit(None, sx, sy), Some(CanvasHit::Topic("t_prob".to_owned())));

		// A name answers the pointer where it is drawn, and nowhere while it is not.
		let (nx, ny) = proj.screen(k.cx, k.cy - k.r - 23.);
		let drawn = Rect { x0: nx - 40., x1: nx + 40., y0: ny - 8., y1: ny + 8. };
		assert_eq!(hit(Some(drawn), nx, ny), Some(CanvasHit::Topic("t_prob".to_owned())));
		assert_eq!(hit(None, nx, ny), None);
	}

	#[test]
	fn a_topics_squares_win_over_another_name_drawn_on_them() {
		let (topics, links, facts, _) = mk_fixture();
		let (sky, scale) = fit_picture(&topics, &links, &facts, 1000., 600.);
		let frame = CamFrame::new((1000., 600.), scale, (sky.width, sky.height));
		let proj = project(home_cam(frame), frame);
		for (named, under) in [("t_prob", "t_bayes"), ("t_bayes", "t_prob")] {
			let k = sky.cluster(under).unwrap();
			let (sx, sy) = proj.screen(k.cx, k.cy);
			let drawn = Rect { x0: sx - 40., x1: sx + 40., y0: sy - 8., y1: sy + 8. };
			let hit = hit_test(&sky, proj, false, &HashMap::new(), |id| (id == named).then_some(drawn), sx, sy);
			assert_eq!(hit, Some(CanvasHit::Topic(under.to_owned())), "the name of {named} took a press on the squares of {under}");
		}
	}

	#[test]
	fn facts_in_no_topic_count_only_when_no_topic_is_in_view() {
		let (mut topics, links, facts, _) = mk_fixture();
		topics[0].ungrouped = true;
		let (sky, _) = fit_picture(&topics, &links, &facts, 1000., 600.);
		let by_id: HashMap<&str, &GraphFactRecord> = facts.iter().map(|f| (f.id.as_ref(), f)).collect();
		let around = |id: &str| {
			let k = sky.cluster(id).unwrap();
			Rect { x0: k.cx - k.r, y0: k.cy - k.r, x1: k.cx + k.r, y1: k.cy + k.r }
		};
		let seen = |view: Rect| {
			let iv = count_in_view(&sky, view, &by_id, None);
			(iv.topics, iv.facts, iv.lit, iv.name)
		};
		assert_eq!(seen(around("t_prob")), (0, 2, 1, None), "the loose facts in view are not counted");
		assert_eq!(seen(Rect { x0: 0., y0: 0., x1: sky.width, y1: sky.height }).0, 1, "Ungrouped counts as a topic");
		assert_eq!(seen(Rect { x0: 0., y0: 0., x1: sky.width, y1: sky.height }).1, 2, "loose facts count beside a topic's");
		assert_eq!(seen(Rect { x0: -9., y0: -9., x1: -8., y1: -8. }), (0, 0, 0, None));
	}

	/// The fixture's sky with Bayes' Theorem centered `dy` under Probability.
	fn stacked(dy: f32) -> Sky {
		let (topics, links, facts, _) = mk_fixture();
		let (sky, _) = fit_picture(&topics, &links, &facts, 1000., 600.);
		let top = sky.cluster("t_prob").unwrap();
		let at = HashMap::from([("t_bayes".to_owned(), (top.cx, top.cy + dy))]);
		crate::derive::graph_drag::apply_cluster_positions(&sky, &at)
	}

	#[test]
	fn a_link_starts_and_stops_clear_of_its_own_topics_names() {
		let sky = stacked(220.);
		let (top, low) = (sky.cluster("t_prob").unwrap(), sky.cluster("t_bayes").unwrap());
		for (from, to) in [("t_prob", "t_bayes"), ("t_bayes", "t_prob")] {
			let seg = route_topic_link(&sky, from, to).unwrap();
			assert!(seg.pts.len() > 2, "the link from {from} lost its line");
			for &(x, y) in &seg.pts {
				assert!(y > name_box(top).y1 && y < low.cy - low.r, "the link from {from} touches a name or leaves a stub at ({x}, {y})");
			}
		}
	}

	#[test]
	fn topics_set_close_together_keep_their_link() {
		let far = stacked(220.);
		let (top, low) = (far.cluster("t_prob").unwrap(), far.cluster("t_bayes").unwrap());
		let sky = stacked(name_box(top).y1 - top.cy + low.r + 10.);
		for (from, to) in [("t_prob", "t_bayes"), ("t_bayes", "t_prob")] {
			assert!(route_topic_link(&sky, from, to).is_some_and(|seg| seg.pts.len() >= 2), "the link from {from} is gone");
		}
	}

	#[test]
	fn update_rest_edges_keeps_bow_signs_and_skips_unmoved_links() {
		let (topics, links, facts, _) = mk_fixture();
		let (sky, _) = fit_picture(&topics, &links, &facts, 1000., 600.);
		let mut base_edges = rest_lines(&sky, &links);
		base_edges[0].bow_sign = 1.0;

		let unmoved = update_rest_edges(&sky, &sky, &base_edges);
		assert_eq!(unmoved, base_edges);

		let moved = crate::derive::graph_drag::apply_cluster_positions(
			&sky,
			&HashMap::from([("t_bayes".to_owned(), (sky.cluster("t_bayes").unwrap().cx + 90., sky.cluster("t_bayes").unwrap().cy - 40.))]),
		);
		let updated = update_rest_edges(&sky, &moved, &base_edges);
		assert_eq!(updated.len(), 1);
		assert_eq!(updated[0].bow_sign, 1.0, "bow_sign should stay fixed while dragging");
		assert_ne!(updated[0].pts, base_edges[0].pts, "moved endpoint must resample the curve");
	}
}
