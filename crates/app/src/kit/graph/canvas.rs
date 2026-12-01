//! 100% native GPUI Constellation Canvas: draws the subtle dot grid, curved topic dependency
//! edges with arrowheads, sunflower star clusters, near-view layered topic figures with
//! derivation arrows and 9x9 pixel moons, topic names, hover name tags, and Find highlights.
//! Handles pointer hover/click/drag-pan, scroll-wheel zoom, and trackpad pinch zoom directly.

use std::collections::{HashMap, HashSet};

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Font, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, PinchEvent, Pixels, Point, ScrollEvent, TestSupportExt as _, TextAlign, Window, canvas, div, fill, point, px, size};
use gs_core::study::progress::TopicStatus;

use super::reveal::ConstellationReveal;
use super::{PAGE, paint_moon, star_hsla, topic_hsla};
use crate::derive::graph::{Cam, CamFrame, FindMatches, MOON_PITCH, Proj, STAR_CAP, fact_is_lit, is_near, pitch_of, project};
use crate::derive::graph_figures::{EdgeSeg, Figures, fact_path, rest_lines, route_topic_link};
use crate::derive::graph_layout::{Cluster, MARK_W, NAME_LINE, NAME_PX, Sky, names_hidden};
use crate::kit::{ctl, focus, reg_fills};
use crate::pages::graph_keys::stop;
use crate::kit::words::shape_single_line;
use crate::look::ActiveLook as _;
use crate::pages::graph::{CachedScene, GraphModel};
use crate::records::graph::{GraphData, GraphFactRecord};

/// Snapshot of everything the canvas paint closure needs for one frame.
struct PaintState {
	sky: Sky,
	frame: CamFrame,
	proj: Proj,
	near: bool,
	moons: bool,
	figures: Figures,
	rest_edges: Vec<EdgeSeg>,
	lit_edges: Vec<EdgeSeg>,
	facts: HashMap<String, GraphFactRecord>,
	selected_topic: Option<String>,
	selected_fact: Option<String>,
	hovered_topic: Option<String>,
	hovered_fact: Option<String>,
	matches: Option<FindMatches>,
	hide_names: bool,
	note: Option<String>,
	reveal: ConstellationReveal,
}

fn build_paint_state(model: &GraphModel, data: &GraphData, scene: CachedScene, cam: Cam, note: Option<String>, reveal: ConstellationReveal, keys_in: bool) -> PaintState {
	let pitch = pitch_of(cam, scene.frame, scene.nn);
	let near = is_near(pitch, cam.z);
	let moons = near && pitch >= MOON_PITCH;
	let proj = project(cam, scene.frame);
	let rest_edges = if near { Vec::new() } else { rest_lines(&scene.sky, &data.topic_links) };
	// While the keys are in the picture, their stop is lit as the pointer lights a topic.
	let hovered_topic = model.hovered_topic.as_deref().map(str::to_owned).or_else(|| keys_in.then(|| stop(&scene.sky, model.keyed_topic.as_deref(), model.selected_topic.as_deref()).map(|k| k.topic_id.clone())).flatten());
	let lead_topic = hovered_topic.as_deref().or(model.selected_topic.as_deref());
	let lit_edges: Vec<EdgeSeg> = if near {
		Vec::new()
	} else if let Some(tid) = lead_topic {
		data.topic_links
			.iter()
			.filter(|l| l.from.as_ref() == tid || l.to.as_ref() == tid)
			.filter_map(|l| route_topic_link(&scene.sky, &l.from, &l.to))
			.collect()
	} else {
		Vec::new()
	};
	let facts: HashMap<String, GraphFactRecord> = data.facts.iter().map(|f| (f.id.to_string(), f.clone())).collect();
	PaintState {
		sky: scene.sky,
		frame: scene.frame,
		proj,
		near,
		moons,
		figures: scene.figures,
		rest_edges,
		lit_edges,
		facts,
		selected_topic: model.selected_topic.as_ref().map(|s| s.to_string()),
		selected_fact: model.selected_fact.as_ref().map(|s| s.to_string()),
		hovered_topic,
		hovered_fact: model.hovered_fact.as_ref().map(|s| s.to_string()),
		matches: model.matches.clone(),
		hide_names: names_hidden(scene.frame.scale),
		note,
		reveal,
	}
}

/// Renders the native GPUI constellation canvas filling its parent container.
pub(crate) fn constellation_canvas(
	model: &GraphModel,
	data: &GraphData,
	scene: CachedScene,
	cam: Cam,
	(note, reveal): (Option<String>, ConstellationReveal),
	window: &Window,
	cx: &App,
) -> AnyElement {
	let keys = model.page.read(cx).keys.clone();
	let paint_state = build_paint_state(model, data, scene, cam, note, reveal, focus::within(&keys, window, cx));

	let bounds_cell = model.page.read(cx).last_canvas_bounds.clone();
	let page_wheel = model.page.clone();
	let bounds_wheel = bounds_cell.clone();
	let page_pinch = model.page.clone();
	let bounds_pinch = bounds_cell.clone();
	let page_down = model.page.clone();
	let bounds_down = bounds_cell.clone();
	let page_move = model.page.clone();
	let bounds_move = bounds_cell.clone();
	let page_up = model.page.clone();
	let bounds_up = bounds_cell.clone();
	let page_keys = model.page.clone();

	div()
		.id(reg_fills(&format!("{PAGE}:canvas"), "constellation canvas fills the graph room"))
		.relative()
		.size_full()
		.bg(cx.look().tokens.surface.page)
		.overflow_hidden()
		.cursor_pointer()
		.on_scroll(move |event: &ScrollEvent, _, cx| {
			let b = bounds_wheel.get();
			let sx = f32::from(event.position.x - b.origin.x);
			let sy = f32::from(event.position.y - b.origin.y);
			let dy = f32::from(event.delta.pixel_delta(px(24.)).y);
			let pinch = event.modifiers.control || event.modifiers.platform;
			page_wheel.update(cx, |g, cx| g.wheel_zoom(dy, pinch, sx, sy, cx));
			cx.stop_propagation();
		})
		.on_pinch(move |event: &PinchEvent, _, cx| {
			let b = bounds_pinch.get();
			let sx = f32::from(event.position.x - b.origin.x);
			let sy = f32::from(event.position.y - b.origin.y);
			page_pinch.update(cx, |g, cx| g.pinch_zoom((1. + event.delta).max(0.01), sx, sy, cx));
			cx.stop_propagation();
		})
		.on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
			let b = bounds_down.get();
			let sx = f32::from(event.position.x - b.origin.x);
			let sy = f32::from(event.position.y - b.origin.y);
			page_down.update(cx, |g, _| g.pointer_down(sx, sy));
		})
		.on_mouse_move(move |event: &MouseMoveEvent, _, cx| {
			let b = bounds_move.get();
			let sx = f32::from(event.position.x - b.origin.x);
			let sy = f32::from(event.position.y - b.origin.y);
			page_move.update(cx, |g, cx| {
				if g.drag.is_some() && event.pressed_button != Some(MouseButton::Left) {
					g.cancel_drag();
				}
				if b.contains(&event.position) || g.drag.is_some() {
					g.pointer_move(sx, sy, cx);
				} else {
					g.clear_hover(cx);
				}
			});
		})
		.on_mouse_up(MouseButton::Left, move |event: &MouseUpEvent, _, cx| {
			let b = bounds_up.get();
			let sx = f32::from(event.position.x - b.origin.x);
			let sy = f32::from(event.position.y - b.origin.y);
			page_up.update(cx, |g, cx| g.pointer_up(sx, sy, cx));
		})
		.child(
			// The picture is one stop of the Tab order; its keys move between the topics.
			div()
				.id(ctl(PAGE, "topics"))
				.size_full()
				.test_support()
				.track_focus(&keys)
				.on_key_down(move |event: &KeyDownEvent, _, cx| {
					if page_keys.update(cx, |g, cx| g.key_down(event, cx)) {
						cx.stop_propagation();
					}
				})
				.child(
					canvas(
						move |bounds, _, _| {
							bounds_cell.set(bounds);
						},
						move |bounds, (), window, cx| paint_constellation(&paint_state, bounds, window, cx),
					)
					.size_full(),
				),
		)
		.test_support()
		.into_any_element()
}

fn paint_constellation(st: &PaintState, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
	let origin = bounds.origin;
	paint_dot_grid(bounds, window, cx);

	if !st.near {
		paint_topic_edges(st, origin, window, cx);
	} else {
		paint_figure_edges(st, origin, window, cx);
	}

	let active_fact = st.hovered_fact.as_deref().or(st.selected_fact.as_deref());
	let active_path: Option<(HashSet<String>, HashSet<String>)> = if st.near {
		active_fact.and_then(|fid| {
			let tid = st.sky.star(fid)?.topic_id.as_str();
			let lines = st.figures.lines.get(tid)?;
			Some(fact_path(lines, fid))
		})
	} else {
		None
	};

	for k in &st.sky.clusters {
		let base_alpha = cluster_alpha(st, k);
		let topic_alpha = base_alpha * st.reveal.cluster_alpha(&k.topic_id);
		if topic_alpha > 0.005 {
			paint_cluster_stars(st, k, StarCtx { topic_alpha, active_fact, active_path: active_path.as_ref(), bounds }, window, cx);
		}
		let name_alpha = base_alpha * st.reveal.name_alpha(&k.topic_id);
		if !k.muted && name_alpha > 0.005 {
			paint_cluster_name(st, k, name_alpha, bounds, window, cx);
		}
	}

	if let Some(hovered_id) = st.hovered_fact.as_deref()
		&& st.selected_fact.as_deref() != Some(hovered_id)
	{
		paint_fact_tag(st, hovered_id, bounds, window, cx);
	}

	if let Some(note) = &st.note {
		let tokens = &cx.look().tokens;
		let font = Font { family: tokens.fonts.ui.into(), ..Font::default() };
		let color = tokens.text.three;
		let line = shape_single_line(note, px(13.), font, color, window);
		let x = origin.x + (bounds.size.width - line.width) / 2.;
		let y = origin.y + bounds.size.height - px(28.);
		let _ = line.paint(point(x, y), px(18.), TextAlign::Left, None, window, cx);
	}
}

fn paint_dot_grid(bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
	let dot = cx.look().tokens.text.four.opacity(0.22);
	let step = 28.0f32;
	let w = f32::from(bounds.size.width);
	let h = f32::from(bounds.size.height);
	let mut y = 14.0f32;
	while y < h {
		let mut x = 14.0f32;
		while x < w {
			window.paint_quad(fill(Bounds::new(bounds.origin + point(px(x), px(y)), size(px(1.5), px(1.5))), dot));
			x += step;
		}
		y += step;
	}
}

fn cluster_alpha(st: &PaintState, k: &Cluster) -> f32 {
	if let Some(matches) = &st.matches {
		let is_picked = st.selected_topic.as_deref() == Some(k.topic_id.as_str());
		if !is_picked && !matches.topics.contains(&k.topic_id) {
			return 0.16;
		}
	}
	if let Some(lead) = st.hovered_topic.as_deref()
		&& !st.near
		&& lead != k.topic_id
		&& !st.lit_edges.iter().any(|e| e.from == k.topic_id || e.to == k.topic_id)
	{
		return 0.35;
	}
	if k.muted { 0.72 } else { 1.0 }
}

fn paint_topic_edges(st: &PaintState, origin: Point<Pixels>, window: &mut Window, cx: &App) {
	let tokens = &cx.look().tokens;
	let has_lit = !st.lit_edges.is_empty();
	let rest_color = tokens.text.four.opacity(if has_lit { 0.12 } else { 0.32 });
	for seg in &st.rest_edges {
		let progress = st.reveal.edge_progress(&seg.from, &seg.to);
		if progress > 0.005 {
			stroke_polyline_partial(&seg.pts, st.proj, origin, progress, px(1.1), rest_color, window);
		}
	}
	let lit_color = tokens.text.two.opacity(0.85);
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
	for (tid, lines) in &st.figures.lines {
		let active_path = active_fact.filter(|fid| st.sky.star(fid).is_some_and(|s| s.topic_id == *tid)).map(|fid| fact_path(lines, fid));
		for l in lines {
			let (Some(&(ax, ay)), Some(&(zx, zy))) = (st.figures.places.get(&l.from), st.figures.places.get(&l.to)) else {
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

			let lit_from = st.facts.get(&l.from).is_some_and(fact_is_lit);
			let lit_to = st.facts.get(&l.to).is_some_and(fact_is_lit);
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
}

fn paint_cluster_stars(st: &PaintState, k: &Cluster, ctx: StarCtx<'_>, window: &mut Window, cx: &App) {
	let StarCtx { topic_alpha, active_fact, active_path, bounds } = ctx;
	let origin = bounds.origin;
	let (view_w, view_h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
	let tokens = &cx.look().tokens;
	let star_side = (st.sky.s * st.proj.k).clamp(2.5, STAR_CAP);
	for star in &k.stars {
		let (lx, ly) = if st.near { st.figures.places.get(&star.id).copied().unwrap_or((star.cx, star.cy)) } else { (star.cx, star.cy) };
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
			&& let Some(fact) = st.facts.get(&star.id)
		{
			if is_picked {
				let ring = Bounds::new(center - point(px(12.), px(12.)), size(px(24.), px(24.)));
				window.paint_quad(fill(ring, tokens.surface.selected.opacity(0.95)));
			}
			paint_moon(fact, center, 18., alpha, window, cx);
		} else {
			let tone = star_hsla(star.tone, cx).opacity(alpha);
			let half = star_side / 2.;
			if is_picked {
				let halo = Bounds::new(center - point(px(half + 2.5), px(half + 2.5)), size(px(star_side + 5.), px(star_side + 5.)));
				window.paint_quad(fill(halo, tokens.text.one.opacity(0.35)));
			}
			let rect = Bounds::new(center - point(px(half), px(half)), size(px(star_side), px(star_side)));
			window.paint_quad(fill(rect, tone));
		}
	}
}

fn paint_cluster_name(st: &PaintState, k: &Cluster, alpha: f32, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
	let is_picked = st.selected_topic.as_deref() == Some(k.topic_id.as_str());
	let is_hovered = st.hovered_topic.as_deref() == Some(k.topic_id.as_str());
	let is_found = st.matches.as_ref().is_some_and(|m| m.topics.contains(&k.topic_id));
	if st.hide_names && !is_picked && !is_hovered && !is_found {
		return;
	}
	let tokens = &cx.look().tokens;
	let font_px = if st.hide_names { NAME_PX } else { (NAME_PX * st.frame.scale).clamp(11., 14.) };
	let (sx, sy) = st.proj.screen(k.cx, k.name_top);
	if sy < 12. || sy > f32::from(bounds.size.height) - 20. {
		return;
	}
	let color = if is_picked || is_hovered { tokens.text.one } else { tokens.text.two.opacity(alpha) };
	let font = Font { family: tokens.fonts.ui.into(), ..Font::default() };
	let has_mark = k.status != TopicStatus::Untested;

	for (idx, line_str) in k.text.iter().enumerate() {
		let shaped = shape_single_line(line_str, px(font_px), font.clone(), color, window);
		let mark_off = if idx == 0 && has_mark { MARK_W } else { 0. };
		let total_w = f32::from(shaped.width) + mark_off;
		let line_x = (sx - total_w / 2.).clamp(8., (f32::from(bounds.size.width) - total_w - 8.).max(8.));
		let line_y = sy + idx as f32 * NAME_LINE;
		if idx == 0 && has_mark {
			let sq = Bounds::new(bounds.origin + point(px(line_x), px(line_y + 3.5)), size(px(8.), px(8.)));
			window.paint_quad(fill(sq, topic_hsla(k.status, k.rate, cx).opacity(alpha)));
		}
		let _ = shaped.paint(bounds.origin + point(px(line_x + mark_off), px(line_y)), px(NAME_LINE), TextAlign::Left, None, window, cx);
	}
}

fn paint_fact_tag(st: &PaintState, fact_id: &str, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
	let (Some(star), Some(fact)) = (st.sky.star(fact_id), st.facts.get(fact_id)) else { return };
	let (lx, ly) = if st.near { st.figures.places.get(fact_id).copied().unwrap_or((star.cx, star.cy)) } else { (star.cx, star.cy) };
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
	let Some(&(x0, y0)) = pts.first() else { return };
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
		let _ = (x0, y0);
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
