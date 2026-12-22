//! The page in small while it is magnified, with a box on the part shown, in the page's bottom left
//! corner. A press or drag on it moves the shown part there.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::ElementExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, ElementId, Entity, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, TestSupportExt as _, Window, div, px};

use super::{Camera, Room, shown_part};
use crate::frame::Frame;
use crate::kit::{pixel, reg};
use crate::look::ActiveLook as _;

/// The map's longer side, in points.
const SIDE: f32 = 128.;
/// From the page's corner to the map's frame.
const INSET: f32 = 16.;
/// From the map's frame to the map.
const PAD: f32 = 6.;

/// The map at `opacity`, or nothing at 100%.
pub(crate) fn mini_map(cam: Camera, room: Room, opacity: f32, frame: &Entity<Frame>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if cam.zoom <= 1. || room.w <= 0. || room.h <= 0. {
		return None;
	}
	let (w, h) = if room.w >= room.h { (SIDE, SIDE * room.h / room.w) } else { (SIDE * room.w / room.h, SIDE) };
	let part = shown_part(cam, room);
	let tokens = &cx.look().tokens;
	let (frame_fill, page_fill, part_fill) = (tokens.menu.fill, tokens.surface.well, tokens.text.one.opacity(0.25));
	let dragging = window.use_keyed_state(ElementId::Name("magnifier:map-drag".into()), cx, |_, _| false);
	let held = *dragging.read(cx);
	let map_bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));

	// The shown part's middle goes to where the map was pressed.
	let go_to = {
		let (frame, map_bounds) = (frame.clone(), map_bounds.clone());
		move |at: Point<Pixels>, cx: &mut App| {
			let b = map_bounds.get();
			let share = |from: Pixels, along: Pixels| (f32::from(from) / f32::from(along)).clamp(0., 1.);
			let (fx, fy) = (share(at.x - b.origin.x, b.size.width), share(at.y - b.origin.y, b.size.height));
			frame.update(cx, |frame, cx| frame.center_page(fx, fy, cx));
		}
	};
	let (go_down, go_move) = (go_to.clone(), go_to);
	let (drag_down, drag_move, drag_up) = (dragging.clone(), dragging.clone(), dragging);
	let set = |drag: &Entity<bool>, on: bool, cx: &mut App| {
		drag.update(cx, |held, cx| {
			if *held != on {
				*held = on;
				cx.notify();
			}
		});
	};

	let map = div()
		.id(reg("magnifier:mini-map"))
		.relative()
		.w(px(w))
		.h(px(h))
		.opacity(opacity)
		.bg(page_fill)
		.when(held, |map| map.cursor_grabbing())
		.when(!held, |map| map.cursor_grab())
		.on_prepaint(move |bounds, _, _| map_bounds.set(bounds))
		.on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
			set(&drag_down, true, cx);
			go_down(event.position, cx);
		})
		.on_mouse_move(move |event: &MouseMoveEvent, _, cx: &mut App| {
			if !*drag_move.read(cx) {
				return;
			}
			if event.pressed_button == Some(MouseButton::Left) {
				go_move(event.position, cx);
			} else {
				set(&drag_move, false, cx);
			}
		})
		.on_mouse_up(MouseButton::Left, move |_: &MouseUpEvent, _, cx| set(&drag_up, false, cx))
		.child(div().absolute().left(px(part.x * w)).top(px(part.y * h)).w(px(part.w * w)).h(px(part.h * h)).bg(part_fill))
		.test_support();
	Some(div().absolute().bottom(px(INSET)).left(px(INSET)).p(px(PAD)).child(pixel::popup_backdrop_at(frame_fill, opacity, cx)).child(map).into_any_element())
}
