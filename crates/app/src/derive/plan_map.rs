//! The plan diagram's geometry: boxes sized to their wrapped
//! titles, placed left to right by dagre (`dugong`, the port the Mermaid renderer uses), and links
//! drawn as dagre's routes through a basis curve, each ending on a straight run into an arrowhead
//! that stops short of the box it points at. Steps and links are by their place in the plan.

use dugong::graphlib::{Graph, GraphOptions};
use dugong::{EdgeLabel, GraphLabel, NodeLabel};
pub(crate) use dugong::RankDir;

use super::P;

/// Box geometry inputs derived from the active font scale, so text zoom grows nodes cleanly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NodeMetrics {
	pub(crate) min_w: f32,
	pub(crate) pad_x: f32,
	pub(crate) pad_y: f32,
	pub(crate) head_h: f32,
	pub(crate) head_gap: f32,
	pub(crate) line_h: f32,
}

impl NodeMetrics {
	/// Metrics for titles set at `font_size` with `line_h` leading.
	pub(crate) fn for_scale(font_size: f32, line_h: f32) -> Self {
		let scale = (font_size / 15.).max(0.75);
		Self {
			min_w: (152. * scale).round(),
			pad_x: (14. * scale).round(),
			pad_y: (10. * scale).round(),
			head_h: (20. * scale).round(),
			head_gap: (4. * scale).round(),
			line_h: line_h.max(font_size * 1.25),
		}
	}
}

/// Space between sibling nodes in a rank (vertical in LR) and between ranks (horizontal in LR).
const NODE_SEP: f32 = 20.;
const RANK_SEP: f32 = 44.;
/// Extra horizontal breathing room so medium-weight glyphs and subpixel kerning never clip.
const WIDTH_SLACK: f32 = 8.;
/// The longest title line, in characters.
const LINE_CHARS: usize = 28;

/// Gap between the cards above and the inline plan map card.
pub(crate) const INLINE_MAP_GAP: f32 = 12.;
/// Inner padding around the compact DAG inside the inline map's inset well.
const INLINE_WELL_PAD: f32 = 12.;
/// Minimum well height to reveal the inline map, and lower height to hide it (24 pt deadband).
const SHOW_MIN_WELL_H: f32 = 108.;
const HIDE_MIN_WELL_H: f32 = 84.;
/// Upper cap on the inline map's well height so longer top-to-bottom plans stay readable and balanced beside the chat.
const MAX_WELL_H: f32 = 360.;
/// Readability scale thresholds (with hysteresis) below which the inline map yields to the modal.
const SHOW_MIN_SCALE: f32 = 0.55;
const HIDE_MIN_SCALE: f32 = 0.50;

/// The arrowhead's height, its scale from its 104 unit drawing, and how far its tip stays off the
/// target box.
const HEAD_H: f32 = 16. / 1.5;
const HEAD_SCALE: f32 = HEAD_H / 104.;
const DOCK_GAP: f32 = 4. / 1.5;
/// The straight run into the head.
const STRAIGHT_RUN: f32 = 12.;
/// The steepest a link may come into a box, off the face's perpendicular, before the head's barbs
/// cross its tip.
const ENTRY_LIMIT: f32 = 40. * std::f32::consts::PI / 180.;

/// Arrow geometry parameters shared between full modal and compact inline layouts.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ArrowStyle {
	head_scale: f32,
	dock_gap: f32,
	straight_run: f32,
}

const FULL_ARROW: ArrowStyle = ArrowStyle { head_scale: HEAD_SCALE, dock_gap: DOCK_GAP, straight_run: STRAIGHT_RUN };
const COMPACT_ARROW: ArrowStyle = ArrowStyle { head_scale: HEAD_SCALE * 0.8, dock_gap: 2.0, straight_run: 6.0 };

/// Node and spacing geometry for the compact inline plan map in the right column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CompactMetrics {
	pub(crate) node_w: f32,
	pub(crate) node_h: f32,
	pub(crate) node_sep: f32,
	pub(crate) rank_sep: f32,
}

impl CompactMetrics {
	/// Metrics derived from the active UI font size, step count, and orientation so double-digit
	/// nodes never clip and vertical TB diagrams keep clean shaft/arrowhead spacing.
	pub(crate) fn for_scale(font_size: f32, step_count: usize, dir: RankDir) -> Self {
		let scale = (font_size / 15.).clamp(0.85, 1.35);
		let base_w = if step_count >= 10 { 38. } else { 34. };
		let (node_sep, rank_sep) = match dir {
			RankDir::TB | RankDir::BT => (14., 14.),
			RankDir::LR | RankDir::RL => (12., 18.),
		};
		Self {
			node_w: (base_w * scale).round(),
			node_h: (26. * scale).round(),
			node_sep: (node_sep * scale).round(),
			rank_sep: (rank_sep * scale).round(),
		}
	}
}

/// Fitted placement of a compact plan layout inside the right-column inline map well.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InlineMapFit {
	pub(crate) well_h: f32,
	pub(crate) scale: f32,
	pub(crate) offset_x: f32,
	pub(crate) offset_y: f32,
}

/// The arrowhead, the long arrow's head from LaTeX, as `M`, `C` and `L` points in a 50.2 by 104 box,
/// tip at (50.2, 52) and the notch's mouth at x 27.2.
pub(crate) const ARROW_HEAD: &[Seg] = &[
	Seg::Move((48., 55.2)),
	Seg::Cubic((49.4, 54.6), (50.2, 53.4), (50.2, 52.)),
	Seg::Cubic((50.2, 50.6), (49.4, 49.4), (48., 48.8)),
	Seg::Cubic((38.2, 45.6), (29.2, 38.8), (21., 28.4)),
	Seg::Cubic((15.2, 21.4), (11.4, 13.2), (9.6, 3.8)),
	Seg::Cubic((9., 1.2), (7.4, 0.), (4.8, 0.)),
	Seg::Cubic((1.6, 0.), (0., 1.6), (0., 5.)),
	Seg::Line((0.2, 5.6)),
	Seg::Cubic((3.6, 23.), (12.6, 36.8), (27.2, 47.2)),
	Seg::Line((27.2, 56.8)),
	Seg::Cubic((12.6, 67.2), (3.6, 81.), (0.2, 98.4)),
	Seg::Line((0., 99.)),
	Seg::Cubic((0., 102.4), (1.6, 104.), (4.8, 104.)),
	Seg::Cubic((7.4, 104.), (9., 102.8), (9.6, 100.2)),
	Seg::Cubic((11.4, 90.8), (15.2, 82.6), (21., 75.6)),
	Seg::Cubic((29.2, 65.2), (38.2, 58.4), (48., 55.2)),
];

/// The head drawing's point that sits on the line's end: the notch's mouth.
pub(crate) const HEAD_MOUTH: P = (27.2, 52.);

/// One piece of a path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Seg {
	Move(P),
	Line(P),
	Cubic(P, P, P),
}

/// One step's box, top left corner and size, and its title in lines.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StepBox {
	pub(crate) x: f32,
	pub(crate) y: f32,
	pub(crate) w: f32,
	pub(crate) h: f32,
	pub(crate) lines: Vec<String>,
}

/// One link: its path, where it ends and the way it points there.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LinkLine {
	pub(crate) from: usize,
	pub(crate) to: usize,
	pub(crate) path: Vec<Seg>,
	pub(crate) end: P,
	pub(crate) toward: P,
}

/// The whole diagram: a box per step (none for a step dagre could not place), the links, the
/// arrowhead scale matching its docked endpoints, and the ink's extent from `origin`, which moves
/// left or up only when a link bows past zero.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlanLayout {
	pub(crate) boxes: Vec<Option<StepBox>>,
	pub(crate) links: Vec<LinkLine>,
	pub(crate) origin: P,
	pub(crate) width: f32,
	pub(crate) height: f32,
	pub(crate) head_scale: f32,
}

impl Default for PlanLayout {
	fn default() -> Self {
		Self { boxes: Vec::new(), links: Vec::new(), origin: (0., 0.), width: 0., height: 0., head_scale: HEAD_SCALE }
	}
}

/// Greedy word wrap to lines of at most `LINE_CHARS`; a longer word is cut across lines. Nothing
/// is dropped: the box grows to hold every line.
pub(crate) fn wrap_title(title: &str) -> Vec<String> {
	let mut lines: Vec<String> = Vec::new();
	for word in title.split_whitespace() {
		let chars: Vec<char> = word.chars().collect();
		for atom in chars.chunks(LINE_CHARS).map(|c| c.iter().collect::<String>()) {
			match lines.last_mut() {
				Some(last) if last.chars().count() + 1 + atom.chars().count() <= LINE_CHARS => {
					last.push(' ');
					last.push_str(&atom);
				}
				_ => lines.push(atom),
			}
		}
	}
	if lines.is_empty() {
		lines.push(String::new());
	}
	lines
}

/// A box's size for its lines, using `measure` for each wrapped line's real rendered width.
fn node_size(lines: &[String], metrics: NodeMetrics, measure: &impl Fn(&str) -> f32) -> (f32, f32) {
	let widest = lines.iter().map(|line| measure(line)).fold(1., f32::max);
	let w = metrics.min_w.max(widest.ceil() + 2. * metrics.pad_x + WIDTH_SLACK);
	let h = metrics.pad_y * 2. + metrics.head_h + metrics.head_gap + (lines.len().max(1) as f32) * metrics.line_h;
	(w, h)
}

/// Whether the plan branches: a step with two links out or two links in. A plan that is one chain
/// shows no map, since its row already says everything.
pub(crate) fn plan_branches(steps: usize, links: &[(usize, usize)]) -> bool {
	let (mut out, mut into) = (vec![0; steps], vec![0; steps]);
	let mut seen = std::collections::HashSet::new();
	for &(from, to) in links.iter().filter(|(f, t)| *f < steps && *t < steps) {
		if !seen.insert((from, to)) {
			continue;
		}
		out[from] += 1;
		into[to] += 1;
		if out[from] > 1 || into[to] > 1 {
			return true;
		}
	}
	false
}

/// Places `titles` and `links` left to right, matching the lesson's horizontal step strip and the
/// landscape modal viewport. Returns an error if dagre cannot place the graph.
pub(crate) fn plan_layout(
	titles: &[&str],
	links: &[(usize, usize)],
	metrics: NodeMetrics,
	measure: impl Fn(&str) -> f32,
) -> Result<PlanLayout, String> {
	if titles.is_empty() {
		return Ok(PlanLayout::default());
	}
	let lines: Vec<Vec<String>> = titles.iter().map(|t| wrap_title(t)).collect();
	let sizes: Vec<(f32, f32)> = lines.iter().map(|l| node_size(l, metrics, &measure)).collect();
	layout_nodes(&sizes, lines, links, (NODE_SEP, RANK_SEP), FULL_ARROW, RankDir::LR)
}

/// Places numbered compact nodes in `dir` (`RankDir::LR` for <= 10-rank plans matching "The plan"
/// modal, or `RankDir::TB` for longer plans that fit cleanly vertically below the step list).
pub(crate) fn compact_plan_layout(
	step_count: usize,
	links: &[(usize, usize)],
	metrics: CompactMetrics,
	dir: RankDir,
) -> Result<PlanLayout, String> {
	if step_count == 0 {
		return Ok(PlanLayout { head_scale: COMPACT_ARROW.head_scale, ..PlanLayout::default() });
	}
	let sizes = vec![(metrics.node_w, metrics.node_h); step_count];
	let lines = vec![Vec::new(); step_count];
	layout_nodes(&sizes, lines, links, (metrics.node_sep, metrics.rank_sep), COMPACT_ARROW, dir)
}

/// Shared dagre placement and curve routing for both the full modal and compact inline plan maps.
fn layout_nodes(
	sizes: &[(f32, f32)],
	lines: Vec<Vec<String>>,
	links: &[(usize, usize)],
	(node_sep, rank_sep): (f32, f32),
	arrow: ArrowStyle,
	dir: RankDir,
) -> Result<PlanLayout, String> {
	let mut g: Graph<NodeLabel, EdgeLabel, GraphLabel> = Graph::new(GraphOptions { multigraph: true, compound: false, ..Default::default() });
	g.set_graph(GraphLabel { rankdir: dir, nodesep: f64::from(node_sep), ranksep: f64::from(rank_sep), marginx: 0., marginy: 0., ..Default::default() });
	g.set_default_edge_label(EdgeLabel::default);
	for (at, &(w, h)) in sizes.iter().enumerate() {
		g.set_node(at.to_string(), NodeLabel { width: f64::from(w), height: f64::from(h), ..Default::default() });
	}
	let mut routed: Vec<(usize, usize)> = Vec::new();
	for &(from, to) in links {
		if from < sizes.len() && to < sizes.len() && !routed.contains(&(from, to)) {
			g.set_edge(from.to_string(), to.to_string());
			routed.push((from, to));
		}
	}
	if let Err(why) = dugong::layout(&mut g) {
		eprintln!("[plan map] dagre could not place the plan: {why:?}");
		return Err(format!("Could not lay out this plan ({why:?})."));
	}
	let boxes: Vec<Option<StepBox>> = lines
		.into_iter()
		.zip(sizes.iter().copied())
		.enumerate()
		.map(|(at, (l, (w, h)))| {
			let node = g.node(&at.to_string())?;
			let (cx, cy) = (node.x? as f32, node.y? as f32);
			Some(StepBox { x: cx - w / 2., y: cy - h / 2., w, h, lines: l })
		})
		.collect();
	let mut links_out = Vec::new();
	for (from, to) in routed {
		let Some(edge) = g.edge(&from.to_string(), &to.to_string(), None) else { continue };
		let mut route: Vec<P> = edge.points.iter().map(|p| (p.x as f32, p.y as f32)).collect();
		// Dagre ends a link where it crosses the box's outline on the way to its center, which can be
		// at a corner. One that comes from the left ends at the middle of the left side instead.
		if let (RankDir::LR, Some(b), [.., prev, last]) = (dir, &boxes[to], route.as_mut_slice())
			&& prev.0 < b.x
		{
			*last = (b.x, b.y + b.h / 2.);
		}
		let Some((path, end, toward)) = link_path(&route, boxes[to].as_ref(), arrow) else { continue };
		links_out.push(LinkLine { from, to, path, end, toward });
	}
	let mut ink = Extent::default();
	for b in boxes.iter().flatten() {
		ink.take((b.x, b.y));
		ink.take((b.x + b.w, b.y + b.h));
	}
	for link in &links_out {
		for seg in &link.path {
			match *seg {
				Seg::Move(p) | Seg::Line(p) => ink.take(p),
				Seg::Cubic(a, b, c) => [a, b, c].into_iter().for_each(|p| ink.take(p)),
			}
		}
	}
	// Dagre's coordinates start at 0; only ink past zero moves the origin.
	let origin = (ink.min.0.min(0.), ink.min.1.min(0.));
	let graph = g.graph();
	let width = (graph.width as f32 - origin.0).max(ink.max.0 - origin.0).max(1.);
	let height = (graph.height as f32 - origin.1).max(ink.max.1 - origin.1).max(1.);
	Ok(PlanLayout { boxes, links: links_out, origin, width, height, head_scale: arrow.head_scale })
}

/// Decides whether the compact inline plan map fits in `avail_card_h` (with hysteresis via
/// `was_shown`) and returns its hug-content well height, scale, and centered diagram offset.
pub(crate) fn inline_map_fit(
	layout: &PlanLayout,
	card_inner_w: f32,
	avail_card_h: f32,
	card_chrome_h: f32,
	was_shown: bool,
) -> Option<InlineMapFit> {
	if layout.width <= 0. || layout.height <= 0. {
		return None;
	}
	let avail_well_h = (avail_card_h - card_chrome_h).floor();
	let min_well = if was_shown { HIDE_MIN_WELL_H } else { SHOW_MIN_WELL_H };
	let min_scale = if was_shown { HIDE_MIN_SCALE } else { SHOW_MIN_SCALE };
	if avail_well_h < min_well {
		return None;
	}
	let inner_w = (card_inner_w - 2. * INLINE_WELL_PAD).max(1.);
	let scale_w = (inner_w / layout.width).min(1.0);
	let natural_well_h = (layout.height * scale_w).ceil() + 2. * INLINE_WELL_PAD;
	let ideal_well_h = natural_well_h.clamp(SHOW_MIN_WELL_H, MAX_WELL_H);
	let well_h = ideal_well_h.min(avail_well_h).floor().max(0.);
	if well_h < min_well {
		return None;
	}
	let inner_h = (well_h - 2. * INLINE_WELL_PAD).max(1.);
	let scale = (inner_w / layout.width).min(inner_h / layout.height).min(1.0);
	if scale < min_scale {
		return None;
	}
	let offset_x = INLINE_WELL_PAD + ((inner_w - layout.width * scale) * 0.5).max(0.);
	let offset_y = INLINE_WELL_PAD + ((inner_h - layout.height * scale) * 0.5).max(0.);
	Some(InlineMapFit { well_h, scale, offset_x, offset_y })
}

#[derive(Default)]
struct Extent {
	min: P,
	max: P,
	any: bool,
}

impl Extent {
	fn take(&mut self, p: P) {
		if !self.any {
			*self = Extent { min: p, max: p, any: true };
			return;
		}
		self.min = (self.min.0.min(p.0), self.min.1.min(p.1));
		self.max = (self.max.0.max(p.0), self.max.1.max(p.1));
	}
}

/// The face of `b` that `border` sits on, as its outward unit normal.
fn face_normal(border: P, b: &StepBox) -> P {
	let faces = [(border.1 - b.y, (0., -1.)), (b.y + b.h - border.1, (0., 1.)), (border.0 - b.x, (-1., 0.)), (b.x + b.w - border.0, (1., 0.))];
	faces.into_iter().fold((f32::INFINITY, (1., 0.)), |best, (d, n)| if d < best.0 { (d, n) } else { best }).1
}

/// The link along dagre's `route`, ending in a straight run whose end the head's mouth sits on, the
/// tip `arrow.dock_gap` off `target`'s face and coming in no steeper than `ENTRY_LIMIT`. Returns
/// the path, its end and the way it points there.
fn link_path(route: &[P], target: Option<&StepBox>, arrow: ArrowStyle) -> Option<(Vec<Seg>, P, P)> {
	let (&last, prev) = (route.last()?, route.get(route.len().checked_sub(2)?)?);
	let len = (last.0 - prev.0).hypot(last.1 - prev.1).max(1e-6);
	let (mut ux, mut uy) = ((last.0 - prev.0) / len, (last.1 - prev.1) / len);
	let tip = match target {
		Some(b) => {
			let n = face_normal(last, b);
			let tip = (last.0 + n.0 * arrow.dock_gap, last.1 + n.1 * arrow.dock_gap);
			let (vx, vy) = (-ux, -uy);
			let vn = vx * n.0 + vy * n.1;
			if vn < ENTRY_LIMIT.cos() {
				let t = (vx - vn * n.0, vy - vn * n.1);
				let tl = t.0.hypot(t.1);
				let side = if tl > 0. { (t.0 / tl, t.1 / tl) } else { (-n.1, n.0) };
				let (c, s) = (ENTRY_LIMIT.cos(), ENTRY_LIMIT.sin());
				(ux, uy) = (-(c * n.0 + s * side.0), -(c * n.1 + s * side.1));
			}
			tip
		}
		None => (last.0 - ux * arrow.dock_gap, last.1 - uy * arrow.dock_gap),
	};
	let overhang = (50.2 - 27.2) * arrow.head_scale;
	let mouth = (tip.0 - ux * overhang, tip.1 - uy * overhang);
	// Clamp the straight run so short compact edges never push `run` behind `prev`.
	let d_prev_mouth = (mouth.0 - prev.0).hypot(mouth.1 - prev.1);
	let effective_run = arrow.straight_run.min(d_prev_mouth * 0.45);
	let run = (mouth.0 - ux * effective_run, mouth.1 - uy * effective_run);
	let mut points = route[..route.len() - 1].to_vec();
	points.extend([run, mouth]);
	Some((basis(&points), mouth, (ux, uy)))
}

/// A basis curve through `points`: a B-spline that starts and ends on its first and last points.
pub(crate) fn basis(points: &[P]) -> Vec<Seg> {
	let Some(&first) = points.first() else { return Vec::new() };
	let mut segs = vec![Seg::Move(first)];
	let Some(&second) = points.get(1) else { return segs };
	let bezier = |a: P, b: P, p: P| Seg::Cubic(((2. * a.0 + b.0) / 3., (2. * a.1 + b.1) / 3.), ((a.0 + 2. * b.0) / 3., (a.1 + 2. * b.1) / 3.), ((a.0 + 4. * b.0 + p.0) / 6., (a.1 + 4. * b.1 + p.1) / 6.));
	let (mut a, mut b) = (first, second);
	for (at, &p) in points.iter().enumerate().skip(2) {
		if at == 2 {
			segs.push(Seg::Line(((5. * a.0 + b.0) / 6., (5. * a.1 + b.1) / 6.)));
		}
		segs.push(bezier(a, b, p));
		(a, b) = (b, p);
	}
	if points.len() > 2 {
		segs.push(bezier(a, b, b));
	}
	segs.push(Seg::Line(b));
	segs
}

#[cfg(test)]
mod tests {
	use super::*;

	fn sample_metrics() -> NodeMetrics {
		NodeMetrics::for_scale(15., 21.)
	}

	fn est_measure(char_w: f32) -> impl Fn(&str) -> f32 {
		move |s: &str| s.chars().count() as f32 * char_w
	}

	#[test]
	fn titles_wrap_at_28_characters_and_cut_a_longer_word() {
		let m = sample_metrics();
		assert_eq!(wrap_title("Bayes rule"), ["Bayes rule"]);
		assert_eq!(wrap_title("Conditional probability from the counting definition"), ["Conditional probability from", "the counting definition"]);
		let long = "x".repeat(30);
		assert_eq!(wrap_title(&long), ["x".repeat(28), "xx".to_owned()]);
		assert_eq!(wrap_title("   "), [""]);
		assert_eq!(node_size(&["ab".to_owned()], m, &est_measure(8.)).0, m.min_w, "a short title keeps the narrowest box");
	}

	#[test]
	fn scaled_metrics_grow_boxes_proportionally_for_text_zoom() {
		let normal = NodeMetrics::for_scale(15., 21.);
		let zoomed = NodeMetrics::for_scale(19., 27.);
		let lines = wrap_title("Counting: stars and bars, inclusion-exclusion");
		let (w1, h1) = node_size(&lines, normal, &est_measure(9.));
		let (w2, h2) = node_size(&lines, zoomed, &est_measure(11.4));
		assert!(w2 > w1 && h2 > h1, "zoomed text metrics must produce larger node boxes: ({w1},{h1}) vs ({w2},{h2})");
	}

	#[test]
	fn a_branch_is_two_links_out_of_or_into_one_step() {
		assert!(!plan_branches(3, &[(0, 1), (1, 2), (1, 2)]), "a chain, a repeated link included, does not branch");
		assert!(plan_branches(3, &[(0, 1), (0, 2)]));
		assert!(plan_branches(3, &[(0, 2), (1, 2)]));
		assert!(!plan_branches(2, &[(0, 5)]), "a link to no step is left out");
	}

	#[test]
	fn the_basis_curve_starts_and_ends_on_its_end_points_as_d3_draws_it() {
		let segs = basis(&[(0., 0.), (60., 0.), (60., 60.)]);
		assert_eq!(segs.first(), Some(&Seg::Move((0., 0.))));
		assert_eq!(segs.last(), Some(&Seg::Line((60., 60.))));
		assert_eq!(segs[1], Seg::Line((10., 0.)), "the first line runs a sixth of the way along");
		assert_eq!(basis(&[(0., 0.), (5., 5.)]), [Seg::Move((0., 0.)), Seg::Line((5., 5.))]);
	}

	#[test]
	fn a_branching_plan_places_its_steps_in_ranks_and_ends_each_link_short_of_its_box() {
		let m = sample_metrics();
		let layout = plan_layout(&["Counting", "Conditional probability", "Independence", "Bayes rule"], &[(0, 1), (0, 2), (1, 3), (2, 3)], m, est_measure(8.5)).unwrap();
		let boxes: Vec<&StepBox> = layout.boxes.iter().map(|b| b.as_ref().expect("every step is placed")).collect();
		assert!(boxes[0].x + boxes[0].w <= boxes[1].x && boxes[1].x + boxes[1].w <= boxes[3].x, "a step sits left of the steps after it");
		let center_x = |b: &StepBox| b.x + b.w / 2.;
		assert!((center_x(boxes[1]) - center_x(boxes[2])).abs() < 1e-3, "the two middle steps share a rank");
		assert!(boxes[1].y + boxes[1].h <= boxes[2].y || boxes[2].y + boxes[2].h <= boxes[1].y, "the middle steps overlap vertically");
		assert_eq!(layout.links.len(), 4);
		for link in &layout.links {
			let target = boxes[link.to];
			let inside = link.end.0 > target.x && link.end.0 < target.x + target.w && link.end.1 > target.y && link.end.1 < target.y + target.h;
			assert!(!inside, "a link into {} ends at {:?}, inside its box", link.to, link.end);
			let n = face_normal(link.end, target);
			let align = -(link.toward.0 * n.0 + link.toward.1 * n.1);
			assert!(align >= ENTRY_LIMIT.cos() - 1e-2, "a link comes in steeper than 40 degrees off its face: {:?}", link.toward);
		}
		assert!(layout.width >= boxes.iter().map(|b| b.x + b.w).fold(0., f32::max) - layout.origin.0);
		assert_eq!(plan_layout(&[], &[], m, est_measure(8.5)).unwrap(), PlanLayout::default());
	}

	#[test]
	fn links_into_one_step_end_at_the_middle_of_its_left_side() {
		let links = [(0, 1), (0, 2), (1, 3), (2, 3)];
		let full = plan_layout(&["Counting", "Conditional probability", "Independence", "Bayes rule"], &links, sample_metrics(), est_measure(8.5)).unwrap();
		let compact = compact_plan_layout(4, &links, CompactMetrics::for_scale(15., 4, RankDir::LR), RankDir::LR).unwrap();
		for layout in [full, compact] {
			for link in &layout.links {
				let target = layout.boxes[link.to].as_ref().unwrap();
				assert!(link.end.0 < target.x && (link.end.1 - target.y - target.h / 2.).abs() < 2., "the link {}->{} ends at {:?}, off the middle of the side of {target:?}", link.from, link.to, link.end);
			}
		}
	}

	#[test]
	fn compact_layout_routes_branching_links_monotonically_without_hairpin_kinks() {
		let metrics = CompactMetrics::for_scale(15., 10, RankDir::LR);
		// 10-step branching Calculus-like DAG with two forks/merges (7 ranks).
		let links = [(0, 1), (1, 2), (1, 3), (2, 4), (3, 4), (4, 5), (4, 6), (5, 7), (6, 7), (7, 8), (8, 9)];
		let layout = compact_plan_layout(10, &links, metrics, RankDir::LR).unwrap();
		assert_eq!(layout.boxes.len(), 10);
		assert_eq!(layout.links.len(), links.len());
		for link in &layout.links {
			let mut xs = Vec::new();
			for seg in &link.path {
				match *seg {
					Seg::Move(p) | Seg::Line(p) => xs.push(p.0),
					Seg::Cubic(a, b, c) => xs.extend([a.0, b.0, c.0]),
				}
			}
			assert!(xs.windows(2).all(|pair| pair[1] >= pair[0] - 0.1), "compact LR link {}->{} reversed horizontally (hairpin kink): {xs:.2?}", link.from, link.to);
		}
		// Fits comfortably inline inside a 336 pt inner card width with 300 pt room below.
		let fit = inline_map_fit(&layout, 336., 300., 84., false).expect("10-step branching plan should fit inline");
		assert!(fit.scale >= SHOW_MIN_SCALE, "10-step scale {:.2} dropped below readability floor", fit.scale);
		assert!(fit.well_h >= SHOW_MIN_WELL_H && fit.well_h <= MAX_WELL_H);
	}

	#[test]
	fn compact_nine_rank_ten_step_plan_still_fits_inline() {
		let metrics = CompactMetrics::for_scale(15., 10, RankDir::LR);
		// 10 steps with a single fork -> 9 ranks wide (worst-case 10-step branching plan).
		let links = [(0, 1), (1, 2), (2, 3), (3, 4), (3, 5), (4, 6), (5, 6), (6, 7), (7, 8), (8, 9)];
		let layout = compact_plan_layout(10, &links, metrics, RankDir::LR).unwrap();
		let fit = inline_map_fit(&layout, 336., 280., 84., false).expect("9-rank 10-step plan must fit inline");
		assert!(fit.scale >= SHOW_MIN_SCALE, "9-rank 10-step scale {:.2} fell below {SHOW_MIN_SCALE}", fit.scale);
	}

	#[test]
	fn compact_tb_layout_fits_sixteen_step_ml_plan_and_fourteen_step_chain_without_hairpins() {
		// 16-step branching Machine Learning plan spanning 12 ranks (too wide for LR, fits cleanly in TB).
		let ml_links = [
			(0, 1), (0, 2), (1, 3), (2, 3), (3, 4), (3, 5), (4, 6), (5, 6),
			(6, 7), (7, 8), (7, 9), (8, 10), (9, 10), (10, 11), (10, 12),
			(11, 13), (12, 13), (13, 14), (14, 15),
		];
		let lr = compact_plan_layout(16, &ml_links, CompactMetrics::for_scale(15., 16, RankDir::LR), RankDir::LR).unwrap();
		assert!(inline_map_fit(&lr, 336., 380., 84., false).is_none(), "12-rank ML plan must fail LR readability scale");

		let tb = compact_plan_layout(16, &ml_links, CompactMetrics::for_scale(15., 16, RankDir::TB), RankDir::TB).unwrap();
		assert_eq!(tb.boxes.len(), 16);
		assert_eq!(tb.links.len(), ml_links.len());
		let boxes: Vec<&StepBox> = tb.boxes.iter().map(|b| b.as_ref().expect("placed")).collect();
		assert!(boxes[0].y + boxes[0].h < boxes[15].y, "TB rank 0 must sit above final rank");
		for link in &tb.links {
			let mut ys = Vec::new();
			for seg in &link.path {
				match *seg {
					Seg::Move(p) | Seg::Line(p) => ys.push(p.1),
					Seg::Cubic(a, b, c) => ys.extend([a.1, b.1, c.1]),
				}
			}
			assert!(ys.windows(2).all(|pair| pair[1] >= pair[0] - 0.1), "compact TB link {}->{} reversed vertically (hairpin kink): {ys:.2?}", link.from, link.to);
			let target = boxes[link.to];
			let inside = link.end.0 > target.x && link.end.0 < target.x + target.w && link.end.1 > target.y && link.end.1 < target.y + target.h;
			assert!(!inside, "TB link into {} ended inside box", link.to);
			let n = face_normal(link.end, target);
			let align = -(link.toward.0 * n.0 + link.toward.1 * n.1);
			assert!(align >= ENTRY_LIMIT.cos() - 1e-2, "TB link came in steeper than 40 degrees: {:?}", link.toward);
		}
		// Fits below a 7-row compacted Plan card at 1440x900 (avail_card_h ~ 380 -> avail_well_h ~ 296).
		let fit = inline_map_fit(&tb, 336., 380., 84., false).expect("16-step ML plan must fit inline in TB");
		assert!(fit.scale >= SHOW_MIN_SCALE, "TB ML scale {:.2} dropped below {SHOW_MIN_SCALE}", fit.scale);
		assert!(fit.well_h >= SHOW_MIN_WELL_H && fit.well_h <= MAX_WELL_H);

		// 14-step linear chain in TB: monotonic vertical arrows, zero hairpin kinks, fits in MAX_WELL_H.
		let chain_links: Vec<(usize, usize)> = (0..13).map(|i| (i, i + 1)).collect();
		let chain_tb = compact_plan_layout(14, &chain_links, CompactMetrics::for_scale(15., 14, RankDir::TB), RankDir::TB).unwrap();
		for link in &chain_tb.links {
			let mut ys = Vec::new();
			for seg in &link.path {
				match *seg {
					Seg::Move(p) | Seg::Line(p) => ys.push(p.1),
					Seg::Cubic(a, b, c) => ys.extend([a.1, b.1, c.1]),
				}
			}
			assert!(ys.windows(2).all(|pair| pair[1] >= pair[0] - 0.1), "14-step TB chain link {}->{} reversed: {ys:.2?}", link.from, link.to);
		}
		let chain_fit = inline_map_fit(&chain_tb, 336., 460., 84., false).expect("14-step TB chain should fit in 360 pt well");
		assert!(chain_fit.scale >= SHOW_MIN_SCALE);
		assert!(chain_fit.well_h <= MAX_WELL_H);
	}

	#[test]
	fn inline_map_fit_hugs_small_plans_caps_tall_ones_and_keeps_hysteresis_deadband() {
		let diamond = compact_plan_layout(4, &[(0, 1), (0, 2), (1, 3), (2, 3)], CompactMetrics::for_scale(15., 4, RankDir::LR), RankDir::LR).unwrap();
		// A 4-step diamond hugs SHOW_MIN_WELL_H instead of stretching into a giant hollow box.
		let roomy = inline_map_fit(&diamond, 336., 500., 84., false).unwrap();
		assert_eq!(roomy.well_h, SHOW_MIN_WELL_H);
		assert_eq!(roomy.scale, 1.0);

		// Deadband between HIDE_MIN_WELL_H (84) and SHOW_MIN_WELL_H (108): 96 pt stays hidden when
		// closed, and stays visible when already open.
		assert!(inline_map_fit(&diamond, 336., 84. + 96., 84., false).is_none(), "must stay hidden inside deadband when closed");
		assert!(inline_map_fit(&diamond, 336., 84. + 96., 84., true).is_some(), "must stay shown inside deadband when already open");
		assert!(inline_map_fit(&diamond, 336., 84. + 80., 84., true).is_none(), "must hide below HIDE_MIN_WELL_H");

		// A very tall multi-branch diagram caps at MAX_WELL_H even with huge available room.
		let tall_layout = PlanLayout { width: 200., height: 520., ..PlanLayout::default() };
		let capped = inline_map_fit(&tall_layout, 336., 700., 84., false).unwrap();
		assert_eq!(capped.well_h, MAX_WELL_H);

		// An extreme 18-rank plan drops below SHOW_MIN_SCALE even in TB and falls back to the modal.
		let mut extreme_links: Vec<(usize, usize)> = (0..17).map(|i| (i, i + 1)).collect();
		extreme_links.push((2, 18));
		extreme_links.push((18, 4));
		let extreme_lr = compact_plan_layout(19, &extreme_links, CompactMetrics::for_scale(15., 19, RankDir::LR), RankDir::LR).unwrap();
		let extreme_tb = compact_plan_layout(19, &extreme_links, CompactMetrics::for_scale(15., 19, RankDir::TB), RankDir::TB).unwrap();
		assert!(inline_map_fit(&extreme_lr, 336., 500., 84., false).is_none(), "18-rank LR plan should fall back");
		assert!(inline_map_fit(&extreme_tb, 336., 500., 84., false).is_none(), "18-rank TB plan should fall back to header button");
	}
}
