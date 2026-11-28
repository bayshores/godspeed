//! The week: today, the six days after it and Later, with a block for each deadline on its day and
//! an outline for one that looks missing. A look places it as a band of columns or, on a narrow
//! page, as an agenda of the days that have something. Every block's fill is the look's own tone,
//! and its space's colour is only its small square. In the band's narrow columns a block holds its
//! name, and "Late" and the time sit on a line under it; in the agenda they sit in the block.
//!
//! Where a click on a block opens its card, the block shows its "Mark done" key over its square
//! under the pointer, and a block done today its "Undo". Marking done fills the check in the
//! space's colour, strikes the name through from the left and dims it; Undo plays it back. In a
//! look with a lead, a click turns the lead to the block instead, and the lead's block is picked.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{Interpolate as _, Selectable as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px, relative};

use super::keys::{self, Key, KeyKind};
use super::marks::square;
use super::week_card::card;
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::derive::week::{Thing, WeekColumn, WeekItem, cut_column};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::motion::{Travel, glide::glide};
use crate::pages::home::{HomeModel, HomePage, Week, colour_of};

/// How a look places the week.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WeekForm {
	/// The days side by side in even columns, Later last.
	Band,
	/// One row per day that has something, its day word in a column of its own, then its blocks.
	Agenda,
}

/// What a click on a block does.
#[derive(Clone)]
pub(crate) enum Pick {
	/// Opens the block's card, and the block holds its own Mark done key.
	Card,
	/// Turns the page's lead to the block, or back from it to the one Home picks. The block of the
	/// thing the lead holds, by its id, is picked.
	Lead(Option<SharedString>),
}

/// Where a look places the week.
pub(crate) struct WeekPlace {
	pub(crate) form: WeekForm,
	pub(crate) pick: Pick,
	/// A tick under each day's name where the day starts.
	pub(crate) ticks: bool,
	/// After the days' names in the band, or as the agenda's last row: a key such as "Add a deadline".
	pub(crate) end: Option<AnyElement>,
}

/// The day word's column in the agenda.
const AGENDA_DAY: f32 = 72.;
/// A day's tick under its name.
const TICK: f32 = 6.;

/// "Today", "Sat 28", "Later", one line of the look's interface words high, with its tick under it
/// where the look draws one.
fn head(column: &WeekColumn, at: usize, ticks: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let line = h_flex().h(tokens.type_.ui.line).flex_none().gap(px(4.));
	let thing = format!("day-{at}");
	let line = match column.date {
		_ if column.today => line.child(Words::new("Today", Role::Ui, tokens.text.one).named("week", &thing)),
		Some(date) => line.child(Words::new(column.short.clone(), Role::Ui, tokens.text.two).named("week", &thing)).child(Words::new(date.to_string(), Role::Ui, tokens.text.three).named("week", &format!("{thing}-date"))),
		None => line.child(Words::new(column.short.clone(), Role::Ui, tokens.text.two).named("week", &thing)),
	};
	let tick = ticks.then(|| div().w(px(1.)).h(px(TICK)).bg(tokens.surface.data));
	v_flex().flex_none().gap(px(2.)).child(line).children(tick).into_any_element()
}

/// The week as the look places it. "Nothing due this week." runs across the days when only Later
/// has something.
pub(crate) fn week(model: &HomeModel, week: &Week, place: WeekPlace, window: &mut Window, cx: &mut App) -> AnyElement {
	let body = match place.form {
		WeekForm::Band => band(model, week, place, window, cx),
		WeekForm::Agenda => agenda(model, week, place, window, cx),
	};
	div().id(reg("home:week")).w_full().child(glide("week", body, window, cx)).test_support().into_any_element()
}

fn nothing_this_week(cx: &App) -> Words {
	Words::new("Nothing due this week.", Role::Body, cx.look().tokens.text.three).named("week", "nothing")
}

fn band(model: &HomeModel, week: &Week, place: WeekPlace, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	// Today's column is a step rounder than its blocks.
	let (today_fill, corner, gap, head_line) = (tokens.surface.today, tokens.radius.block + px(2.), px(8.), tokens.type_.ui.line);
	let quiet = !week.has_this_week();
	let columns: Vec<AnyElement> = week
		.columns
		.iter()
		.enumerate()
		.map(|(at, column)| {
			let blocks = if quiet && column.date.is_some() { Vec::new() } else { blocks(model, week, (column, at), (&place.pick, true), window, cx) };
			let column_box = v_flex().flex_1().flex_basis(px(0.)).min_w_0().gap(px(4.)).p(px(4.)).rounded(corner).when(column.today, |column| column.bg(today_fill));
			column_box.child(head(column, at, place.ticks, cx)).children(blocks).into_any_element()
		})
		.collect();
	let end = place.end.map(|end| div().flex_none().p(px(4.)).child(end));
	let row = h_flex().w_full().items_stretch().gap(gap).children(columns).children(end);
	if !quiet {
		return row.into_any_element();
	}
	// The line sits under the days' heads, centred across the seven of them.
	let days = week.columns.iter().filter(|column| column.date.is_some()).count() as f32;
	let across = relative(days / week.columns.len() as f32);
	v_flex().w_full().relative().child(row).child(div().absolute().top(head_line + px(16.)).left_0().w(across).flex().justify_center().child(nothing_this_week(cx))).into_any_element()
}

fn agenda(model: &HomeModel, week: &Week, place: WeekPlace, window: &mut Window, cx: &mut App) -> AnyElement {
	let rows: Vec<AnyElement> = week
		.columns
		.iter()
		.enumerate()
		.filter(|(_, column)| !column.items.is_empty())
		.map(|(at, column)| {
			let blocks = blocks(model, week, (column, at), (&place.pick, false), window, cx);
			h_flex().w_full().items_start().gap(px(8.)).child(div().w(px(AGENDA_DAY)).flex_none().pt(px(4.)).child(head(column, at, false, cx))).child(h_flex().flex_1().min_w_0().flex_wrap().gap(px(6.)).children(blocks)).into_any_element()
		})
		.collect();
	let quiet = !week.has_this_week();
	v_flex().w_full().gap(px(6.)).children(quiet.then(|| nothing_this_week(cx))).children(rows).children(place.end).into_any_element()
}

/// A column's blocks: the first few of a full day and its "+2", or all of them once unfolded.
/// `under`: in the band's narrow columns, "Late" and the time go on a line under each block.
fn blocks(model: &HomeModel, week: &Week, (column, at): (&WeekColumn, usize), (pick, under): (&Pick, bool), window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let (first, rest) = cut_column(&column.items);
	let shown = if model.unfolded { &column.items[..] } else { first };
	// The time shows in today's column and the date in Later's, where the head names no day.
	let detail = column.today || column.date.is_none();
	let mut blocks: Vec<AnyElement> = shown.iter().map(|item| block(model, week, item, pick, (detail, under), window, cx)).collect();
	if !rest.is_empty() {
		let tokens = &cx.look().tokens;
		let words = if model.unfolded { "Fewer".to_owned() } else { format!("+{}", rest.len()) };
		let thing = format!("more-{at}");
		let page = model.page.clone();
		let key = Key::new(ctl("week", &thing), KeyKind::Flat).h(tokens.size.block).px(px(8.)).child(Words::new(words, Role::Ui, tokens.text.three).named("week", &thing));
		blocks.push(key.on_click(move |_, _, cx| page.update(cx, HomePage::unfold)).into_any_element());
	}
	blocks
}

/// How far a block is in its done form, 0 to 1, for its check and for its strike: a block marked
/// done here moves into it, one undone moves out of it, and any other is at rest.
fn done_share(item: &WeekItem, ticked: &HashMap<SharedString, Moment>, window: &mut Window, cx: &App) -> (f32, f32) {
	let rest = if item.done { 1. } else { 0. };
	let Some(moment) = ticked.get(item.thing.id()) else { return (rest, rest) };
	let moves = cx.look().moves.done;
	let (check, strike) = (moment.at(moves.check, Duration::ZERO, Travel::Tone, window, cx), moment.at(moves.strike, Duration::ZERO, Travel::Place, window, cx));
	if item.done { (check, strike) } else { (1. - check, 1. - strike) }
}

/// The small key over a block's square: "Mark done", or "Undo" on one done today.
fn tick_key(model: &HomeModel, id: &SharedString, done: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (thing, tip, icon) = if done { (format!("undo-{id}"), "Undo", IconName::Undo2) } else { (format!("done-{id}"), "Mark done", IconName::Check) };
	let (page, id) = (model.page.clone(), id.clone());
	let key = Key::new(ctl("week", &thing), KeyKind::Plain).size(tokens.size.mark_key).corner(tokens.radius.mark_key).justify_center().tip(tip).child(Icon::new(icon).size(px(12.)).text_color(tokens.text.one));
	// A press here is the key's, not the block's, so the block's card does not open.
	keys::own_press(key.on_click(move |_, _, cx| page.update(cx, |page, cx| page.set_done(id.clone(), !done, cx)))).into_any_element()
}

fn block(model: &HomeModel, week: &Week, item: &WeekItem, pick: &Pick, (detail, under): (bool, bool), window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let id = item.thing.id().clone();
	let colour = colour_of(&model.open, &item.space_id);
	let fill = tokens.spaces[colour].fill;
	let outline = matches!(item.thing, Thing::Outline(_));
	let (check, strike) = done_share(item, &model.ticked, window, cx);
	let tokens = &cx.look().tokens;
	let (height, first) = (tokens.size.block, (tokens.size.block - Role::Key.of(tokens).line) / 2.);
	let words = tokens.text.one.interpolate(&tokens.text.three, strike);
	// The square and the key over it sit in a box one block high, so they keep to the name's first line.
	let slot = |mark: AnyElement| div().h(height).flex_none().flex().items_center().child(mark).into_any_element();
	let mark = slot(div().relative().size(px(12.)).flex_none().flex().items_center().justify_center().child(square(colour, cx).size(px(6.)).opacity(1. - check)).child(div().absolute().inset_0().opacity(check).child(Icon::new(IconName::Check).size(px(12.)).text_color(fill))).into_any_element());
	let late = item.late.then(|| Words::new("Late", Role::Ui, tokens.status.wrong).named("week", &format!("{id}-late")));
	// A column's narrow block wraps its name onto a second line before it cuts it; the agenda's has the row's room.
	let fit = |name: Words| if under { name.clamped(2) } else { name.cut() };
	let colour_of_name = if outline { tokens.text.two } else { words };
	let name = fit(Words::new(item.name.clone(), Role::Key, colour_of_name).named("week", &id));
	let name = if strike >= 1. { name.struck() } else { name };
	// While the strike runs, a struck copy laid out as the name is shown up to `strike` of its width.
	let running = (strike > 0.01 && strike < 1.).then(|| {
		let copy = div().absolute().top_0().left_0().w(relative(1. / strike)).child(fit(Words::new(item.name.clone(), Role::Key, colour_of_name).struck()));
		div().absolute().top_0().left_0().bottom_0().w(relative(strike)).overflow_hidden().child(copy)
	});
	let struck = div().relative().min_w_0().child(name).children(running);
	let when = item.detail.clone().filter(|_| detail).map(|when| Words::new(when, Role::Ui, tokens.text.three).named("week", &format!("{id}-when")).cut());
	let key = match (outline, pick) {
		(true, _) => Key::new(ctl("week", &id), KeyKind::Flat).border_1().border_dashed().border_color(fill).child(mark),
		(false, Pick::Card) => Key::new(ctl("week", &id), KeyKind::Plain).fill_share(1. - check).lead(mark, slot(tick_key(model, &id, item.done, cx))),
		(false, Pick::Lead(_)) => Key::new(ctl("week", &id), KeyKind::Plain).child(mark),
	};
	let key = key.w_full().min_w_0();
	let (key, line) = if under {
		// A day's column is about 80 pt at its narrowest, so the block keeps its sides tight to leave the name its words.
		let name_box = div().min_w_0().py(first).child(struck);
		(key.px(px(4.)).gap(px(4.)).items_start().min_h(height).child(name_box), (late.is_some() || when.is_some()).then(|| h_flex().min_w_0().px(px(4.)).gap(px(6.)).children(late).children(when)))
	} else {
		(key.px(px(6.)).gap(px(6.)).h(height).children(late).child(struck).child(div().flex_1()).children(when), None)
	};
	let block = match (pick, week.cards.get(&id).cloned()) {
		(Pick::Lead(held), _) => {
			let (page, lead) = (model.page.clone(), held.as_ref() == Some(&id));
			let turn = id.clone();
			key.selected(lead).on_click(move |_, _, cx| page.update(cx, |page, cx| page.pick((!lead).then(|| turn.clone()), cx))).into_any_element()
		}
		(Pick::Card, None) => key.into_any_element(),
		(Pick::Card, Some(shown)) => {
			let (frame, page, teacher) = (model.frame.clone(), model.page.clone(), model.teacher.clone());
			Popover::new(SharedString::from(format!("card:{id}"))).trigger(key).w(px(320.)).p(px(16.)).content(move |_, window, cx| card(&shown, (&frame, &page), colour, &teacher, window, cx)).into_any_element()
		}
	};
	match line {
		None => block,
		Some(line) => v_flex().w_full().min_w_0().gap(px(2.)).child(block).child(line).into_any_element(),
	}
}
