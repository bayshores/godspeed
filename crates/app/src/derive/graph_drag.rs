//! Pure helpers for direct topic cluster dragging, live collision nudging, and applying saved
//! normalized custom positions onto a laid-out `Sky`.

use std::collections::HashMap;

use super::graph_layout::{CLEAR, Cluster, GOLD, NAME_GAP, NAME_LINE, PAD_BOTTOM, PAD_SIDE, PAD_TOP, Sky};

const NUDGE_PASSES: usize = 12;
const PART_PASSES: usize = 48;
const RESTORE_PULL: f32 = 0.20;
const ELLIPSE_RELAX: f32 = 0.65;

/// Visual clearance footprint of one cluster for smooth live nudging.
#[derive(Clone, Copy)]
struct Footprint {
	r: f32,
	rx: f32,
	ry: f32,
	y_off: f32,
}

impl Footprint {
	fn of(k: &Cluster) -> Self {
		let label_h = if k.muted { 0. } else { NAME_GAP + k.text.len() as f32 * NAME_LINE };
		Self {
			r: k.r,
			rx: k.r.max(k.text_w * 0.50) + CLEAR * 0.5,
			ry: k.r + label_h * 0.55 + CLEAR * 0.4,
			y_off: label_h * 0.30,
		}
	}
}

/// Deterministic fallback unit vector when two cluster centers coincide.
fn fallback_dir(orig_a: (f32, f32), orig_b: (f32, f32), seed: usize) -> (f32, f32) {
	let dx = orig_b.0 - orig_a.0;
	let dy = orig_b.1 - orig_a.1;
	let dist = dx.hypot(dy);
	if dist > 1e-3 {
		(dx / dist, dy / dist)
	} else {
		let angle = (seed as f32) * GOLD;
		(angle.cos(), angle.sin())
	}
}

/// Continuously pushes two overlapping clusters apart along their radial/elliptical vector,
/// avoiding the discontinuous horizontal/vertical axis flips of AABB separation.
fn separate_smooth(a: &mut (f32, f32), b: &mut (f32, f32), fa: Footprint, fb: Footprint, weights: (f32, f32), fallback: (f32, f32)) {
	let (wi, wj) = weights;

	// 1. Smooth radial disc-vs-disc clearance.
	let dx = b.0 - a.0;
	let dy = b.1 - a.1;
	let dist = dx.hypot(dy);
	let min_disc = fa.r + fb.r + CLEAR;
	if dist < min_disc {
		let (ux, uy) = if dist > 1e-3 { (dx / dist, dy / dist) } else { fallback };
		let push = min_disc - dist;
		a.0 -= ux * push * wi;
		a.1 -= uy * push * wi;
		b.0 += ux * push * wj;
		b.1 += uy * push * wj;
	}

	// 2. Smooth elliptical (disc + label) clearance.
	let vx = b.0 - a.0;
	let vy = (b.1 + fb.y_off) - (a.1 + fa.y_off);
	let sum_rx = (fa.rx + fb.rx).max(1.);
	let sum_ry = (fa.ry + fb.ry).max(1.);
	let ed = (vx / sum_rx).hypot(vy / sum_ry);
	if ed < 1.0 {
		let (px, py) = if ed > 1e-3 {
			let scale = (1.0 - ed) / ed;
			(vx * scale, vy * scale)
		} else {
			(fallback.0 * sum_rx, fallback.1 * sum_ry)
		};
		a.0 -= px * ELLIPSE_RELAX * wi;
		a.1 -= py * ELLIPSE_RELAX * wi;
		b.0 += px * ELLIPSE_RELAX * wj;
		b.1 += py * ELLIPSE_RELAX * wj;
	}
}

/// Clamps a cluster center `(cx, cy)` inside `sky`'s bounds so its disc and label stay visible.
fn clamp_cluster_center(k: &Cluster, cx: f32, cy: f32, sky_w: f32, sky_h: f32) -> (f32, f32) {
	let half_w = k.r.max(k.text_w / 2.) + PAD_SIDE * 0.5;
	let label_h = if k.muted { 0. } else { NAME_GAP + k.text.len() as f32 * NAME_LINE };
	let min_x = half_w.min(sky_w / 2.);
	let max_x = (sky_w - half_w).max(min_x);
	let min_y = (k.r + PAD_TOP).min(sky_h / 2.);
	let max_y = (sky_h - k.r - label_h - PAD_BOTTOM * 0.5).max(min_y);
	(cx.clamp(min_x, max_x), cy.clamp(min_y, max_y))
}

/// Converts saved normalized `[nx, ny]` positions (`0..=1`) into layout-space `(cx, cy)` coordinates,
/// each a share of its own space's picture: the whole sky, or its space's block in All spaces.
pub(crate) fn resolve_custom_positions(base: &Sky, normalized: &HashMap<String, [f32; 2]>) -> HashMap<String, (f32, f32)> {
	let mut out = HashMap::with_capacity(normalized.len());
	for (id, &[nx, ny]) in normalized {
		let Some((at, k)) = base.by_topic.get(id).and_then(|&at| Some((at, base.clusters.get(at)?))) else { continue };
		let (x, y, w, h) = base.blocks.iter().find(|block| block.clusters.contains(&at)).map_or((0., 0., base.width, base.height), |block| block.page);
		let (cx, cy) = clamp_cluster_center(k, nx * w, ny * h, w, h);
		out.insert(id.clone(), (x + cx, y + cy));
	}
	out
}

/// Where the topics with a saved place in `normalized` stand, and every topic that has to stand
/// aside for one: a later layout knows nothing of the saved places, so it can put a topic on one.
/// Only topics whose circles cross move, so a picture without any stays exactly as it is.
pub(crate) fn resting_positions(base: &Sky, normalized: &HashMap<String, [f32; 2]>) -> HashMap<String, (f32, f32)> {
	let mut places = resolve_custom_positions(base, normalized);
	if base.blocks.is_empty() {
		stand_aside(&base.clusters, (0., 0., base.width, base.height), &mut places);
	}
	for block in &base.blocks {
		stand_aside(base.clusters.get(block.clusters.clone()).unwrap_or(&[]), block.page, &mut places);
	}
	places
}

/// Parts the `clusters` of one `page`, holding the ones in `places` where they stand, and adds the
/// place of each one that moved to `places`.
fn stand_aside(clusters: &[Cluster], page: (f32, f32, f32, f32), places: &mut HashMap<String, (f32, f32)>) {
	let held: Vec<bool> = clusters.iter().map(|k| places.contains_key(&k.topic_id)).collect();
	let start: Vec<(f32, f32)> = clusters.iter().map(|k| places.get(&k.topic_id).copied().unwrap_or((k.cx, k.cy))).collect();
	let mut pos = start.clone();
	for _ in 0..PART_PASSES {
		if !part_crossing(clusters, &held, page, &mut pos) {
			break;
		}
	}
	for ((k, from), to) in clusters.iter().zip(start).zip(pos) {
		if from != to {
			places.insert(k.topic_id.clone(), to);
		}
	}
}

/// Pushes apart every two of `clusters` whose circles cross, and says whether any did. One that is
/// `held` stays and the other gives way; two alike move half each.
fn part_crossing(clusters: &[Cluster], held: &[bool], (x, y, w, h): (f32, f32, f32, f32), pos: &mut [(f32, f32)]) -> bool {
	let mut crossed = false;
	for (i, a) in clusters.iter().enumerate() {
		for (j, b) in clusters.iter().enumerate().skip(i + 1) {
			let (mut pa, mut pb) = (pos[i], pos[j]);
			if (pb.0 - pa.0).hypot(pb.1 - pa.1) >= a.r + b.r {
				continue;
			}
			crossed = true;
			let weights = match (held[i], held[j]) {
				(true, false) => (0., 1.),
				(false, true) => (1., 0.),
				_ => (0.5, 0.5),
			};
			let apart = fallback_dir((a.cx, a.cy), (b.cx, b.cy), i * 29 + j * 13);
			separate_smooth(&mut pa, &mut pb, Footprint::of(a), Footprint::of(b), weights, apart);
			for (at, k, to, share) in [(i, a, pa, weights.0), (j, b, pb, weights.1)] {
				if share > 0. {
					let (cx, cy) = clamp_cluster_center(k, to.0 - x, to.1 - y, w, h);
					pos[at] = (x + cx, y + cy);
				}
			}
		}
	}
	crossed
}

/// Returns a new `Sky` with clusters moved to any layout-space `(cx, cy)` overrides in `overrides`.
pub(crate) fn apply_cluster_positions(base: &Sky, overrides: &HashMap<String, (f32, f32)>) -> Sky {
	if overrides.is_empty() {
		return base.clone();
	}
	let mut next = base.clone();
	for k in &mut next.clusters {
		if let Some(&(nx, ny)) = overrides.get(&k.topic_id) {
			let dx = nx - k.cx;
			let dy = ny - k.cy;
			if dx.abs() > 1e-4 || dy.abs() > 1e-4 {
				k.cx = nx;
				k.cy = ny;
				k.name_top += dy;
				for st in &mut k.stars {
					st.cx += dx;
					st.cy += dy;
				}
			}
		}
	}
	next
}

/// If the dragged cluster sits directly between a displaced neighbor and its resting home,
/// nudges the neighbor gently sideways so it rolls around instead of snowplowing forever.
fn roll_around_dragged(pos: &mut (f32, f32), orig: (f32, f32), dragged: (f32, f32), reach: f32) {
	let to_orig_x = orig.0 - pos.0;
	let to_orig_y = orig.1 - pos.1;
	let away = to_orig_x.hypot(to_orig_y);
	if away <= reach * 0.8 {
		return;
	}
	let to_drag_x = dragged.0 - pos.0;
	let to_drag_y = dragged.1 - pos.1;
	let drag_dist = to_drag_x.hypot(to_drag_y);
	if drag_dist <= 1e-3 || drag_dist >= reach * 1.4 {
		return;
	}
	let (ox, oy) = (to_orig_x / away, to_orig_y / away);
	let (dx, dy) = (to_drag_x / drag_dist, to_drag_y / drag_dist);
	let align = ox * dx + oy * dy;
	let cross = ox * dy - oy * dx;
	if align > 0.85 && cross.abs() < 0.35 {
		let side = if cross >= 0. { -1. } else { 1. };
		pos.0 += -oy * side * 3.0;
		pos.1 += ox * side * 3.0;
	}
}

/// Computes live cluster targets while `dragged_id` is pinned at `(target_cx, target_cy)`,
/// starting from `current` positions so neighboring clusters glide smoothly around the dragged
/// cluster instead of snapping across axes from frame to frame.
pub(crate) fn nudge_around_drag(
	base: &Sky,
	current: &HashMap<String, (f32, f32)>,
	dragged_id: &str,
	target_cx: f32,
	target_cy: f32,
) -> HashMap<String, (f32, f32)> {
	let Some(&drag_idx) = base.by_topic.get(dragged_id) else {
		return HashMap::new();
	};
	let n = base.clusters.len();
	let orig: Vec<(f32, f32)> = base.clusters.iter().map(|k| (k.cx, k.cy)).collect();
	let mut pos: Vec<(f32, f32)> = base.clusters.iter().enumerate().map(|(i, k)| current.get(&k.topic_id).copied().unwrap_or(orig[i])).collect();
	pos[drag_idx] = clamp_cluster_center(&base.clusters[drag_idx], target_cx, target_cy, base.width, base.height);
	let feet: Vec<Footprint> = base.clusters.iter().map(Footprint::of).collect();

	for _ in 0..NUDGE_PASSES {
		let dragged_pos = pos[drag_idx];
		for i in 0..n {
			if i == drag_idx {
				continue;
			}
			pos[i].0 += (orig[i].0 - pos[i].0) * RESTORE_PULL;
			pos[i].1 += (orig[i].1 - pos[i].1) * RESTORE_PULL;
			roll_around_dragged(&mut pos[i], orig[i], dragged_pos, feet[i].rx + feet[drag_idx].rx);
		}
		for i in 0..n {
			for j in (i + 1)..n {
				let weights = if i == drag_idx {
					(0.0, 1.0)
				} else if j == drag_idx {
					(1.0, 0.0)
				} else {
					(0.5, 0.5)
				};
				let mut pa = pos[i];
				let mut pb = pos[j];
				let fb = fallback_dir(orig[i], orig[j], i * 29 + j * 13);
				separate_smooth(&mut pa, &mut pb, feet[i], feet[j], weights, fb);
				pos[i] = pa;
				pos[j] = pb;
			}
		}
		for i in 0..n {
			if i != drag_idx {
				pos[i] = clamp_cluster_center(&base.clusters[i], pos[i].0, pos[i].1, base.width, base.height);
			}
		}
	}

	base.clusters.iter().enumerate().map(|(i, k)| (k.topic_id.clone(), pos[i])).collect()
}

#[cfg(test)]
mod tests {
	use gs_core::study::progress::TopicStatus;

	use super::*;
	use crate::derive::graph_layout::{SkyBlock, fit_picture};
	use crate::records::graph::{GraphAnswer, GraphFactRecord, GraphTopicLink, GraphTopicRecord};
	use crate::records::space_study::Outcome;

	fn sample_sky(count: usize) -> Sky {
		let mut topics = Vec::new();
		let mut links = Vec::new();
		let mut facts = Vec::new();
		for i in 0..count {
			let tid = format!("t_{i:02}");
			let fid = format!("f_{i:02}");
			facts.push(GraphFactRecord {
				id: fid.clone().into(),
				name: format!("Fact {i}").into(),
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
			topics.push(GraphTopicRecord {
				id: tid.into(),
				name: format!("Topic {i} with a realistic name").into(),
				members: vec![fid.into()],
				ungrouped: false,
				column: (i % 3) as i32,
				status: TopicStatus::Shaky,
				rate: Some(0.7),
				right: 2,
				hinted: 0,
				partial: 0,
				answered: 3,
				sure_misses: 0,
			});
			if i > 0 {
				links.push(GraphTopicLink { from: format!("t_{:02}", i - 1).into(), to: format!("t_{i:02}").into(), weight: 2 });
			}
		}
		fit_picture(&topics, &links, &facts, 1200., 700.).0
	}

	#[test]
	fn nudge_around_drag_pins_dragged_cluster_and_clears_neighbors() {
		let sky = sample_sky(12);
		let target = &sky.clusters[1];
		let dragged = &sky.clusters[0];
		let overrides = nudge_around_drag(&sky, &HashMap::new(), &dragged.topic_id, target.cx, target.cy);
		let moved = apply_cluster_positions(&sky, &overrides);
		let after_drag = moved.cluster(&dragged.topic_id).unwrap();
		let after_neighbor = moved.cluster(&target.topic_id).unwrap();
		assert!((after_drag.cx - target.cx).abs() < 1.0);
		assert!((after_drag.cy - target.cy).abs() < 1.0);
		let dist = (after_drag.cx - after_neighbor.cx).hypot(after_drag.cy - after_neighbor.cy);
		assert!(dist >= after_drag.r + after_neighbor.r, "neighbor should slide aside: dist={dist}");
	}

	#[test]
	fn dragging_across_neighbor_center_never_teleports_neighbors() {
		let sky = sample_sky(16);
		let dragged = &sky.clusters[0];
		let neighbor = &sky.clusters[1];
		let start_x = neighbor.cx - 120.;
		let end_x = neighbor.cx + 120.;
		let drag_y = neighbor.cy + 6.;
		let mut prev = nudge_around_drag(&sky, &HashMap::new(), &dragged.topic_id, start_x, drag_y);
		let mut worst_jump = 0.0f32;
		let steps = 120;
		for step in 1..=steps {
			let x = start_x + (end_x - start_x) * (step as f32 / steps as f32);
			let next = nudge_around_drag(&sky, &prev, &dragged.topic_id, x, drag_y);
			for (id, &(nx, ny)) in &next {
				if id == &dragged.topic_id {
					continue;
				}
				let &(px, py) = prev.get(id).unwrap();
				let jump = (nx - px).hypot(ny - py);
				worst_jump = worst_jump.max(jump);
			}
			prev = next;
		}
		assert!(worst_jump < 28., "neighbor jumped {worst_jump:.1}px on a 2px drag step");
	}

	#[test]
	fn saved_edge_positions_round_trip_without_post_drop_snap() {
		let sky = sample_sky(12);
		let dragged = &sky.clusters[0];
		let overrides = nudge_around_drag(&sky, &HashMap::new(), &dragged.topic_id, 0.0, 0.0);
		let &(cx, cy) = overrides.get(&dragged.topic_id).unwrap();
		let saved = HashMap::from([(dragged.topic_id.clone(), [(cx / sky.width).clamp(0., 1.), (cy / sky.height).clamp(0., 1.)])]);
		let resolved = resolve_custom_positions(&sky, &saved);
		let &(rx, ry) = resolved.get(&dragged.topic_id).unwrap();
		assert!((rx - cx).abs() < 0.01 && (ry - cy).abs() < 0.01, "edge position drifted: ({cx}, {cy}) -> ({rx}, {ry})");
	}

	/// The first pair of `sky`'s topics whose circles cross.
	fn crossing(sky: &Sky) -> Option<(&str, &str)> {
		sky.clusters.iter().enumerate().find_map(|(i, a)| {
			let b = sky.clusters[i + 1..].iter().find(|b| (a.cx - b.cx).hypot(a.cy - b.cy) < a.r + b.r)?;
			Some((a.topic_id.as_str(), b.topic_id.as_str()))
		})
	}

	/// The saved place of a topic dropped where `sky` has the topic `on`.
	fn share_of(sky: &Sky, on: &str) -> [f32; 2] {
		let k = sky.cluster(on).unwrap();
		[k.cx / sky.width, k.cy / sky.height]
	}

	#[test]
	fn a_topic_laid_out_on_a_saved_place_stands_aside() {
		let sky = sample_sky(12);
		let saved = HashMap::from([("t_00".to_owned(), share_of(&sky, "t_05"))]);
		assert!(crossing(&apply_cluster_positions(&sky, &resolve_custom_positions(&sky, &saved))).is_some(), "the two topics do not start on each other");

		let resting = resting_positions(&sky, &saved);
		assert_eq!(resting["t_00"], resolve_custom_positions(&sky, &saved)["t_00"], "the saved topic left its place");
		assert!(resting.contains_key("t_05"), "the topic under the saved one did not move");
		assert_eq!(crossing(&apply_cluster_positions(&sky, &resting)), None);
		assert_eq!(resting, resting_positions(&sky, &saved), "the same saved places gave two pictures");
	}

	#[test]
	fn two_saved_topics_on_one_place_both_give_way() {
		let sky = sample_sky(12);
		let share = share_of(&sky, "t_05");
		let saved = HashMap::from([("t_00".to_owned(), share), ("t_05".to_owned(), share)]);
		let (placed, resting) = (resolve_custom_positions(&sky, &saved), resting_positions(&sky, &saved));
		for id in ["t_00", "t_05"] {
			assert_ne!(resting[id], placed[id], "{id} did not give way");
		}
		assert_eq!(crossing(&apply_cluster_positions(&sky, &resting)), None);
	}

	#[test]
	fn saved_places_that_cross_nothing_change_no_other_topic() {
		let sky = sample_sky(12);
		let saved = HashMap::from([("t_00".to_owned(), share_of(&sky, "t_00")), ("t_05".to_owned(), share_of(&sky, "t_05"))]);
		assert_eq!(resting_positions(&sky, &saved), resolve_custom_positions(&sky, &saved));
	}

	#[test]
	fn a_topic_stands_aside_only_for_one_of_its_own_space() {
		let mut sky = sample_sky(12);
		let page = (0., 0., sky.width, sky.height);
		let block = |clusters| SkyBlock { space: None, x: 0., y: 0., w: page.2, h: page.3, page, name_at: (0., 0.), clusters };
		sky.blocks = vec![block(0..6), block(6..12)];
		let [first, near, far] = [0usize, 1, 11].map(|at| sky.clusters[at].topic_id.clone());
		let moved_for = |on: &str| resting_positions(&sky, &HashMap::from([(first.clone(), share_of(&sky, on))])).len();
		assert!(moved_for(&near) > 1, "a topic of the same space did not stand aside");
		assert_eq!(moved_for(&far), 1, "a topic of another space moved");
	}

	#[test]
	fn cleared_neighbor_returns_near_resting_home() {
		let sky = sample_sky(12);
		let dragged = &sky.clusters[0];
		let neighbor = &sky.clusters[1];
		let pushed = nudge_around_drag(&sky, &HashMap::new(), &dragged.topic_id, neighbor.cx, neighbor.cy);
		let moved_away = nudge_around_drag(&sky, &pushed, &dragged.topic_id, dragged.cx, dragged.cy);
		let &(nx, ny) = moved_away.get(&neighbor.topic_id).unwrap();
		let home_err = (nx - neighbor.cx).hypot(ny - neighbor.cy);
		assert!(home_err < 12., "neighbor failed to return near home once cleared: err={home_err:.1}");
	}
}
