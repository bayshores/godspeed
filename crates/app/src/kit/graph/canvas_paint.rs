//! Constellation canvas painter, straight on the window's background: curved topic dependency
//! edges, sunflower star clusters (fading smoothly with `graph_share` across `RevealSky` /
//! `CoverSky`, with active lesson topics and links highlighted when opened from a lesson), and
//! near-view layered topic figures with each fact's moon.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::{App, Bounds, ContentMask, Font, Hsla, PathBuilder, Pixels, Point, TextAlign, Window, fill, point, px, size};

use super::labels::{LabelCache, paint_cluster_names, paint_fact_tag};
use super::reveal::ConstellationReveal;
use super::space_names::{SpaceName, paint_space_names};
use super::{MoonInks, paint_moon, star_hsla};
use crate::derive::graph::{FindMatches, Proj, STAR_CAP, fact_is_lit};
use crate::derive::graph_figures::{EdgeSeg, fact_path};
use crate::derive::graph_layout::{Cluster, StarTone};
use crate::derive::space_sky::SkyHighlight;
use crate::kit::press;
use crate::kit::words::shape_single_line;
use crate::look::ActiveLook as _;
use crate::look::derive_theme::ensure_contrast;
use crate::look::tint;
use crate::pages::graph::CachedScene;

/// Snapshot of everything the canvas paint closure needs for one frame.
pub(super) struct PaintState {
	pub(super) scene: Rc<CachedScene>,
	pub(super) proj: Proj,
	pub(super) near: bool,
	pub(super) moons: bool,
	pub(super) lit_edges: Vec<EdgeSeg>,
	pub(super) active_lesson_edges: Rc<Vec<EdgeSeg>>,
	pub(super) selected_topic: Option<String>,
	pub(super) selected_fact: Option<String>,
	pub(super) hovered_topic: Option<String>,
	pub(super) dragged_topic: Option<String>,
	/// The topic a press is on and how far it is pressed, as a key is: squeezed a little and turned whiter.
	pub(super) pressed: Option<(String, f32)>,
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
	pub(super) now: Instant,
	pub(super) labels: Rc<RefCell<LabelCache>>,
	/// 0.0 when covered by panels, 1.0 in full Graph mode.
	pub(super) graph_share: f32,
	/// Live lesson active and completed topics highlighted when opened from a lesson.
	pub(super) lesson_highlight: Rc<SkyHighlight>,
}

/// A topic away from the one the pointer is on, fully dimmed.
const DIMMED: f32 = 0.35;
/// A link between two topics at rest in Graph mode, as a share of the faintest words' color.
const REST_LINK_ALPHA: f32 = 0.32;
/// How much shows of a topic Find did not match.
const UNFOUND: f32 = 0.16;

/// How much of the topic `topic_id` shows while Find holds `matches`: all of it when it matches or
/// is `picked`.
fn find_fade(matches: Option<&FindMatches>, picked: Option<&str>, topic_id: &str) -> f32 {
	let off = matches.is_some_and(|matches| picked != Some(topic_id) && !matches.topics.contains(topic_id));
	if off { UNFOUND } else { 1. }
}

/// How much of the line between the topics `from` and `to` shows while Find holds `matches`: as much
/// as the fainter of the two.
fn line_find_fade(matches: Option<&FindMatches>, picked: Option<&str>, (from, to): (&str, &str)) -> f32 {
	find_fade(matches, picked, from).min(find_fade(matches, picked, to))
}

impl PaintState {
	fn line_find_fade(&self, line: &EdgeSeg) -> f32 {
		line_find_fade(self.matches.as_ref(), self.selected_topic.as_deref(), (&line.from, &line.to))
	}

	/// How far the lit lines have come in: with the dim when the pointer lit them, whole for a pick.
	fn lit_share(&self) -> f32 {
		if self.dim_lead.is_some() { self.dim } else { 1. }
	}
}

pub(super) fn paint_constellation(st: &PaintState, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
	if st.graph_share <= 0.005 {
		return;
	}
	let origin = bounds.origin;
	let tokens = &cx.look().tokens;
	let active_star = ensure_contrast(tokens.active_spot, &[tokens.page()], 3.05, tokens.page());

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
	// The foot's words and see-through keys lie on the page itself, so the marks end where it starts.
	let over_foot = Bounds::new(origin, size(bounds.size.width, px(st.scene.frame.base_room.y1)));
	window.with_content_mask(Some(ContentMask { bounds: over_foot }), |window| {
		if !st.near {
			paint_topic_edges(st, origin, active_star, window, cx);
		} else {
			paint_figure_edges(st, origin, window, cx);
		}
		window.paint_layer(|window| {
			for k in &st.scene.sky.clusters {
				let ctx = StarCtx { active_fact, active_path: active_path.as_ref(), bounds: over_foot, inks: &inks, active_star };
				paint_cluster_stars(st, k, ctx, window, cx);
			}
		});
	});

	paint_cluster_names(st, bounds, window, cx);
	paint_space_names(st, bounds, window, cx);

	if st.graph_share >= 0.5
		&& let Some(hovered_id) = st.hovered_fact.as_deref()
		&& st.selected_fact.as_deref() != Some(hovered_id)
		&& st.scene.sky.star(hovered_id).is_none_or(|star| !st.scene.sketched_topics.contains(&star.topic_id))
	{
		paint_fact_tag(st, hovered_id, bounds, window, cx);
	}

	if let Some(note) = &st.note {
		let tokens = &cx.look().tokens;
		let font = Font { family: tokens.fonts.ui.into(), ..Font::default() };
		let line = shape_single_line(note, px(13.), font, tokens.text.three.opacity(st.graph_share), window);
		let x = origin.x + (bounds.size.width - line.width) / 2.;
		let y = origin.y + px(st.scene.frame.base_room.y1 - 28.);
		let _ = line.paint(point(x, y), px(18.), TextAlign::Left, None, window, cx);
	}
}

pub(super) fn cluster_alpha(st: &PaintState, k: &Cluster) -> f32 {
	let found = find_fade(st.matches.as_ref(), st.selected_topic.as_deref(), &k.topic_id);
	if found < 1. {
		return found;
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

fn paint_topic_edges(st: &PaintState, origin: Point<Pixels>, active_star: Hsla, window: &mut Window, cx: &App) {
	let tokens = &cx.look().tokens;
	let lit = if st.lit_edges.is_empty() { 0. } else { st.lit_share() };
	let rest_color = tokens.text.four.opacity((REST_LINK_ALPHA + (0.12 - REST_LINK_ALPHA) * lit) * st.graph_share);
	for seg in &st.scene.rest_edges {
		let progress = st.reveal.edge_progress(&seg.from, &seg.to);
		if progress > 0.005 {
			stroke_polyline_partial(&seg.pts, st.proj, origin, progress, px(1.1), rest_color.opacity(st.shown(&seg.from) * st.line_find_fade(seg)), window);
		}
	}
	if !st.active_lesson_edges.is_empty() {
		let active_color = tint::mix(tokens.text.two, active_star, 0.55).opacity(0.48 * (1. - 0.5 * lit) * st.graph_share);
		for seg in st.active_lesson_edges.iter() {
			let progress = st.reveal.edge_progress(&seg.from, &seg.to);
			if progress > 0.005 {
				stroke_polyline_partial(&seg.pts, st.proj, origin, progress, px(1.3), active_color.opacity(st.line_find_fade(seg)), window);
			}
		}
	}
	if lit > 0.005 {
		let lit_color = tokens.text.two.opacity(0.85 * lit * st.graph_share);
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
}

fn paint_figure_edges(st: &PaintState, origin: Point<Pixels>, window: &mut Window, cx: &App) {
	let tokens = &cx.look().tokens;
	let active_fact = st.hovered_fact.as_deref().or(st.selected_fact.as_deref());
	let overall = st.graph_share;
	for (tid, lines) in &st.scene.figures.lines {
		let shown = st.shown(tid) * overall * find_fade(st.matches.as_ref(), st.selected_topic.as_deref(), tid);
		if shown <= 0.005 {
			continue;
		}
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
	active_fact: Option<&'a str>,
	active_path: Option<&'a (HashSet<String>, HashSet<String>)>,
	bounds: Bounds<Pixels>,
	inks: &'a MoonInks,
	active_star: Hsla,
}

fn paint_cluster_stars(st: &PaintState, k: &Cluster, ctx: StarCtx<'_>, window: &mut Window, cx: &App) {
	let StarCtx { active_fact, active_path, bounds, inks, active_star } = ctx;
	let is_active = st.lesson_highlight.active.contains(&k.topic_id);
	let is_done = !is_active && st.lesson_highlight.done.contains(&k.topic_id);
	let topic_alpha = cluster_alpha(st, k) * st.reveal.cluster_alpha(&k.topic_id) * st.shown(&k.topic_id) * st.graph_share;
	if topic_alpha <= 0.005 {
		return;
	}

	let origin = bounds.origin;
	let (view_w, view_h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
	let tokens = &cx.look().tokens;
	let press = st.pressed.as_ref().filter(|(id, _)| !st.near && *id == k.topic_id).map_or(0., |&(_, share)| share);
	let squeeze = press::scale(press, cx).of(2. * k.r * st.proj.k);
	let white = press::white(press, cx).a;
	let active_scale = if is_active && !st.near { 1.18 } else { 1. };
	let hub = st.proj.screen(k.cx, k.cy);
	let star_side = (st.scene.sky.s * st.proj.k).clamp(2.5, STAR_CAP) * squeeze * active_scale;
	let studied_tone = star_hsla(StarTone::Studied, cx);

	for star in &k.stars {
		let (lx, ly) = if st.near { st.scene.figures.places.get(&star.id).copied().unwrap_or((star.cx, star.cy)) } else { (star.cx, star.cy) };
		let (sx, sy) = st.proj.screen(lx, ly);
		let (sx, sy) = (hub.0 + (sx - hub.0) * squeeze, hub.1 + (sy - hub.1) * squeeze);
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
		if alpha <= 0.005 {
			continue;
		}
		let is_picked = st.selected_fact.as_deref() == Some(star.id.as_str()) || st.hovered_fact.as_deref() == Some(star.id.as_str());
		let center = origin + point(px(sx), px(sy));

		if st.moons
			&& !st.scene.sketched_topics.contains(&k.topic_id)
			&& let Some(fact) = st.scene.facts.get(&star.id)
		{
			if is_picked {
				let ring = Bounds::new(center - point(px(12.), px(12.)), size(px(24.), px(24.)));
				window.paint_quad(fill(ring, tokens.surface.selected.opacity(0.95)).corner_radii(px(12.)));
			}
			paint_moon(fact, center, 18., alpha, inks, window);
		} else {
			let tone = star_tone_for(star.tone, (is_active, is_done), (active_star, studied_tone), white, alpha, cx);
			let half = star_side / 2.;
			if is_picked {
				let halo = Bounds::new(center - point(px(half + 2.5), px(half + 2.5)), size(px(star_side + 5.), px(star_side + 5.)));
				window.paint_quad(fill(halo, tokens.text.one.opacity(0.35)));
			}
			paint_star(center, star_side, tone, alpha >= 1. && st.graph_share >= 0.999, window);
		}
	}
}

fn star_tone_for(
	tone: StarTone,
	(is_active, is_done): (bool, bool),
	(active_star, studied_tone): (Hsla, Hsla),
	white: f32,
	alpha: f32,
	cx: &App,
) -> Hsla {
	let base_tone = if is_active {
		active_star
	} else if is_done && tone == StarTone::NotStudied {
		studied_tone
	} else {
		star_hsla(tone, cx)
	};
	base_tone.opacity(alpha).blend(gpui_kit::white().opacity(white * alpha))
}

/// A fact's star, a square `side` across at `center` in `tone`. One drawn `whole`, at full
/// strength in Graph mode, is noted for the looks sweep's marks floor.
fn paint_star(center: Point<Pixels>, side: f32, tone: Hsla, whole: bool, window: &mut Window) {
	let half = side / 2.;
	let rect = Bounds::new(center - point(px(half), px(half)), size(px(side), px(side)));
	window.paint_quad(fill(rect, tone));
	#[cfg(all(test, target_os = "macos"))]
	if whole {
		crate::kit::marks::note("star", rect, tone, window);
	}
	#[cfg(not(all(test, target_os = "macos")))]
	let _ = whole;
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
	fn a_line_shows_under_find_as_much_as_the_fainter_topic_at_its_ends() {
		let found = FindMatches { topics: HashSet::from(["bayes".to_owned(), "basics".to_owned()]), facts: HashSet::new() };
		assert_eq!(line_find_fade(None, None, ("bayes", "limits")), 1., "with Find shut every line shows");
		assert_eq!(line_find_fade(Some(&found), None, ("bayes", "basics")), 1.);
		assert_eq!(line_find_fade(Some(&found), None, ("bayes", "limits")), UNFOUND);
		assert_eq!(line_find_fade(Some(&found), Some("limits"), ("bayes", "limits")), 1., "the picked topic shows as a found one does");
	}
}
