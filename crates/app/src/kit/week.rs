//! `v0.6.83` Home week columns: seven day columns from Today plus Later, each a subtle well
//! (`tokens.surface.hover`), Today headed in highlighter (`tokens.surface.highlight`), dates in
//! DotGothic16, and each deadline drawn as a solid space-color block with dark ink (`on_space`),
//! or a washed block when done, or a dashed outline for a missing rhythm deadline.

use gpui_kit::assets::IconName;
use gpui_kit::base::Interpolate as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, BoxShadow, Context, Div, ElementId, Pixels, SharedString, TestSupportExt as _, Window, div, point, px, relative};

use super::home_gap::dashed_outline;
use super::keys::{self, Key, KeyKind};
use super::marks::done_share;
use super::pixel;
use super::words::{Role, Words, striking};
use super::{ctl, reg};
use crate::derive::week::{Thing, WeekColumn, WeekItem, cut_column};
use crate::frame::{mark_done, move_deadline};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::glide::glide;
use crate::pages::home::{HomeModel, HomePage, Week, color_index_of};
use crate::pages::home_next::StarterAction;

/// How Home places the week.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WeekForm {
	/// The days side by side in even columns, Later last; `wide` from 1000 px of week, where a
	/// day's names are at interface size and their times show.
	Band { wide: bool },
	/// One row per day that has something, its day word in a column of its own, then its blocks.
	Agenda,
}

/// The day word's column in the narrow agenda view.
const AGENDA_DAY: f32 = 76.;

/// "Sat 28" (the date in DotGothic16), today's on the highlighter, or "Later".
fn head(column: &WeekColumn, at: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = format!("day-{at}");
	let ink = if column.today { tokens.text.one } else { tokens.text.two };
	let line = h_flex().w_full().min_h(px(26.)).px(px(6.)).py(px(2.)).flex_none().items_baseline().gap(px(4.)).when(column.today, |line| line.bg(tokens.surface.highlight));
	line.child(Words::new(column.short.clone(), Role::Ui, ink).upright().named("week", &thing))
		.children(column.date.map(|date| Words::new(date.to_string(), Role::Count, ink).named("week", &format!("{thing}-date"))))
		.into_any_element()
}

/// The deadline the next card above the week shows.
fn shown_deadline(model: &HomeModel) -> Option<SharedString> {
	model.starters.ready()?.iter().find_map(|starter| match &starter.action {
		StarterAction::Deadline { deadline_id, .. } => Some(deadline_id.clone()),
		_ => None,
	})
}

/// An open deadline held over the week: what a day column's drop moves, and the block drawn
/// lifted under the pointer meanwhile.
#[derive(Clone)]
struct WeekDrag {
	id: SharedString,
	name: SharedString,
	color_index: usize,
	width: Pixels,
}

impl Render for WeekDrag {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let tokens = &cx.look().tokens;
		div()
			.w(self.width)
			.min_h(px(40.))
			.px(px(6.))
			.py(px(4.))
			.bg(tokens.spaces[self.color_index].fill)
			.border_2()
			.border_color(tokens.text.one)
			// Lifted off the week: a hard shadow, as the look draws a key's plate.
			.shadow(vec![BoxShadow { color: gpui_kit::black().opacity(0.45), offset: point(px(4.), px(4.)), blur_radius: px(0.), spread_radius: px(0.), inset: false }])
			.child(Words::new(self.name.clone(), Role::Small, tokens.text.on_space).clamped(3))
	}
}

/// A day column takes a deadline dropped on it, lit in the highlighter while one is held over it;
/// Later, with no single day, takes none.
fn takes_drop(column_el: Div, model: &HomeModel, column: &WeekColumn, cx: &App) -> Div {
	let Some(day) = column.day.clone() else { return column_el };
	let lit = cx.look().tokens.surface.highlight;
	let frame = model.frame.clone();
	column_el
		.drag_over::<WeekDrag>(move |style, _, _, _| style.bg(lit))
		.on_drop(move |drag: &WeekDrag, _, cx| move_deadline(&frame, (&drag.id, &drag.name, Some(drag.color_index)), &day, cx))
}

/// The week inside Home's Deadlines card.
pub(crate) fn week(model: &HomeModel, week: &Week, form: WeekForm, window: &mut Window, cx: &mut App) -> AnyElement {
	let body = match form {
		WeekForm::Band { wide } => band(model, week, wide, window, cx),
		WeekForm::Agenda => agenda(model, week, window, cx),
	};
	div().id(reg("home:week")).w_full().child(glide("week", body, window, cx)).test_support().into_any_element()
}

fn nothing_this_week(cx: &App) -> Words {
	Words::new("Nothing due this week.", Role::Body, cx.look().tokens.text.two).named("week", "nothing")
}

fn band(model: &HomeModel, week: &Week, wide: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (well_bg, gap, head_line) = (tokens.surface.hover, px(6.), px(30.));
	let quiet = !week.has_this_week();
	let columns: Vec<AnyElement> = week
		.columns
		.iter()
		.enumerate()
		.map(|(at, column)| {
			let blocks = if quiet && column.date.is_some() { Vec::new() } else { blocks(model, (column, at), (column.date.is_none() || wide, wide), window, cx) };
			let column_el = v_flex().flex_1().flex_basis(px(0.)).min_w_0().gap(px(4.)).p(px(4.)).bg(well_bg).child(head(column, at, cx)).children(blocks);
			day_named(takes_drop(column_el, model, column, cx), column).into_any_element()
		})
		.collect();
	let row = h_flex().w_full().items_stretch().gap(gap).children(columns);
	if !quiet {
		return row.into_any_element();
	}
	let days = week.columns.iter().filter(|column| column.date.is_some()).count() as f32;
	let across = relative(days / week.columns.len() as f32);
	v_flex()
		.w_full()
		.relative()
		.child(row)
		.child(div().absolute().top(head_line + px(16.)).left_0().w(across).flex().justify_center().child(nothing_this_week(cx)))
		.into_any_element()
}

fn agenda(model: &HomeModel, week: &Week, window: &mut Window, cx: &mut App) -> AnyElement {
	let well_bg = cx.look().tokens.surface.hover;
	let rows: Vec<AnyElement> = week
		.columns
		.iter()
		.enumerate()
		.filter(|(_, column)| !column.items.is_empty() || column.today)
		.map(|(at, column)| {
			let blocks = blocks(model, (column, at), (true, false), window, cx);
			let row_el = h_flex()
				.w_full()
				.items_start()
				.gap(px(8.))
				.p(px(4.))
				.bg(well_bg)
				.child(div().w(px(AGENDA_DAY)).flex_none().child(head(column, at, cx)))
				.child(v_flex().flex_1().min_w_0().gap(px(4.)).children(blocks));
			day_named(takes_drop(row_el, model, column, cx), column).into_any_element()
		})
		.collect();
	let quiet = !week.has_this_week();
	v_flex().w_full().gap(px(6.)).children(quiet.then(|| nothing_this_week(cx))).children(rows).into_any_element()
}

/// A day's column named by its day ("day:week:2026-12-04"), for tests that drop a deadline on it.
fn day_named(column_el: Div, column: &WeekColumn) -> AnyElement {
	match &column.day {
		Some(day) => column_el.id(ElementId::Name(format!("day:week:{day}").into())).test_support().into_any_element(),
		None => column_el.into_any_element(),
	}
}

/// A column's blocks: the first few of a full day and its "+N more", or all once unfolded.
fn blocks(model: &HomeModel, (column, at): (&WeekColumn, usize), (when, wide): (bool, bool), window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let (first, rest) = cut_column(&column.items);
	let shown = if model.unfolded { &column.items[..] } else { first };
	let mut blocks: Vec<AnyElement> = shown.iter().map(|item| block(model, item, (when, wide), window, cx)).collect();
	if !rest.is_empty() {
		let tokens = &cx.look().tokens;
		let words = if model.unfolded { "Show less".to_owned() } else { format!("+{} more", rest.len()) };
		let thing = format!("more-{at}");
		let page = model.page.clone();
		let key = Key::new(ctl("week", &thing), KeyKind::Flat).h(tokens.size.small_key).px(px(6.)).child(Words::new(words, Role::Small, tokens.text.two).named("week", &thing));
		blocks.push(key.on_click(move |_, _, cx| page.update(cx, HomePage::unfold)).into_any_element());
	}
	blocks
}

/// The small key shown over a block under the pointer: "Mark done" or "Undo".
fn tick_key(model: &HomeModel, id: &SharedString, done: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (thing, tip, icon) = if done { (format!("undo-{id}"), "Undo", IconName::Undo2) } else { (format!("done-{id}"), "Mark done", IconName::Check) };
	let (frame, id) = (model.frame.clone(), id.clone());
	let key = Key::new(ctl("week", &thing), KeyKind::Bar)
		.fill(tokens.bar.fill)
		.size(tokens.size.mark_key)
		.corner(tokens.radius.mark_key)
		.justify_center()
		.tip(tip)
		.child(Icon::new(icon).size(px(11.)).text_color(tokens.bar.ink));
	keys::own_press(key.on_click(move |_, _, cx| mark_done(&frame, &id, !done, cx))).into_any_element()
}

/// One thing due (`WeekBlock`): "late" first when past due, its name, and its time or date under it
/// when `when`; `wide` sets the name at interface size.
fn block(model: &HomeModel, item: &WeekItem, (when, wide): (bool, bool), window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let id = item.thing.id().clone();
	let color_index = color_index_of(&model.open, &item.space_id);
	let space_fill = tokens.spaces[color_index].fill;
	let outline = matches!(item.thing, Thing::Outline(_));
	let (check, strike) = done_share(item.done, model.ticks.moment(item.thing.id()).as_ref(), window, cx);
	let tokens = &cx.look().tokens;
	let washed = space_fill.blend(tokens.surface.page.opacity(0.45));
	let block_fill = space_fill.interpolate(&washed, check);
	let on_block_ink = tokens.text.on_space.interpolate(&tokens.text.one, check);
	// The block the card above shows is picked: framed in ink, as is one the teacher points at.
	let shown = model.shown_outline.clone().or_else(|| shown_deadline(model));
	let picked = shown.as_ref() == Some(&id)
		|| model.frame.read(cx).is_target_lit(&format!("deadline:{id}"))
		|| model.lit_deadline.as_ref().is_some_and(|(lit_id, moment)| {
			let moves = &cx.look().moves.lesson;
			*lit_id == id && moment.at(moves.lit_out, moves.lit_in.length + moves.lit_held, Travel::Tone, window, cx) < 1.
		});
	let late = item.late.then(|| {
		h_flex()
			.relative()
			.flex_none()
			.h(tokens.size.chip)
			.px(px(8.))
			.mb(px(2.))
			.items_center()
			.child(pixel::notched_backdrop(tokens.status.wrong, None))
			.child(Words::new("late", Role::Small, tokens.surface.page).named("week", &format!("{id}-late")).medium())
	});
	let name_color = if outline { tokens.text.one } else { on_block_ink };
	let role = if wide { Role::Ui } else { Role::Small };
	let struck = striking(Words::new(item.name.clone(), role, name_color).named("week", &id).clamped(3), Words::new(item.name.clone(), role, name_color).clamped(3), strike);
	let when = item.detail.clone().filter(|_| when).map(|when| Words::new(when, Role::Small, name_color).upright().named("week", &format!("{id}-when")).cut());
	let hover_tick = div().absolute().top(px(4.)).right(px(4.)).child(tick_key(model, &id, item.done, cx)).into_any_element();
	let key = if outline {
		Key::new(ctl("week", &id), KeyKind::Flat)
			.relative()
			.corner(px(0.))
			.child(dashed_outline(if picked { tokens.text.one } else { space_fill }))
	} else {
		Key::new(ctl("week", &id), KeyKind::Flat)
			.relative()
			.fill(block_fill)
			.fill_share(1. - 0.25 * check)
			.corner(px(0.))
			.border_2()
			.border_color(if picked { tokens.text.one } else { block_fill })
	};
	let key = key
		.lead(div(), hover_tick)
		.w_full()
		.min_w_0()
		.min_h(px(40.))
		.px(px(6.))
		.py(px(4.))
		.flex_col()
		.items_start()
		.children(late)
		.child(div().w_full().min_w_0().child(struck))
		.children(when);
	let (page, thing) = (model.page.clone(), item.thing.clone());
	let key = key.on_click(move |_, _, cx| page.update(cx, |page, cx| page.pick(thing.clone(), cx)));
	// An open deadline can be dragged to another day; an outline or one done cannot.
	match &item.thing {
		Thing::Deadline(id) if !item.done => {
			let drag = WeekDrag { id: id.clone(), name: item.name.clone(), color_index, width: px(140.) };
			div().id(ElementId::Name(format!("drag:week:{id}").into())).w_full().on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone())).child(key).test_support().into_any_element()
		}
		_ => key.into_any_element(),
	}
}
