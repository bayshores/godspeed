//! Pure helpers for direct topic cluster dragging, live collision nudging, and applying saved
//! normalized custom positions onto a laid-out `Sky`.

use std::collections::HashMap;

use super::graph_layout::{Cluster, NAME_GAP, NAME_LINE, PAD_BOTTOM, PAD_SIDE, PAD_TOP, Sky, separate_pair};

const NUDGE_PASSES: usize = 14;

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

/// Computes live cluster positions while `dragged_id` is pinned at `(target_cx, target_cy)`,
/// softly sliding neighboring clusters aside so discs and labels never collide.
pub(crate) fn nudge_around_drag(base: &Sky, dragged_id: &str, target_cx: f32, target_cy: f32) -> HashMap<String, (f32, f32)> {
	let Some(&drag_idx) = base.by_topic.get(dragged_id) else {
		return HashMap::new();
	};
	let n = base.clusters.len();
	let orig: Vec<(f32, f32)> = base.clusters.iter().map(|k| (k.cx, k.cy)).collect();
	let mut pos = orig.clone();
	pos[drag_idx] = clamp_cluster_center(&base.clusters[drag_idx], target_cx, target_cy, base.width, base.height);

	let half_w: Vec<f32> = base.clusters.iter().map(|k| k.r.max(k.text_w / 2.)).collect();
	let bot_ext: Vec<f32> = base.clusters.iter().map(|k| k.r + if k.muted { 0. } else { NAME_GAP + k.text.len() as f32 * NAME_LINE }).collect();
	let aspect = (base.width / base.height.max(1.)).clamp(0.55, 2.8);

	for _ in 0..NUDGE_PASSES {
		for i in 0..n {
			if i == drag_idx {
				continue;
			}
			pos[i].0 += (orig[i].0 - pos[i].0) * 0.22;
			pos[i].1 += (orig[i].1 - pos[i].1) * 0.22;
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
				let ea = (base.clusters[i].r, half_w[i], bot_ext[i]);
				let eb = (base.clusters[j].r, half_w[j], bot_ext[j]);
				separate_pair(&mut pa, &mut pb, (ea, eb), weights, aspect, i * 29 + j * 13);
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
	use crate::derive::graph_layout::fit_picture;
	use crate::records::graph::{GraphAnswer, GraphFactRecord, GraphTopicLink, GraphTopicRecord};
	use crate::records::space_study::Outcome;

	#[test]
	fn nudge_around_drag_pins_dragged_cluster_and_clears_neighbors() {
		let mut topics = Vec::new();
		let mut links = Vec::new();
		let mut facts = Vec::new();
		for i in 0..12 {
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
				answered: 1,
				rate: Some(1.0),
				latest: Some(Outcome::Right),
				moon_phase: 1,
			});
			topics.push(GraphTopicRecord {
				id: tid.into(),
				name: format!("Topic {i}").into(),
				members: vec![fid.into()],
				ungrouped: false,
				column: i % 3,
				status: TopicStatus::Shaky,
				rate: Some(0.7),
				right: 2,
				hinted: 0,
				answered: 3,
				sure_misses: 0,
			});
			if i > 0 {
				links.push(GraphTopicLink { from: format!("t_{:02}", i - 1).into(), to: format!("t_{i:02}").into(), weight: 2 });
			}
		}
		let (sky, _) = fit_picture(&topics, &links, &facts, 1200., 700.);
		let target = &sky.clusters[1];
		let dragged = &sky.clusters[0];
		let overrides = nudge_around_drag(&sky, &dragged.topic_id, target.cx, target.cy);
		let moved = apply_cluster_positions(&sky, &overrides);
		let after_drag = moved.cluster(&dragged.topic_id).unwrap();
		let after_neighbor = moved.cluster(&target.topic_id).unwrap();
		assert!((after_drag.cx - target.cx).abs() < 1.0);
		assert!((after_drag.cy - target.cy).abs() < 1.0);
		let dist = (after_drag.cx - after_neighbor.cx).hypot(after_drag.cy - after_neighbor.cy);
		assert!(dist >= after_drag.r + after_neighbor.r, "neighbor should slide aside: dist={dist}");
	}
}
