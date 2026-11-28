//! Tool's lists on Home. Unfinished and Work on next sit flat on the page under a quiet head, a row
//! each, with what is the same on every row drawn as data: a lesson's steps as a short meter, a
//! topic's status as a bar, and "Study" only under the pointer. The spaces sit in a sunken well
//! across the page's foot, each with its topics as a meter as long as its share and its chip at
//! the row's end.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Hsla, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use crate::frame::go_to;
use crate::kit::home_spaces::{chip_words, files_chip, space_meter};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::meters::{STEPS_MOST, meter, status_colour};
use crate::kit::placeholder::{block, part};
use crate::kit::words::{Role, Words, width_of};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::home::{HomeModel, SpaceRow};
use crate::pages::home_next::{LessonItem, Listed, Next, TopicRow};
use crate::pages::{Place, SpacePage};
use crate::records::Read;

/// A step's share of a lesson's meter.
const STEP: f32 = 10.;
/// A topic's bar.
const BAR: f32 = 40.;
/// The room kept at a row's end for a space's chip.
const CHIP_ROOM: f32 = 240.;

/// A list under its quiet head; none when it has no rows.
fn list(thing: &str, head: &'static str, rows: Vec<AnyElement>, cx: &App) -> Option<AnyElement> {
	if rows.is_empty() {
		return None;
	}
	let words = Words::new(head, Role::Ui, cx.look().tokens.text.two).named("home", thing);
	Some(v_flex().id(reg(&format!("home:{thing}"))).w_full().gap(px(8.)).child(words).child(v_flex().w_full().children(rows)).test_support().into_any_element())
}

/// A list's row: its space's square, its name, and at its end what it draws as data.
fn row(thing: &str, colour: Option<usize>, name: SharedString, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let mark = match colour {
		Some(colour) => square(colour, cx),
		None => div().size(px(8.)).flex_none(),
	};
	let name = div().flex_1().min_w_0().flex().child(Words::new(name, Role::Ui, tokens.text.one).named("home", thing).cut());
	Key::new(ctl("home", thing), KeyKind::Flat).w_full().min_w_0().h(tokens.size.starter_row).px(px(8.)).gap(px(12.)).child(mark).child(name)
}

/// A list that waits with the lead, and is left out where the lead's read failed, since the lead
/// says so.
fn after_next(thing: &str, model: &HomeModel, rows: impl FnOnce(&Next, &mut Window, &mut App) -> Vec<AnyElement>, head: &'static str, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if matches!(model.next, Read::Failed(_)) {
		return None;
	}
	let height = cx.look().tokens.size.starter_row;
	let content = |next: &Next, window: &mut Window, cx: &mut App| {
		let rows = rows(next, window, cx);
		list(thing, head, rows, cx)
	};
	// A failed read was left out above, so the part never draws its error line.
	part(thing, &model.next, |cx| v_flex().w_full().gap(px(8.)).child(block(px(96.), height, cx)).child(block(px(240.), height, cx)), content, ("", &model.frame), window, cx)
}

/// The unfinished lessons, less the one the lead holds: one click continues one where it stopped.
pub(super) fn unfinished(model: &HomeModel, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let rows = |next: &Next, window: &mut Window, cx: &mut App| {
		let shown = next.unfinished.iter().enumerate().filter(|(at, _)| next.lead.listed() != Some(Listed::Lesson(*at)));
		shown.map(|(_, lesson)| lesson).enumerate().map(|(at, lesson)| lesson_row(model, lesson, at, window, cx)).collect()
	};
	after_next("unfinished", model, rows, "Unfinished", window, cx)
}

fn lesson_row(model: &HomeModel, lesson: &LessonItem, at: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = format!("unfinished-{at}");
	let steps = lesson.steps.map(|steps| {
		let tokens = &cx.look().tokens;
		let (done, rest) = (tokens.text.two, tokens.surface.track);
		let parts: Vec<(f32, Hsla)> = (0..steps.total).map(|step| (1., if step < steps.done { done } else { rest })).collect();
		let width = (STEP * steps.total as f32).min(STEPS_MOST);
		div().w(px(width)).flex_none().child(meter(&thing, &parts, 1., window, cx))
	});
	let key = row(&thing, lesson.colour, lesson.title.clone(), cx).children(steps).on_click(go_to(&model.frame, Place::Lesson, window));
	let detail = lesson.detail.clone();
	let key = if detail.is_empty() { key } else { key.tip(detail) };
	key.into_any_element()
}

/// The topics to work on next, less the one the lead holds: one click studies one.
pub(super) fn work_on(model: &HomeModel, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let rows = |next: &Next, window: &mut Window, cx: &mut App| {
		let shown = next.topics.iter().enumerate().filter(|(at, _)| next.lead.listed() != Some(Listed::Topic(*at)));
		shown.map(|(_, topic)| topic).enumerate().map(|(at, topic)| topic_row(model, topic, at, window, cx)).collect()
	};
	after_next("work-on", model, rows, "Work on next", window, cx)
}

fn topic_row(model: &HomeModel, topic: &TopicRow, at: usize, window: &Window, cx: &App) -> AnyElement {
	let thing = format!("work-on-{at}");
	let tokens = &cx.look().tokens;
	let bar = || div().w(px(BAR)).h(tokens.size.meter).flex_none().rounded(tokens.size.meter / 2.).bg(status_colour(topic.status, topic.colour, cx));
	let study = h_flex().flex_none().gap(px(8.)).child(bar()).child(Words::new("Study", Role::Ui, tokens.text.two).named("home", &format!("{thing}-study")));
	row(&thing, Some(topic.colour), topic.name.clone(), cx).trail(bar(), study).on_click(go_to(&model.frame, Place::Lesson, window)).into_any_element()
}

/// The spaces' well across the page's foot, `wide` wide. `narrow`: no room is kept for the chips.
/// The names' column takes the room the longest name needs, up to a third of the well.
pub(super) fn spaces(model: &HomeModel, narrow: bool, wide: Pixels, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let height = cx.look().tokens.size.spaces_row;
	let content = |rows: &Vec<SpaceRow>, window: &mut Window, cx: &mut App| {
		let longest = rows.iter().map(|space| width_of(&space.name, Role::Ui, window, cx)).fold(px(0.), Pixels::max);
		// One point more, so rounding never cuts the longest name.
		let names = (longest + px(1.)).min(wide / 3.);
		let rows: Vec<AnyElement> = rows.iter().map(|space| space_row(model, space, (narrow, names), window, cx)).collect();
		let tokens = &cx.look().tokens;
		(!rows.is_empty()).then(|| v_flex().w_full().p(px(12.)).rounded(tokens.radius.field).bg(tokens.surface.well).shadow(tokens.shadow.well.clone()).children(rows).into_any_element())
	};
	let part = part("spaces", &model.spaces, |cx| v_flex().w_full().gap(px(4.)).child(block(px(320.), height, cx)).child(block(px(240.), height, cx)), content, ("Couldn't load your spaces.", &model.frame), window, cx)?;
	Some(div().id(reg("home:spaces")).w_full().child(part).test_support().into_any_element())
}

/// A space's row: its square and name, its topics as a meter or its line, and its chip at the end.
/// One click opens its Progress.
fn space_row(model: &HomeModel, space: &SpaceRow, (narrow, names): (bool, Pixels), window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = format!("space-{}", space.id);
	let line = if space.failed { cx.look().tokens.status.wrong } else { cx.look().tokens.text.three };
	let drawn = space_meter(space, &thing, line, window, cx);
	let chip = chip_words(space).map(|words| files_chip(space, words, &thing, &model.frame, window, cx));
	let end = if narrow { h_flex().flex_none().children(chip) } else { h_flex().w(px(CHIP_ROOM)).flex_none().justify_end().children(chip) };
	let tokens = &cx.look().tokens;
	let name = div().w(names).flex_none().min_w_0().flex().child(Words::new(space.name.clone(), Role::Ui, tokens.text.one).named("home", &thing).cut());
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	let key = Key::new(ctl("home", &thing), KeyKind::Flat).w_full().min_w_0().h(tokens.size.spaces_row).px(px(8.)).gap(px(12.)).child(square(space.colour, cx)).child(name).child(drawn).child(end).on_click(go_to(&model.frame, progress, window));
	key.into_any_element()
}
