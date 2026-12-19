//! Draggable pane edge: clear at rest (Quiet draws no lines), fading in `tokens.pane_edge.hover`
//! on hover or drag. Built on `gpui_kit::base::resize_handle` with clamped width math, and keyboard
//! resizing via ArrowLeft/ArrowRight (16 pt step), Home (min), and End (max). Every pane edge
//! behaves one way: a drag is held on the pane's first width and taps the trackpad as it lands on
//! it or on a limit, and a double-click glides the width back to the first (`PaneGlide`).

use std::rc::Rc;

use gpui_kit::base::{HandleEdge, InteractiveElementExt as _, ResizeHandleContext, ResizeHandleRenderer, ResizeHandleState, resize_handle};
use gpui_kit::prelude::*;
use gpui_kit::{
	AnyElement, App, Axis, Bounds, Context, DispatchPhase, Div, DragMoveEvent, ElementId, Empty, Entity, KeyDownEvent, MouseButton, MouseExitEvent, MouseMoveEvent, Pixels, Render, SharedString, Stateful,
	TestSupportExt as _, Window, canvas, div, px,
};

use super::{ctl, focus};
use crate::derive::haptic::pane_edge_lands;
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};
use crate::os::haptic;

/// How far one Left/Right arrow press moves a pane's border (pt).
pub(crate) const KEY_STEP: f32 = 16.;

/// A resizable pane's default width and the range a drag or key press may reach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PaneBounds {
	pub(crate) initial: f32,
	pub(crate) min: f32,
	pub(crate) max: f32,
}

/// Clamps `width` to `[bounds.min, bounds.max]` and rounds to whole points.
pub(crate) fn clamp_width(width: f32, bounds: PaneBounds) -> f32 {
	width.clamp(bounds.min, bounds.max).round()
}

/// How near its first width, in points, a dragged pane edge is held at it.
const PULL: f32 = 6.;

/// The width a dragged edge takes when the pointer asks for `width`, pulled toward `rest`, the
/// pane's first width: held on it within `PULL` points of it, then let go over the next `PULL`
/// points, where the edge catches up with the pointer, so the width never jumps as the pointer
/// passes.
pub(crate) fn pulled_toward(width: f32, rest: f32) -> f32 {
	let gap = width - rest;
	let away = gap.abs();
	if away <= PULL {
		rest
	} else if away < 2. * PULL {
		rest + gap.signum() * (away - PULL) * 2.
	} else {
		width
	}
}

/// Where the pointer has to ask for the edge to be at `width`, which `pulled_toward` maps onto
/// `width`: a drag that starts at `width` starts from here, so the edge never jumps on its first
/// move.
pub(crate) fn unpulled(width: f32, rest: f32) -> f32 {
	let gap = width - rest;
	let away = gap.abs();
	if away > 0. && away < 2. * PULL { rest + gap.signum() * (PULL + away / 2.) } else { width }
}

/// Width while dragging a handle from the `start_width` the pane had as the pointer was at
/// `start_x`, held on its first width: moving the pointer right widens a pane whose edge is on its
/// right (`rightward`), and left widens one whose edge is on its left.
pub(crate) fn dragged_edge(start_width: f32, start_x: f32, x: f32, rightward: bool, bounds: PaneBounds) -> f32 {
	let moved = if rightward { x - start_x } else { start_x - x };
	clamp_width(pulled_toward(unpulled(start_width, bounds.initial) + moved, bounds.initial), bounds)
}

/// Width after a key on the handle, or `None` when `key` is not one of its keys.
/// Arrows move the border the way they point; Home and End jump to the narrowest and widest.
pub(crate) fn keyed_width(width: f32, key: &str, bounds: PaneBounds) -> Option<f32> {
	match key {
		"home" => Some(bounds.min),
		"end" => Some(bounds.max),
		"left" => Some(clamp_width(width + KEY_STEP, bounds)),
		"right" => Some(clamp_width(width - KEY_STEP, bounds)),
		_ => None,
	}
}

/// Drag payload carried from the edge handle to its enclosing container's `on_drag_move`.
#[derive(Clone, Debug)]
pub(crate) struct PaneDrag {
	pub(crate) id: SharedString,
	pub(crate) start_width: f32,
}

/// Empty drag ghost so GPUI shows no floating preview box while dragging a pane edge.
pub(crate) struct DragGhost;

impl Render for DragGhost {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		Empty
	}
}

/// Callback invoked whenever dragging, double-clicking, or pressing a key changes the pane's width.
pub(crate) type OnResize = Rc<dyn Fn(f32, &mut Window, &mut App)>;

/// Callback invoked as a drag takes the edge, so the owner ends a glide where it is drawn.
pub(crate) type OnGrab = Rc<dyn Fn(&mut App)>;

/// What a pane's edge tells its owner: a width dragged or keyed to, the first width a double-click
/// asks for (the owner glides there, with `PaneGlide`), and a drag taking the edge.
#[derive(Clone)]
pub(crate) struct PaneEdge {
	pub(crate) resize: OnResize,
	pub(crate) reset: OnResize,
	pub(crate) grab: OnGrab,
}

/// One drag of a pane's edge: where it began and which stop it last tapped on, so a landing taps
/// once however many moves follow.
#[derive(Clone)]
pub(crate) struct EdgeDrag {
	began: Entity<Option<(f32, f32)>>,
	held: Entity<Option<f32>>,
	rightward: bool,
	bounds: PaneBounds,
}

impl EdgeDrag {
	/// The drag of the edge kept under `key`; `rightward` is whether the pane lies left of its edge.
	pub(crate) fn new(key: &str, rightward: bool, bounds: PaneBounds, window: &mut Window, cx: &mut App) -> Self {
		let began = window.use_keyed_state(ElementId::Name(format!("pane-drag:{key}").into()), cx, |_, _| None);
		let held = window.use_keyed_state(ElementId::Name(format!("pane-drag-held:{key}").into()), cx, |_, _| None);
		Self { began, held, rightward, bounds }
	}

	fn stops(&self) -> [f32; 3] {
		[self.bounds.initial, self.bounds.min, self.bounds.max]
	}

	/// The edge, `width` wide, was taken with the pointer at `x`. A drag that starts on a stop
	/// holds it, and taps nothing.
	pub(crate) fn begin(&self, width: f32, x: f32, cx: &mut App) {
		let stops = self.stops();
		self.began.update(cx, |began, _| *began = Some((width, x)));
		self.held.update(cx, |held, _| *held = pane_edge_lands(None, width, stops).0);
	}

	/// The pointer is at `x`: the width the edge takes, with the trackpad's tap where it lands on a
	/// stop. `width` is what the pane had as the drag began, for a drag whose start was not seen.
	pub(crate) fn moved(&self, width: f32, x: f32, cx: &mut App) -> f32 {
		let (start_width, start_x) = match *self.began.read(cx) {
			Some(start) => start,
			None => {
				self.begin(width, x, cx);
				(width, x)
			}
		};
		let next = dragged_edge(start_width, start_x, x, self.rightward, self.bounds);
		let (held, tap) = pane_edge_lands(*self.held.read(cx), next, self.stops());
		self.held.update(cx, |slot, _| *slot = held);
		if tap {
			haptic::snap();
		}
		next
	}

	/// The button was let go.
	pub(crate) fn end(&self, cx: &mut App) {
		self.began.update(cx, |began, _| *began = None);
	}
}

/// A pane's width on its way to another on the Zen spring. The owner saves the width the glide goes
/// to as it starts; the glide is how it is drawn, as of the frame's start (`shown`), so everything
/// in a frame reads one width.
#[derive(Clone, Copy)]
pub(crate) struct PaneGlide {
	from: f32,
	to: f32,
	began: Moment,
	shown: f32,
}

impl PaneGlide {
	pub(crate) fn start(from: f32, to: f32, cx: &App) -> Self {
		Self { from, to, began: Moment::now(cx), shown: from }
	}

	/// The width as of this frame.
	pub(crate) fn shown(&self) -> f32 {
		self.shown
	}

	/// Moves the glide on for this frame, once, before anything reads the width. It says whether the
	/// width has landed, with the trackpad's tap. Under Reduce Motion it lands in its first frame.
	pub(crate) fn advance(&mut self, window: &mut Window, cx: &App) -> bool {
		let share = self.began.zen(window, cx);
		if share < 1. {
			self.shown = self.from + (self.to - self.from) * share;
			return false;
		}
		haptic::snap();
		true
	}
}

/// What `resizable_pane` needs to draw a pane with a leading draggable edge.
pub(crate) struct PaneSpec {
	pub(crate) page: &'static str,
	pub(crate) thing: SharedString,
	pub(crate) width: f32,
	pub(crate) bounds: PaneBounds,
}

/// Whether the pointer left the window since it last moved, kept for the edge `id`: a handle under
/// the pointer as it leaves stays hovered, as the window sends no last move.
pub(crate) fn pointer_left(id: &ElementId, window: &mut Window, cx: &mut App) -> Entity<bool> {
	window.use_keyed_state(ElementId::Name(format!("pane-left:{id}").into()), cx, |_, _| false)
}

/// `edge_box` keeping `left` (`pointer_left`) as the pointer leaves the window and comes back. It
/// listens on the whole window, before any element can stop the event: the handle over the box takes
/// the pointer's events.
pub(crate) fn watch_leaving(edge_box: Stateful<Div>, left: &Entity<bool>) -> Stateful<Div> {
	let left = left.clone();
	let listen = move |_: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
		let (gone, back) = (left.clone(), left.clone());
		window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
			if phase == DispatchPhase::Capture && !*gone.read(cx) {
				gone.update(cx, |left, _| *left = true);
				window.refresh();
			}
		});
		window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
			if phase == DispatchPhase::Capture && *back.read(cx) {
				back.update(cx, |left, _| *left = false);
				window.refresh();
			}
		});
	};
	edge_box.child(canvas(|_, _, _| (), listen).absolute().size_0())
}

/// Whether an edge's line shows: while it is held, or under the pointer still in the window.
pub(crate) fn edge_lit(state: ResizeHandleState, left: bool) -> bool {
	match state {
		ResizeHandleState::Idle => false,
		ResizeHandleState::Hovered => !left,
		ResizeHandleState::Pressed | ResizeHandleState::Dragging => true,
	}
}

/// Quiet's resize-handle renderer: zero line at rest, fading to `tokens.pane_edge.hover` on hover
/// or drag, sized from `tokens.pane_edge.grab`.
fn quiet_appearance(id: ElementId, left: Entity<bool>) -> ResizeHandleRenderer {
	Rc::new(move |ctx: &ResizeHandleContext, window: &mut Window, cx: &mut App| {
		let active = edge_lit(ctx.state(), *left.read(cx));
		let hover_moves = cx.look().moves.hover;
		let look = &cx.look().tokens.pane_edge;
		let (grab, rest, hover) = (look.grab, look.rest, look.hover);
		let mv = if active { hover_moves.enter } else { hover_moves.leave };
		let tone = window.with_element_namespace(id.clone(), |window| motion::to("edge-tone", if active { hover } else { rest }, mv, Travel::Tone, window, cx));
		let line = div().flex_none().rounded(px(1.)).bg(tone);
		let line = if ctx.axis() == Axis::Horizontal { line.h_full().w((grab / 3.).max(px(2.))) } else { line.w_full().h((grab / 3.).max(px(2.))) };
		Some(line.into_any_element())
	})
}

/// A pane wrapped with its leading draggable edge on the left. Dragging the edge, double-clicking
/// it (the owner glides to `spec.bounds.initial`), or focusing it with Tab and pressing
/// Left/Right/Home/End calls the `edge`'s callbacks with the clamped width.
pub(crate) fn resizable_pane(spec: PaneSpec, content: impl IntoElement, edge: PaneEdge, window: &mut Window, cx: &mut App) -> AnyElement {
	let id = ctl(spec.page, &spec.thing);
	let drag_id: SharedString = format!("{}:{}", spec.page, spec.thing).into();
	let grab = cx.look().tokens.pane_edge.grab;
	let bounds = spec.bounds;
	let width = spec.width;
	let drag = EdgeDrag::new(&format!("{}:{}", spec.page, spec.thing), false, bounds, window, cx);
	let (drag_on, drag_move, drag_drop, drag_up) = (drag.clone(), drag.clone(), drag.clone(), drag);
	let PaneEdge { resize, reset, grab: on_grab } = edge;
	let (on_key, grab_on_key) = (resize.clone(), on_grab.clone());
	let left = pointer_left(&id, window, cx);
	let handle = resize_handle(ElementId::Name(format!("pane-handle:{}:{}", spec.page, spec.thing).into()), Axis::Horizontal)
		.inside(HandleEdge::Leading)
		.with_appearance(quiet_appearance(id.clone(), left.clone()))
		.on_drag(PaneDrag { id: drag_id.clone(), start_width: width }, move |drag, _, window, cx| {
			on_grab(cx);
			drag_on.begin(drag.start_width, f32::from(window.mouse_position().x), cx);
			cx.new(|_| DragGhost)
		})
		.on_double_click(move |_, window, cx| reset(bounds.initial, window, cx));
	// Wrap the leading edge with a keyboard-focusable hit target matching `tokens.pane_edge.grab`
	// so Tab reaches it, draws Quiet's ring, and handles ArrowLeft/ArrowRight/Home/End without
	// calling `prevent_default` on left mouse-down (which would cancel the drag handle).
	let keys = focus::handle(&id, window, cx);
	let ring = focus::ring(keys.is_focused(window) && window.last_input_was_keyboard(), &id, px(3.), window, cx);
	let edge_box = watch_leaving(div().id(id), &left)
		.absolute()
		.top(px(2.))
		.left_0()
		.bottom(px(2.))
		.w(grab)
		.test_support()
		.track_focus(&keys)
		.on_key_down(move |event: &KeyDownEvent, window, cx| {
			if event.keystroke.modifiers.modified() {
				return;
			}
			if let Some(next) = keyed_width(width, event.keystroke.key.as_str(), bounds) {
				cx.stop_propagation();
				window.prevent_default();
				// A key takes the edge as a drag does, from where a glide has drawn it.
				grab_on_key(cx);
				on_key(next, window, cx);
			}
		})
		.child(handle)
		.children(ring);
	div()
		.relative()
		.w(px(width))
		.h_full()
		.flex_none()
		.on_drag_move(move |event: &DragMoveEvent<PaneDrag>, window, cx| {
			if event.drag(cx).id != drag_id {
				return;
			}
			let next = drag_move.moved(event.drag(cx).start_width, f32::from(event.event.position.x), cx);
			resize(next, window, cx);
		})
		.on_drop(move |_: &PaneDrag, _, cx| drag_drop.end(cx))
		.capture_any_mouse_up(move |event, _, cx| {
			if event.button == MouseButton::Left {
				drag_up.end(cx);
			}
		})
		.child(content)
		.child(edge_box)
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	const BOUNDS: PaneBounds = PaneBounds { initial: 360., min: 260., max: 560. };

	#[test]
	fn clamp_drag_and_keyboard_steps_match_pane_width_model() {
		assert_eq!(clamp_width(100., BOUNDS), 260.);
		assert_eq!(clamp_width(800., BOUNDS), 560.);
		assert_eq!(clamp_width(360.4, BOUNDS), 360.);
		assert_eq!(clamp_width(360.6, BOUNDS), 361.);

		// Dragging left widens a right-docked pane; dragging right narrows it.
		assert_eq!(dragged_edge(360., 1000., 940., false, BOUNDS), 420.);
		assert_eq!(dragged_edge(360., 1000., 1080., false, BOUNDS), 280.);
		assert_eq!(dragged_edge(360., 1000., 400., false, BOUNDS), 560.);
		assert_eq!(dragged_edge(360., 1000., 1500., false, BOUNDS), 260.);
		// The edge of a pane on the left widens it as the pointer moves right.
		assert_eq!(dragged_edge(360., 1000., 1060., true, BOUNDS), 420.);

		assert_eq!(keyed_width(360., "left", BOUNDS), Some(376.));
		assert_eq!(keyed_width(360., "right", BOUNDS), Some(344.));
		assert_eq!(keyed_width(360., "home", BOUNDS), Some(260.));
		assert_eq!(keyed_width(360., "end", BOUNDS), Some(560.));
		assert_eq!(keyed_width(555., "left", BOUNDS), Some(560.));
		assert_eq!(keyed_width(265., "right", BOUNDS), Some(260.));
		assert_eq!(keyed_width(360., "up", BOUNDS), None);
	}

	#[test]
	fn an_edge_is_held_on_its_first_width_and_let_go_without_a_jump() {
		assert_eq!(pulled_toward(296., 296.), 296.);
		assert_eq!(pulled_toward(301., 296.), 296.);
		assert_eq!(pulled_toward(290., 296.), 296.);
		assert_eq!(pulled_toward(310., 296.), 310., "beyond the pull the edge follows the pointer");
		assert_eq!(pulled_toward(250., 296.), 250.);
		let widths: Vec<f32> = (0..400).map(|i| pulled_toward(250. + i as f32 * 0.25, 296.)).collect();
		assert!(widths.windows(2).all(|pair| pair[1] >= pair[0] && pair[1] - pair[0] <= 0.5 + 1e-3), "a quarter point of pointer moves the edge at most half a point");
	}

	#[test]
	fn a_drag_starts_from_the_pointer_place_that_gives_the_width_it_starts_at() {
		for width in 284..=308 {
			let width = width as f32;
			assert!((pulled_toward(unpulled(width, 296.), 296.) - width).abs() < 1e-3, "{width} did not come back to itself");
		}
		// A drag that starts at 300 and moves a point right moves the edge by the pull's two points.
		let start = PaneBounds { initial: 296., min: 260., max: 520. };
		assert_eq!(dragged_edge(300., 500., 500., true, start), 300.);
		assert_eq!(dragged_edge(300., 500., 501., true, start), 302.);
		assert_eq!(dragged_edge(300., 500., 499., true, start), 298.);
		assert_eq!(dragged_edge(300., 500., 499., false, start), 302., "a pane whose edge is on the left widens as the pointer moves left");
	}
}
