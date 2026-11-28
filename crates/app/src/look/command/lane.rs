//! Command's week lane, heading Home's "Due": the next seven days as a picture on the well tone,
//! time running left to right in seven equal day slots told apart by tone, with a "now" line in
//! today's slot. Each deadline is a small square in its space's colour at the moment it is due; a
//! late one sits at the left end with the late colour down its side, one done today is at 40 % with
//! a check, and one that looks missing is a dashed square on its day. Squares closer than a mark's
//! room stack upward, three at most, the third counting the rest. The picked one is larger, with its
//! name beside it; a click on a square picks it, and its tooltip names it and its time left. The
//! days' names run under the lane.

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

/// The side with more room beside the `at`th square for its name, up to the next square on its
/// level or the lane's end: true for its left; and how much room that is.
fn name_side(spots: &[Placed], at: usize, width: Pixels) -> (bool, Pixels) {
	let spot = &spots[at];
	let others = spots.iter().enumerate().filter(|(other, placed)| *other != at && placed.level == spot.level).map(|(_, placed)| placed.x);
	let (mut left, mut right) = (px(0.), width);
	for x in others {
		if x < spot.x {
			left = left.max(x + px(MARK / 2. + PATCH));
		} else {
			right = right.min(x - px(MARK / 2. + PATCH));
		}
	}
	let half = px(PICKED / 2. + PATCH + 4.);
	let (on_left, on_right) = (spot.x - half - left, right - spot.x - half);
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
	let marks: Vec<AnyElement> = marks.collect();
	let lane = div().id(reg("home:lane")).relative().w(width).h(px(HEIGHT)).rounded(px(10.)).bg(tokens.surface.well).overflow_hidden().child(h_flex().size_full().children(slots)).child(now).children(marks).test_support();
	let days = week.columns.iter().filter(|column| column.date.is_some()).enumerate().map(|(at, column)| {
		let (words, tone) = if column.today { ("Today".to_owned(), tokens.text.one) } else { (column.short.clone(), tokens.text.three) };
		// Centred in its slot, a day's name fits the narrowest lane.
		div().w(slot).flex_none().flex().justify_center().child(Words::new(words, Role::Ui, tone).named("lane", &format!("day-{at}")))
	});
	v_flex().w(width).gap(px(6.)).child(lane).child(h_flex().w(width).children(days)).into_any_element()
}

/// One thing's square at its place, as a key that picks it. `named`: it is picked, with the side and
/// the room for its name beside it.
fn square(model: &HomeModel, week: &Week, item: &WeekItem, (spot, named, width): (&Placed, Option<(bool, Pixels)>, Pixels), cx: &App) -> AnyElement {
	let picked = named.is_some();
	let tokens = &cx.look().tokens;
	let colour = colour_of(&model.open, &item.space_id);
	let size = px(if picked { PICKED } else { MARK });
	let drawn = match (&item.thing, week.cards.get(item.thing.id())) {
		(Thing::Outline(_), _) => missing_mark(colour, size, cx),
		(Thing::Deadline(_), Some(Card::Deadline { kind, .. })) => {
			let state = if item.done { State::Done } else if item.late { State::Late } else { State::Open };
			deadline_mark(colour, kind, state, size, cx)
		}
		(Thing::Deadline(_), _) => deadline_mark(colour, "", State::Open, size, cx),
	};
	let left = item.due_ms().map(|due| time_left::long(due, model.now_ms));
	let tip: SharedString = left.map_or_else(|| item.name.to_string(), |left| format!("{}, {left}", item.name)).into();
	let page = model.page.clone();
	let id = spot.id.clone();
	let key = Key::new(ctl("lane", &spot.id), KeyKind::Flat).corner(px(6.)).p(px(PATCH)).child(drawn).tip(tip).on_click(move |_, _, cx| page.update(cx, |page, cx| page.pick(Some(id.clone()), cx)));
	let reach = size + px(PATCH * 2.);
	let top = px(HEIGHT - FOOT) - reach - px(LEVEL) * spot.level as f32;
	let x = (spot.x - reach / 2.).clamp(px(0.), width - reach);
	let more = (spot.more > 0).then(|| Words::new(format!("+{}", spot.more), Role::Count, tokens.text.two));
	// The picked one's name sits on the side with more room, cut short of the next square there.
	let name = named.filter(|(_, room)| *room >= px(NAME_LEAST)).map(|(_, room)| div().max_w(room).min_w_0().flex().child(Words::new(item.name.clone(), Role::Ui, tokens.text.one).cut()));
	let toward_left = named.is_some_and(|(left, _)| left);
	let beside = h_flex().absolute().top(top).h(reach).gap(px(4.)).items_center();
	let beside = if toward_left { beside.right(width - x - reach).flex_row_reverse() } else { beside.left(x) };
	beside.child(key).children(more).children(name).into_any_element()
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
	fn the_picked_name_takes_the_side_with_more_room_up_to_the_next_square_on_its_level() {
		let spots = |xs: &[(f32, usize)]| xs.iter().enumerate().map(|(at, (x, level))| Placed { id: at.to_string().into(), x: px(*x), level: *level, more: 0 }).collect::<Vec<_>>();
		let room = |(left, room): (bool, Pixels)| (left, f32::from(room));
		// Alone near the left end: its name goes right, to the lane's end.
		assert_eq!(room(name_side(&spots(&[(100., 0)]), 0, px(700.))), (false, 584.));
		// A neighbour on its level 150 to the right and none to the left: left, to the lane's start.
		assert_eq!(room(name_side(&spots(&[(300., 0), (450., 0)]), 0, px(700.))), (true, 284.));
		// A square on another level is no neighbour.
		assert_eq!(room(name_side(&spots(&[(600., 0), (620., 1)]), 0, px(700.))), (true, 584.));
	}
}
