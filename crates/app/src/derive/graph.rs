//! Pure helpers for the Graph page: Find matching, topic/fact panel copy, link sharing,
//! 9x9 pixel moon cell geometry, camera projection/zoom/pan/fly-to math, and in-view counts.

use std::collections::{HashMap, HashSet};

use gs_core::spaces::today_note::local_day;
use gs_core::study::Tally;

use crate::derive::home::{month_day, weekday};
use crate::derive::progress::right_words;
use crate::records::graph::{GraphChainRecord, GraphFactRecord, GraphTopicLink, GraphTopicRecord};
use crate::records::space_study::Outcome;

/// A star is never drawn bigger than this on screen; only gaps keep growing.
pub(crate) const STAR_CAP: f32 = 12.;
/// Pitch (in screen points) from which the picture is near and shows topic figures.
pub(crate) const NEAR_PITCH: f32 = 28.;
/// Pitch from which facts draw as pixel moons; topic fly-to lands at least this close.
pub(crate) const MOON_PITCH: f32 = 44.;
/// Deepest landing pitch for an automatic flight into a topic.
const FLY_PITCH: f32 = 72.;
/// Maximum zoom pitch (distance between neighboring stars in screen points).
const TOP_PITCH: f32 = 92.;
/// Zoom step factor for one `+` / `-` press or foot-bar zoom click.
pub(crate) const ZOOM_STEP: f32 = 1.35;
/// A flight to a topic fits its disc to this share of the canvas's shorter side.
const FILL: f32 = 0.6;
/// Room kept above a topic's top star/moon when the topic is taller than the canvas.
const TOP_ROOM: f32 = 18.;
/// Minimum room width/height for showing a slip below the picture rather than panel alone.
pub(crate) const PANEL_ALONE_W: f32 = 760.;
pub(crate) const PANEL_ALONE_H: f32 = 470.;
/// Grid width (in cells) of a fact's pixel moon.
pub(crate) const MOON_N: usize = 9;

/// Find's matched topic and fact ids; none when the query is empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FindMatches {
	pub(crate) topics: HashSet<String>,
	pub(crate) facts: HashSet<String>,
}

/// What Find lights: topics whose name matches or that hold a matching fact, and facts
/// matching by name, statement, or belonging to a matched topic (case-insensitive).
pub(crate) fn find_matches(query: &str, topics: &[GraphTopicRecord], facts: &[GraphFactRecord]) -> Option<FindMatches> {
	let q = query.trim().to_lowercase();
	if q.is_empty() {
		return None;
	}
	let named: HashSet<String> = topics.iter().filter(|t| t.name.to_lowercase().contains(&q)).map(|t| t.id.to_string()).collect();
	let mut hits = FindMatches { topics: named.clone(), facts: HashSet::new() };
	for f in facts {
		let in_named = f.topic_id.as_deref().is_some_and(|tid| named.contains(tid));
		if !in_named && !f.name.to_lowercase().contains(&q) && !f.statement.to_lowercase().contains(&q) {
			continue;
		}
		hits.facts.insert(f.id.to_string());
		if let Some(tid) = &f.topic_id {
			hits.topics.insert(tid.to_string());
		}
	}
	Some(hits)
}

/// True while the space has facts but none is in a topic yet (only Ungrouped exists).
pub(crate) fn nothing_grouped(topics: &[GraphTopicRecord]) -> bool {
	!topics.is_empty() && topics.iter().all(|t| t.ungrouped)
}

/// Caption shown under ungrouped facts when no grouping run is in flight.
pub(crate) fn sorts_next_line(teacher: &str, facts: usize, least: usize) -> String {
	if facts < least {
		format!("Topics appear once this space has {least} facts.")
	} else {
		format!("{teacher} sorts these {facts} facts into topics next.")
	}
}

/// Topic pane's count line: `"7 facts, 3 of 4 right"` or `"7 facts, not tested"`.
pub(crate) fn topic_count_line(fact_count: usize, topic: &GraphTopicRecord) -> String {
	let word = if fact_count == 1 { "fact" } else { "facts" };
	let right = if topic.answered == 0 {
		"not tested".to_owned()
	} else {
		right_words(Tally { answered: topic.answered, right: topic.right, hinted: topic.hinted, wrong: 0, dont_know: 0, rate: topic.rate })
	};
	format!("{fact_count} {word}, {right}")
}

/// Sure-miss note under a topic's score when wrong answers were given at confidence 4 or 5.
pub(crate) fn sure_miss_note(topic: &GraphTopicRecord) -> Option<String> {
	(topic.sure_misses > 0).then(|| format!("On {} of the misses you picked 4 or 5, so you felt sure.", topic.sure_misses))
}

/// A fact's answer line: `"Not asked yet"`, or `"1 of 3 right, last Fri Nov 20"`.
pub(crate) fn answer_line(fact: &GraphFactRecord) -> String {
	if fact.answers.is_empty() {
		return "Not asked yet".to_owned();
	}
	let tally = Tally { answered: fact.answered, right: fact.right, hinted: fact.hinted, wrong: 0, dont_know: 0, rate: fact.rate };
	let base = right_words(tally);
	match fact.answers.last().and_then(|a| a.answered_at) {
		Some(ms) => format!("{base}, last {} {}", weekday(ms), month_day(&local_day(ms))),
		None => base,
	}
}

/// True when a fact's statement repeats its name, so the panel shows it once.
pub(crate) fn same_words(name: &str, statement: &str) -> bool {
	let plain = |s: &str| s.trim().trim_end_matches(['.', ' ', '\t', '\n']).to_lowercase();
	statement.trim().is_empty() || plain(name) == plain(statement)
}

/// True when the fact's latest answer was right.
pub(crate) fn fact_is_lit(fact: &GraphFactRecord) -> bool {
	fact.latest == Some(Outcome::Right)
}

/// "Needs first" (incoming arrows) and "Leads to" (outgoing arrows) for `topic_id`, heaviest first.
pub(crate) fn topic_neighbors<'a>(topic_id: &str, links: &[GraphTopicLink], by_id: &HashMap<&str, &'a GraphTopicRecord>) -> (Vec<&'a GraphTopicRecord>, Vec<&'a GraphTopicRecord>) {
	let mut incoming: Vec<&GraphTopicLink> = links.iter().filter(|l| l.to.as_ref() == topic_id).collect();
	incoming.sort_by(|a, b| b.weight.cmp(&a.weight).then_with(|| a.from.cmp(&b.from)));
	let needs = incoming.into_iter().filter_map(|l| by_id.get(l.from.as_ref()).copied()).collect();

	let mut outgoing: Vec<&GraphTopicLink> = links.iter().filter(|l| l.from.as_ref() == topic_id).collect();
	outgoing.sort_by(|a, b| b.weight.cmp(&a.weight).then_with(|| a.to.cmp(&b.to)));
	let leads = outgoing.into_iter().filter_map(|l| by_id.get(l.to.as_ref()).copied()).collect();
	(needs, leads)
}

/// Fact ids that `fact_id` builds on (premises) and leads to (conclusions), deduplicated in order.
pub(crate) fn fact_links(fact_id: &str, chains: &[GraphChainRecord]) -> (Vec<String>, Vec<String>) {
	let mut builds = Vec::new();
	let mut leads = Vec::new();
	let mut seen_b = HashSet::new();
	let mut seen_l = HashSet::new();
	for c in chains {
		if c.conclusion.as_ref() == fact_id {
			for p in &c.premises {
				if p.as_ref() != fact_id && seen_b.insert(p.as_ref()) {
					builds.push(p.to_string());
				}
			}
		}
		if c.premises.iter().any(|p| p.as_ref() == fact_id) && c.conclusion.as_ref() != fact_id && seen_l.insert(c.conclusion.as_ref()) {
			leads.push(c.conclusion.to_string());
		}
	}
	(builds, leads)
}

/// Distributes a `budget` of visible chips evenly across groups, one per group per pass.
pub(crate) fn share_links(counts: &[usize], budget: usize) -> Vec<usize> {
	let mut shown = vec![0usize; counts.len()];
	let total: usize = counts.iter().sum();
	let mut left = budget.min(total);
	while left > 0 {
		for (i, &count) in counts.iter().enumerate() {
			if left > 0 && shown[i] < count {
				shown[i] += 1;
				left -= 1;
			}
		}
	}
	shown
}

/// One cell's role in a 9x9 pixel moon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MoonCellKind {
	Lit,
	Rim,
	Dark,
	Center,
}

/// Returns the `(col, row, kind)` cells for a 9x9 pixel moon given `(asked, in_lessons, phase)`.
pub(crate) fn moon_cells(asked: bool, in_lessons: bool, phase: u8) -> Vec<(usize, usize, MoonCellKind)> {
	let r = MOON_N as f32 / 2.;
	let mut disc = [[false; MOON_N]; MOON_N];
	for (j, row) in disc.iter_mut().enumerate() {
		for (i, slot) in row.iter_mut().enumerate() {
			let dx = i as f32 + 0.5 - r;
			let dy = j as f32 + 0.5 - r;
			if dx * dx + dy * dy <= r * r + 0.3 {
				*slot = true;
			}
		}
	}
	let is_rim = |i: usize, j: usize| -> bool {
		if !disc[j][i] {
			return false;
		}
		let left = i > 0 && disc[j][i - 1];
		let right = i + 1 < MOON_N && disc[j][i + 1];
		let up = j > 0 && disc[j - 1][i];
		let down = j + 1 < MOON_N && disc[j + 1][i];
		!(left && right && up && down)
	};
	let p = phase.min(4) as f32;
	let mut out = Vec::with_capacity(64);
	for (j, row) in disc.iter().enumerate() {
		let dy = j as f32 + 0.5 - r;
		let w = (r * r - dy * dy).max(0.).sqrt();
		for (i, &inside) in row.iter().enumerate() {
			if !inside {
				continue;
			}
			let dx = i as f32 + 0.5 - r;
			let rim = is_rim(i, j);
			if !asked || phase == 0 {
				if rim {
					out.push((i, j, MoonCellKind::Rim));
				} else if !asked && in_lessons && i == 4 && j == 4 {
					out.push((i, j, MoonCellKind::Center));
				} else if (i + j).is_multiple_of(2) {
					out.push((i, j, MoonCellKind::Dark));
				}
			} else {
				let lit = phase >= 4 || dx > w * (1. - p / 2.);
				if lit {
					out.push((i, j, MoonCellKind::Lit));
				} else if rim {
					out.push((i, j, MoonCellKind::Rim));
				} else if (i + j).is_multiple_of(2) {
					out.push((i, j, MoonCellKind::Dark));
				}
			}
		}
	}
	out
}

/// Camera state: zoom factor `z` (>= 1.0) and layout point `(x, y)` at the canvas center.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cam {
	pub(crate) z: f32,
	pub(crate) x: f32,
	pub(crate) y: f32,
}

/// Canvas frame dimensions paired with the fitted sky dimensions and base scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CamFrame {
	pub(crate) w: f32,
	pub(crate) h: f32,
	pub(crate) scale: f32,
	pub(crate) sky_w: f32,
	pub(crate) sky_h: f32,
}

/// Layout-to-screen linear projection: `screen = layout * k + (tx, ty)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Proj {
	pub(crate) k: f32,
	pub(crate) tx: f32,
	pub(crate) ty: f32,
}

impl Proj {
	pub(crate) fn screen(self, lx: f32, ly: f32) -> (f32, f32) {
		(lx * self.k + self.tx, ly * self.k + self.ty)
	}

	pub(crate) fn layout(self, sx: f32, sy: f32) -> (f32, f32) {
		((sx - self.tx) / self.k, (sy - self.ty) / self.k)
	}
}

/// Axis-aligned rectangle in layout or screen coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
	pub(crate) x0: f32,
	pub(crate) x1: f32,
	pub(crate) y0: f32,
	pub(crate) y1: f32,
}

impl Rect {
	/// True when `self` and `other` overlap after inflating by `(pad_x, pad_y)`.
	pub(crate) fn collides(self, other: Rect, pad_x: f32, pad_y: f32) -> bool {
		self.x0 - pad_x < other.x1 && self.x1 + pad_x > other.x0 && self.y0 - pad_y < other.y1 && self.y1 + pad_y > other.y0
	}
}

pub(crate) fn home_cam(f: CamFrame) -> Cam {
	Cam { z: 1., x: f.sky_w / 2., y: f.sky_h / 2. }
}

pub(crate) fn zoomed(c: Cam) -> bool {
	c.z > 1.001
}

pub(crate) fn project(c: Cam, f: CamFrame) -> Proj {
	let k = (f.scale * c.z).max(1e-4);
	Proj { k, tx: f.w / 2. - c.x * k, ty: f.h / 2. - c.y * k }
}

pub(crate) fn view_rect(c: Cam, f: CamFrame, margin: f32) -> Rect {
	let k = (f.scale * c.z).max(1e-4);
	let hw = (f.w / 2. + margin) / k;
	let hh = (f.h / 2. + margin) / k;
	Rect { x0: c.x - hw, x1: c.x + hw, y0: c.y - hh, y1: c.y + hh }
}

pub(crate) fn clamp_cam(c: Cam, f: CamFrame, z_max: f32) -> Cam {
	let z = c.z.clamp(1., z_max.max(1.));
	let k = (f.scale * z).max(1e-4);
	let keep = |v: f32, half: f32, size: f32| if 2. * half >= size { size / 2. } else { v.clamp(half, size - half) };
	Cam { z, x: keep(c.x, f.w / 2. / k, f.sky_w), y: keep(c.y, f.h / 2. / k, f.sky_h) }
}

pub(crate) fn zoom_at(c: Cam, f: CamFrame, factor: f32, sx: f32, sy: f32, z_max: f32) -> Cam {
	let (ax, ay) = project(c, f).layout(sx, sy);
	let z = (c.z * factor).clamp(1., z_max.max(1.));
	let k = (f.scale * z).max(1e-4);
	clamp_cam(Cam { z, x: ax - (sx - f.w / 2.) / k, y: ay - (sy - f.h / 2.) / k }, f, z_max)
}

/// Camera zoomed by `factor` around the canvas center, clamped to `[1.0, z_max]` and snapping back
/// to `home_cam` when zooming out reaches the whole-space floor.
pub(crate) fn zoom_centered(c: Cam, f: CamFrame, factor: f32, z_max: f32) -> Cam {
	let next = zoom_at(c, f, factor, f.w / 2., f.h / 2., z_max);
	if factor < 1. && next.z <= 1.005 { home_cam(f) } else { next }
}

pub(crate) fn pan_by(c: Cam, f: CamFrame, dx: f32, dy: f32, z_max: f32) -> Cam {
	let k = (f.scale * c.z).max(1e-4);
	clamp_cam(Cam { z: c.z, x: c.x - dx / k, y: c.y - dy / k }, f, z_max)
}

pub(crate) fn zoom_for_pitch(pitch: f32, nn: f32, f: CamFrame) -> f32 {
	pitch / (nn * f.scale).max(1e-4)
}

pub(crate) fn top_zoom(nn: f32, f: CamFrame) -> f32 {
	zoom_for_pitch(TOP_PITCH, nn, f).max(1.)
}

pub(crate) fn pitch_of(c: Cam, f: CamFrame, nn: f32) -> f32 {
	nn * f.scale * c.z
}

pub(crate) fn is_near(pitch: f32, z: f32) -> bool {
	z > 1.001 && pitch >= NEAR_PITCH
}

/// Camera landing target when flying into a topic cluster.
pub(crate) fn cam_on_topic(center: (f32, f32), r: f32, top_star_y: f32, name_lines: usize, f: CamFrame, pitch: (f32, f32)) -> Cam {
	let (cx, cy) = center;
	let (nn, z_max) = pitch;
	let d = (2. * r).max(1.);
	let below = 7. + name_lines as f32 * 17.;
	let fit_z = (FILL * f.w.min(f.h)) / d / f.scale.max(1e-4);
	let z = fit_z.max(zoom_for_pitch(MOON_PITCH, nn, f)).min(zoom_for_pitch(FLY_PITCH, nn, f)).min(z_max.max(1.));
	let kz = (f.scale * z).max(1e-4);
	let y = if d * kz + below > f.h - 2. * TOP_ROOM {
		top_star_y + (f.h / 2. - TOP_ROOM - STAR_CAP / 2.) / kz
	} else {
		cy + below / 2. / kz
	};
	clamp_cam(Cam { z, x: cx, y }, f, z_max)
}

/// Smooth interpolation between two cameras so zoom changes evenly in ratio.
pub(crate) fn between_cam(a: Cam, b: Cam, t: f32) -> Cam {
	let t = t.clamp(0., 1.);
	let z = a.z * (b.z / a.z.max(1e-4)).powf(t);
	let s = if (a.z - b.z).abs() < 1e-6 { t } else { (1. / a.z - 1. / z) / (1. / a.z - 1. / b.z) };
	Cam { z, x: a.x + (b.x - a.x) * s, y: a.y + (b.y - a.y) * s }
}

pub(crate) fn ease_out_cubic(t: f32) -> f32 {
	let u = 1. - t.clamp(0., 1.);
	1. - u * u * u
}

/// Zoom factor for a GPUI scroll delta (positive `delta_y_px` scrolls up and zooms in).
pub(crate) fn wheel_factor(delta_y_px: f32, pinch: bool) -> f32 {
	(delta_y_px * if pinch { 0.01 } else { 0.0025 }).exp()
}

/// What the foot line counts while zoomed in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InView {
	pub(crate) topics: usize,
	pub(crate) facts: usize,
	pub(crate) lit: usize,
	pub(crate) name: Option<String>,
}

/// True when the panel takes the picture's place instead of docking as a slip under it.
pub(crate) fn panel_alone(w: f32, h: f32) -> bool {
	w < PANEL_ALONE_W || h < PANEL_ALONE_H
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::records::graph::GraphAnswer;
	use gs_core::study::progress::TopicStatus;

	fn sample_topic(id: &str, name: &str) -> GraphTopicRecord {
		GraphTopicRecord {
			id: id.to_owned().into(),
			name: name.to_owned().into(),
			members: vec!["f1".into()],
			ungrouped: false,
			column: 0,
			status: TopicStatus::Shaky,
			rate: Some(0.75),
			right: 3,
			hinted: 0,
			answered: 4,
			sure_misses: 1,
		}
	}

	fn sample_fact(id: &str, topic: &str, name: &str, statement: &str) -> GraphFactRecord {
		GraphFactRecord {
			id: id.to_owned().into(),
			name: name.to_owned().into(),
			statement: statement.to_owned().into(),
			topic_id: Some(topic.to_owned().into()),
			born: None,
			in_lessons: true,
			answers: vec![GraphAnswer { outcome: Outcome::Right, answered_at: None, level: None }],
			right: 1,
			hinted: 0,
			answered: 1,
			rate: Some(1.0),
			latest: Some(Outcome::Right),
			moon_phase: 1,
		}
	}

	#[test]
	fn find_matches_topics_and_facts_case_insensitively() {
		let topics = vec![sample_topic("t1", "Bayes"), sample_topic("t2", "Graphs")];
		let facts = vec![
			sample_fact("f1", "t1", "Prior", "Initial belief."),
			sample_fact("f2", "t2", "BFS", "Uses a queue."),
		];
		assert!(find_matches("  ", &topics, &facts).is_none());
		let hit = find_matches("bayes", &topics, &facts).unwrap();
		assert!(hit.topics.contains("t1"));
		assert!(hit.facts.contains("f1"));
		assert!(!hit.topics.contains("t2"));

		let hit_stmt = find_matches("queue", &topics, &facts).unwrap();
		assert!(hit_stmt.topics.contains("t2"));
		assert!(hit_stmt.facts.contains("f2"));
	}

	#[test]
	fn camera_zoom_pan_and_bounds_stay_inside_sky() {
		let f = CamFrame { w: 1000., h: 600., scale: 1., sky_w: 1000., sky_h: 600. };
		let home = home_cam(f);
		assert!(!zoomed(home));
		let z_in = zoom_at(home, f, 2.0, 250., 150., 6.0);
		assert!(zoomed(z_in));
		assert!((z_in.z - 2.0).abs() < 1e-4);
		let panned = pan_by(z_in, f, 5000., 5000., 6.0);
		assert!(panned.x >= f.w / 2. / panned.z - 1e-2);
		assert!(panned.y >= f.h / 2. / panned.z - 1e-2);
		let mid = between_cam(home, z_in, 0.5);
		assert!(mid.z > 1.0 && mid.z < 2.0);
		assert!(wheel_factor(40., false) > 1.0);
		assert!(wheel_factor(-40., false) < 1.0);
		assert!(wheel_factor(40., true) > wheel_factor(40., false));

		// A fitted sky smaller than the canvas is centered, not pinned top-left.
		let small = CamFrame { w: 1200., h: 800., scale: 1., sky_w: 600., sky_h: 400. };
		let proj = project(home_cam(small), small);
		assert!((proj.tx - 300.).abs() < 1e-3);
		assert!((proj.ty - 200.).abs() < 1e-3);
		let clamped = clamp_cam(Cam { z: 1., x: 0., y: 0. }, small, 4.0);
		assert!((clamped.x - 300.).abs() < 1e-3);
		assert!((clamped.y - 200.).abs() < 1e-3);

		// Centered zoom steps in/out cleanly, clamps to [1.0, z_max], and snaps back to home_cam.
		let stepped_in = zoom_centered(home, f, ZOOM_STEP, 2.0);
		assert!((stepped_in.z - ZOOM_STEP).abs() < 1e-4);
		let stepped_out = zoom_centered(stepped_in, f, 1. / ZOOM_STEP, 2.0);
		assert_eq!(stepped_out, home);
		let capped = zoom_centered(stepped_in, f, 10.0, 2.0);
		assert!((capped.z - 2.0).abs() < 1e-4);

		// Rect collision with padding matches screen/layout AABB checks.
		let a = Rect { x0: 10., x1: 50., y0: 20., y1: 40. };
		let touching = Rect { x0: 54., x1: 90., y0: 20., y1: 40. };
		assert!(!a.collides(touching, 2., 2.));
		assert!(a.collides(touching, 6., 2.));
	}

	#[test]
	fn moon_phases_and_link_sharing_behave_cleanly() {
		let empty = moon_cells(false, true, 0);
		assert!(empty.iter().any(|(_, _, k)| *k == MoonCellKind::Center));
		let full = moon_cells(true, true, 4);
		assert!(full.iter().all(|(_, _, k)| *k == MoonCellKind::Lit));
		assert_eq!(share_links(&[5, 3], 4), vec![2, 2]);
		assert_eq!(share_links(&[1, 6], 4), vec![1, 3]);
		assert!(same_words("Bayes' rule", "bayes' rule."));
		assert!(!same_words("Bayes' rule", "P(A|B) = P(B|A)P(A)/P(B)."));
	}

	#[test]
	fn cam_on_topic_frames_chosen_cluster_inside_short_post_slip_sky() {
		// Reproduces a large multi-cluster sky where opening the bottom slip shortens the canvas
		// (changing `scale` and `sky_w`/`sky_h`), verifying `cam_on_topic` always projects the
		// chosen cluster cleanly inside the visible viewport.
		let (w, h) = (1436.0_f32, 480.0_f32);
		let sky_w = 1900.0_f32;
		let sky_h = 1100.0_f32;
		let scale = (w / sky_w).min(h / sky_h);
		let frame = CamFrame { w, h, scale, sky_w, sky_h };
		let nn = 22.0_f32;
		let z_max = top_zoom(nn, frame);

		for &(cx, cy, r) in &[(160.0_f32, 160.0_f32, 55.0_f32), (950.0, 550.0, 68.0), (1740.0, 940.0, 60.0)] {
			let cam = cam_on_topic((cx, cy), r, cy - r, 1, frame, (nn, z_max));
			let proj = project(cam, frame);
			let (sx, sy) = proj.screen(cx, cy);
			assert!(sx >= 0.0 && sx <= w, "cluster ({cx},{cy}) projected off-screen horizontally: sx={sx}, w={w}, cam={cam:?}");
			assert!(sy >= 0.0 && sy <= h, "cluster ({cx},{cy}) projected off-screen vertically: sy={sy}, h={h}, cam={cam:?}");
			assert!(cam.z >= 1.0 && cam.z <= z_max + 1e-4, "zoom out of bounds: {cam:?}, z_max={z_max}");
		}
	}
}
