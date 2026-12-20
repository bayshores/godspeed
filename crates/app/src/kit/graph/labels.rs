//! Constellation topic labels and hover fact tags: priority-ordered screen-space placement,
//! look-timed occlusion fades, cached line widths, and near-view fact hover tags.

use std::collections::HashMap;
use std::time::Instant;

use gpui_kit::{App, Bounds, Font, Hsla, Pixels, SharedString, TextAlign, Window, fill, point, px, size};
use gs_core::study::progress::TopicStatus;

use super::canvas_paint::{PaintState, cluster_alpha};
use super::topic_hsla;
use crate::derive::graph::Rect;
use crate::derive::graph_layout::{Cluster, MARK_W, NAME_PX};
use crate::kit::words::shape_single_line;
use crate::look::ActiveLook as _;

/// Smooth visibility fade state for one topic label.
#[derive(Clone, Copy, Debug)]
struct LabelFade {
	value: f32,
	target: f32,
	last: Instant,
}

/// Per-page cache of label occlusion fades and measured line widths so colliding labels fade
/// smoothly instead of blinking and occluded labels skip text shaping.
#[derive(Default)]
pub(crate) struct LabelCache {
	fades: HashMap<String, LabelFade>,
	widths_for: (u32, u32),
	widths: HashMap<(String, u16, bool, SharedString), f32>,
}

impl LabelCache {
	pub(crate) fn clear(&mut self) {
		self.fades.clear();
		self.widths_for = (0, 0);
		self.widths.clear();
	}

	fn sync_sky_size(&mut self, sky_size: (u32, u32)) {
		if self.widths_for != sky_size {
			self.widths_for = sky_size;
			self.widths.clear();
		}
	}

	/// Advances `topic_id`'s fade toward `wants_visible` (`1.` or `0.`) at `now` using the look's
	/// `(enter_ms, leave_ms)` durations, returning `(alpha, still_fading)`. First-seen labels start
	/// at rest so pages open with zero motion.
	fn advance_fade(&mut self, topic_id: &str, wants_visible: bool, must_show: bool, (enter_ms, leave_ms): (f32, f32), now: Instant) -> (f32, bool) {
		if must_show {
			self.fades.insert(topic_id.to_owned(), LabelFade { value: 1., target: 1., last: now });
			return (1., false);
		}
		let goal = if wants_visible { 1. } else { 0. };
		let entry = self.fades.entry(topic_id.to_owned()).or_insert(LabelFade { value: goal, target: goal, last: now });
		let was_moving = (entry.value - entry.target).abs() > 0.001;
		if !was_moving {
			entry.last = now;
			entry.target = goal;
			return (entry.value, (entry.value - entry.target).abs() > 0.001);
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
			(entry.value, false)
		} else {
			(entry.value, true)
		}
	}

	fn label_width(&mut self, k: &Cluster, font_px: f32, has_mark: bool, font: &Font, window: &Window) -> f32 {
		let key = (k.topic_id.clone(), (font_px * 2.).round() as u16, has_mark, font.family.clone());
		if let Some(&w) = self.widths.get(&key) {
			return w;
		}
		let w = k
			.text
			.iter()
			.enumerate()
			.map(|(i, line)| {
				let shaped = shape_single_line(line, px(font_px), font.clone(), Hsla::default(), window);
				f32::from(shaped.width) + if i == 0 && has_mark { MARK_W } else { 0. }
			})
			.fold(0.0f32, f32::max);
		self.widths.insert(key, w);
		w
	}
}

/// Smoothstep opacity (`0..=1`) for resting topic labels driven by live effective scale `proj.k`.
fn rest_name_zoom_alpha(k: f32) -> f32 {
	let t = ((k - 0.32) / (0.62 - 0.32)).clamp(0., 1.);
	t * t * (3. - 2. * t)
}

/// Priority-ordered, screen-space collision-faded topic labels driven by live `proj.k`.
pub(super) fn paint_cluster_names(st: &PaintState, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
	let view_w = f32::from(bounds.size.width);
	let bottom_limit = st.scene.frame.base_room.y1 - if st.note.is_some() { 40. } else { 16. };
	let rest_zoom = rest_name_zoom_alpha(st.proj.k);
	let few_matches = st.matches.as_ref().is_some_and(|m| m.topics.len() <= 8);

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

	let mut placed: Vec<Rect> = Vec::with_capacity(order.len() + 1);
	let dragged_disc = st.dragged_topic.as_deref().and_then(|id| st.scene.sky.cluster(id)).map(|dk| {
		let (dsx, dsy) = st.proj.screen(dk.cx, dk.cy);
		let sr = dk.r * st.proj.k + 4.;
		Rect { x0: dsx - sr, x1: dsx + sr, y0: dsy - sr, y1: dsy + sr }
	});
	let font_family: SharedString = cx.look().tokens.fonts.ui.into();
	let font = Font { family: font_family, ..Font::default() };
	let hover = cx.look().moves.hover;
	let fade_ms = (hover.enter.length.as_secs_f32() * 1000., hover.leave.length.as_secs_f32() * 1000.);
	let mut labels = st.labels.borrow_mut();
	labels.sync_sky_size((st.scene.sky.width.round() as u32, st.scene.sky.height.round() as u32));
	let mut any_fading = false;

	for (tier, _, _, k) in order {
		let reveal_alpha = st.reveal.name_alpha(&k.topic_id) * st.shown(&k.topic_id) * st.graph_share * st.sky_shown;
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
		let max_w = labels.label_width(k, font_px, has_mark, &font, window);

		let x0 = if tier == 2 {
			let x0 = sx - max_w / 2.;
			if x0 < 6. || x0 + max_w > view_w - 6. {
				continue;
			}
			x0
		} else {
			(sx - max_w / 2.).clamp(8., (view_w - max_w - 8.).max(8.))
		};
		let y0 = sy;
		let rect = Rect { x0, x1: x0 + max_w, y0, y1: y0 + total_h };
		let must_show = tier == 0 || (tier == 1 && few_matches);
		let blocked_by_drag = !must_show && dragged_disc.is_some_and(|d| rect.collides(d, 4., 4.));
		let wants_visible = must_show || (!blocked_by_drag && !placed.iter().any(|p| rect.collides(*p, 6., 4.)));
		if wants_visible {
			placed.push(rect);
		}
		let (fade_alpha, fading) = labels.advance_fade(&k.topic_id, wants_visible, must_show, fade_ms, st.now);
		any_fading |= fading;
		let alpha = base_alpha * fade_alpha;
		if alpha <= 0.005 {
			continue;
		}

		let tokens = &cx.look().tokens;
		let color = if tier == 0 { tokens.text.one.opacity(alpha) } else { tokens.text.two.opacity(alpha) };
		paint_cluster_label(k, (x0, y0, max_w, font_px, line_h), (alpha, has_mark, color, &font), bounds, window, cx);
	}
	drop(labels);
	if any_fading {
		crate::motion::redraw_next_frame(window);
	}
}

fn paint_cluster_label(
	k: &Cluster,
	(x0, y0, max_w, font_px, line_h): (f32, f32, f32, f32, f32),
	(alpha, has_mark, color, font): (f32, bool, Hsla, &Font),
	bounds: Bounds<Pixels>,
	window: &mut Window,
	cx: &mut App,
) {
	let shaped: Vec<_> = k.text.iter().map(|line| shape_single_line(line, px(font_px), font.clone(), color, window)).collect();
	if has_mark && let Some(first) = shaped.first() {
		let first_w = f32::from(first.width) + MARK_W;
		let mark_x = x0 + (max_w - first_w) / 2.;
		let mark_y = y0 + (line_h - 8.) / 2.;
		let sq = Bounds::new(bounds.origin + point(px(mark_x), px(mark_y)), size(px(8.), px(8.)));
		window.paint_quad(fill(sq, topic_hsla(k.status, k.rate, cx).opacity(alpha)));
		#[cfg(all(test, target_os = "macos"))]
		if alpha >= 1. {
			crate::kit::marks::note("topic", sq, topic_hsla(k.status, k.rate, cx), window);
		}
	}
	for (idx, line) in shaped.into_iter().enumerate() {
		let mark_off = if idx == 0 && has_mark { MARK_W } else { 0. };
		let line_w = f32::from(line.width) + mark_off;
		let line_x = x0 + (max_w - line_w) / 2.;
		let line_y = y0 + idx as f32 * line_h;
		let _ = line.paint(bounds.origin + point(px(line_x + mark_off), px(line_y)), px(line_h), TextAlign::Left, None, window, cx);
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
		// First frame opens at rest without asking for animation frames.
		assert_eq!(cache.advance_fade("t_a", true, false, fade_ms, t0), (1., false));
		assert_eq!(cache.advance_fade("t_b", false, false, fade_ms, t0), (0., false));

		// Occluding a visible label seconds later begins a fade instead of snapping to 0.
		let t1 = t0 + std::time::Duration::from_secs(5);
		let (a1, fading1) = cache.advance_fade("t_a", false, false, fade_ms, t1);
		assert_eq!(a1, 1.);
		assert!(fading1);

		let t2 = t1 + std::time::Duration::from_millis(50);
		let (a2, fading2) = cache.advance_fade("t_a", false, false, fade_ms, t2);
		assert!((a2 - 0.5).abs() < 0.05, "expected midpoint fade, got {a2}");
		assert!(fading2);

		let t3 = t1 + std::time::Duration::from_millis(105);
		let (a3, fading3) = cache.advance_fade("t_a", false, false, fade_ms, t3);
		assert_eq!(a3, 0.);
		assert!(!fading3);
	}
}
