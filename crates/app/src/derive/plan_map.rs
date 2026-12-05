//! The plan diagram's geometry: boxes sized to their wrapped
//! titles, placed top to bottom by dagre (`dugong`, the port the Mermaid renderer uses), and links
//! drawn as dagre's routes through a basis curve, each ending on a straight run into an arrowhead
//! that stops short of the box it points at. Steps and links are by their place in the plan.

use dugong::graphlib::{Graph, GraphOptions};
use dugong::{EdgeLabel, GraphLabel, NodeLabel, RankDir};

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

/// The arrowhead's height, its scale from its 104 unit drawing, and how far its tip runs past the
/// line's end (the line stops at the head's notch).
const HEAD_H: f32 = 16. / 1.5;
pub(crate) const HEAD_SCALE: f32 = HEAD_H / 104.;
const HEAD_TIP_OVERHANG: f32 = (50.2 - 27.2) * HEAD_SCALE;
/// How far the tip stays off the box it points at.
const DOCK_GAP: f32 = 4. / 1.5;
/// The straight run into the head.
const STRAIGHT_RUN: f32 = 12.;
/// The steepest a link may come into a box, off the face's perpendicular, before the head's barbs
/// cross its tip.
const ENTRY_LIMIT: f32 = 40. * std::f32::consts::PI / 180.;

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

/// The whole diagram: a box per step (none for a step dagre could not place), the links, and the
/// ink's extent from `origin`, which moves left or up only when a link bows past zero.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PlanLayout {
	pub(crate) boxes: Vec<Option<StepBox>>,
	pub(crate) links: Vec<LinkLine>,
	pub(crate) origin: P,
	pub(crate) width: f32,
	pub(crate) height: f32,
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
	let mut g: Graph<NodeLabel, EdgeLabel, GraphLabel> = Graph::new(GraphOptions { multigraph: true, compound: false, ..Default::default() });
	g.set_graph(GraphLabel { rankdir: RankDir::LR, nodesep: f64::from(NODE_SEP), ranksep: f64::from(RANK_SEP), marginx: 0., marginy: 0., ..Default::default() });
	g.set_default_edge_label(EdgeLabel::default);
	let lines: Vec<Vec<String>> = titles.iter().map(|t| wrap_title(t)).collect();
	let sizes: Vec<(f32, f32)> = lines.iter().map(|l| node_size(l, metrics, &measure)).collect();
	for (at, &(w, h)) in sizes.iter().enumerate() {
		g.set_node(at.to_string(), NodeLabel { width: f64::from(w), height: f64::from(h), ..Default::default() });
	}
	let mut routed: Vec<(usize, usize)> = Vec::new();
	for &(from, to) in links {
		if from < titles.len() && to < titles.len() && !routed.contains(&(from, to)) {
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
		.zip(sizes)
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
		let route: Vec<P> = edge.points.iter().map(|p| (p.x as f32, p.y as f32)).collect();
		let Some((path, end, toward)) = link_path(&route, boxes[to].as_ref()) else { continue };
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
	Ok(PlanLayout { boxes, links: links_out, origin, width, height })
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
/// tip `DOCK_GAP` off `target`'s face and coming in no steeper than `ENTRY_LIMIT`. Returns the path,
/// its end and the way it points there.
fn link_path(route: &[P], target: Option<&StepBox>) -> Option<(Vec<Seg>, P, P)> {
	let (&last, prev) = (route.last()?, route.get(route.len().checked_sub(2)?)?);
	let len = (last.0 - prev.0).hypot(last.1 - prev.1).max(1e-6);
	let (mut ux, mut uy) = ((last.0 - prev.0) / len, (last.1 - prev.1) / len);
	let tip = match target {
		Some(b) => {
			let n = face_normal(last, b);
			let tip = (last.0 + n.0 * DOCK_GAP, last.1 + n.1 * DOCK_GAP);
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
		None => (last.0 - ux * DOCK_GAP, last.1 - uy * DOCK_GAP),
	};
	let mouth = (tip.0 - ux * HEAD_TIP_OVERHANG, tip.1 - uy * HEAD_TIP_OVERHANG);
	let run = (mouth.0 - ux * STRAIGHT_RUN, mouth.1 - uy * STRAIGHT_RUN);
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
}
