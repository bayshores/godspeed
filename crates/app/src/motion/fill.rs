//! Sliding indicators: a list's picked row, a menu's highlighted row, a tab bar's bottom underline,
//! or the top bar's lit marker, drawn as one animated surface behind its items. Children are
//! measured as they are laid out; a menu's highlight glides at hover speed (`moves.hover`), the
//! others in `moves.fill`.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Div, ElementId, Hsla, Pixels, Point, Window, div, px};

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
	/// Relative bounds of the lit tab clamped inside the host width, once both have been measured.
	pub(crate) fn relative(&self) -> Option<Bounds<Pixels>> {
		let origin = self.host_origin?;
		let lit = self.lit_bounds?;
		let rel_x = (f32::from(lit.origin.x - origin.x)).clamp(0., f32::from(self.host_width));
		let max_w = (f32::from(self.host_width) - rel_x).max(0.);
		let w = f32::from(lit.size.width).min(max_w);
		Some(Bounds::new(gpui_kit::point(px(rel_x), lit.origin.y - origin.y), gpui_kit::size(px(w), lit.size.height)))
	}
}

/// Renders one animated `.lh-lit-marker` behind a nav container, gliding smoothly in `moves.fill`
/// (220 ms) while morphing its fill color between `surface.page` and the active space's color.
pub(crate) fn lit_marker_element(
	id: &str,
	target: Option<Bounds<Pixels>>,
	tone: Hsla,
	window: &mut Window,
	cx: &mut App,
) -> Option<AnyElement> {
	let target = target?;
	let mv = cx.look().moves.fill;
	let el_id = ElementId::Name(format!("lit-marker:{id}").into());
	window.with_element_namespace(el_id, |window| {
		let at = to("bounds", target, mv, Travel::Place, window, cx);
		let color = to("tone", tone, mv, Travel::Tone, window, cx);
		Some(div().absolute().left(at.origin.x).top(at.origin.y).w(at.size.width).h(at.size.height).bg(color).into_any_element())
	})
}
