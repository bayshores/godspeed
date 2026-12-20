//! 100% native GPUI Constellation Canvas element: builds the per-frame paint snapshot for both
//! ambient mode (behind space panels: star hover glow + click to open Graph only) and interactive
//! Graph mode (pan, zoom, cluster drag, pinch, and keyboard focus).

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{
	AnyElement, App, Div, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, ScrollEvent, Stateful, TestSupportExt as _, Window, canvas, div, px,
};

use super::PAGE;
use super::canvas_paint::{PaintState, paint_constellation};
use super::reveal::ConstellationReveal;
use crate::derive::graph::{Cam, MOON_PITCH, is_near, pitch_of, project, wheel_factor};
use crate::derive::graph_figures::{EdgeSeg, route_topic_link, route_topic_link_with_bow};
use crate::derive::space_sky::SkyHighlight;
use crate::kit::{ctl, focus, press, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::moves::{Curve, Move};
use crate::motion::{self, Travel};
use crate::pages::graph::{CachedScene, GraphModel};
use crate::pages::graph_keys::stop;
use crate::records::graph::GraphData;

/// Per-frame presentation parameters for the unified Space Sky / Graph canvas.
pub(crate) struct CanvasView {
	pub(crate) note: Option<String>,
	pub(crate) reveal: ConstellationReveal,
	pub(crate) others: f32,
	/// 0.0 in ambient mode behind floating panels, 1.0 in full Graph mode.
	pub(crate) graph_share: f32,
	/// Overall sky visibility (0.0..=1.0, used for space switches and non-space fades).
	pub(crate) sky_shown: f32,
	/// True in Graph mode (binds pan, zoom, drag, pinch, keyboard, and Tab focus).
	pub(crate) interactive: bool,
	/// Cached live lesson active and completed topics highlighted while on a space lesson.
	pub(crate) lesson_highlight: Rc<SkyHighlight>,
}

/// How far the picture dims around the topic the pointer or the keys are on, on the hover tone, and
/// that topic, kept while the dim fades after they leave it.
fn hover_dim(hovered: Option<&str>, window: &mut Window, cx: &mut App) -> (f32, Option<String>) {
	let tone = cx.look().moves.hover;
	let mv = if hovered.is_some() { tone.enter } else { tone.leave };
	let share = motion::to("graph:hover-dim", if hovered.is_some() { 1. } else { 0. }, mv, Travel::Tone, window, cx).clamp(0., 1.);
	let kept = window.use_keyed_state("graph:hover-dim-topic", cx, |_, _| None::<String>);
	if let Some(topic) = hovered
		&& kept.read(cx).as_deref() != Some(topic)
	{
		kept.update(cx, |kept, _| *kept = Some(topic.to_owned()));
	}
	let lead = (share > 0.).then(|| kept.read(cx).clone()).flatten();
	(share, lead)
}

/// Smooth ambient hover lift (`0.0..=1.0`) for the hovered outer star cluster only.
fn ambient_hover_lift(hovered: Option<&str>, window: &mut Window, cx: &mut App) -> Option<(String, f32)> {
	let mv = Move::ms(180, Curve::EASE);
	let share = motion::to("sky:ambient-hover", if hovered.is_some() { 1. } else { 0. }, mv, Travel::Tone, window, cx).clamp(0., 1.);
	let topic = motion::held("sky:ambient-hover-topic", hovered.map(str::to_owned), window, cx);
	topic.filter(|_| share > 0.005).map(|t| (t, share))
}

/// The topic the pointer is on; while the keys are in the picture, their stop, lit as the pointer
/// lights a topic.
fn hovered_topic(model: &GraphModel, scene: &CachedScene, keys: &FocusHandle, window: &Window, cx: &App) -> Option<String> {
	model.hovered_topic.as_deref().map(str::to_owned).or_else(|| {
		focus::within(keys, window, cx).then(|| stop(&scene.sky, model.keyed_topic.as_deref(), model.selected_topic.as_deref()).map(|k| k.topic_id.clone())).flatten()
	})
}

/// How far the topic under a press is pressed, 0 to 1, with that topic, kept while the press eases back.
fn press_share(pressed: Option<&str>, window: &mut Window, cx: &mut App) -> Option<(String, f32)> {
	let share = window.with_element_namespace("graph", |window| press::amount(pressed.is_some(), window, cx));
	let topic = motion::held("graph:press-topic", pressed.map(str::to_owned), window, cx);
	topic.filter(|_| share > 0.).map(|topic| (topic, share))
}

/// The picture's box. Its pointer is the hand only over something a press picks, a topic or, close in,
/// a fact; everywhere else it stays a plain arrow.
fn canvas_box(hovered_topic: Option<&str>, hovered_fact: Option<&str>) -> Stateful<Div> {
	let canvas = div().id(reg_fills(&format!("{PAGE}:canvas"), "constellation canvas fills the page area")).relative().size_full().overflow_hidden();
	if hovered_topic.is_some() || hovered_fact.is_some() { canvas.cursor_pointer() } else { canvas.cursor_default() }
}

type Hover = (Option<String>, (f32, Option<String>), Option<(String, f32)>, Option<(String, f32)>);

fn route_edges_touching(
	data: &GraphData,
	scene: &CachedScene,
	lit_bow_signs: &std::cell::RefCell<crate::pages::graph::BowSignCache>,
	matches_edge: impl Fn(&str, &str) -> bool,
) -> Vec<EdgeSeg> {
	let sky_size = (scene.sky.width.round() as u32, scene.sky.height.round() as u32);
	let mut signs_guard = lit_bow_signs.borrow_mut();
	if signs_guard.0 != sky_size {
		signs_guard.0 = sky_size;
		signs_guard.1.clear();
	}
	let signs = &mut signs_guard.1;
	data.topic_links
		.iter()
		.filter(|l| matches_edge(l.from.as_ref(), l.to.as_ref()))
		.filter_map(|l| {
			if let Some(rest) = scene.rest_edges.iter().find(|e| e.from == l.from.as_ref() && e.to == l.to.as_ref()) {
				return Some(rest.clone());
			}
			let key = (l.from.to_string(), l.to.to_string());
			if let Some(&bow_sign) = signs.get(&key) {
				route_topic_link_with_bow(&scene.sky, &l.from, &l.to, bow_sign)
			} else {
				let seg = route_topic_link(&scene.sky, &l.from, &l.to)?;
				signs.insert(key, seg.bow_sign);
				Some(seg)
			}
		})
		.collect()
}

fn cached_active_lesson_edges(
	model: &GraphModel,
	data: &GraphData,
	data_version: u64,
	scene: &CachedScene,
	highlight: &Rc<SkyHighlight>,
	window: &mut Window,
	cx: &mut App,
) -> Rc<Vec<EdgeSeg>> {
	if highlight.active.is_empty() {
		return Rc::default();
	}
	type Key = (u64, u32, u32, Rc<SkyHighlight>);
	let sky_size = (scene.sky.width.round() as u32, scene.sky.height.round() as u32);
	let cache = window.use_keyed_state("sky:active-edges", cx, |_, _| None::<(Key, Rc<Vec<EdgeSeg>>)>);
	if let Some(((ver, sw, sh, prev_hi), edges)) = cache.read(cx).as_ref()
		&& *ver == data_version
		&& (*sw, *sh) == sky_size
		&& (Rc::ptr_eq(prev_hi, highlight) || prev_hi.active == highlight.active)
	{
		return Rc::clone(edges);
	}
	let active = &highlight.active;
	let routed = Rc::new(route_edges_touching(data, scene, &model.page.read(cx).lit_bow_signs, |from, to| active.contains(from) || active.contains(to)));
	cache.update(cx, |slot, _| *slot = Some(((data_version, sky_size.0, sky_size.1, Rc::clone(highlight)), Rc::clone(&routed))));
	routed
}

fn build_paint_state(
	(model, data): (&GraphModel, &GraphData),
	(scene, cam): (Rc<CachedScene>, Cam),
	view: CanvasView,
	(hovered_topic, (dim, dim_lead), pressed, ambient_hover): Hover,
	window: &mut Window,
	cx: &mut App,
) -> PaintState {
	let now = cx.background_executor().now();
	let pitch = pitch_of(cam, scene.frame, scene.nn);
	let near = view.graph_share > 0.005 && is_near(pitch, cam.z);
	let moons = near && pitch >= MOON_PITCH;
	let proj = project(cam, scene.frame);
	let lead_topic = if view.graph_share > 0.005 { dim_lead.as_deref().or(model.selected_topic.as_deref()) } else { None };
	let (data_version, dragged_topic, labels, lit_edges, need_active) = {
		let page = model.page.read(cx);
		let dragged_topic = if view.interactive {
			page.drag.as_ref().filter(|d| d.moved).and_then(|d| d.cluster.as_ref()).map(|c| c.topic_id.clone())
		} else {
			None
		};
		let lit_edges = if !near && let Some(tid) = lead_topic {
			route_edges_touching(data, &scene, &page.lit_bow_signs, |from, to| from == tid || to == tid)
		} else {
			Vec::new()
		};
		let need_active = !near && view.graph_share < 0.995 && !view.lesson_highlight.active.is_empty();
		(page.data_version, dragged_topic, Rc::clone(&page.labels), lit_edges, need_active)
	};
	let active_lesson_edges = if need_active {
		cached_active_lesson_edges(model, data, data_version, &scene, &view.lesson_highlight, window, cx)
	} else {
		Rc::default()
	};
	PaintState {
		scene,
		proj,
		near,
		moons,
		lit_edges,
		active_lesson_edges,
		selected_topic: model.selected_topic.as_ref().map(|s| s.to_string()),
		selected_fact: model.selected_fact.as_ref().map(|s| s.to_string()),
		hovered_topic,
		dragged_topic,
		pressed,
		dim,
		dim_lead,
		hovered_fact: if view.interactive { model.hovered_fact.as_ref().map(|s| s.to_string()) } else { None },
		matches: if view.graph_share > 0.005 { model.matches.clone() } else { None },
		note: view.note,
		reveal: view.reveal,
		scope: model.scope.as_ref().map(|s| s.to_string()),
		others: view.others,
		space_names: model.space_names.clone(),
		now,
		labels,
		graph_share: view.graph_share,
		sky_shown: view.sky_shown,
		lesson_highlight: view.lesson_highlight,
		ambient_hover,
	}
}

/// Renders the native GPUI constellation canvas filling its parent container.
pub(crate) fn constellation_canvas(
	model: &GraphModel,
	data: &GraphData,
	scene: Rc<CachedScene>,
	cam: Cam,
	view: CanvasView,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let interactive = view.interactive;
	let keys = model.page.read(cx).keys.clone();
	let (hovered, dim, pressed, ambient_hover) = if interactive {
		let hovered = hovered_topic(model, &scene, &keys, window, cx);
		let dim = hover_dim(hovered.as_deref(), window, cx);
		let pressed = model.page.read(cx).drag.as_ref().and_then(|d| d.pressed.clone());
		let pressed = press_share(pressed.as_deref(), window, cx);
		(hovered, dim, pressed, None)
	} else {
		let lift = ambient_hover_lift(model.hovered_topic.as_deref(), window, cx);
		(None, (0., None), None, lift)
	};
	let paint_state = build_paint_state((model, data), (scene, cam), view, (hovered, dim, pressed, ambient_hover), window, cx);
	let bounds_cell = model.page.read(cx).last_canvas_bounds.clone();

	if !interactive {
		return ambient_canvas(model, paint_state, bounds_cell);
	}
	interactive_canvas(model, keys, paint_state, bounds_cell)
}

fn ambient_canvas(model: &GraphModel, paint_state: PaintState, bounds_cell: Rc<std::cell::Cell<gpui_kit::Bounds<gpui_kit::Pixels>>>) -> AnyElement {
	let page_move = model.page.clone();
	let bounds_move = bounds_cell.clone();
	let page_leave = model.page.clone();
	let page_down = model.page.clone();
	let bounds_down = bounds_cell.clone();
	let page_up = model.page.clone();
	let bounds_up = bounds_cell.clone();
	let page_out = model.page.clone();

	canvas_box(model.hovered_topic.as_deref(), None)
		.on_mouse_move(move |event: &MouseMoveEvent, _, cx| {
			let b = bounds_move.get();
			let sx = f32::from(event.position.x - b.origin.x);
			let sy = f32::from(event.position.y - b.origin.y);
			page_move.update(cx, |g, cx| {
				if b.contains(&event.position) {
					g.ambient_pointer_move(sx, sy, cx);
				} else {
					g.ambient_clear_hover(cx);
				}
			});
		})
		.on_hover(move |over, _, cx| {
			if !*over {
				page_leave.update(cx, |g, cx| g.ambient_clear_hover(cx));
			}
		})
		.on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
			let b = bounds_down.get();
			let sx = f32::from(event.position.x - b.origin.x);
			let sy = f32::from(event.position.y - b.origin.y);
			page_down.update(cx, |g, _| g.ambient_pointer_down(sx, sy));
		})
		.on_mouse_up(MouseButton::Left, move |event: &MouseUpEvent, _, cx| {
			let b = bounds_up.get();
			let sx = f32::from(event.position.x - b.origin.x);
			let sy = f32::from(event.position.y - b.origin.y);
			page_up.update(cx, |g, cx| g.ambient_pointer_up(sx, sy, cx));
		})
		.on_mouse_up_out(MouseButton::Left, move |_, _, cx| {
			page_out.update(cx, |g, cx| g.ambient_clear_hover(cx));
		})
		.child(
			canvas(
				move |bounds, _, _| {
					bounds_cell.replace(bounds);
				},
				move |bounds, (), window, cx| paint_constellation(&paint_state, bounds, window, cx),
			)
			.size_full(),
		)
		.test_support()
		.into_any_element()
}

fn interactive_canvas(
	model: &GraphModel,
	keys: FocusHandle,
	paint_state: PaintState,
	bounds_cell: Rc<std::cell::Cell<gpui_kit::Bounds<gpui_kit::Pixels>>>,
) -> AnyElement {
	let page_wheel = model.page.clone();
	let bounds_wheel = bounds_cell.clone();
	let page_pinch = model.page.clone();
	let bounds_pinch = bounds_cell.clone();
	let page_down = model.page.clone();
	let bounds_down = bounds_cell.clone();
	let page_move = model.page.clone();
	let bounds_move = bounds_cell.clone();
	let page_leave = model.page.clone();
	let page_up = model.page.clone();
	let page_out = model.page.clone();
	let bounds_up = bounds_cell.clone();
	let page_keys = model.page.clone();

	canvas_box(model.hovered_topic.as_deref(), model.hovered_fact.as_deref())
		.on_scroll(move |event: &ScrollEvent, _, cx| {
			let b = bounds_wheel.get();
			let sx = f32::from(event.position.x - b.origin.x);
			let sy = f32::from(event.position.y - b.origin.y);
			let dy = f32::from(event.delta.pixel_delta(px(24.)).y);
			let pinch = event.modifiers.control || event.modifiers.platform;
			page_wheel.update(cx, |g, cx| g.zoom_by(wheel_factor(dy, pinch), sx, sy, cx));
			cx.stop_propagation();
		})
		.on_pinch(move |event: &PinchEvent, _, cx| {
			let b = bounds_pinch.get();
			let sx = f32::from(event.position.x - b.origin.x);
			let sy = f32::from(event.position.y - b.origin.y);
			page_pinch.update(cx, |g, cx| g.zoom_by((1. + event.delta).max(0.01), sx, sy, cx));
			cx.stop_propagation();
		})
		.on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
			let b = bounds_down.get();
			let sx = f32::from(event.position.x - b.origin.x);
			let sy = f32::from(event.position.y - b.origin.y);
			page_down.update(cx, |g, cx| g.pointer_down(sx, sy, cx));
		})
		.on_mouse_move(move |event: &MouseMoveEvent, _, cx| {
			let b = bounds_move.get();
			let sx = f32::from(event.position.x - b.origin.x);
			let sy = f32::from(event.position.y - b.origin.y);
			page_move.update(cx, |g, cx| {
				if g.drag.is_some() && event.pressed_button != Some(MouseButton::Left) {
					g.cancel_drag(cx);
				}
				if b.contains(&event.position) || g.drag.is_some() {
					g.pointer_move(sx, sy, cx);
				} else {
					g.clear_hover(cx);
				}
			});
		})
		.on_hover(move |over, _, cx| {
			if !*over {
				page_leave.update(cx, |g, cx| {
					if g.drag.is_none() {
						g.clear_hover(cx);
					}
				});
			}
		})
		.on_mouse_up(MouseButton::Left, move |event: &MouseUpEvent, _, cx| {
			let b = bounds_up.get();
			let sx = f32::from(event.position.x - b.origin.x);
			let sy = f32::from(event.position.y - b.origin.y);
			page_up.update(cx, |g, cx| g.pointer_up(sx, sy, cx));
		})
		// A press let go past the picture ends there and then, as a key's does.
		.on_mouse_up_out(MouseButton::Left, move |_, _, cx| {
			page_out.update(cx, |g, cx| g.cancel_drag(cx));
		})
		.child(
			canvas(
				move |bounds, _, _| {
					bounds_cell.replace(bounds);
				},
				move |bounds, (), window, cx| paint_constellation(&paint_state, bounds, window, cx),
			)
			.absolute()
			.inset_0()
			.size_full(),
		)
		.child(
			// Inset 3 pt from the full-bleed canvas edges so the 2 pt focus ring stays inside the window.
			div()
				.id(ctl(PAGE, "topics"))
				.role(gpui_kit::Role::Canvas)
				.aria_label("Knowledge graph")
				.absolute()
				.inset(px(3.))
				.test_support()
				.track_focus(&keys)
				.on_key_down(move |event: &KeyDownEvent, _, cx| {
					if page_keys.update(cx, |g, cx| g.key_down(event, cx)) {
						cx.stop_propagation();
					}
				}),
		)
		.test_support()
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use gpui_kit::{CursorStyle, Styled as _};

	use super::canvas_box;

	#[test]
	fn the_pointer_is_a_hand_over_a_pick_and_an_arrow_elsewhere() {
		let cursor = |topic, fact| canvas_box(topic, fact).style().mouse_cursor;
		assert_eq!(cursor(Some("t"), None), Some(CursorStyle::PointingHand));
		assert_eq!(cursor(None, Some("f")), Some(CursorStyle::PointingHand));
		assert_eq!(cursor(None, None), Some(CursorStyle::Arrow));
	}
}
