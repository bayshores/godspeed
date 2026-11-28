//! The week: today, the six days after it and Later, with a block for each deadline on its day and
//! an outline for one that looks missing. A look places it as a band of columns or, on a narrow
//! page, as an agenda of the days that have something. Every block's fill is the look's own tone,
//! and its space's colour is only its small square. In the band's narrow columns a block holds its
//! name, and "Late" and the time sit on a line under it; in the agenda they sit in the block.
//!
//! Under the pointer a block shows its "Mark done" key over its square, and a block done today its
//! "Undo". Marking done fills the check in the space's colour, strikes the name through from the
//! left and dims it; Undo plays it back. A click on a block opens its card.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::Interpolate as _;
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

/// The day word's column in the agenda.
const AGENDA_DAY: f32 = 72.;

/// The thing's id in the test ids and the cards' map.
fn thing_id(thing: &Thing) -> &SharedString {
	match thing {
		Thing::Deadline(id) | Thing::Outline(id) => id,
	}
}

/// "Today", "Sat 28", "Later", one line of the look's interface words high.
fn head(column: &WeekColumn, at: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let line = h_flex().h(tokens.type_.ui.line).flex_none().gap(px(4.));
	let thing = format!("day-{at}");
	match column.date {
		_ if column.today => line.child(Words::new("Today", Role::Ui, tokens.text.one).named("week", &thing)),
		Some(date) => line.child(Words::new(column.short.clone(), Role::Ui, tokens.text.two).named("week", &thing)).child(Words::new(date.to_string(), Role::Ui, tokens.text.three).named("week", &format!("{thing}-date"))),
		None => line.child(Words::new(column.short.clone(), Role::Ui, tokens.text.two).named("week", &thing)),
	}
	.into_any_element()
}

/// The week as the look places it. "Nothing due this week." runs across the days when only Later
/// has something.
pub(crate) fn week(model: &HomeModel, week: &Week, form: WeekForm, window: &mut Window, cx: &mut App) -> AnyElement {
	let body = match form {
		WeekForm::Band => band(model, week, window, cx),
		WeekForm::Agenda => agenda(model, week, window, cx),
	};
	div().id(reg("home:week")).w_full().child(glide("week", body, window, cx)).test_support().into_any_element()
}

fn nothing_this_week(cx: &App) -> Words {
	Words::new("Nothing due this week.", Role::Body, cx.look().tokens.text.three).named("week", "nothing")
}

fn band(model: &HomeModel, week: &Week, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (today_fill, gap, head_line) = (tokens.keys.flat.hover, px(8.), tokens.type_.ui.line);
	let quiet = !week.has_this_week();
	let columns: Vec<AnyElement> = week
		.columns
		.iter()
		.enumerate()
		.map(|(at, column)| {
			let blocks = if quiet && column.date.is_some() { Vec::new() } else { blocks(model, week, (column, at), true, window, cx) };
			let column_box = v_flex().flex_1().flex_basis(px(0.)).min_w_0().gap(px(4.)).p(px(4.)).rounded(px(8.)).when(column.today, |column| column.bg(today_fill));
			column_box.child(head(column, at, cx)).children(blocks).into_any_element()
		})
		.collect();
	let row = h_flex().w_full().items_stretch().gap(gap).children(columns);
	if !quiet {
		return row.into_any_element();
	}
	// The line sits under the days' heads, centred across the seven of them.
	let days = week.columns.iter().filter(|column| column.date.is_some()).count() as f32;
	let across = relative(days / week.columns.len() as f32);
	v_flex().w_full().relative().child(row).child(div().absolute().top(head_line + px(16.)).left_0().w(across).flex().justify_center().child(nothing_this_week(cx))).into_any_element()
}

fn agenda(model: &HomeModel, week: &Week, window: &mut Window, cx: &mut App) -> AnyElement {
	let rows: Vec<AnyElement> = week
		.columns
		.iter()
		.enumerate()
		.filter(|(_, column)| !column.items.is_empty())
		.map(|(at, column)| {
			let blocks = blocks(model, week, (column, at), false, window, cx);
			h_flex().w_full().items_start().gap(px(8.)).child(div().w(px(AGENDA_DAY)).flex_none().pt(px(4.)).child(head(column, at, cx))).child(h_flex().flex_1().min_w_0().flex_wrap().gap(px(6.)).children(blocks)).into_any_element()
		})
		.collect();
	let quiet = !week.has_this_week();
	v_flex().w_full().gap(px(6.)).children(quiet.then(|| nothing_this_week(cx))).children(rows).into_any_element()
}

/// A column's blocks: the first few of a full day and its "+2", or all of them once unfolded.
/// `under`: in the band's narrow columns, "Late" and the time go on a line under each block.
fn blocks(model: &HomeModel, week: &Week, (column, at): (&WeekColumn, usize), under: bool, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let (first, rest) = cut_column(&column.items);
	let shown = if model.unfolded { &column.items[..] } else { first };
	// The time shows in today's column and the date in Later's, where the head names no day.
	let detail = column.today || column.date.is_none();
	let mut blocks: Vec<AnyElement> = shown.iter().map(|item| block(model, week, item, (detail, under), window, cx)).collect();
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
	let Some(moment) = ticked.get(thing_id(&item.thing)) else { return (rest, rest) };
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

fn block(model: &HomeModel, week: &Week, item: &WeekItem, (detail, under): (bool, bool), window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let id = thing_id(&item.thing).clone();
	let colour = colour_of(&model.open, &item.space_id);
	let fill = tokens.spaces[colour].fill;
	let outline = matches!(item.thing, Thing::Outline(_));
	let (check, strike) = done_share(item, &model.ticked, window, cx);
	let tokens = &cx.look().tokens;
	let words = tokens.text.one.interpolate(&tokens.text.three, strike);
	let mark = div().relative().size(px(12.)).flex_none().flex().items_center().justify_center().child(square(colour, cx).size(px(6.)).opacity(1. - check)).child(div().absolute().inset_0().opacity(check).child(Icon::new(IconName::Check).size(px(12.)).text_color(fill)));
	let late = item.late.then(|| Words::new("Late", Role::Ui, tokens.status.wrong).named("week", &format!("{id}-late")));
	let name = Words::new(item.name.clone(), Role::Key, if outline { tokens.text.two } else { words }).named("week", &id).cut();
	let struck = div().relative().min_w_0().child(name).child(div().absolute().left_0().top(relative(0.5)).h(px(1.)).w(relative(strike)).bg(words));
	let when = item.detail.clone().filter(|_| detail).map(|when| Words::new(when, Role::Ui, tokens.text.three).named("week", &format!("{id}-when")).cut());
	let key = if outline {
		Key::new(ctl("week", &id), KeyKind::Flat).border_1().border_dashed().border_color(fill).child(mark)
	} else {
		let tick = tick_key(model, &id, item.done, cx);
		Key::new(ctl("week", &id), KeyKind::Plain).fill_share(1. - check).lead(mark, tick)
	};
	let key = key.w_full().min_w_0().h(tokens.size.block).px(px(6.)).gap(px(6.));
	let (key, line) = if under {
		(key.child(struck), (late.is_some() || when.is_some()).then(|| h_flex().min_w_0().px(px(6.)).gap(px(6.)).children(late).children(when)))
	} else {
		(key.children(late).child(struck).child(div().flex_1()).children(when), None)
	};
	let block = match week.cards.get(&id).cloned() {
		None => key.into_any_element(),
		Some(shown) => {
			let (frame, page, teacher) = (model.frame.clone(), model.page.clone(), model.teacher.clone());
			Popover::new(SharedString::from(format!("card:{id}"))).trigger(key).w(px(320.)).p(px(16.)).content(move |_, window, cx| card(&shown, (&frame, &page), colour, &teacher, window, cx)).into_any_element()
		}
	};
	match line {
		None => block,
		Some(line) => v_flex().w_full().min_w_0().gap(px(2.)).child(block).child(line).into_any_element(),
	}
}
