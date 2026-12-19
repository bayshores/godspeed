//! Sliding indicators: a list's picked row, a menu's highlighted row or a tab row's lit tile, drawn
//! as one animated surface behind its items. Children are measured as they are laid out; a menu's
//! highlight glides at hover speed (`moves.hover`), the others in `moves.fill`.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Div, ElementId, Hsla, Pixels, TestSupportExt as _, Window, div};

use super::{Travel, redraw_next_frame, to};
use crate::kit::pixel;
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;
use crate::look::moves::Move;

/// The name of a fill's shape, which a test finds the fill by.
pub(crate) const FILL_SHAPE: &str = "fill-shape";

/// `list` with a fill in `tone` rounded by `radius` behind its child `picked`. The list's first
/// child must sit at its top left, since the others are measured from it.
pub(crate) fn sliding(id: &str, list: Div, picked: Option<usize>, tone: Hsla, radius: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let mv = cx.look().moves.fill;
	slide(id, list, picked, (mv, true), move |at| div().rounded(radius).bg(tone).w(at.size.width).h(at.size.height), window, cx)
}

/// `list` with `glass` (its fill, tint and rim) behind its child `picked`, as `sliding`.
pub(crate) fn sliding_glass(id: &str, list: Div, picked: Option<usize>, glass: Glass, window: &mut Window, cx: &mut App) -> AnyElement {
	let mv = cx.look().moves.fill;
	slide(id, list, picked, (mv, true), move |at| div().w(at.size.width).h(at.size.height).child(crate::kit::glass::backdrop(glass)), window, cx)
}

/// A menu's highlight: a notched fill in `tone` behind the row under the pointer or the keys,
/// gliding to the next one at hover speed. The same rule for `list` as in `sliding`.
pub(crate) fn sliding_hover(id: &str, list: Div, picked: Option<usize>, tone: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let mv = cx.look().moves.hover.enter;
	slide(id, list, picked, (mv, false), move |at| div().w(at.size.width).h(at.size.height).child(pixel::notched_backdrop(tone, None)), window, cx)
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

/// `fades` says whether a list's fill fades out where it stood when nothing is picked, and fades in
/// where it is picked again, not gliding in from where it stood. A row of tabs always has a pick, so
/// only a list of rows ever takes the fade; a menu's highlight comes and goes with the pointer at once.
/// The fill's state belongs to `id`, so a list that another list replaces needs an `id` that names
/// what it belongs to, or the new list would light where the old one's fill stood.
fn slide(id: &str, list: Div, picked: Option<usize>, (mv, fades): (Move, bool), shape: impl FnOnce(Bounds<Pixels>) -> Div, window: &mut Window, cx: &mut App) -> AnyElement {
	let id = ElementId::Name(format!("fill:{id}").into());
	let (fill, measured) = window.with_element_namespace(id.clone(), |window| {
		let measured = window.use_keyed_state("measured", cx, |_, _| Vec::<Bounds<Pixels>>::new());
		// The row the fill last stood on, which it fades out on, glued to the row as it moves, when
		// nothing is picked, and fades in on, not gliding from there, when something is picked again.
		let last = window.use_keyed_state("last", cx, |_, _| None::<usize>);
		let key = cx.look().moves.key;
		let shown = to("shown", if picked.is_some() || !fades { 1. } else { 0. }, key, Travel::Tone, window, cx).clamp(0., 1.);
		let from_none = fades && last.read(cx).is_none();
		let on = picked.or_else(|| (*last.read(cx)).filter(|_| fades));
		let place = on.and_then(|at| measured.read(cx).get(at).copied()).filter(|_| picked.is_some() || shown > 0.);
		last.update(cx, |last, _| *last = place.and(on));
		let fill = place.map(|target| {
			let at = to("slide", target, if from_none || picked.is_none() { Move::NONE } else { mv }, Travel::Place, window, cx);
			shape(at).id(FILL_SHAPE).absolute().left(at.origin.x).top(at.origin.y).when(shown < 1., |fill| fill.opacity(shown)).test_support()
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
