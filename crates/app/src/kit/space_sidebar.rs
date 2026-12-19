//! A space's sidebar: one glass panel at the window's left that holds the space's lists, from just
//! under the window's top, where its head holds the window's buttons and the sidebar's key. It
//! stands beside the page while the page keeps the smallest window's width, and lies over the
//! page in a narrower window, where a press outside closes it. Shut, it peeks over the page while
//! the pointer rests at the window's left edge. It slides in and out, and the page takes or gives
//! its room in the same glide. Its right edge drags to resize it.

use std::rc::Rc;

use gpui_kit::base::{InteractiveElementExt as _, ResizeHandleContext, ResizeHandleRenderer, resize_handle};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Axis, Div, DragMoveEvent, ElementId, Entity, FocusHandle, KeyDownEvent, MouseButton, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::haptic::pane_edge_lands;
use crate::frame::Frame;
use crate::frame::window::drags;
use crate::kit::backdrop::{RECEDE, veil};
use crate::kit::one_window::files_column::PAGE;
use crate::kit::pane::{DragGhost, KEY_STEP, OnResize, PaneBounds, PaneDrag, clamp_width, dragged_right_edge, edge_lit, pointer_left, watch_leaving};
use crate::kit::writing_row::OnPress;
use crate::kit::{ctl, focus, glass, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};
use crate::os::haptic;

/// What the sidebar's width is saved under: text older than the sidebar, kept so a saved width stays.
pub(crate) const WIDTH_KEY: &str = "file-tree";
/// How wide the panel may be, and is until the learner drags its edge, at the usual text size.
const USUAL_BOUNDS: PaneBounds = PaneBounds { initial: 296., min: 260., max: 520. };
/// From the window's left edge, its top and its foot to the panel: the window's buttons sit in its
/// head as they sit in their housing while it is shut.
const EDGE: f32 = 6.;
/// How wide the band along the window's left edge is where the pointer rests to bring the shut
/// sidebar.
const PEEK_BAND: f32 = 6.;
/// From the panel's edge to its lists.
const PAD: f32 = 7.;

/// How wide the panel may be at the text size in use: a larger one widens it by as much as its
/// names grow, so it shows as much of each name as at the usual size.
pub(crate) fn bounds(cx: &App) -> PaneBounds {
	let scaled = |width: f32| cx.look().tokens.widen(width);
	PaneBounds { initial: scaled(USUAL_BOUNDS.initial), min: scaled(USUAL_BOUNDS.min), max: scaled(USUAL_BOUNDS.max) }
}

/// The room a docked panel `width` wide takes from the page.
pub(crate) fn slot_width(width: f32) -> f32 {
	EDGE + width
}

/// Where the sidebar's key stands in the panel's head, from the window's left, with the panel
/// `width` wide and fully in: at the head's right end, as far in as the lists' keys.
pub(crate) fn key_in_head(width: f32, key: f32) -> f32 {
	slot_width(width) - PAD - key
}

/// What the pointer over a part of the sidebar tells its peek: on, or off.
pub(crate) type OnPeek = Rc<dyn Fn(bool, &mut App)>;

/// The least width of the page beside the sidebar at the usual text size: the top bar, whose tabs
/// start right of the sidebar, still holds one line there with five spaces open. Many more tabs, or
/// a long teacher's name, can still take it to two.
const PAGE_BESIDE: f32 = 860.;

/// Whether a panel `width` wide stands beside the page in a window `window_w` wide, with the bar's
/// words `grown` (`Tokens::bar_grow`): the page keeps `PAGE_BESIDE`, grown as they are. Narrower, the
/// panel steps aside.
pub(crate) fn docks(window_w: f32, width: f32, grown: f32) -> bool {
	window_w - slot_width(width) >= PAGE_BESIDE * grown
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

/// The page's side of the sidebar, over the frame's body: where the sidebar is further in than the
/// room the page gave it, it lies over the page, which recedes; `on_close` is called by a press
/// outside it while it holds the focus.
pub(crate) fn under_page(slide: &Slide<'_>, on_close: OnPress) -> AnyElement {
	let over = (slide.shown - slide.beside).max(0.);
	let outside = div().absolute().inset_0().children((over > 0.001).then(|| veil(RECEDE * over)));
	// Like a dialog's dimmed page, the layer a press outside lands on is no region of its own.
	let outside = match slide.keys {
		Some(_) => outside.occlude().on_mouse_down(MouseButton::Left, move |_, window, cx| {
			cx.stop_propagation();
			on_close(window, cx);
		}),
		None => outside,
	};
	if slide.live { outside } else { motion::inert(outside) }.into_any_element()
}

/// The panel around `lists`, slid in from the window's left by `shown`, over the top bar and the
/// frame's body. Its head, `head` tall from the window's top, is where the window's buttons and the
/// sidebar's key sit, and moves the window as the top bar does. `on_hover` hears the pointer come
/// and go, which keeps a peek.
pub(crate) fn panel(lists: AnyElement, slide: &Slide<'_>, head: Pixels, on_hover: OnPeek, cx: &App) -> AnyElement {
	let glass = cx.look().tokens.glass.panel;
	let over = (slide.shown - slide.beside).max(0.);
	// The head runs over the panel's padding, so all of it moves the window.
	let head = drags(div()).id(reg("sidebar:head-room")).flex_none().w(px(slide.width)).h(head - px(EDGE)).mt(px(-PAD)).ml(px(-PAD)).test_support();
	let panel = v_flex()
		.id(reg_fills(PAGE, "The sidebar is as tall as the window, however short its lists"))
		.occlude()
		.absolute()
		.top(px(EDGE))
		.bottom(px(EDGE))
		.left(px(EDGE - slot_width(slide.width) * (1. - slide.shown)))
		.w(px(slide.width))
		.p(px(PAD))
		// Over the page the glass gets the window's own background under it, so the page's words
		// do not show through.
		.child(if over > 0.001 { glass::over_words(glass) } else { glass::backdrop(glass) })
		.child(head)
		.child(lists)
		.on_hover(move |over, _, cx| on_hover(*over, cx));
	let panel = match slide.keys {
		Some(keys) => panel.track_focus(keys),
		None => panel,
	};
	// The panel slides in past the window's left edge: of what it holds, the part in the window
	// is the part that shows.
	let slides = div().id(ElementId::Name("glide:sidebar".into())).absolute().inset_0().overflow_hidden().child(panel.test_support()).test_support();
	let layer = div().absolute().inset_0().child(slides);
	if slide.live { layer } else { motion::inert(layer) }.into_any_element()
}

/// The band along the window's left edge, under the top bar, where the pointer rests to bring the
/// shut sidebar over the page. It draws nothing, so it is no region.
pub(crate) fn peek_band(on_hover: OnPeek) -> AnyElement {
	div()
		.id(ElementId::Name("sidebar-peek-band".into()))
		.absolute()
		.left_0()
		.top_0()
		.bottom_0()
		.w(px(PEEK_BAND))
		.on_hover(move |over, _, cx| on_hover(*over, cx))
		.into_any_element()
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
		Rc::new(move |next, _, cx| f.update(cx, |frame, cx| frame.set_sidebar_width(next, cx)))
	};
	// A double-click glides the width back to its first width.
	let on_reset: OnResize = {
		let f = frame.clone();
		Rc::new(move |next, _, cx| f.update(cx, |frame, cx| frame.glide_sidebar_to(next, cx)))
	};
	let drag_start = window.use_keyed_state(ElementId::Name("pane-drag:sidebar:resize".into()), cx, |_, _| None::<(f32, f32)>);
	// The stop the drag last tapped on, so a landing taps once however many moves follow.
	let drag_held = window.use_keyed_state(ElementId::Name("pane-drag-held:sidebar:resize".into()), cx, |_, _| None::<f32>);
	let (drag_start_on, drag_start_move, drag_start_up) = (drag_start.clone(), drag_start.clone(), drag_start);
	let (held_on, held_move) = (drag_held.clone(), drag_held);
	let (on_key, on_drag) = (on_resize.clone(), on_resize);
	let press_frame = frame.clone();
	let stops = [bounds.initial, bounds.min, bounds.max];
	let left = pointer_left(&id, window, cx);
	let handle = resize_handle(ElementId::Name("pane-handle:sidebar:resize".into()), Axis::Horizontal)
		.with_appearance(seam_appearance(id.clone(), left.clone()))
		.on_drag(PaneDrag { id: drag_id.clone(), start_width: width }, move |drag, _, window, cx| {
			drag_start_on.update(cx, |slot, _| *slot = Some((drag.start_width, f32::from(window.mouse_position().x))));
			// A glide on its way ends where it is drawn, and a drag starting on a stop does not tap.
			press_frame.update(cx, |frame, cx| frame.stop_sidebar_glide(cx));
			held_on.update(cx, |held, _| *held = pane_edge_lands(None, drag.start_width, stops).0);
			cx.new(|_| DragGhost)
		})
		.on_double_click(move |_, window, cx| on_reset(bounds.initial, window, cx));
	let keys = focus::handle(&id, window, cx);
	let ring = focus::ring(keys.is_focused(window) && window.last_input_was_keyboard(), &id, px(2.), window, cx);
	// `resize_handle` spans `-4..+5` (9 px) around its parent's left edge; an anchor at `left(4)`
	// inside a 9 px box that starts 4 before the panel's edge centers both on that edge. It runs
	// along the panel's straight edge only, never past its rounded corners.
	let corner = f32::from(cx.look().tokens.glass.panel.radius);
	let edge_box = watch_leaving(div().id(id), &left)
		.absolute()
		.top_0()
		.bottom(px(EDGE + corner))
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
				held_move.update(cx, |held, _| *held = pane_edge_lands(None, pair.0, stops).0);
				pair
			}
		};
		let next = dragged_right_edge(start_width, start_x, x, bounds);
		let (held, tap) = pane_edge_lands(*held_move.read(cx), next, stops);
		held_move.update(cx, |slot, _| *slot = held);
		if tap {
			haptic::snap();
		}
		on_drag(next, window, cx);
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
	fn the_sidebar_stands_beside_the_page_only_while_the_top_bar_holds_one_line() {
		// 296 wide with its edge takes 302: beside the page from a window 1162 wide.
		assert!(!docks(1161., USUAL_BOUNDS.initial, 1.));
		assert!(docks(1162., USUAL_BOUNDS.initial, 1.));
		// Dragged to its widest, or with larger words in the bar, it needs a wider window.
		assert!(!docks(1300., USUAL_BOUNDS.max, 1.));
		assert!(docks(PAGE_BESIDE + slot_width(USUAL_BOUNDS.max), USUAL_BOUNDS.max, 1.));
		assert!(!docks(1162., USUAL_BOUNDS.initial, 1.1));
	}
}
