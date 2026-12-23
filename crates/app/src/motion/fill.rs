//! Sliding indicators: a list's picked row, a menu's highlighted row or a tab row's lit tile, drawn
//! as one animated surface behind its items. Children are measured as they are laid out; a menu's
//! highlight glides at hover speed (`moves.hover`), the others in `moves.fill`.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Div, ElementId, Hsla, Pixels, TestSupportExt as _, Window, div, px};

use super::{Travel, on_pixels, redraw_next_frame, to};
use crate::kit::glass::{Squeeze, squeezed_as};
use crate::kit::pixel;
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;
use crate::look::moves::Move;

/// `list` with a fill in `tone` rounded by `radius` behind its child `picked`. The list's first
/// child must sit at its top left, since the others are measured from it.
pub(crate) fn sliding(id: &str, list: Div, picked: Option<usize>, tone: Hsla, radius: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let moves = &cx.look().moves;
	let (mv, key) = (moves.fill, moves.key);
	slide(id, list, picked, (mv, key), (move |at| div().rounded(radius).bg(tone).w(at.size.width).h(at.size.height), None), window, cx)
}

/// `list` with `glass` (its fill, tint and rim) behind its child `picked`, as `sliding`.
pub(crate) fn sliding_glass(id: &str, list: Div, picked: Option<usize>, glass: Glass, window: &mut Window, cx: &mut App) -> AnyElement {
	let moves = &cx.look().moves;
	let (mv, key) = (moves.fill, moves.key);
	slide(id, list, picked, (mv, key), (move |at| div().w(at.size.width).h(at.size.height).child(crate::kit::glass::backdrop(glass)), None), window, cx)
}

/// `list` with the picked part of a pick-one set behind its child `picked`: a key's glass in the
/// pick's white (`tokens.choice.picked`), rounded by `radius`, as `sliding`.
pub(crate) fn sliding_pick(id: &str, list: Div, picked: Option<usize>, radius: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	sliding_pick_pressed(id, list, picked, radius, None, window, cx)
}

/// `sliding_pick` whose glass is squeezed by the press of the picked key, as the lit tab's is
/// (`Key::squeezes`, `glass::squeezed_as`), so the glass and the key move their ends in as one.
pub(crate) fn sliding_pick_pressed(id: &str, list: Div, picked: Option<usize>, radius: Pixels, press: Option<Rc<Cell<Squeeze>>>, window: &mut Window, cx: &mut App) -> AnyElement {
	let glass = {
		let tokens = &cx.look().tokens;
		Glass { fill: tokens.choice.picked, radius, ..tokens.glass.tile }
	};
	let moves = &cx.look().moves;
	let (mv, key) = (moves.fill, moves.key);
	slide(id, list, picked, (mv, key), (move |at| div().w(at.size.width).h(at.size.height).child(crate::kit::glass::backdrop(glass)), press), window, cx)
}

/// A menu's highlight: a notched fill in `tone` behind the row under the pointer or the keys,
/// gliding to the next one at hover speed and fading in and out at it as a key's hover does. The
/// same rule for `list` as in `sliding`.
pub(crate) fn sliding_hover(id: &str, list: Div, picked: Option<usize>, tone: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let mv = cx.look().moves.hover.enter;
	slide(id, list, picked, (mv, mv), (move |at| div().w(at.size.width).h(at.size.height).child(pixel::notched_backdrop(tone, None)), None), window, cx)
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

/// Where a fill stood on the frame before: the row it was on, the place it aimed for and was
/// drawn at, and the place the row was measured at.
#[derive(Clone, Copy)]
struct Stood {
	row: usize,
	aimed: Bounds<Pixels>,
	drawn: Bounds<Pixels>,
	seen: Bounds<Pixels>,
}

/// `fade` is the move on which a list's fill fades out where it stood when nothing is picked, and
/// fades in where it is picked again, not gliding in from where it stood. A row of tabs always has
/// a pick, so only a list of rows ever fades.
/// A `press` squeezes the fill about its center by what the picked key's press says.
/// The fill's state belongs to `id`, so a list that another list replaces needs an `id` that names
/// what it belongs to, or the new list would light where the old one's fill stood.
fn slide(id: &str, list: Div, picked: Option<usize>, (mv, fade): (Move, Move), (shape, press): (impl FnOnce(Bounds<Pixels>) -> Div, Option<Rc<Cell<Squeeze>>>), window: &mut Window, cx: &mut App) -> AnyElement {
	let lit = ElementId::Name(format!("lit:{id}").into());
	let id = ElementId::Name(format!("fill:{id}").into());
	let (fill, measured) = window.with_element_namespace(id.clone(), |window| {
		let measured = window.use_keyed_state("measured", cx, |_, _| Vec::<Bounds<Pixels>>::new());
		// The row the fill last stood on, which it fades out on when nothing is picked, and fades in
		// on, not gliding from there, when something is picked again.
		let last = window.use_keyed_state("last", cx, |_, _| None::<Stood>);
		let stood = *last.read(cx);
		let shown = to("shown", if picked.is_some() { 1. } else { 0. }, fade, Travel::Tone, window, cx).clamp(0., 1.);
		let from_none = stood.is_none();
		let on = picked.or_else(|| stood.map(|stood| stood.row));
		let target = on.and_then(|at| measured.read(cx).get(at).copied()).filter(|_| picked.is_some() || shown > 0.);
		let fill = on.zip(target).map(|(row, target)| {
			// A fill that rests on its row goes where the row goes (one above it leaving), not on a
			// move that starts slowly again each frame. The row's place was measured a frame ago,
			// so the fill aims a frame ahead along the row's way. The pick counts as the same row
			// when its place is within a few points of where the fill stood, though a row above it
			// is gone from the list and its index has moved.
			let following = stood.filter(|stood| near(stood.aimed, stood.drawn, 0.5) && (row == stood.row || near(target, stood.drawn, 10.)));
			// A fill still on its way to a row that glides is not sent on a glide of its own, which
			// starts again each frame the row moves and so trails it: it closes on the row by a share
			// of the way it has left, until it has joined it.
			let catching = stood.filter(|stood| following.is_none() && !near(target, stood.seen, 0.5) && near(target, stood.seen, MOST_A_ROW_MOVES));
			let aim = following.or(catching).map_or(target, |stood| Bounds { origin: target.origin + (target.origin - stood.seen.origin), size: target.size });
			let at = match catching {
				Some(stood) => to("slide", Bounds { origin: aim.origin + (stood.drawn.origin - stood.aimed.origin) * CLOSING_ON, size: aim.size }, Move::NONE, Travel::Place, window, cx),
				None => to("slide", aim, if following.is_some() || from_none || picked.is_none() { Move::NONE } else { mv }, Travel::Place, window, cx),
			};
			let whole = on_pixels(at, window.scale_factor());
			let placed = match press {
				Some(press) => div().absolute().w(whole.size.width).h(whole.size.height).child(squeezed_as(shape(whole), press)),
				None => shape(whole).absolute(),
			};
			(Stood { row, aimed: aim, drawn: at, seen: target }, placed.left(whole.origin.x).top(whole.origin.y).when(shown < 1., |fill| fill.opacity(shown)).id(lit).test_support())
		});
		last.update(cx, |last, _| *last = fill.as_ref().map(|(stood, _)| *stood));
		let fill = fill.map(|(_, shape)| shape);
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

/// The most, in points, that a row a fill is on moves in one frame and is still told from another
/// row picked.
const MOST_A_ROW_MOVES: f32 = 30.;

/// The share of the way behind its row that a fill closing on a gliding row keeps each frame: a
/// tenth is left after about twelve, as long as a glide at hover speed.
const CLOSING_ON: f32 = 0.82;

/// Whether two places are the same, to within `points`.
fn near(one: Bounds<Pixels>, other: Bounds<Pixels>, points: f32) -> bool {
	let close = |a: Pixels, b: Pixels| (a - b).abs() < px(points);
	close(one.origin.x, other.origin.x) && close(one.origin.y, other.origin.y) && close(one.size.width, other.size.width) && close(one.size.height, other.size.height)
}
