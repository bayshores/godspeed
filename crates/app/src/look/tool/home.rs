//! Tool's Home: one surface with a few large regions told apart by depth and space. The head holds
//! the date as the title, the studied line beside it and the study well at its right; under it the
//! lead slab and the week's well in the main column, Unfinished and Work on next in the side
//! column, and the spaces' well across both. A narrower page stacks them in one column. Where the
//! main column is too narrow for the week's track, the track runs across both columns under the
//! lists, and where the page is too, the week is an agenda of the days that have something. The
//! regions arrive one after another in reading order when the app opens. A new learner sees a short
//! centred column; a learner with no deadline sees the no-deadline line in the week's place.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Pixels, TestSupportExt as _, Window, div, px};

use super::home_lists::{spaces, unfinished, work_on};
use super::lead::{lead, start};
use crate::kit::deadline_keys::{add_deadline, no_deadlines, to_deadlines};
use crate::kit::keys::{self, KeyKind};
use crate::kit::placeholder::{block, part};
use crate::kit::{ctl, reg};
use crate::kit::study::{space_chip, study_field, study_key};
use crate::kit::week::{Pick, WeekForm, WeekPlace, week};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::motion::Travel;
use crate::pages::home::{HomeForm, HomeModel};
use crate::records::Read;

/// A page's content is capped and centred beyond this.
const CONTENT: f32 = 1480.;
/// The side column, and on a very wide page.
const SIDE: f32 = 360.;
const SIDE_VERY_WIDE: f32 = 400.;
/// The study well at the head's right on a wide page.
const WELL: f32 = 480.;
/// The least width the week's track needs: each day's column then holds a seven-letter word, such
/// as "Problem", on its block's first line, where a narrower column breaks it inside the word.
const TRACK: f32 = 880.;
/// The most the space chip takes in the study well, so the field keeps room for its placeholder.
const CHIP: f32 = 160.;
/// The new learner's column.
const NEW_LEARNER: f32 = 640.;
/// Between one region's arrival and the next.
const APART: Duration = Duration::from_millis(30);
/// How far a region rises as it arrives.
const RISE: f32 = 4.;

pub(super) fn home(model: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	model.page.update(cx, |page, cx| page.take_focus(window, cx));
	let tokens = &cx.look().tokens;
	let side = tokens.space.page_side.at(room.width);
	let content = (room.size.width - side * 2.).min(px(CONTENT));
	let body = if model.form == HomeForm::NewLearner {
		new_learner(model, room, content.min(px(NEW_LEARNER)), window, cx)
	} else {
		regions(model, room.width, content, window, cx)
	};
	let id = ElementId::Name(format!("reg:scroll:home:{}", room.width.name()).into());
	v_flex().id(id).size_full().overflow_y_scroll().child(v_flex().w_full().items_center().p(side).child(body)).test_support().into_any_element()
}

/// The `at`th region in reading order, fading in and rising as it arrives.
fn arrive(model: &HomeModel, at: u32, region: AnyElement, window: &mut Window, cx: &App) -> AnyElement {
	let (moves, delay) = (cx.look().moves.arrive, APART * at);
	let (shown, risen) = (model.opened.at(moves, delay, Travel::Tone, window, cx), model.opened.at(moves, delay, Travel::Place, window, cx));
	div().w_full().relative().top(px(RISE) * (1. - risen)).opacity(shown).child(region).into_any_element()
}

/// Every region of a Home with spaces, placed for `width` in `content`.
fn regions(model: &HomeModel, width: Width, content: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let narrow = width == Width::Narrow;
	let section = cx.look().tokens.space.section;
	let head = head(model, width, cx);
	let head = arrive(model, 0, head, window, cx);
	let lead = lead(model, narrow, window, cx).map(|lead| arrive(model, 1, lead, window, cx));
	let (unfinished, work_on) = (unfinished(model, window, cx), work_on(model, window, cx));
	let side = match width {
		Width::VeryWide => Some(px(SIDE_VERY_WIDE)),
		Width::Wide => Some(px(SIDE)),
		Width::Medium | Width::Narrow => None,
	};
	let side = side.filter(|_| unfinished.is_some() || work_on.is_some());
	let (form, across) = week_place(side.map_or(content, |side| content - side - section), content);
	let week = match model.form {
		HomeForm::NoDeadlines => Some(no_deadlines(model, window, cx)),
		HomeForm::WithData | HomeForm::NewLearner => week_well(model, form, window, cx),
	};
	// The regions arrive in reading order, which has the week after the lists where it runs under them.
	let (week_at, lists_at) = if across { (4, 2) } else { (2, 3) };
	let week = week.map(|week| arrive(model, week_at, week, window, cx));
	let unfinished = unfinished.map(|list| arrive(model, lists_at, list, window, cx));
	let work_on = work_on.map(|list| arrive(model, lists_at + 1, list, window, cx));
	let spaces = spaces(model, narrow, content, window, cx).map(|well| arrive(model, 5, well, window, cx));
	let stack = v_flex().w(content).gap(section).child(head);
	match width {
		Width::Wide | Width::VeryWide => {
			let lists = side.map(|side| v_flex().w(side).flex_none().gap(section).children(unfinished).children(work_on));
			let (beside, under) = if across { (None, week) } else { (week, None) };
			let main = v_flex().flex_1().min_w_0().gap(section).children(lead).children(beside);
			stack.child(h_flex().w_full().items_start().gap(section).child(main).children(lists)).children(under).children(spaces)
		}
		Width::Medium => {
			let lists = h_flex().w_full().items_start().gap(px(24.)).children(unfinished.map(|list| div().flex_1().min_w_0().child(list))).children(work_on.map(|list| div().flex_1().min_w_0().child(list)));
			stack.children(lead).children(week).child(lists).children(spaces)
		}
		Width::Narrow => stack.children(lead).children(week).children(unfinished).children(work_on).children(spaces),
	}
	.into_any_element()
}

/// The date as the page's title, the studied line beside it, and the study well: in one row on a
/// wide page, one under the other on a narrower one.
fn head(model: &HomeModel, width: Width, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let date = Words::new(model.date.clone(), Role::Mark { narrow: false }, tokens.text.one).named("home", "date");
	let wide = matches!(width, Width::Wide | Width::VeryWide);
	let studied = model.studied.as_ref().map(|studied| {
		let line = Words::new(studied.line.clone(), Role::Body, tokens.text.two).named("home", "studied");
		if wide { div().flex_1().min_w_0().pb(px(4.)).flex().child(line.cut()) } else { div().w_full().child(line.wraps()) }
	});
	let well = study_well(model, cx);
	let region = if wide {
		let words = h_flex().flex_1().min_w_0().items_end().gap(px(16.)).child(date).children(studied);
		h_flex().w_full().items_center().gap(px(24.)).child(words).child(div().w(px(WELL)).flex_none().child(well))
	} else {
		v_flex().w_full().gap(px(8.)).child(date).children(studied).child(div().h(px(8.))).child(well)
	};
	region.id(reg("home:head")).test_support().into_any_element()
}

/// The study field in a well, with the space the lesson goes in and "Study" at its right end.
fn study_well(model: &HomeModel, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let field = div().id(ctl("home", "field")).flex_1().min_w_0().min_h(tokens.type_.field.line).child(study_field(model, cx)).test_support();
	div()
		.id(reg("home:box"))
		.w_full()
		.min_h(tokens.size.key + px(4.))
		.flex()
		.items_center()
		.gap(px(8.))
		.pl(px(12.))
		.pr(px(2.))
		.py(px(2.))
		.rounded(tokens.radius.field)
		.bg(tokens.surface.well)
		.shadow(tokens.shadow.well.clone())
		.child(field)
		.children(space_chip(model, cx).map(|chip| div().max_w(px(CHIP)).min_w_0().flex().child(chip)))
		.child(study_key(model, KeyKind::Plain, cx))
		.test_support()
		.into_any_element()
}

/// The week's form and whether it runs across both columns, from the main column's width and the
/// page's: its track in the main column where it fits there, its track across both columns where it
/// fits only there, and its agenda where it fits in neither.
fn week_place(main: Pixels, content: Pixels) -> (WeekForm, bool) {
	if main >= px(TRACK) {
		(WeekForm::Band, false)
	} else if content >= px(TRACK) {
		(WeekForm::Band, true)
	} else {
		(WeekForm::Agenda, false)
	}
}

/// The week in its well, the days' names along its top with their ticks and "Add a deadline" at the
/// row's end, as a plus in the track so the days keep their room; a click on a block turns the lead
/// to it. Left out where the deadlines could not be read, as the lead says so.
fn week_well(model: &HomeModel, form: WeekForm, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if matches!(model.week, Read::Failed(_)) {
		return None;
	}
	let lead = model.next.ready().and_then(|next| next.lead.names().cloned());
	let end = match form {
		WeekForm::Agenda => add_deadline(model, window, cx),
		WeekForm::Band => to_deadlines(model, keys::icon("home", "add-deadline", IconName::Plus, "Add a deadline", cx), window),
	};
	let place = WeekPlace { form, pick: Pick::Lead(lead), ticks: true, end: Some(end) };
	let height = cx.look().tokens.size.block;
	let blocks = |cx: &App| v_flex().w_full().gap(px(8.)).child(block(px(96.), px(20.), cx)).child(block(px(240.), height, cx));
	let shown = part("week", &model.week, blocks, |shown, window, cx| Some(week(model, shown, place, window, cx)), ("Couldn't load your deadlines.", &model.frame), window, cx)?;
	let tokens = &cx.look().tokens;
	Some(div().id(reg("home:week-well")).w_full().p(px(12.)).rounded(tokens.radius.field).bg(tokens.surface.well).shadow(tokens.shadow.well.clone()).child(shown).test_support().into_any_element())
}

/// The new learner's Home: the date, the lead that starts a space, and the study well, in one short
/// column whose top sits at the look's share of the page's height.
fn new_learner(model: &HomeModel, room: Room, column: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let top = room.size.height * tokens.space.sparse_top;
	let date = Words::new(model.date.clone(), Role::Mark { narrow: false }, tokens.text.one).named("home", "date");
	let head = arrive(model, 0, div().id(reg("home:head")).w_full().child(date).test_support().into_any_element(), window, cx);
	let lead = start(model, room.width == Width::Narrow, window, cx);
	let lead = arrive(model, 1, lead, window, cx);
	let well = study_well(model, cx);
	let well = arrive(model, 2, well, window, cx);
	v_flex().w(column).pt(top).gap(px(24.)).child(head).child(lead).child(well).into_any_element()
}
