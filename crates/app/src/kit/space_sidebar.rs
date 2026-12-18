//! A space's sidebar: one glass panel at the window's left that holds the space's lists. It stands
//! beside the page while the page keeps the smallest window's width, and lies over the page in a
//! narrower window, where a press outside closes it. It slides in and out, and the page takes or
//! gives its room in the same glide. Its right edge drags to resize it.

use std::rc::Rc;

use gpui_kit::base::{InteractiveElementExt as _, ResizeHandleContext, ResizeHandleRenderer, resize_handle};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Axis, Div, DragMoveEvent, ElementId, Entity, FocusHandle, KeyDownEvent, MouseButton, SharedString, TestSupportExt as _, Window, div, px};

use crate::frame::Frame;
use crate::frame::window::MIN_SIZE;
use crate::kit::backdrop::{RECEDE, veil};
use crate::kit::one_window::files_column::PAGE;
use crate::kit::pane::{DragGhost, KEY_STEP, OnResize, PaneBounds, PaneDrag, clamp_width, edge_lit, pointer_left, watch_leaving};
use crate::kit::writing_row::OnPress;
use crate::kit::{ctl, focus, glass, reg_fills};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};

/// What the sidebar's width is saved under: text older than the sidebar, kept so a saved width stays.
pub(crate) const WIDTH_KEY: &str = "file-tree";
/// How wide the panel may be, and is until the learner drags its edge, at the usual text size.
const USUAL_BOUNDS: PaneBounds = PaneBounds { initial: 296., min: 260., max: 520. };
/// From the window's left edge, the top bar and the window's foot to the panel.
const SIDE: f32 = 12.;
/// From the panel's edge to its lists.
const PAD: f32 = 7.;

/// How wide the panel may be at the text size in use: a larger one widens it by as much as its
/// names grow, so it shows as much of each name as at the usual size.
pub(crate) fn bounds(cx: &App) -> PaneBounds {
	let grow = cx.look().tokens.text_grow();
	let scaled = |width: f32| (width * grow).round();
	PaneBounds { initial: scaled(USUAL_BOUNDS.initial), min: scaled(USUAL_BOUNDS.min), max: scaled(USUAL_BOUNDS.max) }
}

/// The room a docked panel `width` wide takes from the page.
pub(crate) fn slot_width(width: f32) -> f32 {
	SIDE + width
}

/// Whether a panel `width` wide stands beside the page in a window `window_w` wide: the page keeps
/// the smallest window's width. Narrower, the panel lies over the page.
pub(crate) fn docks(window_w: f32, width: f32) -> bool {
	window_w - slot_width(width) >= MIN_SIZE.0
}

/// How the sidebar is drawn this frame.
pub(crate) struct Slide<'a> {
	pub(crate) width: f32,
	/// How far in the panel is, from 0 out past the window's left to 1.
	pub(crate) shown: f32,
	/// The share of its slot it takes from the page, from 0 to 1: all of it beside the page, none
	/// of it over the page.
	pub(crate) beside: f32,
	/// Whether its keys answer: not while it leaves.
	pub(crate) live: bool,
	/// The focus it holds while open over the page, where a press outside it closes it.
	pub(crate) keys: Option<&'a FocusHandle>,
}

impl Slide<'_> {
	/// The room it takes from the page this frame.
	pub(crate) fn takes(&self) -> f32 {
		slot_width(self.width) * self.beside
	}
}

/// The room the sidebar takes from the page, in the row the page stands in.
pub(crate) fn spacer(slide: &Slide<'_>) -> Div {
	div().flex_none().w(px(slide.takes())).h_full()
}

/// The sidebar over the frame's body: the panel around `lists`, slid in from the window's left by
/// `shown`. Where it is further in than the room the page gave it, it lies over the page, which
/// recedes; `on_close` is called by a press outside it while it holds the focus.
pub(crate) fn layer(lists: AnyElement, slide: &Slide<'_>, on_close: OnPress, cx: &App) -> AnyElement {
	let glass = cx.look().tokens.glass.panel;
	let over = (slide.shown - slide.beside).max(0.);
	let panel = v_flex()
		.id(reg_fills(PAGE, "The sidebar is as tall as the window under the top bar, however short its lists"))
		.occlude()
		.absolute()
		.top(px(SIDE))
		.bottom(px(SIDE))
		.left(px(SIDE - slot_width(slide.width) * (1. - slide.shown)))
		.w(px(slide.width))
		.p(px(PAD))
		// Over the page the glass gets the window's own background under it, so the page's words
		// do not show through.
		.child(if over > 0.001 { glass::over_words(glass) } else { glass::backdrop(glass) })
		.child(lists);
	let panel = match slide.keys {
		Some(keys) => panel.track_focus(keys),
		None => panel,
	};
	let outside = div().absolute().inset_0().children((over > 0.001).then(|| veil(RECEDE * over)));
	// Like a dialog's dimmed page, the layer a press outside lands on is no region of its own.
	let outside = match slide.keys {
		Some(_) => outside.occlude().on_mouse_down(MouseButton::Left, move |_, window, cx| {
			cx.stop_propagation();
			on_close(window, cx);
		}),
		None => outside,
	};
	// The panel slides in past the window's left edge: of what it holds, the part in the window
	// is the part that shows.
	let slides = div().id(ElementId::Name("glide:sidebar".into())).absolute().inset_0().overflow_hidden().child(panel.test_support()).test_support();
	let layer = div().absolute().inset_0().child(outside).child(slides);
	if slide.live { layer } else { motion::inert(layer) }.into_any_element()
}

fn seam_appearance(id: ElementId, left: Entity<bool>) -> ResizeHandleRenderer {
	Rc::new(move |ctx: &ResizeHandleContext, window: &mut Window, cx: &mut App| {
		let active = edge_lit(ctx.state(), *left.read(cx));
		let (hover_moves, grab, rest, hover) = {
			let look = cx.look();
			(look.moves.hover, look.tokens.pane_edge.grab, look.tokens.bar.border.opacity(0.), look.tokens.bar.edge)
		};
		let mv = if active { hover_moves.enter } else { hover_moves.leave };
		let tone = window.with_element_namespace(id.clone(), |window| motion::to("edge-tone", if active { hover } else { rest }, mv, Travel::Tone, window, cx));
		let line_w = (grab / 3.).max(px(2.));
		Some(div().relative().left(px(-0.5)).flex_none().h_full().w(line_w).rounded(px(1.)).bg(tone).into_any_element())
	})
}

/// Attaches the docked panel's right-edge resize handle (`ctl:sidebar:resize`) and window-wide
/// drag listeners to the frame's `body`, so either side of the edge shows the resize cursor and a
/// drag never stops at the panel's width as it was.
pub(crate) fn attach_resize(body: Div, width: f32, frame: &Entity<Frame>, window: &mut Window, cx: &mut App) -> Div {
	let id = ctl(PAGE, "resize");
	let drag_id: SharedString = format!("{PAGE}:resize").into();
	let bounds = bounds(cx);
	let on_resize: OnResize = {
		let f = frame.clone();
		Rc::new(move |next, _, cx| f.update(cx, |frame, cx| frame.set_pane_width(WIDTH_KEY, next, cx)))
	};
	let drag_start = window.use_keyed_state(ElementId::Name("pane-drag:sidebar:resize".into()), cx, |_, _| None::<(f32, f32)>);
	let (drag_start_on, drag_start_move, drag_start_up) = (drag_start.clone(), drag_start.clone(), drag_start);
	let (reset, on_key, on_drag) = (on_resize.clone(), on_resize.clone(), on_resize);
	let left = pointer_left(&id, window, cx);
	let handle = resize_handle(ElementId::Name("pane-handle:sidebar:resize".into()), Axis::Horizontal)
		.with_appearance(seam_appearance(id.clone(), left.clone()))
		.on_drag(PaneDrag { id: drag_id.clone(), start_width: width }, move |drag, _, window, cx| {
			drag_start_on.update(cx, |slot, _| *slot = Some((drag.start_width, f32::from(window.mouse_position().x))));
			cx.new(|_| DragGhost)
		})
		.on_double_click(move |_, window, cx| reset(bounds.initial, window, cx));
	let keys = focus::handle(&id, window, cx);
	let ring = focus::ring(keys.is_focused(window) && window.last_input_was_keyboard(), &id, px(2.), window, cx);
	// `resize_handle` spans `-4..+5` (9 px) around its parent's left edge; an anchor at `left(4)`
	// inside a 9 px box that starts 4 before the panel's edge centers both on that edge. It runs
	// along the panel's straight edge only, never past its rounded corners.
	let corner = f32::from(cx.look().tokens.glass.panel.radius);
	let edge_box = watch_leaving(div().id(id), &left)
		.absolute()
		.top(px(SIDE + corner))
		.bottom(px(SIDE + corner))
		.left(px(slot_width(width) - 4.))
		.w(px(9.))
		.cursor_col_resize()
		.test_support()
		.track_focus(&keys)
		.on_key_down(move |event: &KeyDownEvent, window, cx| {
			if event.keystroke.modifiers.modified() {
				return;
			}
			// The edge is the panel's right one, so Right widens it.
			let next = match event.keystroke.key.as_str() {
				"home" => Some(bounds.min),
				"end" => Some(bounds.max),
				"left" => Some(clamp_width(width - KEY_STEP, bounds)),
				"right" => Some(clamp_width(width + KEY_STEP, bounds)),
				_ => None,
			};
			if let Some(next) = next {
				cx.stop_propagation();
				window.prevent_default();
				on_key(next, window, cx);
			}
		})
		.child(div().relative().left(px(4.)).h_full().child(handle))
		.children(ring);
	body.on_drag_move(move |event: &DragMoveEvent<PaneDrag>, window, cx| {
		if event.drag(cx).id != drag_id {
			return;
		}
		let x = f32::from(event.event.position.x);
		let (start_width, start_x) = match *drag_start_move.read(cx) {
			Some(pair) => pair,
			None => {
				let pair = (event.drag(cx).start_width, x);
				drag_start_move.update(cx, |slot, _| *slot = Some(pair));
				pair
			}
		};
		on_drag(clamp_width(start_width + x - start_x, bounds), window, cx);
	})
	.capture_any_mouse_up(move |event, _, cx| {
		if event.button == MouseButton::Left && drag_start_up.read(cx).is_some() {
			drag_start_up.update(cx, |slot, _| *slot = None);
		}
	})
	.child(edge_box)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_sidebar_stands_beside_the_page_only_while_the_page_keeps_the_smallest_windows_width() {
		// 296 wide with its side takes 308: beside the page from a window 1028 wide.
		assert!(!docks(MIN_SIZE.0, USUAL_BOUNDS.initial));
		assert!(!docks(1027., USUAL_BOUNDS.initial));
		assert!(docks(1028., USUAL_BOUNDS.initial));
		// Dragged to its widest it needs a wider window.
		assert!(!docks(1100., USUAL_BOUNDS.max));
		assert!(docks(MIN_SIZE.0 + slot_width(USUAL_BOUNDS.max), USUAL_BOUNDS.max));
	}
}
