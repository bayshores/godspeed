//! Pure helpers for the Graph page: Find matching, topic/fact panel copy, link sharing,
//! camera projection/zoom/pan/fly-to math, and in-view counts.

use std::collections::{HashMap, HashSet};

use gs_core::spaces::today_note::local_day;
use gs_core::study::Tally;

use crate::derive::all_facts::fact_matches;
use crate::derive::dates::{month_day, weekday};
use crate::derive::progress::right_words;
use crate::derive::search::fuzzy_score;
use crate::records::graph::{GraphChainRecord, GraphFactRecord, GraphProposition, GraphTopicLink, GraphTopicRecord};
use crate::records::space_study::Outcome;

/// A star is never drawn bigger than this on screen; only gaps keep growing.
pub(crate) const STAR_CAP: f32 = 12.;
/// Pitch (in screen points) from which the picture is near and shows topic figures.
pub(crate) const NEAR_PITCH: f32 = 28.;
/// Pitch from which facts draw as moons; topic fly-to lands at least this close.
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
/// The most a slip's card grows to under the picture.
pub(crate) const SLIP_MOST: f32 = 320.;
/// The gap over a slip docked under the picture.
pub(crate) const SLIP_TOP: f32 = 8.;
/// The key back to a fact's topic, over the fact's card, with the gap under it.
pub(crate) const SLIP_TAB: f32 = 48.;
/// The least height the picture keeps over a slip.
const PICTURE_LEAST: f32 = 120.;
/// The least height over the foot for a panel to float beside the picture.
const PANEL_SIDE_MIN_H: f32 = 398.;
/// The least height over the foot for a slip under the picture: the tallest slip and the picture.
const PANEL_UNDER_MIN_H: f32 = SLIP_TOP + SLIP_TAB + SLIP_MOST + PICTURE_LEAST;
/// From this room width a panel floats at the picture's left, leaving the picture room for a topic.
const PANEL_SIDE_MIN_W: f32 = 1000.;
/// Under this room width, and always beside the picture, a panel is one column.
pub(crate) const PANEL_STACK_W: f32 = 760.;
/// Width of a panel floating beside the picture, and the gap the picture keeps from it.
pub(crate) const PANEL_SIDE_W: f32 = 600.;
const PANEL_SIDE_GAP: f32 = 24.;

/// Find's matched topic and fact ids; none when the query is empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FindMatches {
	pub(crate) topics: HashSet<String>,
	pub(crate) facts: HashSet<String>,
}

/// What Find lights: topics whose name matches or that hold a matching fact, and facts
/// matching by name, statement or another name, or belonging to a matched topic. Ungrouped is no
/// topic to find by name, though a fact of its own that matches lights it. A text matches as
/// Search matches a chat's title (`fuzzy_score`): it holds every typed word, in any case. The other
/// names are in `propositions` alone, which hold no fact of a topic the teacher only sketched.
pub(crate) fn find_matches(query: &str, topics: &[GraphTopicRecord], facts: &[GraphFactRecord], propositions: &[GraphProposition]) -> Option<FindMatches> {
	if query.trim().is_empty() {
		return None;
	}
	let hit = |text: &str| fuzzy_score(query, text).is_some();
	let named: HashSet<String> = topics.iter().filter(|t| !t.ungrouped && hit(&t.name)).map(|t| t.id.to_string()).collect();
	let known: HashSet<&str> = propositions.iter().filter(|p| fact_matches(query, p)).map(|p| p.id.as_ref()).collect();
	let mut hits = FindMatches { topics: named.clone(), facts: HashSet::new() };
	for f in facts {
		let in_named = f.topic_id.as_deref().is_some_and(|tid| named.contains(tid));
		if !in_named && !known.contains(f.id.as_ref()) && !hit(&f.name) && !hit(&f.statement) {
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
		right_words(topic.tally())
	};
	format!("{fact_count} {word}, {right}")
}

/// Sure-miss note under a topic's score when wrong answers were given at confidence 4 or 5, which
/// the note never says as numbers: nothing on the panel explains them.
pub(crate) fn sure_miss_note(topic: &GraphTopicRecord) -> Option<String> {
	(topic.sure_misses > 0).then(|| format!("You felt sure on {} of the misses.", topic.sure_misses))
}

/// A fact's answer line: `"Not asked yet"`, or `"1 of 3 right, last asked Friday Nov 20"`.
pub(crate) fn answer_line(fact: &GraphFactRecord) -> String {
	if fact.answers.is_empty() {
		return "Not asked yet".to_owned();
	}
	let tally = Tally { answered: fact.answered, right: fact.right, hinted: fact.hinted, partial: fact.partial, wrong: 0, dont_know: 0, rate: fact.rate };
	let base = right_words(tally);
	match fact.answers.last().and_then(|a| a.answered_at) {
		Some(ms) => format!("{base}, last asked {} {}", weekday(ms), month_day(&local_day(ms))),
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

/// Camera state: zoom factor `z` (>= 1.0) and layout point `(x, y)` at the canvas center.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cam {
	pub(crate) z: f32,
	pub(crate) x: f32,
	pub(crate) y: f32,
}

/// Canvas frame dimensions paired with the fitted sky dimensions and base scale, the resting
/// safe-area box (`base_room`, inset by page side padding and the Graph foot bar), and the room
/// of the canvas a panel leaves free (`room`): a flight frames its topic in `room` while
/// `home_cam` and resting clamps anchor cleanly to `base_room`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CamFrame {
	pub(crate) w: f32,
	pub(crate) h: f32,
	pub(crate) scale: f32,
	pub(crate) sky_w: f32,
	pub(crate) sky_h: f32,
	pub(crate) base_room: Rect,
	pub(crate) room: Rect,
}

impl CamFrame {
	/// A frame with the whole canvas free.
	#[cfg(test)]
	pub(crate) fn new((w, h): (f32, f32), scale: f32, (sky_w, sky_h): (f32, f32)) -> Self {
		let full = Rect { x0: 0., x1: w, y0: 0., y1: h };
		Self { w, h, scale, sky_w, sky_h, base_room: full, room: full }
	}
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
	pub(crate) fn width(self) -> f32 {
		(self.x1 - self.x0).max(0.)
	}

	pub(crate) fn height(self) -> f32 {
		(self.y1 - self.y0).max(0.)
	}

	pub(crate) fn center(self) -> (f32, f32) {
		((self.x0 + self.x1) / 2., (self.y0 + self.y1) / 2.)
	}

	/// True when `self` and `other` overlap after inflating by `(pad_x, pad_y)`.
	pub(crate) fn collides(self, other: Rect, pad_x: f32, pad_y: f32) -> bool {
		self.x0 - pad_x < other.x1 && self.x1 + pad_x > other.x0 && self.y0 - pad_y < other.y1 && self.y1 + pad_y > other.y0
	}
}

pub(crate) fn home_cam(f: CamFrame) -> Cam {
	let (bx, by) = f.base_room.center();
	let scale = f.scale.max(1e-4);
	Cam {
		z: 1.,
		x: f.sky_w / 2. + (f.w / 2. - bx) / scale,
		y: f.sky_h / 2. + (f.h / 2. - by) / scale,
	}
}

pub(crate) fn zoomed(c: Cam) -> bool {
	c.z > 1.001
}

pub(crate) fn project(c: Cam, f: CamFrame) -> Proj {
	let k = (f.scale * c.z).max(1e-4);
	Proj { k, tx: f.w / 2. - c.x * k, ty: f.h / 2. - c.y * k }
}

/// The part of the sky seen in the frame's free room, widened by `margin` screen points.
pub(crate) fn view_rect(c: Cam, f: CamFrame, margin: f32) -> Rect {
	let k = (f.scale * c.z).max(1e-4);
	Rect {
		x0: c.x + (f.room.x0 - f.w / 2. - margin) / k,
		x1: c.x + (f.room.x1 - f.w / 2. + margin) / k,
		y0: c.y + (f.room.y0 - f.h / 2. - margin) / k,
		y1: c.y + (f.room.y1 - f.h / 2. + margin) / k,
	}
}

/// Where the camera's center may sit on one axis so a span from `lo` to `hi` around it (layout
/// units) stays on a sky `size` long; a span longer than the sky is centered on it.
fn keep_range(lo: f32, hi: f32, size: f32) -> (f32, f32) {
	if hi - lo >= size {
		let mid = size / 2. - (lo + hi) / 2.;
		(mid, mid)
	} else {
		(-lo, size - hi)
	}
}

/// Keeps the camera on the sky: either `base_room` or the room a panel leaves free stays on it,
/// so a flight can frame a topic beside a panel, zooming out locks cleanly to `home_cam` with
/// zero vertical slop, and no view jumps when a panel opens.
pub(crate) fn clamp_cam(c: Cam, f: CamFrame, z_max: f32) -> Cam {
	let z = c.z.clamp(1., z_max.max(1.));
	let k = (f.scale * z).max(1e-4);
	let axis = |v: f32, (a_lo, a_hi): (f32, f32), (r0, r1): (f32, f32), full: f32, size: f32| {
		let (a0, a1) = keep_range((a_lo - full / 2.) / k, (a_hi - full / 2.) / k, size);
		let (b0, b1) = keep_range((r0 - full / 2.) / k, (r1 - full / 2.) / k, size);
		v.clamp(a0.min(b0), a1.max(b1))
	};
	Cam {
		z,
		x: axis(c.x, (f.base_room.x0, f.base_room.x1), (f.room.x0, f.room.x1), f.w, f.sky_w),
		y: axis(c.y, (f.base_room.y0, f.base_room.y1), (f.room.y0, f.room.y1), f.h, f.sky_h),
	}
}

/// Screen points kept free around what `cam_showing` brings into view.
const SHOW_ROOM: f32 = 24.;

/// `c` moved just far enough, at the same zoom, that `r` (layout units) stands in the frame's free
/// room with some space around it, or fills the room when it is larger. The same camera when it
/// already does.
pub(crate) fn cam_showing(c: Cam, f: CamFrame, r: Rect, z_max: f32) -> Cam {
	let v = view_rect(c, f, -SHOW_ROOM);
	let least = |a: f32, b: f32| 0f32.clamp(a.min(b), a.max(b));
	let (dx, dy) = (least(r.x0 - v.x0, r.x1 - v.x1), least(r.y0 - v.y0, r.y1 - v.y1));
	if dx == 0. && dy == 0. { c } else { clamp_cam(Cam { x: c.x + dx, y: c.y + dy, ..c }, f, z_max) }
}

/// Where `c` looks once the sky is laid out again for a new canvas, `from` and `to` being the
/// frames before and after: the topic centered at `was` before and at `now` after keeps its place
/// in the canvas, as a share of its width and height, at the same zoom.
pub(crate) fn kept_view(c: Cam, (from, to): (CamFrame, CamFrame), (was, now): ((f32, f32), (f32, f32))) -> Cam {
	let (k_from, k_to) = ((from.scale * c.z).max(1e-4), (to.scale * c.z).max(1e-4));
	let axis = |was: f32, now: f32, at: f32, full_from: f32, full_to: f32| now - (was - at) * k_from / full_from.max(1.) * full_to / k_to;
	Cam { z: c.z, x: axis(was.0, now.0, c.x, from.w, to.w), y: axis(was.1, now.1, c.y, from.h, to.h) }
}

pub(crate) fn zoom_at(c: Cam, f: CamFrame, factor: f32, sx: f32, sy: f32, z_max: f32) -> Cam {
	let (ax, ay) = project(c, f).layout(sx, sy);
	let z = (c.z * factor).clamp(1., z_max.max(1.));
	let k = (f.scale * z).max(1e-4);
	clamp_cam(Cam { z, x: ax - (sx - f.w / 2.) / k, y: ay - (sy - f.h / 2.) / k }, f, z_max)
}

/// Camera zoomed by `factor` around the free room's center, clamped to `[1.0, z_max]` and snapping back
/// to `home_cam` when zooming out reaches the whole-space floor.
pub(crate) fn zoom_centered(c: Cam, f: CamFrame, factor: f32, z_max: f32) -> Cam {
	let (rx, ry) = f.room.center();
	let next = zoom_at(c, f, factor, rx, ry, z_max);
	if factor < 1. && next.z <= 1.005 { home_cam(f) } else { next }
}

pub(crate) fn pan_by(c: Cam, f: CamFrame, dx: f32, dy: f32, z_max: f32) -> Cam {
	let k = (f.scale * c.z).max(1e-4);
	clamp_cam(Cam { z: c.z, x: c.x - dx / k, y: c.y - dy / k }, f, z_max)
}

pub(crate) fn zoom_for_pitch(pitch: f32, nn: f32, f: CamFrame) -> f32 {
	pitch / (nn * f.scale).max(1e-4)
}

/// The closest view, as scale times zoom, a picture of star pitch `nn` allows when `fit` is its
/// scale in the whole view: the top pitch, or the whole view when its stars stand wider apart.
pub(crate) fn top_k(nn: f32, fit: f32) -> f32 {
	(TOP_PITCH / nn.max(1e-4)).max(fit)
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

/// Camera landing target when flying into a topic cluster: the topic sits in the middle of the
/// frame's free room, or with its top star at the room's top when it is taller than the room.
pub(crate) fn cam_on_topic(center: (f32, f32), r: f32, top_star_y: f32, name_lines: usize, f: CamFrame, pitch: (f32, f32)) -> Cam {
	let (cx, cy) = center;
	let (nn, z_max) = pitch;
	let (room_w, room_h) = (f.room.x1 - f.room.x0, f.room.y1 - f.room.y0);
	let (rx, ry) = f.room.center();
	let d = (2. * r).max(1.);
	let below = 7. + name_lines as f32 * 17.;
	let fit_z = (FILL * room_w.min(room_h)) / d / f.scale.max(1e-4);
	let z = fit_z.max(zoom_for_pitch(MOON_PITCH, nn, f)).min(zoom_for_pitch(FLY_PITCH, nn, f)).min(z_max.max(1.));
	let kz = (f.scale * z).max(1e-4);
	let y = if d * kz + below > room_h - 2. * TOP_ROOM {
		top_star_y - (f.room.y0 + TOP_ROOM + STAR_CAP / 2. - f.h / 2.) / kz
	} else {
		cy + below / 2. / kz - (ry - f.h / 2.) / kz
	};
	clamp_cam(Cam { z, x: cx - (rx - f.w / 2.) / kz, y }, f, z_max)
}

/// Camera landing target when flying into a sketched-only topic: frames its cluster and
/// neighboring links cleanly in the free room while staying just outside near-view so topic
/// dependency arrows remain visible and lit.
pub(crate) fn cam_on_sketched_topic(center: (f32, f32), r: f32, name_lines: usize, f: CamFrame, pitch: (f32, f32)) -> Cam {
	let (cx, cy) = center;
	let (nn, z_max) = pitch;
	let (room_w, room_h) = (f.room.x1 - f.room.x0, f.room.y1 - f.room.y0);
	let (rx, ry) = f.room.center();
	let d = (2. * r).max(1.);
	let below = 7. + name_lines as f32 * 17.;
	let max_far = zoom_for_pitch(NEAR_PITCH - 2., nn, f).max(1.);
	let fit_z = (0.35 * room_w.min(room_h)) / d / f.scale.max(1e-4);
	let z = fit_z.min(max_far).max(1.4_f32.min(max_far)).min(z_max.max(1.));
	let kz = (f.scale * z).max(1e-4);
	let y = cy + below / 2. / kz - (ry - f.h / 2.) / kz;
	clamp_cam(Cam { z, x: cx - (rx - f.w / 2.) / kz, y }, f, z_max)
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

/// Where a topic's or fact's panel goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelPlace {
	/// Floating at the picture's left, the picture's free room beside it.
	Side,
	/// Docked under the picture, across the room.
	Under,
	/// In the picture's place, on a room too short for both.
	Alone,
}

/// The panel's place in a room `w` wide with `over_foot` of height above the foot, which takes one
/// line or two.
pub(crate) fn panel_place(w: f32, over_foot: f32) -> PanelPlace {
	let (place, least) = if w >= PANEL_SIDE_MIN_W { (PanelPlace::Side, PANEL_SIDE_MIN_H) } else { (PanelPlace::Under, PANEL_UNDER_MIN_H) };
	if over_foot < least { PanelPlace::Alone } else { place }
}

/// The canvas's free room beside a panel floating at `base_room`'s left.
pub(crate) fn room_beside_panel(base_room: Rect) -> Rect {
	Rect { x0: (base_room.x0 + PANEL_SIDE_W + PANEL_SIDE_GAP).min(base_room.x1), ..base_room }
}

/// The canvas's free room above a panel docked at `base_room`'s foot.
pub(crate) fn room_above_slip(base_room: Rect, slip_h: f32) -> Rect {
	Rect { y1: (base_room.y1 - slip_h).max(base_room.y0 + PICTURE_LEAST).min(base_room.y1), ..base_room }
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::records::graph::GraphAnswer;
	use gs_core::study::progress::TopicStatus;

	#[test]
	fn a_kept_view_holds_its_topic_at_the_same_share_of_a_new_canvas() {
		let wide = CamFrame::new((1400., 800.), 2., (700., 400.));
		let narrow = CamFrame::new((700., 900.), 1., (700., 900.));
		let cam = Cam { z: 3., x: 300., y: 200. };
		// The topic sits a quarter of the canvas right of the middle, and moved in the new sky.
		let was = (300. + 1400. / 4. / (2. * 3.), 200.);
		let kept = kept_view(cam, (wide, narrow), (was, (500., 600.)));
		let (sx, sy) = project(kept, narrow).screen(500., 600.);
		assert!((sx - 700. * 0.75).abs() < 0.01 && (sy - 900. * 0.5).abs() < 0.01, "the topic is at ({sx}, {sy}) in the new canvas");
		assert!((kept.z - cam.z).abs() < f32::EPSILON, "the zoom changed");
	}

	/// The view moves no further than it takes to show the topic, and stays when the topic already shows.
	#[test]
	fn the_camera_moves_just_far_enough_to_show_a_topic() {
		let whole = CamFrame::new((1000., 800.), 1., (1000., 800.));
		let beside_a_panel = CamFrame { room: Rect { x1: 600., ..whole.room }, ..whole };
		let rect = |x0: f32, x1: f32, y0: f32, y1: f32| Rect { x0, x1, y0, y1 };
		let (near, close) = (Cam { z: 2., x: 500., y: 400. }, Cam { z: 4., x: 500., y: 400. });
		for (what, cam, frame, topic, want) in [
			("in view", near, whole, rect(500., 600., 300., 400.), near),
			("off to the right", near, whole, rect(800., 900., 300., 400.), Cam { x: 662., ..near }),
			("in the sky's corner, past which the camera never goes", near, whole, rect(0., 100., 0., 100.), Cam { x: 250., y: 200., ..near }),
			("under a panel", near, beside_a_panel, rect(500., 600., 300., 400.), Cam { x: 562., ..near }),
			("larger than the view, which it fills", near, whole, rect(100., 900., 300., 400.), near),
			("larger than the view, off to the right", close, whole, rect(700., 1000., 350., 420.), Cam { x: 819., ..close }),
		] {
			assert_eq!(cam_showing(cam, frame, topic, 8.), want, "a topic {what}");
		}
	}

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
			partial: 0,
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
			partial: 0,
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
		assert!(find_matches("  ", &topics, &facts, &[]).is_none());
		let hit = find_matches("bayes", &topics, &facts, &[]).unwrap();
		assert!(hit.topics.contains("t1"));
		assert!(hit.facts.contains("f1"));
		assert!(!hit.topics.contains("t2"));

		let hit_stmt = find_matches("queue", &topics, &facts, &[]).unwrap();
		assert!(hit_stmt.topics.contains("t2"));
		assert!(hit_stmt.facts.contains("f2"));

		// Search's rule: every typed word, in any order; skipped letters do not match.
		assert!(find_matches("queue uses", &topics, &facts, &[]).unwrap().facts.contains("f2"));
		assert!(find_matches("qeue", &topics, &facts, &[]).unwrap().facts.is_empty());
	}

	#[test]
	fn find_never_matches_ungrouped_by_name_but_keeps_its_matching_facts_lit() {
		let topics = vec![sample_topic("t1", "Bayes"), GraphTopicRecord { ungrouped: true, ..sample_topic("loose", "Ungrouped") }];
		let facts = vec![sample_fact("f1", "t1", "Evidence", "What was seen."), sample_fact("f2", "loose", "Prior", "Initial belief.")];
		let by_name = find_matches("group", &topics, &facts, &[]).unwrap();
		assert!(by_name.topics.is_empty() && by_name.facts.is_empty(), "Ungrouped was found as a topic: {by_name:?}");
		let by_fact = find_matches("prior", &topics, &facts, &[]).unwrap();
		assert!(by_fact.facts.contains("f2") && by_fact.topics.contains("loose"), "a loose fact that matches is not lit: {by_fact:?}");
	}

	#[test]
	fn find_lights_a_fact_by_the_other_names_all_facts_finds_it_by() {
		let topics = vec![sample_topic("t1", "Expectation")];
		let facts = vec![sample_fact("f1", "t1", "Law of total expectation", "Average the averages of each case.")];
		let stored = GraphProposition {
			id: "f1".into(),
			name: "Law of total expectation".into(),
			statement: "Average the averages of each case.".into(),
			aliases: vec!["LOTUS".into()],
			created_at: "2026-12-01T10:00:00.000Z".into(),
			born: None,
		};
		assert!(fact_matches("lotus", &stored));
		let hit = find_matches("lotus", &topics, &facts, &[stored]).unwrap();
		assert!(hit.facts.contains("f1") && hit.topics.contains("t1"));
	}

	#[test]
	fn camera_zoom_pan_and_bounds_stay_inside_sky() {
		let f = CamFrame::new((1000., 600.), 1., (1000., 600.));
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
		let small = CamFrame::new((1200., 800.), 1., (600., 400.));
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
	fn the_panels_lines_say_sure_in_words_and_never_say_last_weekday() {
		assert_eq!(sure_miss_note(&sample_topic("t1", "Bayes")).as_deref(), Some("You felt sure on 1 of the misses."));
		let mut fact = sample_fact("f1", "t1", "Prior", "Initial belief.");
		assert_eq!(answer_line(&fact), "1 of 1 right");
		fact.answers[0].answered_at = Some(1_700_000_000_000);
		let line = answer_line(&fact);
		assert!(line.starts_with("1 of 1 right, last asked "), "the date reads as another day: {line}");
	}

	#[test]
	fn link_sharing_and_same_words_behave_cleanly() {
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
		let frame = CamFrame::new((w, h), scale, (sky_w, sky_h));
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

	#[test]
	fn a_flight_frames_its_topic_in_the_room_beside_a_floating_panel() {
		let (w, h) = (1392.0_f32, 780.0_f32);
		let (sky_w, sky_h) = (1600.0_f32, 900.0_f32);
		let scale = (w / sky_w).min(h / sky_h);
		let full = CamFrame::new((w, h), scale, (sky_w, sky_h));
		assert_eq!(panel_place(w, h), PanelPlace::Side);
		assert_eq!(panel_place(720., 852.), PanelPlace::Under);
		assert_eq!(panel_place(1392., 320.), PanelPlace::Alone);
		let frame = CamFrame { room: room_beside_panel(full.base_room), ..full };
		let nn = 22.0_f32;
		let z_max = top_zoom(nn, frame);
		// A topic at the sky's left edge, the middle, and the right edge all land beside the panel.
		for &(cx, cy, r) in &[(80.0_f32, 450.0_f32, 50.0_f32), (800.0, 450.0, 60.0), (1540.0, 300.0, 50.0)] {
			let cam = cam_on_topic((cx, cy), r, cy - r, 1, frame, (nn, z_max));
			let (sx, sy) = project(cam, frame).screen(cx, cy);
			assert!(sx > frame.room.x0 && sx < w, "topic at {cx} landed at x {sx}, under the panel or past the canvas ({cam:?})");
			assert!(sy > 0. && sy < h, "topic at {cy} landed at y {sy} ({cam:?})");
			// Panning back by nothing keeps the view: the clamp accepts what the flight framed.
			assert_eq!(clamp_cam(cam, frame, z_max), cam);
		}
		// The whole space stays where it was when a panel opens: home is inside both clamps.
		assert_eq!(clamp_cam(home_cam(full), frame, z_max), home_cam(full));
		// The view counts only the free room.
		let seen = view_rect(home_cam(full), frame, 0.);
		assert!(seen.x0 > 0. && (seen.x1 - sky_w / 2. - (w / 2.) / scale).abs() < 1e-2);

		// Sketched topics stay just outside near-view so topic dependency links remain lit.
		let sketched = cam_on_sketched_topic((800., 450.), 50., 1, frame, (nn, z_max));
		assert!(!is_near(pitch_of(sketched, frame, nn), sketched.z), "sketched topic flight entered near-view");
		let tiny = cam_on_sketched_topic((300., 200.), 50., 1, CamFrame::new((1400., 800.), 1.5, (600., 400.)), (22., 2.5));
		assert!(tiny.z >= 1.0 && tiny.z <= 2.5);
	}

	/// Wherever a slip goes under the picture, the tallest one leaves the picture its room.
	#[test]
	fn a_slip_under_the_picture_never_reaches_into_the_pictures_room() {
		for over_foot in 160..900 {
			let base_room = Rect { x0: 24., x1: 696., y0: 0., y1: over_foot as f32 };
			if panel_place(720., base_room.y1) == PanelPlace::Under {
				let tallest = SLIP_TOP + SLIP_TAB + SLIP_MOST;
				let picture = room_above_slip(base_room, tallest);
				assert!(picture.y1 <= base_room.y1 - tallest, "with {over_foot} over the foot the picture ends at {}, under the slip", picture.y1);
			}
		}
		assert_eq!(panel_place(720., 396.), PanelPlace::Alone, "a window 720 by 608 cannot hold both");
	}

	#[test]
	fn home_cam_and_clamp_cam_anchor_tightly_to_base_room_with_zero_slop() {
		for (w, h, pad_x, foot_h) in [(1440., 852., 32., 72.), (720., 852., 24., 116.), (1100., 752., 32., 72.)] {
			let base_room = Rect { x0: pad_x, x1: w - pad_x, y0: 0., y1: h - foot_h };
			let (sky_w, sky_h) = (1200., 700.);
			let scale = (base_room.width() / sky_w).min(base_room.height() / sky_h).min(1.);
			let frame = CamFrame { w, h, scale, sky_w, sky_h, base_room, room: base_room };
			let home = home_cam(frame);
			let proj = project(home, frame);
			let (cx, cy) = proj.screen(sky_w / 2., sky_h / 2.);
			let (bx, by) = base_room.center();
			assert!((cx - bx).abs() < 0.01 && (cy - by).abs() < 0.01, "sky center ({cx}, {cy}) missed base_room center ({bx}, {by})");
			// Zero vertical or horizontal slop at z = 1.0: any offset clamps back to exact home_cam.
			let nudged = clamp_cam(Cam { z: 1.0, x: home.x + 250., y: home.y - 250. }, frame, 4.0);
			assert!((nudged.x - home.x).abs() < 1e-3 && (nudged.y - home.y).abs() < 1e-3, "clamp_cam leaked slop: {nudged:?} vs {home:?}");
			// Opening a panel changes only `room`, never `home_cam` or Frame-0 projection.
			let with_panel = CamFrame { room: room_beside_panel(base_room), ..frame };
			assert_eq!(home_cam(with_panel), home);
			assert_eq!(project(home, with_panel), proj);
		}
	}
}
