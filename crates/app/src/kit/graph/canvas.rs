//! 100% native GPUI Constellation Canvas element: builds the per-frame paint snapshot and wires
//! pointer hover/click/drag-pan, scroll-wheel zoom, trackpad pinch zoom, and keyboard focus.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, ScrollEvent, Stateful, TestSupportExt as _, Window, canvas, div, px};

use super::PAGE;
use super::canvas_paint::{PaintState, paint_constellation};
use super::reveal::ConstellationReveal;
use crate::derive::graph::{Cam, MOON_PITCH, is_near, pitch_of, project, wheel_factor};
use crate::derive::graph_figures::{EdgeSeg, route_topic_link, route_topic_link_with_bow};
use crate::kit::{ctl, focus, reg_fills};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};
use crate::pages::graph::{CachedScene, GraphModel};
use crate::pages::graph_keys::stop;
use crate::records::graph::GraphData;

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

/// The topic the pointer is on; while the keys are in the picture, their stop, lit as the pointer
/// lights a topic.
fn hovered_topic(model: &GraphModel, scene: &CachedScene, keys: &FocusHandle, window: &Window, cx: &App) -> Option<String> {
	model.hovered_topic.as_deref().map(str::to_owned).or_else(|| {
		focus::within(keys, window, cx).then(|| stop(&scene.sky, model.keyed_topic.as_deref(), model.selected_topic.as_deref()).map(|k| k.topic_id.clone())).flatten()
	})
}

/// How far the topic under a press is pressed, 0 to 1, with that topic, kept while the press eases back.
fn press_share(pressed: Option<&str>, window: &mut Window, cx: &mut App) -> Option<(String, f32)> {
	let moves = cx.look().moves.press;
	let share = window.with_element_namespace("graph", |window| motion::pressed(pressed.is_some(), &moves, window, cx)).clamp(0., 1.);
	let topic = motion::held("graph:press-topic", pressed.map(str::to_owned), window, cx);
	topic.filter(|_| share > 0.).map(|topic| (topic, share))
}

/// The picture's box. Its pointer is the hand only over something a press picks, a topic or, close in,
/// a fact; everywhere else a press pans, and the pointer is a plain arrow.
fn canvas_box(hovered_topic: Option<&str>, hovered_fact: Option<&str>) -> Stateful<Div> {
	let canvas = div().id(reg_fills(&format!("{PAGE}:canvas"), "constellation canvas fills the graph room")).relative().size_full().overflow_hidden();
	if hovered_topic.is_some() || hovered_fact.is_some() { canvas.cursor_pointer() } else { canvas.cursor_default() }
}

/// The topic the pointer is on, how far the picture dims for it with the topic it dims for, and the
/// topic a press is on.
type Hover = (Option<String>, (f32, Option<String>), Option<(String, f32)>);

fn build_paint_state(
	model: &GraphModel,
	data: &GraphData,
	scene: Rc<CachedScene>,
	cam: Cam,
	(note, reveal, others): (Option<String>, ConstellationReveal, f32),
	(hovered_topic, (dim, dim_lead), pressed): Hover,
	cx: &App,
) -> PaintState {
	let now = cx.background_executor().now();
	let pitch = pitch_of(cam, scene.frame, scene.nn);
	let near = is_near(pitch, cam.z);
	let moons = near && pitch >= MOON_PITCH;
	let proj = project(cam, scene.frame);
	let lead_topic = dim_lead.as_deref().or(model.selected_topic.as_deref());
	let page = model.page.read(cx);
	let dragged_topic = page.drag.as_ref().filter(|d| d.moved).and_then(|d| d.cluster.as_ref()).map(|c| c.topic_id.clone());
	let labels = Rc::clone(&page.labels);
	let lit_edges: Vec<EdgeSeg> = if near {
		Vec::new()
	} else if let Some(tid) = lead_topic {
		let sky_size = (scene.sky.width.round() as u32, scene.sky.height.round() as u32);
		let mut signs_guard = page.lit_bow_signs.borrow_mut();
		if signs_guard.0 != sky_size {
			signs_guard.0 = sky_size;
			signs_guard.1.clear();
		}
		let signs = &mut signs_guard.1;
		data.topic_links
			.iter()
			.filter(|l| l.from.as_ref() == tid || l.to.as_ref() == tid)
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
	} else {
		Vec::new()
	};
	PaintState {
		scene,
		proj,
		near,
		moons,
		lit_edges,
		selected_topic: model.selected_topic.as_ref().map(|s| s.to_string()),
		selected_fact: model.selected_fact.as_ref().map(|s| s.to_string()),
		hovered_topic,
		dragged_topic,
		pressed,
		dim,
		dim_lead,
		hovered_fact: model.hovered_fact.as_ref().map(|s| s.to_string()),
		matches: model.matches.clone(),
		note,
		reveal,
		scope: model.scope.as_ref().map(|s| s.to_string()),
		others,
		space_names: model.space_names.clone(),
		now,
		labels,
	}
}

/// Renders the native GPUI constellation canvas filling its parent container.
pub(crate) fn constellation_canvas(
	model: &GraphModel,
	data: &GraphData,
	scene: Rc<CachedScene>,
	cam: Cam,
	looks: (Option<String>, ConstellationReveal, f32),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let keys = model.page.read(cx).keys.clone();
	let hovered = hovered_topic(model, &scene, &keys, window, cx);
	let dim = hover_dim(hovered.as_deref(), window, cx);
	let pressed = model.page.read(cx).drag.as_ref().and_then(|d| d.pressed.clone());
	let pressed = press_share(pressed.as_deref(), window, cx);
	let paint_state = build_paint_state(model, data, scene, cam, looks, (hovered, dim, pressed), cx);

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
	let page_out = model.page.clone();
	let bounds_up = bounds_cell.clone();
	let page_keys = model.page.clone();
	let page_bounds = model.page.clone();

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
			// The picture is one stop of the Tab order; its keys move between the topics.
			div()
				.id(ctl(PAGE, "topics"))
				.role(gpui_kit::Role::Canvas)
				.aria_label("Knowledge graph")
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
						move |bounds, window, cx| {
							let prev = bounds_cell.replace(bounds);
							if (f32::from(bounds.size.width) - f32::from(prev.size.width)).abs() > 0.5
								|| (f32::from(bounds.size.height) - f32::from(prev.size.height)).abs() > 0.5
							{
								let page = page_bounds.clone();
								window.defer(cx, move |_, cx| {
									page.update(cx, |_, cx| cx.notify());
								});
							}
						},
						move |bounds, (), window, cx| paint_constellation(&paint_state, bounds, window, cx),
					)
					.size_full(),
				),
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
