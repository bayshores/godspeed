//! Sliding indicators: a list's picked row, a menu's highlighted row, a tab bar's bottom underline,
//! or the top bar's lit marker, drawn as one animated surface behind its items. Children are
//! measured as they are laid out; a menu's highlight glides at hover speed (`moves.hover`), the
//! others in `moves.fill`.

use std::time::Duration;

use gpui_kit::base::Interpolate as _;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Div, ElementId, Hsla, Pixels, Point, SharedString, TestSupportExt as _, Window, div, px};

use super::moment::Moment;
use super::{Travel, redraw_next_frame, to};
use crate::kit::pixel;
use crate::look::ActiveLook as _;
use crate::look::moves::Move;

/// `list` with a fill in `tone` behind its child `picked`. The list's first child must sit at its
/// top left, since the others are measured from it.
pub(crate) fn sliding(id: &str, list: Div, picked: Option<usize>, tone: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let (radius, mv) = (cx.look().tokens.radius.key, cx.look().moves.fill);
	slide(id, list, picked, mv, move |at| div().rounded(radius).bg(tone).w(at.size.width).h(at.size.height), window, cx)
}

/// A menu's highlight: a notched fill in `tone` behind the row under the pointer or the keys,
/// gliding to the next one at hover speed. The same rule for `list` as in `sliding`.
pub(crate) fn sliding_hover(id: &str, list: Div, picked: Option<usize>, tone: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let mv = cx.look().moves.hover.enter;
	slide(id, list, picked, mv, move |at| div().w(at.size.width).h(at.size.height).child(pixel::notched_backdrop(tone, None)), window, cx)
}

/// A pop-up's list of `rows` with the menus' gliding highlight under the one the pointer is over,
/// and none while it is over none. The rows must not draw their own hover fill.
pub(crate) fn hover_list(id: &str, rows: Vec<AnyElement>, tone: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let over = window.use_keyed_state(ElementId::Name(format!("hover-list:{id}").into()), cx, |_, _| None::<usize>);
	let picked = *over.read(cx);
	let rows = rows.into_iter().enumerate().map(|(at, row)| {
		let over = over.clone();
		div()
			.id(ElementId::Name(format!("hover-list:{id}:{at}").into()))
			.w_full()
			.on_hover(move |entered, _, cx| {
				over.update(cx, |over, cx| {
					if *entered {
						*over = Some(at);
					} else if *over == Some(at) {
						*over = None;
					}
					cx.notify();
				});
			})
			.child(row)
	});
	sliding_hover(id, v_flex().w_full().children(rows), picked, tone, window, cx)
}

fn slide(id: &str, list: Div, picked: Option<usize>, mv: Move, shape: impl FnOnce(Bounds<Pixels>) -> Div, window: &mut Window, cx: &mut App) -> AnyElement {
	let id = ElementId::Name(format!("fill:{id}").into());
	let (fill, measured) = window.with_element_namespace(id.clone(), |window| {
		let measured = window.use_keyed_state("measured", cx, |_, _| Vec::<Bounds<Pixels>>::new());
		let target = picked.and_then(|at| measured.read(cx).get(at).copied());
		let fill = target.map(|target| {
			let at = to("slide", target, mv, Travel::Place, window, cx);
			shape(at).absolute().left(at.origin.x).top(at.origin.y)
		});
		(fill, measured)
	});
	let list = list.on_children_prepainted(move |children, window, cx| {
		let Some(first) = children.first().map(|child| child.origin) else { return };
		let children: Vec<Bounds<Pixels>> = children.iter().map(|child| Bounds { origin: child.origin - first, size: child.size }).collect();
		if *measured.read(cx) != children {
			measured.update(cx, |measured, _| {
				*measured = children;
			});
			redraw_next_frame(window);
		}
	});
	div().id(id).relative().children(fill).child(list).into_any_element()
}

/// Bottom-anchored sliding underline (`bar_h` tall in `tone`) across the direct children of `list`,
/// sitting on top of a `.lh-tabs` bottom rule and gliding in `moves.fill` (220 ms).
pub(crate) fn sliding_underline(
	id: &str,
	list: Div,
	picked: Option<usize>,
	tone: Hsla,
	bar_h: Pixels,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let el_id = ElementId::Name(format!("underline:{id}").into());
	let mv = cx.look().moves.fill;
	let (bar, measured) = window.with_element_namespace(el_id.clone(), |window| {
		let measured = window.use_keyed_state("measured", cx, |_, _| Vec::<Bounds<Pixels>>::new());
		let target = picked.and_then(|at| measured.read(cx).get(at).copied());
		let bar = target.map(|target| {
			let left = to("x", target.origin.x, mv, Travel::Place, window, cx);
			let width = to("w", target.size.width, mv, Travel::Place, window, cx);
			let color = to("tone", tone, mv, Travel::Tone, window, cx);
			div().absolute().left(left).bottom_0().w(width).h(bar_h).bg(color)
		});
		(bar, measured)
	});
	let list = list.on_children_prepainted(move |children, window, cx| {
		let Some(first) = children.first().map(|child| child.origin) else { return };
		let children: Vec<Bounds<Pixels>> = children.iter().map(|child| Bounds { origin: child.origin - first, size: child.size }).collect();
		if *measured.read(cx) != children {
			measured.update(cx, |measured, _| {
				*measured = children;
			});
			redraw_next_frame(window);
		}
	});
	div().id(el_id).relative().w_full().child(list).children(bar).into_any_element()
}

/// Measured anchor coordinates for a free-standing `.lh-lit-marker` (used by the top bar, where
/// the lit tab may sit inside a horizontally scrolling sub-strip).
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct MarkerGeometry {
	pub(crate) host_origin: Option<Point<Pixels>>,
	pub(crate) host_width: Pixels,
	pub(crate) lit_bounds: Option<Bounds<Pixels>>,
}

impl MarkerGeometry {
	/// Relative bounds of `bounds` clamped inside the host width, once `host_origin` is known.
	pub(crate) fn relative_of(&self, bounds: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
		let origin = self.host_origin?;
		let rel_x = (f32::from(bounds.origin.x - origin.x)).clamp(0., f32::from(self.host_width));
		let max_w = (f32::from(self.host_width) - rel_x).max(0.);
		let w = f32::from(bounds.size.width).min(max_w);
		Some(Bounds::new(gpui_kit::point(px(rel_x), bounds.origin.y - origin.y), gpui_kit::size(px(w), bounds.size.height)))
	}

	/// Relative bounds of the lit tab clamped inside the host width, once both have been measured.
	pub(crate) fn relative(&self) -> Option<Bounds<Pixels>> {
		self.relative_of(self.lit_bounds?)
	}
}

/// Inputs for the top bar's sliding `.lh-lit-marker`.
pub(crate) struct LitMarkerSpec {
	pub(crate) key: SharedString,
	pub(crate) target: Option<Bounds<Pixels>>,
	/// Starting rectangle when `key` changes from another tab at rest (e.g. clamped to the
	/// departing tab's post-kebab width so frame 0 never overlaps the adjacent tab).
	pub(crate) depart_from: Option<Bounds<Pixels>>,
	pub(crate) tone: Hsla,
}

/// Result of drawing the sliding `.lh-lit-marker`: the marker element plus its horizontal slide
/// progress (`0.0..=1.0`, `1.0` at rest or under reduced motion) so tab ink stays in lockstep.
pub(crate) struct LitMarkerOut {
	pub(crate) element: Option<AnyElement>,
	pub(crate) progress: f32,
}

#[derive(Clone)]
struct LitMarkerState {
	key: SharedString,
	from_bounds: Bounds<Pixels>,
	to_bounds: Bounds<Pixels>,
	from_tone: Hsla,
	to_tone: Hsla,
	changed: Option<Moment>,
}

/// Renders one animated `.lh-lit-marker` behind a nav container, gliding smoothly in `moves.fill`
/// (220 ms) while morphing its fill color between `surface.page` and the active space's color.
pub(crate) fn lit_marker_element(id: &str, spec: LitMarkerSpec, window: &mut Window, cx: &mut App) -> LitMarkerOut {
	let el_id = ElementId::Name(format!("lit-marker:{id}").into());
	let state = window.use_keyed_state(el_id, cx, |_, _| None::<LitMarkerState>);
	let Some(target) = spec.target else {
		if state.read(cx).is_some() {
			state.update(cx, |slot, _| *slot = None);
		}
		return LitMarkerOut { element: None, progress: 1. };
	};
	let mv = cx.look().moves.fill;
	let prev = state.read(cx).clone();
	let next = match prev {
		None => LitMarkerState {
			key: spec.key,
			from_bounds: target,
			to_bounds: target,
			from_tone: spec.tone,
			to_tone: spec.tone,
			changed: None,
		},
		Some(mut s) if s.key != spec.key => {
			let (cur_bounds, cur_tone, was_at_rest) = match s.changed {
				Some(at) => {
					let tp = at.at(mv, Duration::ZERO, Travel::Place, window, cx);
					let tt = at.at(mv, Duration::ZERO, Travel::Tone, window, cx);
					(s.from_bounds.interpolate(&s.to_bounds, tp), s.from_tone.interpolate(&s.to_tone, tt), false)
				}
				None => (s.to_bounds, s.to_tone, true),
			};
			s.key = spec.key;
			s.from_bounds = if was_at_rest { spec.depart_from.unwrap_or(cur_bounds) } else { cur_bounds };
			s.to_bounds = target;
			s.from_tone = cur_tone;
			s.to_tone = spec.tone;
			s.changed = Some(Moment::now(cx));
			s
		}
		Some(mut s) => {
			if s.to_bounds != target || s.to_tone != spec.tone {
				if s.changed.is_some() {
					// Refine destination after prepaint without restarting the active slide.
					s.to_bounds = target;
					s.to_tone = spec.tone;
				} else {
					s.from_bounds = target;
					s.to_bounds = target;
					s.from_tone = spec.tone;
					s.to_tone = spec.tone;
				}
			}
			s
		}
	};
	let (place_p, tone_p) = match next.changed {
		Some(at) => (at.at(mv, Duration::ZERO, Travel::Place, window, cx), at.at(mv, Duration::ZERO, Travel::Tone, window, cx)),
		None => (1., 1.),
	};
	let at = next.from_bounds.interpolate(&next.to_bounds, place_p);
	let color = next.from_tone.interpolate(&next.to_tone, tone_p);
	let settled = if place_p >= 1. && tone_p >= 1. && next.changed.is_some() {
		LitMarkerState { from_bounds: next.to_bounds, from_tone: next.to_tone, changed: None, ..next }
	} else {
		next
	};
	state.update(cx, |slot, _| *slot = Some(settled));
	let el = div()
		.id(ElementId::Name(format!("{id}:lit-marker").into()))
		.absolute()
		.left(at.origin.x)
		.top(at.origin.y)
		.w(at.size.width)
		.h(at.size.height)
		.bg(color)
		.test_support()
		.into_any_element();
	LitMarkerOut { element: Some(el), progress: place_p }
}
