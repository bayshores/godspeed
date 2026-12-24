//! Constellation topic labels and hover fact tags: priority-ordered screen-space placement,
//! look-timed occlusion fades, cached line widths, and near-view fact hover tags.

use std::collections::HashMap;
use std::time::Instant;

use gpui_kit::{App, Bounds, Font, Hsla, Pixels, SharedString, TextAlign, Window, fill, point, px, size};
use gs_core::study::progress::TopicStatus;

use super::canvas_paint::{PaintState, cluster_alpha};
use super::TopicInks;
use crate::derive::graph::Rect;
use crate::derive::graph_layout::{Cluster, MARK_W, NAME_PX, NameSide};
use crate::kit::words::shape_single_line;
use crate::look::ActiveLook as _;

/// The room a name needs on every side of the box under its squares, past what it needs to stay
/// there, before it comes back from over them: a name at the edge of its room does not flip
/// between the two.
const SIDE_SLACK: f32 = 8.;

/// Smooth visibility fade state for one topic label.
#[derive(Clone, Copy, Debug)]
struct LabelFade {
	value: f32,
	target: f32,
	side: NameSide,
	last: Instant,
}

/// Per-page cache of label occlusion fades and measured line widths so colliding labels fade
/// smoothly instead of blinking and occluded labels skip text shaping, and of where each name was
/// drawn, which is where it takes the pointer.
#[derive(Default)]
pub(crate) struct LabelCache {
	fades: HashMap<String, LabelFade>,
	widths_for: (u32, u32),
	reaches: HashMap<(String, u16, bool, SharedString), (f32, f32)>,
	/// Where the last frame drew each name, in the picture. A name it did not draw has none.
	boxes: HashMap<String, Rect>,
}

impl LabelCache {
	pub(crate) fn clear(&mut self) {
		self.fades.clear();
		self.widths_for = (0, 0);
		self.reaches.clear();
		self.boxes.clear();
	}

	fn sync_sky_size(&mut self, sky_size: (u32, u32)) {
		if self.widths_for != sky_size {
			self.widths_for = sky_size;
			self.reaches.clear();
		}
	}

	/// Where in the picture `topic_id`'s name is drawn, none while it is not.
	pub(crate) fn drawn_box(&self, topic_id: &str) -> Option<Rect> {
		self.boxes.get(topic_id).copied()
	}

	/// The side of its squares `topic_id`'s name is drawn on, none while it is hidden.
	fn shown_side(&self, topic_id: &str) -> Option<NameSide> {
		self.fades.get(topic_id).filter(|fade| fade.value > 0.001).map(|fade| fade.side)
	}

	/// Advances `topic_id`'s fade toward its place `wanted` (`None` hides it) at `now` using the
	/// look's `(enter_ms, leave_ms)` durations, returning `(alpha, side drawn on, still_fading)`.
	/// A name changing sides fades out where it is, then in on the other side. First-seen labels
	/// start at rest so pages open with zero motion.
	fn advance_fade(&mut self, topic_id: &str, wanted: Option<NameSide>, must_show: bool, (enter_ms, leave_ms): (f32, f32), now: Instant) -> (f32, NameSide, bool) {
		let first = if wanted.is_some() { 1. } else { 0. };
		let entry = self.fades.entry(topic_id.to_owned()).or_insert(LabelFade { value: first, target: first, side: wanted.unwrap_or_default(), last: now });
		if let Some(side) = wanted
			&& entry.value <= 0.001
		{
			entry.side = side;
		}
		let stays = wanted == Some(entry.side);
		if must_show && stays {
			*entry = LabelFade { value: 1., target: 1., last: now, ..*entry };
			return (1., entry.side, false);
		}
		let goal = if stays { 1. } else { 0. };
		let was_moving = (entry.value - entry.target).abs() > 0.001;
		if !was_moving {
			entry.last = now;
			entry.target = goal;
			return (entry.value, entry.side, (entry.value - entry.target).abs() > 0.001);
		}
		let dt_ms = now.saturating_duration_since(entry.last).as_secs_f32() * 1000.;
		entry.last = now;
		entry.target = goal;
		let dur_ms = if entry.value < entry.target { enter_ms } else { leave_ms };
		let step = if dur_ms <= 0. { 1. } else { (dt_ms / dur_ms).clamp(0., 1.) };
		if entry.value < entry.target {
			entry.value = (entry.value + step).min(entry.target);
		} else {
			entry.value = (entry.value - step).max(entry.target);
		}
		if (entry.value - entry.target).abs() <= 0.001 {
			entry.value = entry.target;
			// Faded out to change sides, it still has to come in on the other one.
			(entry.value, entry.side, wanted.is_some() && !stays)
		} else {
			(entry.value, entry.side, true)
		}
	}

	/// `name_reach` of `k`'s name, its lines measured once at each size.
	fn label_reach(&mut self, k: &Cluster, font_px: f32, has_mark: bool, font: &Font, window: &Window) -> (f32, f32) {
		let key = (k.topic_id.clone(), (font_px * 2.).round() as u16, has_mark, font.family.clone());
		if let Some(&reach) = self.reaches.get(&key) {
			return reach;
		}
		let widths = k.text.iter().map(|line| f32::from(shape_single_line(line, px(font_px), font.clone(), Hsla::default(), window).width));
		let reach = name_reach(widths, has_mark);
		self.reaches.insert(key, reach);
		reach
	}
}

/// How far a name whose lines are `widths` wide reaches left and right of its middle: the words of
/// every line are centered on it, and the status square hangs left of the first line's.
fn name_reach(widths: impl Iterator<Item = f32>, has_mark: bool) -> (f32, f32) {
	widths.enumerate().fold((0.0f32, 0.0f32), |(left, right), (i, w)| {
		let mark = if i == 0 && has_mark { MARK_W } else { 0. };
		(left.max(w / 2. + mark), right.max(w / 2.))
	})
}

/// The side of its squares a name goes on, `None` when neither has room. `free` tells whether a side
/// has room with so many points to spare. A name stays under its squares while it can, and one
/// over them comes back only once there is room to spare under them, and never while it
/// `must_show`: the name under the pointer does not move away from it.
fn pick_side(shown: Option<NameSide>, must_show: bool, free: impl Fn(NameSide, f32) -> bool) -> Option<NameSide> {
	use NameSide::{Above, Below};
	if shown == Some(Above) && free(Above, 0.) && (must_show || !free(Below, SIDE_SLACK)) {
		Some(Above)
	} else if free(Below, 0.) {
		Some(Below)
	} else if free(Above, 0.) {
		Some(Above)
	} else {
		must_show.then_some(Below)
	}
}

/// Smoothstep opacity (`0..=1`) for resting topic labels driven by live effective scale `proj.k`.
fn rest_name_zoom_alpha(k: f32) -> f32 {
	let t = ((k - 0.32) / (0.62 - 0.32)).clamp(0., 1.);
	t * t * (3. - 2. * t)
}

/// The box around `k`'s squares on screen.
fn disc_box(st: &PaintState, k: &Cluster) -> Rect {
	let (sx, sy) = st.proj.screen(k.cx, k.cy);
	let sr = k.r * st.proj.k + 4.;
	Rect { x0: sx - sr, x1: sx + sr, y0: sy - sr, y1: sy + sr }
}

/// Whether a name at `at`, over `k`'s squares, is inside the picture and off every other topic's
/// squares. Close in there is never room: a topic's figure reaches past its disc.
fn room_above(st: &PaintState, k: &Cluster, at: Rect) -> bool {
	!st.near && at.y0 >= st.names_top(&k.topic_id) && !st.scene.sky.clusters.iter().any(|other| other.topic_id != k.topic_id && at.collides(disc_box(st, other), 0., 0.))
}

/// The topics to name, the first to take their room first, each with its tier: the picked and the
/// pointed at (0), found by Find (1), then the rest (2).
fn names_in_order(st: &PaintState, rest_zoom: f32) -> Vec<(u8, bool, usize, &Cluster)> {
	let mut order: Vec<(u8, bool, usize, &Cluster)> = st
		.scene
		.sky
		.clusters
		.iter()
		.filter(|k| !k.muted && !k.text.is_empty())
		.filter_map(|k| {
			let picked = st.selected_topic.as_deref() == Some(k.topic_id.as_str());
			let hovered = st.hovered_topic.as_deref() == Some(k.topic_id.as_str());
			let found = st.matches.as_ref().is_some_and(|m| m.topics.contains(&k.topic_id));
			let tier = if picked || hovered {
				0
			} else if found {
				1
			} else {
				if rest_zoom <= 0.005 {
					return None;
				}
				2
			};
			Some((tier, k.status == TopicStatus::Untested, k.stars.len(), k))
		})
		.collect();

	order.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then_with(|| b.2.cmp(&a.2)).then_with(|| a.3.topic_id.cmp(&b.3.topic_id)));
	order
}

/// Priority-ordered, screen-space collision-faded topic labels driven by live `proj.k`.
pub(super) fn paint_cluster_names(st: &PaintState, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
	let view_w = f32::from(bounds.size.width);
	let bottom_limit = st.scene.frame.base_room.y1 - if st.note.is_some() { 40. } else { 16. };
	let rest_zoom = rest_name_zoom_alpha(st.proj.k);
	let few_matches = st.matches.as_ref().is_some_and(|m| m.topics.len() <= 8);
	let order = names_in_order(st, rest_zoom);

	let mut placed: Vec<Rect> = Vec::with_capacity(order.len() + 1);
	let dragged_disc = st.dragged_topic.as_deref().and_then(|id| st.scene.sky.cluster(id)).map(|k| disc_box(st, k));
	let font_family: SharedString = cx.look().tokens.fonts.ui.into();
	let font = Font { family: font_family, ..Font::default() };
	let hover = cx.look().moves.hover;
	let fade_ms = (hover.enter.length.as_secs_f32() * 1000., hover.leave.length.as_secs_f32() * 1000.);
	let mut labels = st.labels.borrow_mut();
	labels.sync_sky_size((st.scene.sky.width.round() as u32, st.scene.sky.height.round() as u32));
	labels.boxes.clear();
	let inks = TopicInks::new(cx);
	let mut any_fading = false;

	for (tier, _, _, k) in order {
		let reveal_alpha = st.reveal.name_alpha(&k.topic_id) * st.shown(&k.topic_id) * st.graph_share;
		let base_alpha = if tier <= 1 { reveal_alpha } else { cluster_alpha(st, k) * reveal_alpha * rest_zoom };
		if base_alpha <= 0.005 {
			continue;
		}
		let raw_px = if tier <= 1 { (NAME_PX * st.proj.k).clamp(NAME_PX, 14.) } else { (NAME_PX * st.proj.k).clamp(11., 14.) };
		let font_px = (raw_px * 2.).round() * 0.5;
		let line_h = (font_px * 1.3).round().max(15.);
		let total_h = k.text.len() as f32 * line_h;
		let (sx, disc_bot) = st.proj.screen(k.cx, k.cy + k.r);
		let (_, raw_y) = st.proj.screen(k.cx, k.name_top);
		let sy = raw_y.max(disc_bot + 5.);
		let est_half = (k.text_w * (font_px / NAME_PX)) * 0.5 + 16.;
		if sy < 8. || sy + total_h > bottom_limit {
			continue;
		}
		if tier == 2 {
			if sx + est_half < 6. || sx - est_half > view_w - 6. {
				continue;
			}
		} else if sx + est_half < -40. || sx - est_half > view_w + 40. {
			continue;
		}

		let has_mark = k.status != TopicStatus::Untested;
		let (left, right) = labels.label_reach(k, font_px, has_mark, &font, window);

		let x0 = if tier == 2 {
			if sx - left < 6. || sx + right > view_w - 6. {
				continue;
			}
			sx - left
		} else {
			(sx - left).clamp(8., (view_w - left - right - 8.).max(8.))
		};
		let below = Rect { x0, x1: x0 + left + right, y0: sy, y1: sy + total_h };
		let hub_y = st.proj.screen(k.cx, k.cy).1;
		let must_show = tier == 0 || (tier == 1 && few_matches);
		let dragged = dragged_disc.filter(|_| !must_show);
		let free = |side: NameSide, spare: f32| {
			let at = side.place(below, hub_y);
			let clear = !placed.iter().any(|p| at.collides(*p, 6. + spare, 4. + spare)) && !dragged.is_some_and(|d| at.collides(d, 4. + spare, 4. + spare));
			clear && (side == NameSide::Below || room_above(st, k, at))
		};
		let wanted = pick_side(labels.shown_side(&k.topic_id), must_show, free);
		if let Some(side) = wanted {
			placed.push(side.place(below, hub_y));
		}
		let (fade_alpha, side, fading) = labels.advance_fade(&k.topic_id, wanted, must_show, fade_ms, st.now);
		any_fading |= fading;
		let alpha = base_alpha * fade_alpha;
		if alpha <= 0.005 {
			continue;
		}

		let drawn = side.place(below, hub_y);
		labels.boxes.insert(k.topic_id.clone(), drawn);
		let tokens = &cx.look().tokens;
		let color = if tier == 0 { tokens.text.one.opacity(alpha) } else { tokens.text.two.opacity(alpha) };
		paint_cluster_label(k, (x0 + left, drawn.y0, font_px, line_h), (alpha, has_mark.then(|| inks.of(k.status, k.rate)), color, &font), bounds, window, cx);
	}
	drop(labels);
	if any_fading {
		crate::motion::redraw_next_frame(window);
	}
}

/// Paints `k`'s name from `y0` down, the words of its lines centered on `mid_x`, with its status
/// square in the color `mark` before the first.
fn paint_cluster_label(
	k: &Cluster,
	(mid_x, y0, font_px, line_h): (f32, f32, f32, f32),
	(alpha, mark, color, font): (f32, Option<Hsla>, Hsla, &Font),
	bounds: Bounds<Pixels>,
	window: &mut Window,
	cx: &mut App,
) {
	let shaped: Vec<_> = k.text.iter().map(|line| shape_single_line(line, px(font_px), font.clone(), color, window)).collect();
	if let Some(mark) = mark
		&& let Some(first) = shaped.first()
	{
		let mark_x = mid_x - f32::from(first.width) / 2. - MARK_W;
		let mark_y = y0 + (line_h - 8.) / 2.;
		let sq = Bounds::new(bounds.origin + point(px(mark_x), px(mark_y)), size(px(8.), px(8.)));
		window.paint_quad(fill(sq, mark.opacity(alpha)));
		#[cfg(all(test, target_os = "macos"))]
		if alpha >= 1. {
			crate::kit::marks::note("topic", sq, mark, window);
		}
	}
	for (idx, line) in shaped.into_iter().enumerate() {
		let line_x = mid_x - f32::from(line.width) / 2.;
		let line_y = y0 + idx as f32 * line_h;
		let _ = line.paint(bounds.origin + point(px(line_x), px(line_y)), px(line_h), TextAlign::Left, None, window, cx);
	}
}

pub(super) fn paint_fact_tag(st: &PaintState, fact_id: &str, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
	let (Some(star), Some(fact)) = (st.scene.sky.star(fact_id), st.scene.facts.get(fact_id)) else { return };
	let (lx, ly) = if st.near { st.scene.figures.places.get(fact_id).copied().unwrap_or((star.cx, star.cy)) } else { (star.cx, star.cy) };
	let (sx, sy) = st.proj.screen(lx, ly);
	let tokens = &cx.look().tokens;
	let mut label = fact.name.to_string();
	if label.chars().count() > 44 {
		label = format!("{}…", label.chars().take(43).collect::<String>());
	}
	let font = Font { family: tokens.fonts.ui.into(), ..Font::default() };
	let shaped = shape_single_line(&label, px(12.5), font, tokens.bar.ink, window);
	let tag_w = f32::from(shaped.width) + 16.;
	let tag_h = 24.0f32;
	let w = f32::from(bounds.size.width);
	let h = st.scene.frame.base_room.y1;
	let left = if sx + 14. + tag_w <= w - 8. {
		sx + 14.
	} else if sx - 14. - tag_w >= 8. {
		sx - 14. - tag_w
	} else {
		(sx - tag_w / 2.).clamp(8., (w - tag_w - 8.).max(8.))
	};
	let top = (sy - tag_h / 2.).clamp(8., (h - tag_h - 8.).max(8.));
	let bg = Bounds::new(bounds.origin + point(px(left), px(top)), size(px(tag_w), px(tag_h)));
	let border = Bounds::new(bounds.origin + point(px(left - 1.), px(top - 1.)), size(px(tag_w + 2.), px(tag_h + 2.)));
	window.paint_quad(fill(border, tokens.bar.rim));
	window.paint_quad(fill(bg, tokens.bar.fill));
	let _ = shaped.paint(bounds.origin + point(px(left + 8.), px(top + 4.)), px(16.), TextAlign::Left, None, window, cx);
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn rest_label_fade_is_smooth_and_monotone() {
		assert_eq!(rest_name_zoom_alpha(0.20), 0.);
		assert_eq!(rest_name_zoom_alpha(0.32), 0.);
		let mid = rest_name_zoom_alpha(0.47);
		assert!(mid > 0.4 && mid < 0.6, "midpoint should be smooth: {mid}");
		assert!(rest_name_zoom_alpha(0.55) > mid);
		assert_eq!(rest_name_zoom_alpha(0.62), 1.);
		assert_eq!(rest_name_zoom_alpha(1.50), 1.);
	}

	#[test]
	fn label_boxes_detect_margin_collisions() {
		let a = Rect { x0: 100., x1: 180., y0: 50., y1: 68. };
		let touch = Rect { x0: 184., x1: 240., y0: 50., y1: 68. };
		let clear = Rect { x0: 190., x1: 240., y0: 50., y1: 68. };
		assert!(a.collides(touch, 6., 4.));
		assert!(!a.collides(clear, 6., 4.));
	}

	#[test]
	fn label_fade_starts_at_rest_and_fades_smoothly_on_occlusion() {
		let mut cache = LabelCache::default();
		let t0 = Instant::now();
		let fade_ms = (100., 100.);
		let below = NameSide::Below;
		// First frame opens at rest without asking for animation frames.
		assert_eq!(cache.advance_fade("t_a", Some(below), false, fade_ms, t0), (1., below, false));
		assert_eq!(cache.advance_fade("t_b", None, false, fade_ms, t0), (0., below, false));

		// Occluding a visible label seconds later begins a fade instead of snapping to 0.
		let t1 = t0 + std::time::Duration::from_secs(5);
		let (a1, _, fading1) = cache.advance_fade("t_a", None, false, fade_ms, t1);
		assert_eq!(a1, 1.);
		assert!(fading1);

		let t2 = t1 + std::time::Duration::from_millis(50);
		let (a2, _, fading2) = cache.advance_fade("t_a", None, false, fade_ms, t2);
		assert!((a2 - 0.5).abs() < 0.05, "expected midpoint fade, got {a2}");
		assert!(fading2);

		let t3 = t1 + std::time::Duration::from_millis(105);
		let (a3, _, fading3) = cache.advance_fade("t_a", None, false, fade_ms, t3);
		assert_eq!(a3, 0.);
		assert!(!fading3);
	}

	#[test]
	fn a_name_changing_sides_fades_out_where_it_is_then_in_on_the_other_side() {
		let mut cache = LabelCache::default();
		let t0 = Instant::now();
		cache.advance_fade("t_a", Some(NameSide::Below), false, (100., 100.), t0);
		let mut seen = Vec::new();
		for frame in 1..60u64 {
			let step = cache.advance_fade("t_a", Some(NameSide::Above), false, (100., 100.), t0 + std::time::Duration::from_millis(frame * 10));
			seen.push(step);
			if !step.2 {
				break;
			}
		}
		assert_eq!(seen.last(), Some(&(1., NameSide::Above, false)), "the name did not arrive on the other side: {seen:?}");
		let turned = seen.iter().position(|(_, side, _)| *side == NameSide::Above).unwrap();
		assert!(seen[turned].0 <= 0.001 && seen[turned - 1].0 <= 0.001, "the name jumped sides while it showed: {seen:?}");
	}

	#[test]
	fn a_name_goes_over_its_squares_when_the_room_under_them_is_taken_and_does_not_flip_back_and_forth() {
		use NameSide::{Above, Below};
		// `spare` is the room under the squares past what the name needs, negative when it is taken.
		let pick = |shown, must_show, spare: f32, above: bool| pick_side(shown, must_show, move |side, more| if side == Below { spare >= more } else { above });
		assert_eq!(pick(None, false, 20., true), Some(Below));
		assert_eq!(pick(Some(Below), false, -1., true), Some(Above));
		assert_eq!(pick(Some(Below), false, -1., false), None);
		// At the edge of its room, a name stays on the side it is on.
		assert_eq!(pick(Some(Above), false, 1., true), Some(Above));
		assert_eq!(pick(Some(Below), false, 1., true), Some(Below));
		assert_eq!(pick(Some(Above), false, SIDE_SLACK, true), Some(Below));
		// The name under the pointer stays where it is, and always shows.
		assert_eq!(pick(Some(Above), true, 20., true), Some(Above));
		assert_eq!(pick(Some(Below), true, -1., false), Some(Below));
	}

	#[test]
	fn the_status_square_hangs_left_of_words_centered_on_one_middle() {
		assert_eq!(name_reach([80., 60.].into_iter(), true), (40. + MARK_W, 40.));
		assert_eq!(name_reach([40., 100.].into_iter(), true), (50., 50.));
		assert_eq!(name_reach([80.].into_iter(), false), (40., 40.));
	}
}
