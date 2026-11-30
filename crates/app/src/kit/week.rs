//! `v0.6.83` Home week columns: seven day columns from Today plus Later, each a subtle well
//! (`tokens.surface.hover`), Today headed in highlighter (`tokens.surface.highlight`), dates in
//! DotGothic16, and each deadline drawn as a solid space-color block with dark ink (`on_space`),
//! or a washed block when done, or a dashed outline for a missing rhythm deadline.

use gpui_kit::assets::IconName;
use gpui_kit::base::Interpolate as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, SharedString, TestSupportExt as _, Window, div, px, relative};

use super::home_gap::dashed_outline;
use super::keys::{self, Key, KeyKind};
use super::marks::done_share;
use super::popup;
use super::week_card::card;
use super::words::{Role, Words, striking};
use super::{ctl, reg};
use crate::derive::week::{Thing, WeekColumn, WeekItem, cut_column};
use crate::frame::mark_done;
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::glide::glide;
use crate::pages::home::{HomeModel, HomePage, Week, color_index_of};

/// How Home places the week.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WeekForm {
	/// The days side by side in even columns, Later last.
	Band,
	/// One row per day that has something, its day word in a column of its own, then its blocks.
	Agenda,
}

/// The day word's column in the narrow agenda view.
const AGENDA_DAY: f32 = 76.;

/// "Today" (highlighted), "Sat 28" (date in DotGothic16), or "Later".
fn head(column: &WeekColumn, at: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = format!("day-{at}");
	let line = h_flex().w_full().min_h(px(26.)).px(px(6.)).py(px(2.)).flex_none().items_baseline().gap(px(4.));
	match column.date {
		_ if column.today => line
			.bg(tokens.surface.highlight)
			.child(Words::new("Today", Role::Ui, tokens.text.one).named("week", &thing)),
		Some(date) => line
			.child(Words::new(column.short.clone(), Role::Ui, tokens.text.two).named("week", &thing))
			.child(Words::new(date.to_string(), Role::Count, tokens.text.two).named("week", &format!("{thing}-date"))),
		None => line.child(Words::new(column.short.clone(), Role::Ui, tokens.text.two).named("week", &thing)),
	}
	.into_any_element()
}

/// The week inside Home's Deadlines card.
pub(crate) fn week(model: &HomeModel, week: &Week, form: WeekForm, window: &mut Window, cx: &mut App) -> AnyElement {
	let body = match form {
		WeekForm::Band => band(model, week, window, cx),
		WeekForm::Agenda => agenda(model, week, window, cx),
	};
	div().id(reg("home:week")).w_full().child(glide("week", body, window, cx)).test_support().into_any_element()
}

fn nothing_this_week(cx: &App) -> Words {
	Words::new("Nothing due this week.", Role::Body, cx.look().tokens.text.two).named("week", "nothing")
}

fn band(model: &HomeModel, week: &Week, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (well_bg, gap, head_line) = (tokens.surface.hover, px(6.), px(30.));
	let quiet = !week.has_this_week();
	let columns: Vec<AnyElement> = week
		.columns
		.iter()
		.enumerate()
		.map(|(at, column)| {
			let blocks = if quiet && column.date.is_some() { Vec::new() } else { blocks(model, week, (column, at), true, window, cx) };
			v_flex()
				.flex_1()
				.flex_basis(px(0.))
				.min_w_0()
				.gap(px(4.))
				.p(px(4.))
				.bg(well_bg)
				.child(head(column, at, cx))
				.children(blocks)
				.into_any_element()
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
			let blocks = blocks(model, week, (column, at), false, window, cx);
			h_flex()
				.w_full()
				.items_start()
				.gap(px(8.))
				.p(px(4.))
				.bg(well_bg)
				.child(div().w(px(AGENDA_DAY)).flex_none().child(head(column, at, cx)))
				.child(v_flex().flex_1().min_w_0().gap(px(4.)).children(blocks))
				.into_any_element()
		})
		.collect();
	let quiet = !week.has_this_week();
	v_flex().w_full().gap(px(6.)).children(quiet.then(|| nothing_this_week(cx))).children(rows).into_any_element()
}

/// A column's blocks: the first few of a full day and its "+N more", or all once unfolded.
fn blocks(model: &HomeModel, week: &Week, (column, at): (&WeekColumn, usize), under: bool, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let (first, rest) = cut_column(&column.items);
	let shown = if model.unfolded { &column.items[..] } else { first };
	let detail = column.today || column.date.is_none();
	let mut blocks: Vec<AnyElement> = shown.iter().map(|item| block(model, week, item, (detail, under), window, cx)).collect();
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

fn block(model: &HomeModel, week: &Week, item: &WeekItem, (detail, under): (bool, bool), window: &mut Window, cx: &mut App) -> AnyElement {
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
	let lit = model.frame.read(cx).is_target_lit(&format!("deadline:{id}"))
		|| model.lit_deadline.as_ref().is_some_and(|(lit_id, moment)| {
			let moves = &cx.look().moves.lesson;
			*lit_id == id && moment.at(moves.lit_out, moves.lit_in.length + moves.lit_held, Travel::Tone, window, cx) < 1.
		});
	let late = item.late.then(|| {
		div()
			.px(px(5.))
			.rounded(tokens.radius.block)
			.bg(tokens.status.wrong)
			.child(Words::new("late", Role::Small, tokens.text.on_space).named("week", &format!("{id}-late")).medium())
	});
	let fit = |name: Words| if under { name.clamped(3) } else { name.cut() };
	let name_color = if outline { tokens.text.one } else { on_block_ink };
	let role = if under { Role::Small } else { Role::Ui };
	let struck = striking(fit(Words::new(item.name.clone(), role, name_color).named("week", &id)), fit(Words::new(item.name.clone(), role, name_color)), strike);
	let when_color = if outline || under { tokens.text.two } else { on_block_ink };
	let when = item.detail.clone().filter(|_| detail).map(|when| Words::new(when, Role::Small, when_color).named("week", &format!("{id}-when")).cut());
	let rest_mark = if check > 0.01 {
		div().size(px(14.)).flex_none().flex().items_center().justify_center().opacity(check).child(Icon::new(IconName::Check).size(px(11.)).text_color(name_color)).into_any_element()
	} else {
		div().w(px(0.)).into_any_element()
	};
	let hover_tick = div().absolute().top(px(4.)).right(px(4.)).child(tick_key(model, &id, item.done, cx)).into_any_element();
	let key = if outline {
		Key::new(ctl("week", &id), KeyKind::Flat)
			.relative()
			.corner(px(0.))
			.child(dashed_outline(if lit { tokens.text.one } else { space_fill }))
	} else {
		Key::new(ctl("week", &id), KeyKind::Flat)
			.relative()
			.fill(block_fill)
			.fill_share(1. - 0.25 * check)
			.corner(px(0.))
			.border_2()
			.border_color(if lit { tokens.text.one } else { block_fill })
			.lead(rest_mark, hover_tick)
	};
	let key = key.w_full().min_w_0();
	let (key, line) = if under {
		let name_box = div().flex_1().min_w_0().py(px(4.)).child(struck);
		(
			key.px(px(6.)).gap(px(4.)).items_start().min_h(px(36.)).child(name_box),
			(late.is_some() || when.is_some()).then(|| h_flex().min_w_0().px(px(2.)).gap(px(6.)).items_center().children(late).children(when)),
		)
	} else {
		(key.px(px(8.)).gap(px(6.)).min_h(px(36.)).py(px(4.)).children(late).child(div().flex_1().min_w_0().child(struck)).children(when), None)
	};
	let block = match week.cards.get(&id).cloned() {
		None => key.into_any_element(),
		Some(shown) => {
			let (frame, teacher) = (model.frame.clone(), model.teacher.clone());
			popup::card(format!("week:{id}"), key, Anchor::TopLeft, move |control, window, cx| card(&shown, &frame, color_index, &teacher, &control, window, cx), window, cx)
		}
	};
	match line {
		None => block,
		Some(line) => v_flex().w_full().min_w_0().gap(px(3.)).child(block).child(line).into_any_element(),
	}
}
