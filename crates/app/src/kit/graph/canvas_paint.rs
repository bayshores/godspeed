//! Constellation canvas painter, straight on the window's background: curved topic dependency
//! edges, sunflower star clusters, near-view layered topic figures with each fact's moon, live-zoom
//! collision-culled topic labels, and hover fact tags.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::{App, Bounds, Font, Hsla, PathBuilder, Pixels, Point, TextAlign, Window, fill, point, px, size};
use gs_core::study::progress::TopicStatus;

use super::reveal::ConstellationReveal;
use super::space_names::{SpaceName, paint_space_names};
use super::{MoonInks, paint_moon, star_hsla, topic_hsla};
use crate::derive::graph::{FindMatches, Proj, Rect, STAR_CAP, fact_is_lit};
use crate::derive::graph_figures::{EdgeSeg, fact_path};
use crate::derive::graph_layout::{Cluster, MARK_W, NAME_PX};
use crate::kit::words::shape_single_line;
use crate::look::ActiveLook as _;
use crate::pages::graph::CachedScene;

/// Snapshot of everything the canvas paint closure needs for one frame.
pub(super) struct PaintState {
	pub(super) scene: Rc<CachedScene>,
	pub(super) proj: Proj,
	pub(super) near: bool,
	pub(super) moons: bool,
	pub(super) lit_edges: Vec<EdgeSeg>,
	pub(super) selected_topic: Option<String>,
	pub(super) selected_fact: Option<String>,
	pub(super) hovered_topic: Option<String>,
	/// How far the picture has dimmed around `dim_lead`, the topic the pointer is on or just left.
	pub(super) dim: f32,
	pub(super) dim_lead: Option<String>,
	pub(super) hovered_fact: Option<String>,
	pub(super) matches: Option<FindMatches>,
	pub(super) note: Option<String>,
	pub(super) reveal: ConstellationReveal,
	/// All spaces: the open space, how much of the other spaces shows, and each space's name.
	pub(super) scope: Option<String>,
	pub(super) others: f32,
	pub(super) space_names: Vec<SpaceName>,
}

/// A topic away from the one the pointer is on, fully dimmed.
const DIMMED: f32 = 0.35;

impl PaintState {
	/// How far the lit lines have come in: with the dim when the pointer lit them, whole for a pick.
	fn lit_share(&self) -> f32 {
		if self.dim_lead.is_some() { self.dim } else { 1. }
	}
}

/// Smoothstep opacity (`0..=1`) for resting topic labels driven by live effective scale `proj.k`.
fn rest_name_zoom_alpha(k: f32) -> f32 {
	let t = ((k - 0.32) / (0.62 - 0.32)).clamp(0., 1.);
	t * t * (3. - 2. * t)
}

pub(super) fn paint_constellation(st: &PaintState, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
	let origin = bounds.origin;

	if !st.near {
		paint_topic_edges(st, origin, window, cx);
	} else {
		paint_figure_edges(st, origin, window, cx);
	}

	let active_fact = st.hovered_fact.as_deref().or(st.selected_fact.as_deref());
	let active_path: Option<(HashSet<String>, HashSet<String>)> = if st.near {
		active_fact.and_then(|fid| {
			let tid = st.scene.sky.star(fid)?.topic_id.as_str();
			let lines = st.scene.figures.lines.get(tid)?;
			Some(fact_path(lines, fid))
		})
	} else {
		None
	};

	let inks = MoonInks::new(cx);
	for k in &st.scene.sky.clusters {
		let topic_alpha = cluster_alpha(st, k) * st.reveal.cluster_alpha(&k.topic_id) * st.shown(&k.topic_id);
		if topic_alpha > 0.005 {
			paint_cluster_stars(st, k, StarCtx { topic_alpha, active_fact, active_path: active_path.as_ref(), bounds, inks: &inks }, window, cx);
		}
	}

	paint_cluster_names(st, bounds, window, cx);
	paint_space_names(st, bounds, window, cx);

	if let Some(hovered_id) = st.hovered_fact.as_deref()
		&& st.selected_fact.as_deref() != Some(hovered_id)
	{
		paint_fact_tag(st, hovered_id, bounds, window, cx);
	}

	if let Some(note) = &st.note {
		let tokens = &cx.look().tokens;
		let font = Font { family: tokens.fonts.ui.into(), ..Font::default() };
		let line = shape_single_line(note, px(13.), font, tokens.text.three, window);
		let x = origin.x + (bounds.size.width - line.width) / 2.;
		let y = origin.y + bounds.size.height - px(28.);
		let _ = line.paint(point(x, y), px(18.), TextAlign::Left, None, window, cx);
	}
}

fn cluster_alpha(st: &PaintState, k: &Cluster) -> f32 {
	if let Some(matches) = &st.matches {
		let is_picked = st.selected_topic.as_deref() == Some(k.topic_id.as_str());
		if !is_picked && !matches.topics.contains(&k.topic_id) {
			return 0.16;
		}
	}
	let rest = if k.muted { 0.72 } else { 1.0 };
	if let Some(lead) = st.dim_lead.as_deref()
		&& !st.near
		&& lead != k.topic_id
		&& !st.lit_edges.iter().any(|e| e.from == k.topic_id || e.to == k.topic_id)
	{
		return rest + (DIMMED - rest) * st.dim;
	}
	rest
}

fn paint_topic_edges(st: &PaintState, origin: Point<Pixels>, window: &mut Window, cx: &App) {
	let tokens = &cx.look().tokens;
	let lit = if st.lit_edges.is_empty() { 0. } else { st.lit_share() };
	let rest_color = tokens.text.four.opacity(0.32 + (0.12 - 0.32) * lit);
	for seg in &st.scene.rest_edges {
		let progress = st.reveal.edge_progress(&seg.from, &seg.to);
		if progress > 0.005 {
			stroke_polyline_partial(&seg.pts, st.proj, origin, progress, px(1.1), rest_color.opacity(st.shown(&seg.from)), window);
		}
	}
	let lit_color = tokens.text.two.opacity(0.85 * lit);
	for seg in &st.lit_edges {
		let progress = st.reveal.edge_progress(&seg.from, &seg.to);
		if progress > 0.005 {
			stroke_polyline_partial(&seg.pts, st.proj, origin, progress, px(1.5), lit_color, window);
			if progress >= 0.99
				&& let Some(&(ex, ey)) = seg.pts.last()
			{
				let (sx, sy) = st.proj.screen(ex, ey);
				paint_arrow(origin + point(px(sx), px(sy)), seg.ux, seg.uy, 6., lit_color, window);
			}
		}
	}
}

fn paint_figure_edges(st: &PaintState, origin: Point<Pixels>, window: &mut Window, cx: &App) {
	let tokens = &cx.look().tokens;
	let active_fact = st.hovered_fact.as_deref().or(st.selected_fact.as_deref());
	for (tid, lines) in &st.scene.figures.lines {
		let shown = st.shown(tid);
		let active_path = active_fact.filter(|fid| st.scene.sky.star(fid).is_some_and(|s| s.topic_id == *tid)).map(|fid| fact_path(lines, fid));
		for l in lines {
			let (Some(&(ax, ay)), Some(&(zx, zy))) = (st.scene.figures.places.get(&l.from), st.scene.figures.places.get(&l.to)) else {
				continue;
			};
			let (sax, say) = st.proj.screen(ax, ay);
			let (szx, szy) = st.proj.screen(zx, zy);
			let dx = szx - sax;
			let dy = szy - say;
			let dist = dx.hypot(dy);
			let trim = if st.moons { 12. } else { 7. };
			if dist <= trim * 2. + 2. {
				continue;
			}
			let ux = dx / dist;
			let uy = dy / dist;
			let p0 = origin + point(px(sax + ux * trim), px(say + uy * trim));
			let p1 = origin + point(px(szx - ux * trim), px(szy - uy * trim));

			let lit_from = st.scene.facts.get(&l.from).is_some_and(fact_is_lit);
			let lit_to = st.scene.facts.get(&l.to).is_some_and(fact_is_lit);
			let mut color = match (lit_from, lit_to) {
				(true, true) => tokens.text.one.opacity(0.65),
				(true, false) | (false, true) => tokens.text.two.opacity(0.4),
				(false, false) => tokens.text.four.opacity(0.28),
			};
			let mut dashed = false;
			if let Some((needs, leads)) = &active_path {
				let on_need = (active_fact == Some(l.to.as_str()) || needs.contains(&l.to)) && needs.contains(&l.from);
				let on_lead = (active_fact == Some(l.from.as_str()) || leads.contains(&l.from)) && leads.contains(&l.to);
				if on_need {
					color = tokens.text.one.opacity(0.9);
				} else if on_lead {
					color = tokens.text.two.opacity(0.8);
					dashed = true;
				} else {
					color = color.opacity(0.18);
				}
			}
			let color = color.opacity(shown);
			if dashed {
				stroke_dashed(p0, p1, px(1.2), color, window);
			} else {
				let mut path = PathBuilder::stroke(px(1.2));
				path.move_to(p0);
				path.line_to(p1);
				if let Ok(built) = path.build() {
					window.paint_path(built, color);
				}
			}
			if st.moons {
				paint_arrow(p1, ux, uy, 5., color, window);
			}
		}
	}
}

struct StarCtx<'a> {
	topic_alpha: f32,
	active_fact: Option<&'a str>,
	active_path: Option<&'a (HashSet<String>, HashSet<String>)>,
	bounds: Bounds<Pixels>,
	inks: &'a MoonInks,
}

fn paint_cluster_stars(st: &PaintState, k: &Cluster, ctx: StarCtx<'_>, window: &mut Window, cx: &App) {
	let StarCtx { topic_alpha, active_fact, active_path, bounds, inks } = ctx;
	let origin = bounds.origin;
	let (view_w, view_h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
	let tokens = &cx.look().tokens;
	let star_side = (st.scene.sky.s * st.proj.k).clamp(2.5, STAR_CAP);
	for star in &k.stars {
		let (lx, ly) = if st.near { st.scene.figures.places.get(&star.id).copied().unwrap_or((star.cx, star.cy)) } else { (star.cx, star.cy) };
		let (sx, sy) = st.proj.screen(lx, ly);
		if sx < -24. || sx > view_w + 24. || sy < -24. || sy > view_h + 24. {
			continue;
		}
		let mut alpha = topic_alpha;
		if let Some(matches) = &st.matches
			&& !matches.facts.contains(&star.id)
		{
			alpha = alpha.min(0.2);
		}
		if let Some((needs, leads)) = active_path
			&& active_fact != Some(star.id.as_str())
			&& !needs.contains(&star.id)
			&& !leads.contains(&star.id)
		{
			alpha *= 0.25;
		}
		let is_picked = st.selected_fact.as_deref() == Some(star.id.as_str()) || st.hovered_fact.as_deref() == Some(star.id.as_str());
		let center = origin + point(px(sx), px(sy));

		if st.moons
			&& let Some(fact) = st.scene.facts.get(&star.id)
		{
			if is_picked {
				let ring = Bounds::new(center - point(px(12.), px(12.)), size(px(24.), px(24.)));
				window.paint_quad(fill(ring, tokens.surface.selected.opacity(0.95)).corner_radii(px(12.)));
			}
			paint_moon(fact, center, 18., alpha, inks, window);
		} else {
			let tone = star_hsla(star.tone, cx).opacity(alpha);
			let half = star_side / 2.;
			if is_picked {
				let halo = Bounds::new(center - point(px(half + 2.5), px(half + 2.5)), size(px(star_side + 5.), px(star_side + 5.)));
				window.paint_quad(fill(halo, tokens.text.one.opacity(0.35)));
			}
			let rect = Bounds::new(center - point(px(half), px(half)), size(px(star_side), px(star_side)));
			window.paint_quad(fill(rect, tone));
			#[cfg(all(test, target_os = "macos"))]
			if alpha >= 1. {
				crate::kit::marks::note("star", rect, tone, window);
			}
		}
	}
}

/// Priority-ordered, screen-space collision-culled topic labels driven by live `proj.k`.
fn paint_cluster_names(st: &PaintState, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
	let view_w = f32::from(bounds.size.width);
	let view_h = f32::from(bounds.size.height);
	let bottom_limit = view_h - if st.note.is_some() { 40. } else { 16. };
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

	let mut placed: Vec<Rect> = Vec::with_capacity(order.len());
	let font_family: gpui_kit::SharedString = cx.look().tokens.fonts.ui.into();
	let font = Font { family: font_family, ..Font::default() };

	for (tier, _, _, k) in order {
		let reveal_alpha = st.reveal.name_alpha(&k.topic_id) * st.shown(&k.topic_id);
		let alpha = if tier <= 1 { reveal_alpha } else { cluster_alpha(st, k) * reveal_alpha * rest_zoom };
		if alpha <= 0.005 {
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

		let tokens = &cx.look().tokens;
		let color = if tier == 0 { tokens.text.one.opacity(alpha) } else { tokens.text.two.opacity(alpha) };
		let has_mark = k.status != TopicStatus::Untested;
		let shaped: Vec<_> = k.text.iter().map(|line| shape_single_line(line, px(font_px), font.clone(), color, window)).collect();
		let max_w = shaped
			.iter()
			.enumerate()
			.map(|(i, s)| f32::from(s.width) + if i == 0 && has_mark { MARK_W } else { 0. })
			.fold(0.0f32, f32::max);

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
		if !must_show && placed.iter().any(|p| rect.collides(*p, 6., 4.)) {
			continue;
		}
		placed.push(rect);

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
}

fn paint_fact_tag(st: &PaintState, fact_id: &str, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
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
	let h = f32::from(bounds.size.height);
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

fn stroke_polyline_partial(pts: &[(f32, f32)], proj: Proj, origin: Point<Pixels>, progress: f32, width: Pixels, color: Hsla, window: &mut Window) {
	if pts.is_empty() {
		return;
	}
	let screen: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| proj.screen(x, y)).collect();
	let mut path = PathBuilder::stroke(width);
	path.move_to(origin + point(px(screen[0].0), px(screen[0].1)));
	if progress >= 0.999 {
		for &(sx, sy) in &screen[1..] {
			path.line_to(origin + point(px(sx), px(sy)));
		}
	} else {
		let total: f32 = screen.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum();
		let mut remain = total * progress.clamp(0., 1.);
		for seg in screen.windows(2) {
			let len = (seg[1].0 - seg[0].0).hypot(seg[1].1 - seg[0].1);
			if remain >= len {
				path.line_to(origin + point(px(seg[1].0), px(seg[1].1)));
				remain -= len;
			} else if len > 0.001 {
				let t = (remain / len).clamp(0., 1.);
				path.line_to(origin + point(px(seg[0].0 + (seg[1].0 - seg[0].0) * t), px(seg[0].1 + (seg[1].1 - seg[0].1) * t)));
				break;
			}
		}
	}
	if let Ok(built) = path.build() {
		window.paint_path(built, color);
	}
}

fn stroke_dashed(p0: Point<Pixels>, p1: Point<Pixels>, width: Pixels, color: Hsla, window: &mut Window) {
	let dx = f32::from(p1.x - p0.x);
	let dy = f32::from(p1.y - p0.y);
	let len = dx.hypot(dy);
	if len < 1. {
		return;
	}
	let (ux, uy) = (dx / len, dy / len);
	let mut at = 0.0f32;
	while at < len {
		let end = (at + 4.).min(len);
		let mut path = PathBuilder::stroke(width);
		path.move_to(p0 + point(px(ux * at), px(uy * at)));
		path.line_to(p0 + point(px(ux * end), px(uy * end)));
		if let Ok(built) = path.build() {
			window.paint_path(built, color);
		}
		at += 8.;
	}
}

fn paint_arrow(tip: Point<Pixels>, ux: f32, uy: f32, size_px: f32, color: Hsla, window: &mut Window) {
	let back_x = -ux * size_px;
	let back_y = -uy * size_px;
	let side_x = -uy * size_px * 0.55;
	let side_y = ux * size_px * 0.55;
	let mut path = PathBuilder::fill();
	path.move_to(tip);
	path.line_to(tip + point(px(back_x + side_x), px(back_y + side_y)));
	path.line_to(tip + point(px(back_x - side_x), px(back_y - side_y)));
	path.close();
	if let Ok(built) = path.build() {
		window.paint_path(built, color);
	}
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
}
