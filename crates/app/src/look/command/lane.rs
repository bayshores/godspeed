//! Command's week lane, heading Home's "Due": the next seven days as a picture on the well tone,
//! time running left to right in seven equal day slots told apart by tone, with a "now" line in
//! today's slot. Each deadline is a small square in its space's colour at the moment it is due; a
//! late one sits at the left end with the late colour down its side, one done today is at 40 % with
//! a check, and one that looks missing is a dashed square on its day. Squares closer than a mark's
//! room stack upward, three at most, the third counting the rest. The picked one is larger, with its
//! name hugging it on the side with more room, kept clear of the other squares on its level; a click
//! on a square picks it, and its tooltip names it and its time left. The days' names run under the
//! lane.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, SharedString, TestSupportExt as _, div, px};
use gs_base::time::{DAY_MS, parse_date};
use gs_core::spaces::today_note::local_day;

use super::marks::{State, deadline_mark, missing_mark};
use crate::derive::time_left;
use crate::derive::week::{Thing, WeekItem};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::home::{Card, HomeModel, Week, colour_of};

const HEIGHT: f32 = 72.;
const DAYS: usize = 7;
const MARK: f32 = 14.;
const PICKED: f32 = 20.;
/// A mark's key reaches this far round its square, for the pointer's patch.
const PATCH: f32 = 2.;
/// Marks whose keys would touch stack upward instead, 4 points apart.
const ROOM: f32 = PICKED + PATCH * 2. + 2.;
const LEVEL: f32 = MARK + PATCH * 2. + 4.;
const LEVELS: usize = 3;
/// The lowest level's key sits this far above the lane's foot.
const FOOT: f32 = 10.;
const NOW_LINE: f32 = 1.5;
/// The picked one's name shows only with at least this much room beside it.
const NAME_LEAST: f32 = 48.;
/// Between the picked one's key and its name.
const BESIDE: f32 = 4.;
/// The picked one's name keeps this far from any other square on its level.
const CLEAR: f32 = 12.;

/// One square on the lane, at its place.
struct Placed {
	id: SharedString,
	x: Pixels,
	level: usize,
	/// How many more stack behind it, counted on the third.
	more: usize,
}

/// Where each thing of the week goes: its moment's share of the seven days across `width`, a late
/// one at the left end; then up a level from any square too close beside it, at most three high.
fn placed(moments: &[(SharedString, f32)], width: Pixels) -> Vec<Placed> {
	let mut placed: Vec<Placed> = Vec::new();
	for (id, share) in moments {
		let x = width * share.clamp(0., 1.);
		let near: Vec<usize> = placed.iter().filter(|other| (other.x - x).abs() < px(ROOM)).map(|other| other.level).collect();
		match (0..LEVELS).find(|level| !near.contains(level)) {
			Some(level) => placed.push(Placed { id: id.clone(), x, level, more: 0 }),
			None => {
				if let Some(top) = placed.iter_mut().rev().find(|other| (other.x - x).abs() < px(ROOM) && other.level == LEVELS - 1) {
					top.more += 1;
				}
			}
		}
	}
	placed
}

/// The left of a key for a square `size` wide at `x`: centred on its moment, kept inside the lane.
fn key_left(x: Pixels, size: f32, width: Pixels) -> Pixels {
	let reach = px(size + PATCH * 2.);
	(x - reach / 2.).clamp(px(0.), width - reach)
}

/// Where the `at`th square's name goes: on the side with more room, from `BESIDE` off its key to
/// `CLEAR` short of the next square on its level or to the lane's end. True for its left, and how
/// wide the room is.
fn name_side(spots: &[Placed], at: usize, width: Pixels) -> (bool, Pixels) {
	let spot = &spots[at];
	let own = key_left(spot.x, PICKED, width);
	let (mut left, mut right) = (px(0.), width);
	for other in spots.iter().enumerate().filter(|(other, placed)| *other != at && placed.level == spot.level).map(|(_, placed)| placed) {
		let square = key_left(other.x, MARK, width) + px(PATCH);
		if other.x < spot.x {
			left = left.max(square + px(MARK + CLEAR));
		} else {
			right = right.min(square - px(CLEAR));
		}
	}
	let (on_left, on_right) = (own - px(BESIDE) - left, right - own - px(PICKED + PATCH * 2. + BESIDE));
	if on_left > on_right { (true, on_left) } else { (false, on_right) }
}

/// The lane, `width` wide, with `picked` the thing the detail shows.
pub(super) fn lane(model: &HomeModel, week: &Week, picked: Option<&SharedString>, width: Pixels, cx: &App) -> AnyElement {
	let start = parse_date(&format!("{}T00:00", local_day(model.now_ms))).unwrap_or(model.now_ms);
	let span = (DAYS as i64 * DAY_MS) as f32;
	let items: Vec<_> = week.columns.iter().filter(|column| column.date.is_some()).flat_map(|column| &column.items).collect();
	let moments: Vec<(SharedString, f32)> = items.iter().map(|item| (item.thing.id().clone(), if item.late { 0. } else { item.due_ms().map_or(0., |due| (due - start) as f32 / span) })).collect();
	let tokens = &cx.look().tokens;
	let slot = width / DAYS as f32;
	let slots = (0..DAYS).map(|at| div().w(slot).h_full().flex_none().when(at % 2 == 1, |slot| slot.bg(tokens.keys.flat.hover.opacity(0.5))));
	let now = div().absolute().top_0().bottom_0().left(slot * ((model.now_ms - start) as f32 / DAY_MS as f32)).w(px(NOW_LINE)).bg(tokens.text.one);
	let spots = placed(&moments, width);
	let marks = spots.iter().enumerate().filter_map(|(at, spot)| {
		let item = items.iter().find(|item| item.thing.id() == &spot.id)?;
		let named = (picked == Some(&spot.id)).then(|| name_side(&spots, at, width));
		Some(square(model, week, item, (spot, named, width), cx))
	});
	let marks: Vec<AnyElement> = marks.flatten().collect();
	let lane = div().id(reg("home:lane")).relative().w(width).h(px(HEIGHT)).rounded(px(10.)).bg(tokens.surface.well).overflow_hidden().child(h_flex().size_full().children(slots)).child(now).children(marks).test_support();
	let days = week.columns.iter().filter(|column| column.date.is_some()).enumerate().map(|(at, column)| {
		let (words, tone) = if column.today { ("Today".to_owned(), tokens.text.one) } else { (column.short.clone(), tokens.text.three) };
		// Centred in its slot, a day's name fits the narrowest lane.
		div().w(slot).flex_none().flex().justify_center().child(Words::new(words, Role::Ui, tone).named("lane", &format!("day-{at}")))
	});
	v_flex().w(width).gap(px(6.)).child(lane).child(h_flex().w(width).children(days)).into_any_element()
}

/// One thing's square at its place, as a key that picks it, with how many more stack behind it.
/// `named`: it is picked, with the side and the room for its name, which hugs its key there.
fn square(model: &HomeModel, week: &Week, item: &WeekItem, (spot, named, width): (&Placed, Option<(bool, Pixels)>, Pixels), cx: &App) -> Vec<AnyElement> {
	let picked = named.is_some();
	let tokens = &cx.look().tokens;
	let colour = colour_of(&model.open, &item.space_id);
	let size = if picked { PICKED } else { MARK };
	let drawn = match (&item.thing, week.cards.get(item.thing.id())) {
		(Thing::Outline(_), _) => missing_mark(colour, px(size), cx),
		(Thing::Deadline(_), Some(Card::Deadline { kind, .. })) => {
			let state = if item.done { State::Done } else if item.late { State::Late } else { State::Open };
			deadline_mark(colour, kind, state, px(size), cx)
		}
		(Thing::Deadline(_), _) => deadline_mark(colour, "", State::Open, px(size), cx),
	};
	let left = item.due_ms().map(|due| time_left::long(due, model.now_ms));
	let tip: SharedString = left.map_or_else(|| item.name.to_string(), |left| format!("{}, {left}", item.name)).into();
	let page = model.page.clone();
	let id = spot.id.clone();
	let key = Key::new(ctl("lane", &spot.id), KeyKind::Flat).corner(px(6.)).p(px(PATCH)).child(drawn).tip(tip).on_click(move |_, _, cx| page.update(cx, |page, cx| page.pick(Some(id.clone()), cx)));
	let reach = px(size + PATCH * 2.);
	let (top, x) = (px(HEIGHT - FOOT) - reach - px(LEVEL) * spot.level as f32, key_left(spot.x, size, width));
	// Beside the key, a row as tall as the key: from its right edge, or ending at its left edge.
	let row = |toward_left: bool| {
		let row = div().absolute().top(top).h(reach).flex().items_center();
		if toward_left { row.right(width - x + px(BESIDE)).justify_end() } else { row.left(x + reach + px(BESIDE)) }
	};
	let mut drawn = vec![div().absolute().top(top).left(x).child(key).into_any_element()];
	let name = named.filter(|(_, room)| *room >= px(NAME_LEAST));
	if let Some((toward_left, room)) = name {
		// Cut on the left, the name keeps its end against the key.
		let words = Words::new(item.name.clone(), Role::Ui, tokens.text.one).named("lane", &format!("name-{}", spot.id)).cut();
		drawn.push(row(toward_left).max_w(room).when(toward_left, |row| row.text_right()).child(words).into_any_element());
	}
	if spot.more > 0 {
		let away = name.is_some_and(|(toward_left, _)| !toward_left);
		drawn.push(row(away).child(Words::new(format!("+{}", spot.more), Role::Count, tokens.text.two)).into_any_element());
	}
	drawn
}

#[cfg(test)]
mod tests {
	use super::*;

	fn at(moments: &[f32]) -> Vec<(f32, usize, usize)> {
		let moments: Vec<(SharedString, f32)> = moments.iter().enumerate().map(|(at, share)| (at.to_string().into(), *share)).collect();
		placed(&moments, px(700.)).into_iter().map(|spot| ((f32::from(spot.x) * 10.).round() / 10., spot.level, spot.more)).collect()
	}

	#[test]
	fn a_moment_is_its_share_of_the_week_and_close_ones_stack_three_high() {
		assert_eq!(at(&[0., 0.5]), [(0., 0, 0), (350., 0, 0)]);
		assert_eq!(at(&[0.5, 0.501, 0.502, 0.503, 0.504]), [(350., 0, 0), (350.7, 1, 0), (351.4, 2, 2)]);
	}

	#[test]
	fn the_picked_name_takes_the_side_with_more_room_and_keeps_clear_of_the_next_square_on_its_level() {
		let spots = |xs: &[(f32, usize)]| xs.iter().enumerate().map(|(at, (x, level))| Placed { id: at.to_string().into(), x: px(*x), level: *level, more: 0 }).collect::<Vec<_>>();
		let room = |(left, room): (bool, Pixels)| (left, f32::from(room));
		// Alone at 100: its key runs 88 to 112, so its name goes right from 116 to the lane's end.
		assert_eq!(room(name_side(&spots(&[(100., 0)]), 0, px(700.))), (false, 584.));
		// A square at 450 on its level starts at 443, so the room on the right ends 12 short of it,
		// 115 wide; the room on the left runs from the lane's start to 4 short of its key at 288.
		assert_eq!(room(name_side(&spots(&[(300., 0), (450., 0)]), 0, px(700.))), (true, 284.));
		// A square at 200 on its left ends at 207, so the left room starts 12 past it, at 219.
		assert_eq!(room(name_side(&spots(&[(600., 0), (200., 0)]), 0, px(700.))), (true, 365.));
		// A square on another level is no neighbour.
		assert_eq!(room(name_side(&spots(&[(600., 0), (620., 1)]), 0, px(700.))), (true, 584.));
	}
}
