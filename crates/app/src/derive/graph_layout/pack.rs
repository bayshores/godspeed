//! Connected-component decomposition, locally bounded intra-component force simulation,
//! aspect-aware spiral packing, and hard 2D collision resolution for the constellation sky.

use std::collections::{HashMap, HashSet};

use super::{GOLD, Node, PAD_X, PAD_Y, separate_pair, stable_hash};
use crate::records::graph::{GraphTopicLink, GraphTopicRecord};

const COMP_ITERS: usize = 100;
const COLLISION_PASSES: usize = 48;
const COMP_COLLISION_PASSES: usize = 32;
const COMP_GAP: f32 = 18.;
const SPIRAL_STEPS: usize = 2000;
const SPIRAL_WINDOW: f32 = 110.;
/// Two topics push each other up to this many times the distance they want between them.
const REPULSION_REACH: f32 = 2.4;

/// Splits grouped topics into undirected connected components (largest first, deterministic)
/// followed by each ungrouped topic as its own trailing singleton component. When no topic links
/// exist yet, all grouped topics form one component so they spread evenly instead of spiralling.
pub(super) fn split_components<'a>(
	grouped: &[&'a GraphTopicRecord],
	loose: &[&'a GraphTopicRecord],
	live: &[&GraphTopicLink],
) -> Vec<Vec<&'a GraphTopicRecord>> {
	let mut comps: Vec<Vec<&'a GraphTopicRecord>> = if live.is_empty() {
		if grouped.is_empty() { Vec::new() } else { vec![grouped.to_vec()] }
	} else {
		let mut adj: HashMap<&str, Vec<&str>> = HashMap::with_capacity(grouped.len());
		for l in live {
			adj.entry(l.from.as_ref()).or_default().push(l.to.as_ref());
			adj.entry(l.to.as_ref()).or_default().push(l.from.as_ref());
		}
		let by_id: HashMap<&str, &'a GraphTopicRecord> = grouped.iter().map(|&t| (t.id.as_ref(), t)).collect();
		let mut ordered: Vec<&'a GraphTopicRecord> = grouped.to_vec();
		ordered.sort_by(|a, b| a.column.cmp(&b.column).then_with(|| a.id.cmp(&b.id)));
		let mut seen: HashSet<&str> = HashSet::with_capacity(grouped.len());
		let mut out = Vec::new();
		for start in ordered {
			if seen.insert(start.id.as_ref()) {
				out.push(collect_component(start.id.as_ref(), &adj, &by_id, &mut seen));
			}
		}
		out.sort_by(|a, b| {
			let facts_a: usize = a.iter().map(|t| t.members.len()).sum();
			let facts_b: usize = b.iter().map(|t| t.members.len()).sum();
			let min_a = a.iter().map(|t| t.id.as_ref()).min().unwrap_or("");
			let min_b = b.iter().map(|t| t.id.as_ref()).min().unwrap_or("");
			b.len().cmp(&a.len()).then_with(|| facts_b.cmp(&facts_a)).then_with(|| min_a.cmp(min_b))
		});
		out
	};

	let mut loose_sorted = loose.to_vec();
	loose_sorted.sort_by(|a, b| a.id.cmp(&b.id));
	for t in loose_sorted {
		comps.push(vec![t]);
	}
	for comp in &mut comps {
		comp.sort_by(|a, b| a.column.cmp(&b.column).then_with(|| a.id.cmp(&b.id)));
	}
	comps
}

fn collect_component<'a, 'b>(
	start: &'b str,
	adj: &HashMap<&'b str, Vec<&'b str>>,
	by_id: &HashMap<&'a str, &'a GraphTopicRecord>,
	seen: &mut HashSet<&'b str>,
) -> Vec<&'a GraphTopicRecord> {
	let mut stack = vec![start];
	let mut comp = Vec::new();
	while let Some(cur) = stack.pop() {
		if let Some(&rec) = by_id.get(cur) {
			comp.push(rec);
		}
		for &nb in adj.get(cur).into_iter().flatten() {
			if seen.insert(nb) {
				stack.push(nb);
			}
		}
	}
	comp
}

/// Lays out every connected component with locally bounded forces, packs secondary components and
/// singletons tightly around the largest component, and resolves all remaining 2D collisions.
pub(super) fn arrange_components(
	nodes: &mut [Node<'_>],
	comp_ranges: &[(usize, usize)],
	live: &[&GraphTopicLink],
	aspect: f32,
	room_h: f32,
) {
	if nodes.len() <= 1 {
		return;
	}
	let index_by_id: HashMap<&str, usize> = nodes.iter().enumerate().map(|(i, n)| (n.t.id.as_ref(), i)).collect();
	let sole_comp = comp_ranges.len() == 1;
	for &(start, end) in comp_ranges {
		let comp_edges: Vec<(usize, usize, u32)> = live
			.iter()
			.filter_map(|l| {
				let u = *index_by_id.get(l.from.as_ref())?;
				let v = *index_by_id.get(l.to.as_ref())?;
				let range = start..end;
				(range.contains(&u) && range.contains(&v)).then(|| (u - start, v - start, l.weight))
			})
			.collect();
		simulate_component(&mut nodes[start..end], &comp_edges, aspect, room_h, sole_comp);
	}
	pack_components(nodes, comp_ranges, aspect);
	resolve_2d_collisions(nodes, aspect, COLLISION_PASSES);
}

fn simulate_component(slice: &mut [Node<'_>], edges: &[(usize, usize, u32)], aspect: f32, room_h: f32, sole_comp: bool) {
	let m = slice.len();
	if m <= 1 {
		return;
	}
	if m == 2 {
		let gap = slice[0].half_w + slice[1].half_w + PAD_X + 12.;
		let tilt = (stable_hash(&slice[0].t.id, 21) - 0.5) * 0.4;
		let (dx, dy) = (gap * 0.5 * tilt.cos(), gap * 0.5 * tilt.sin());
		slice[0].cx = -dx;
		slice[0].cy = -dy;
		slice[1].cx = dx;
		slice[1].cy = dy;
		return;
	}

	let c_levels = slice[0].c_levels;
	let comp_area: f32 = slice.iter().map(|n| std::f32::consts::PI * (n.pack_r + 12.).powi(2)).sum();
	let natural_h = (comp_area * 2.1 / (std::f32::consts::PI * aspect)).sqrt();
	let sole_small = sole_comp && m <= 10;
	let spread_h = if sole_small { natural_h.max(room_h * 0.52) } else { natural_h.max(130.) };
	let spread_w = spread_h * aspect;
	seed_component(slice, c_levels, spread_w, spread_h);

	let max_temp = spread_w.max(spread_h) * 0.085;
	let rep_slack = if sole_small { 48. } else { 16. };
	let edge_slack = if sole_small { 72. } else { 16. };
	let edge_k = if sole_small { 0.10 } else { 0.20 };
	let grav_base = if sole_small { 0.018 } else { 0.068 };
	let col_pull = if sole_small { 0.085 } else { 0.048 };
	let mut fx = vec![0.0f32; m];
	let mut fy = vec![0.0f32; m];

	for iter in 0..COMP_ITERS {
		fx.fill(0.0);
		fy.fill(0.0);
		let progress = iter as f32 / COMP_ITERS as f32;
		let temp = (max_temp * (1.0 - progress).powf(1.25)).max(1.0);
		accumulate_repulsion(slice, rep_slack, &mut fx, &mut fy);

		// Weighted link attraction pulls connected topics into tight neighborhoods.
		for &(u, v, weight) in edges {
			let dx = slice[v].cx - slice[u].cx;
			let dy = slice[v].cy - slice[u].cy;
			let d = dx.hypot(dy).max(0.5);
			let rest = slice[u].pack_r + slice[v].pack_r + edge_slack;
			if d > rest {
				let w_mul = 1.0 + ((weight.max(1) as f32).ln() * 0.7).min(2.0);
				let att = (d - rest) * edge_k * w_mul;
				let (ux, uy) = (dx / d, dy / d);
				fx[u] += ux * att;
				fy[u] += uy * att;
				fx[v] -= ux * att;
				fy[v] -= uy * att;
			}
		}

		// Aspect-aware elliptical gravity + gentle horizontal prerequisite bias.
		for ((fxi, fyi), n) in fx.iter_mut().zip(fy.iter_mut()).zip(slice.iter()) {
			*fxi += -n.cx / aspect * grav_base;
			*fyi += -n.cy * aspect * grav_base * 1.25;
			if c_levels >= 2 {
				let target_x = (n.col_u - 0.5) * spread_w * 0.76;
				*fxi += (target_x - n.cx) * col_pull;
			}
		}

		for ((&fxi, &fyi), n) in fx.iter().zip(fy.iter()).zip(slice.iter_mut()) {
			let mag = fxi.hypot(fyi);
			if mag > 1e-4 {
				let step = mag.min(temp);
				n.cx += (fxi / mag) * step;
				n.cy += (fyi / mag) * step;
			}
		}
	}

	resolve_2d_collisions(slice, aspect, COMP_COLLISION_PASSES);
	let (min_x, max_x, min_y, max_y) = slice_bounds(slice);
	let (mx, my) = ((min_x + max_x) / 2., (min_y + max_y) / 2.);
	for n in slice.iter_mut() {
		n.cx -= mx;
		n.cy -= my;
	}
}

fn seed_component(slice: &mut [Node<'_>], c_levels: usize, spread_w: f32, spread_h: f32) {
	let m = slice.len() as f32;
	for (i, n) in slice.iter_mut().enumerate() {
		if c_levels >= 2 {
			n.cx = (n.col_u - 0.5) * spread_w * 0.78 + (stable_hash(&n.t.id, 11) - 0.5) * spread_w * 0.16;
			n.cy = (stable_hash(&n.t.id, 12) - 0.5) * spread_h * 0.72;
		} else {
			let frac = ((i as f32 + 0.5) / m).sqrt();
			let angle = i as f32 * GOLD + stable_hash(&n.t.id, 13) * 0.4;
			n.cx = frac * angle.cos() * spread_w * 0.45;
			n.cy = frac * angle.sin() * spread_h * 0.45;
		}
	}
}

/// Pushes apart every two topics that are near each other. A topic asks only the cells around it,
/// in rising order, so the pushes add up exactly as if it had asked every topic.
fn accumulate_repulsion(slice: &[Node<'_>], rep_slack: f32, fx: &mut [f32], fy: &mut [f32]) {
	let cells = Cells::of(slice, rep_slack);
	let mut near = Vec::new();
	for (i, n) in slice.iter().enumerate() {
		cells.later_near(i, n, &mut near);
		for &j in &near {
			repel(slice, (i, j), rep_slack, fx, fy);
		}
	}
}

/// Topics by the square cell they stand in. A cell is wider than the farthest any two topics push
/// each other, so a topic's own cell and the eight around it hold every topic it can push.
struct Cells {
	side: f32,
	left: f32,
	top: f32,
	columns: usize,
	held: Vec<Vec<usize>>,
}

impl Cells {
	fn of(slice: &[Node<'_>], rep_slack: f32) -> Self {
		let widest = slice.iter().map(|n| n.pack_r).fold(0.0f32, f32::max);
		// The hundredth more keeps a rounded distance from landing two cells away.
		let side = (2. * widest + rep_slack) * REPULSION_REACH * 1.01;
		let left = slice.iter().map(|n| n.cx).fold(f32::INFINITY, f32::min);
		let top = slice.iter().map(|n| n.cy).fold(f32::INFINITY, f32::min);
		let mut cells = Cells { side, left, top, columns: 0, held: Vec::new() };
		let places: Vec<(usize, usize)> = slice.iter().map(|n| cells.place(n)).collect();
		cells.columns = places.iter().map(|&(column, _)| column + 1).max().unwrap_or(0);
		let rows = places.iter().map(|&(_, row)| row + 1).max().unwrap_or(0);
		cells.held.resize(cells.columns * rows, Vec::new());
		for (i, (column, row)) in places.into_iter().enumerate() {
			cells.held[row * cells.columns + column].push(i);
		}
		cells
	}

	/// The column and row of the cell a topic stands in.
	fn place(&self, n: &Node<'_>) -> (usize, usize) {
		(((n.cx - self.left) / self.side) as usize, ((n.cy - self.top) / self.side) as usize)
	}

	/// Fills `near` with the topics after `i` in its cell and the cells around it, in rising order.
	fn later_near(&self, i: usize, n: &Node<'_>, near: &mut Vec<usize>) {
		near.clear();
		let (column, row) = self.place(n);
		for cells in self.held.chunks(self.columns).take(row + 2).skip(row.saturating_sub(1)) {
			for cell in cells.iter().take(column + 2).skip(column.saturating_sub(1)) {
				near.extend(cell.iter().copied().filter(|&j| j > i));
			}
		}
		near.sort_unstable();
	}
}

/// Pushes topics `i` and `j` apart, unless they are past each other's reach.
fn repel(slice: &[Node<'_>], (i, j): (usize, usize), rep_slack: f32, fx: &mut [f32], fy: &mut [f32]) {
	let mut dx = slice[j].cx - slice[i].cx;
	let mut dy = slice[j].cy - slice[i].cy;
	if dx.abs() < 1e-3 && dy.abs() < 1e-3 {
		let a = ((i * 31 + j * 17) as f32) * GOLD;
		dx = a.cos();
		dy = a.sin();
	}
	let d = dx.hypot(dy).max(0.5);
	let min_d = slice[i].pack_r + slice[j].pack_r + rep_slack;
	let cutoff = min_d * REPULSION_REACH;
	if d >= cutoff {
		return;
	}
	let t = 1.0 - d / cutoff;
	let mut rep = min_d * 0.58 * t * t;
	if d < min_d {
		rep += (min_d - d) * 1.4;
	}
	let (ux, uy) = (dx / d, dy / d);
	fx[i] -= ux * rep;
	fy[i] -= uy * rep;
	fx[j] += ux * rep;
	fy[j] += uy * rep;
}

fn slice_bounds(slice: &[Node<'_>]) -> (f32, f32, f32, f32) {
	let min_x = slice.iter().map(|n| n.cx - n.half_w).fold(f32::INFINITY, f32::min);
	let max_x = slice.iter().map(|n| n.cx + n.half_w).fold(f32::NEG_INFINITY, f32::max);
	let min_y = slice.iter().map(|n| n.cy - n.r).fold(f32::INFINITY, f32::min);
	let max_y = slice.iter().map(|n| n.cy + n.bot_ext).fold(f32::NEG_INFINITY, f32::max);
	(min_x, max_x, min_y, max_y)
}

/// Packs each secondary component and singleton tightly around the placed silhouette along an
/// aspect-weighted Archimedean spiral, minimizing the resulting viewport-normalized bounding box.
fn pack_components(nodes: &mut [Node<'_>], comp_ranges: &[(usize, usize)], aspect: f32) {
	if comp_ranges.len() <= 1 {
		return;
	}
	let mut placed_end = comp_ranges[0].1;
	let (mut p_min_x, mut p_max_x, mut p_min_y, mut p_max_y) = slice_bounds(&nodes[..placed_end]);

	for (ci, &(start, end)) in comp_ranges.iter().enumerate().skip(1) {
		let (c_min_x, c_max_x, c_min_y, c_max_y) = slice_bounds(&nodes[start..end]);
		let (pmx, pmy) = ((p_min_x + p_max_x) / 2., (p_min_y + p_max_y) / 2.);
		let base_ang = ci as f32 * GOLD;
		let mut best = (0.0f32, 0.0f32);
		let mut best_score = f32::INFINITY;
		let mut found_r: Option<f32> = None;

		for step_k in 1..=SPIRAL_STEPS {
			let rad = 15.0 * (step_k as f32).sqrt();
			if let Some(first_r) = found_r
				&& rad > first_r + SPIRAL_WINDOW
			{
				break;
			}
			let ang = base_ang + step_k as f32 * 0.39;
			let ox = pmx + ang.cos() * rad * aspect;
			let oy = pmy + ang.sin() * rad;
			if !placement_clear(nodes, placed_end, start..end, ox, oy) {
				continue;
			}
			let n_min_x = p_min_x.min(c_min_x + ox);
			let n_max_x = p_max_x.max(c_max_x + ox);
			let n_min_y = p_min_y.min(c_min_y + oy);
			let n_max_y = p_max_y.max(c_max_y + oy);
			let score = ((n_max_x - n_min_x) / aspect).max(n_max_y - n_min_y) + ((ox - pmx) / aspect).hypot(oy - pmy) * 0.08;
			if score < best_score {
				best_score = score;
				best = (ox, oy);
				if found_r.is_none() {
					found_r = Some(rad);
				}
			}
		}

		if found_r.is_none() {
			best = fallback_placement((p_min_x, p_max_x, p_min_y, p_max_y), (c_min_x, c_max_x, c_min_y, c_max_y), aspect);
		}

		for n in &mut nodes[start..end] {
			n.cx += best.0;
			n.cy += best.1;
		}
		p_min_x = p_min_x.min(c_min_x + best.0);
		p_max_x = p_max_x.max(c_max_x + best.0);
		p_min_y = p_min_y.min(c_min_y + best.1);
		p_max_y = p_max_y.max(c_max_y + best.1);
		placed_end = end;
	}
}

/// Guaranteed-clear bounding-box fallback when the spiral search radius cannot clear a huge or
/// narrow placed silhouette, picking the shorter aspect-normalized side (right or bottom).
fn fallback_placement(placed: (f32, f32, f32, f32), cand: (f32, f32, f32, f32), aspect: f32) -> (f32, f32) {
	let (p_min_x, p_max_x, p_min_y, p_max_y) = placed;
	let (c_min_x, c_max_x, c_min_y, c_max_y) = cand;
	let (pmx, pmy) = ((p_min_x + p_max_x) / 2., (p_min_y + p_max_y) / 2.);
	let (cmx, cmy) = ((c_min_x + c_max_x) / 2., (c_min_y + c_max_y) / 2.);

	let right = (p_max_x + COMP_GAP + PAD_X - c_min_x, pmy - cmy);
	let r_w = (p_max_x.max(c_max_x + right.0)) - p_min_x.min(c_min_x + right.0);
	let r_h = (p_max_y.max(c_max_y + right.1)) - p_min_y.min(c_min_y + right.1);
	let r_score = (r_w / aspect).max(r_h);

	let below = (pmx - cmx, p_max_y + COMP_GAP + PAD_Y - c_min_y);
	let b_w = (p_max_x.max(c_max_x + below.0)) - p_min_x.min(c_min_x + below.0);
	let b_h = (p_max_y.max(c_max_y + below.1)) - p_min_y.min(c_min_y + below.1);
	let b_score = (b_w / aspect).max(b_h);

	if r_score <= b_score { right } else { below }
}

fn placement_clear(nodes: &[Node<'_>], placed_end: usize, cand: std::ops::Range<usize>, ox: f32, oy: f32) -> bool {
	for cn in &nodes[cand] {
		let (cx, cy) = (cn.cx + ox, cn.cy + oy);
		for pn in &nodes[..placed_end] {
			if (cx - pn.cx).hypot(cy - pn.cy) < cn.r + pn.r + COMP_GAP {
				return false;
			}
			let x_ov = (cx + cn.half_w).min(pn.cx + pn.half_w) - (cx - cn.half_w).max(pn.cx - pn.half_w) + PAD_X;
			let y_ov = (cy + cn.bot_ext).min(pn.cy + pn.bot_ext) - (cy - cn.r).max(pn.cy - pn.r) + PAD_Y;
			if x_ov > 0. && y_ov > 0. {
				return false;
			}
		}
	}
	true
}

/// Hard 2D circle + label-box collision resolution so no two clusters or labels overlap.
fn resolve_2d_collisions(nodes: &mut [Node<'_>], aspect: f32, passes: usize) {
	let n = nodes.len();
	for _ in 0..passes {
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

#[cfg(test)]
mod tests {
	use super::super::make_node;
	use super::super::tests::make_graph;
	use super::*;

	#[test]
	fn topics_ask_only_the_ones_near_them_and_are_pushed_just_as_far() {
		let (topics, _, _) = make_graph(300);
		let slack = 16.;
		let bits = |forces: &[f32]| forces.iter().map(|f| f.to_bits()).collect::<Vec<_>>();
		for (wide, tall) in [(3600., 2000.), (900., 500.), (12_000., 40.)] {
			let mut nodes: Vec<Node<'_>> = topics.iter().map(|t| make_node(t, 6. + t.members.len() as f32 * 4., 120., 0.5, 1)).collect();
			for n in &mut nodes {
				n.cx = (stable_hash(&n.t.id, 1) - 0.5) * wide;
				n.cy = (stable_hash(&n.t.id, 2) - 0.5) * tall;
			}
			// Two topics on one spot are pushed apart too.
			(nodes[7].cx, nodes[7].cy) = (nodes[250].cx, nodes[250].cy);

			let (mut fx, mut fy) = (vec![0.0f32; nodes.len()], vec![0.0f32; nodes.len()]);
			accumulate_repulsion(&nodes, slack, &mut fx, &mut fy);
			let (mut all_x, mut all_y) = (vec![0.0f32; nodes.len()], vec![0.0f32; nodes.len()]);
			for i in 0..nodes.len() {
				for j in (i + 1)..nodes.len() {
					repel(&nodes, (i, j), slack, &mut all_x, &mut all_y);
				}
			}
			assert!(all_x.iter().any(|f| *f != 0.), "no topic was pushed in {wide}x{tall}");
			assert_eq!(bits(&fx), bits(&all_x), "the sideways pushes differ in {wide}x{tall}");
			assert_eq!(bits(&fy), bits(&all_y), "the up and down pushes differ in {wide}x{tall}");

			if tall == 2000. {
				let cells = Cells::of(&nodes, slack);
				let mut near = Vec::new();
				let mut asked = 0;
				for (i, n) in nodes.iter().enumerate() {
					cells.later_near(i, n, &mut near);
					asked += near.len();
				}
				let every = nodes.len() * (nodes.len() - 1) / 2;
				assert!(asked * 4 < every, "{asked} of {every} pairs were asked");
			}
		}
	}

	#[test]
	fn fallback_placement_clears_placed_bounds_along_shorter_aspect_side() {
		let tall = (-100., 100., -900., 900.);
		let cand = (-40., 40., -30., 30.);
		let (ox, oy) = fallback_placement(tall, cand, 1.8);
		assert!(cand.0 + ox >= tall.1 + COMP_GAP + PAD_X - 1e-3, "tall box should place to the right: ox={ox}, oy={oy}");

		let wide = (-1200., 1200., -100., 100.);
		let (bx, by) = fallback_placement(wide, cand, 0.6);
		assert!(cand.2 + by >= wide.3 + COMP_GAP + PAD_Y - 1e-3, "wide box should place below: bx={bx}, by={by}");
	}
}
