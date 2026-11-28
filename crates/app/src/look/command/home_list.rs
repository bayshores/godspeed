//! Command's list on Home: "Due" with the week lane and the deadlines in groups by day, then
//! "Unfinished" and "Work on next". Rows are one line, and what a group's rows share is said once by
//! its head: the day by its group and the lane, never on the row. At a row's right end is at most one
//! picture (a deadline's readiness, a lesson's steps, a topic's strength), which its own key
//! replaces under the pointer. A deadline, a missing deadline or a topic row picks its thing for the
//! detail; a lesson row opens the lesson at once. The picked row has the selected fill, which slides.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, Hsla, Pixels, SharedString, Window, div, px};
use gs_core::study::progress::TopicStatus;

use super::lane::lane;
use super::marks::{State, deadline_mark, mark, missing_mark, plain_mark};
use super::tokens::GROUP_HEAD;
use crate::derive::time_left;
use crate::derive::week::{Thing, WeekItem, day_groups};
use crate::frame::go_to;
use crate::kit::deadline_keys::add_deadline;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::meters::{STEPS_MOST, meter};
use crate::kit::words::{Role, Words};
use crate::kit::ctl;
use crate::look::ActiveLook as _;
use crate::motion::fill::sliding;
use crate::pages::Place;
use crate::pages::home::{Card, HomeModel, Meter, Week, colour_of};
use crate::pages::home_next::{Lead, LessonItem, Listed, Next, TopicRow};

/// The deadlines show this many rows until "Show all".
const FOLDED: usize = 8;
const MARK: f32 = 22.;
const DAY_HEAD: f32 = 28.;
/// Above every group head but the first.
const ABOVE_GROUP: f32 = 16.;
/// A meter's segment.
const SEGMENT: f32 = 10.;
const READY_SEGMENTS: usize = 5;
const STRENGTH_SEGMENTS: usize = 3;

/// The list's parts: the Due group's head and lane, which a narrow page shows apart, and the rows
/// under them with the one picked.
pub(super) struct List {
	pub(super) top: Vec<AnyElement>,
	pub(super) rows: Vec<AnyElement>,
	pub(super) picked: Option<usize>,
}

/// How many rows Home lists, once what it lists is read.
pub(super) fn row_count(model: &HomeModel) -> Option<usize> {
	let (next, week) = (model.next.ready()?, model.week.ready()?);
	let deadlines: usize = week.columns.iter().map(|column| column.items.len()).sum();
	Some(deadlines + next.unfinished.len() + next.topics.len())
}

/// A group's head: its name and count, and at most one key at its right end.
fn group_head(name: &'static str, count: usize, key: Option<AnyElement>, first: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = name.to_lowercase().replace(' ', "-");
	let count = Words::new(count.to_string(), Role::Ui, tokens.text.three).named("home", &format!("{thing}-count"));
	let head = h_flex().w_full().h(px(GROUP_HEAD)).flex_none().px(px(10.)).gap(px(8.)).child(Words::new(name, Role::Ui, tokens.text.three).named("home", &thing)).child(count).child(div().flex_1()).children(key);
	if first { head } else { head.mt(px(ABOVE_GROUP)) }.into_any_element()
}

fn day_head(name: &'static str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = format!("day-{}", name.to_lowercase());
	h_flex().w_full().h(px(DAY_HEAD)).flex_none().px(px(10.)).child(Words::new(name, Role::Ui, tokens.text.three).named("home", &thing)).into_any_element()
}

/// A row: its mark, its title cut to one line, and what its caller adds at its end.
fn row(thing: &str, mark: Div, title: Words, picked: bool, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let title = div().flex_1().min_w_0().flex().child(title.named("home", thing).cut());
	Key::new(ctl("home", thing), KeyKind::Flat).w_full().min_w_0().h(tokens.size.starter_row).px(px(10.)).gap(px(12.)).slid(picked).child(mark).child(title)
}

/// A segment meter of `count` segments, `lit` of them in `tone`, the rest on the track.
fn segments(id: &str, count: usize, lit: usize, tone: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let track = cx.look().tokens.surface.track;
	let parts: Vec<(f32, Hsla)> = (0..count).map(|at| (1., if at < lit { tone } else { track })).collect();
	let width = (px(SEGMENT) * count as f32).min(px(STEPS_MOST));
	div().w(width).flex_none().child(meter(id, &parts, 1., window, cx)).into_any_element()
}

/// A small flat key inside a row, which takes its own press.
fn own_key(thing: &str, words: &'static str, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl("home", thing), KeyKind::Flat).h(px(28.)).px(px(8.)).child(Words::new(words, Role::Key, tokens.text.two).named("home", thing))
}

/// A deadline's row: its mark, its name (struck once done), its readiness as five segments or its
/// problems done; under the pointer "Mark done", with its lateness for a late one, or "Undo".
fn deadline_row(model: &HomeModel, week: &Week, item: &WeekItem, picked: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let colour = colour_of(&model.open, &item.space_id);
	let id = item.thing.id().clone();
	let thing = format!("due-{id}");
	let card = week.cards.get(&id);
	let state = if item.done { State::Done } else if item.late { State::Late } else { State::Open };
	let mark = match (&item.thing, card) {
		(Thing::Outline(_), _) => missing_mark(colour, px(MARK), cx),
		(Thing::Deadline(_), Some(Card::Deadline { kind, .. })) => deadline_mark(colour, kind, state, px(MARK), cx),
		(Thing::Deadline(_), _) => deadline_mark(colour, "", state, px(MARK), cx),
	};
	let fill = cx.look().tokens.spaces[colour % 8].fill;
	let picture = match card {
		Some(Card::Deadline { meter: Meter::Problems(count), done: false, .. }) => Some(segments(&thing, count.total as usize, count.done as usize, fill, window, cx)),
		Some(Card::Deadline { ready: Some(ready), done: false, .. }) => Some(segments(&thing, READY_SEGMENTS, (ready * READY_SEGMENTS as f32).round() as usize, fill, window, cx)),
		_ => None,
	};
	let tokens = &cx.look().tokens;
	let title = if item.done { Words::new(item.name.clone(), Role::Ui, tokens.text.two).struck() } else { Words::new(item.name.clone(), Role::Ui, tokens.text.one) };
	let page = model.page.clone();
	let tick = |done: bool, thing: &str, words: &'static str, cx: &App| {
		let (page, id) = (page.clone(), id.clone());
		keys::own_press(own_key(thing, words, cx).on_click(move |_, _, cx| page.update(cx, |page, cx| page.set_done(id.clone(), done, cx)))).into_any_element()
	};
	let own = match (&item.thing, state) {
		(Thing::Outline(_), _) => None,
		(_, State::Done) => Some(tick(false, &format!("undo-{id}"), "Undo", cx)),
		(_, State::Late) => {
			let late = item.due_ms().map(|due| Words::new(time_left::long(due, model.now_ms), Role::Ui, tokens.status.late).named("home", &format!("late-{id}")));
			Some(h_flex().flex_none().gap(px(4.)).children(late).child(tick(true, &format!("done-{id}"), "Mark done", cx)).into_any_element())
		}
		(_, State::Open) => Some(tick(true, &format!("done-{id}"), "Mark done", cx)),
	};
	let key = row(&thing, mark, title, picked, cx);
	let key = match own {
		Some(own) => key.trail(picture.unwrap_or_else(|| div().into_any_element()), own),
		None => key.children(picture),
	};
	let page = model.page.clone();
	key.on_click(move |_, _, cx| page.update(cx, |page, cx| page.pick(Some(id.clone()), cx))).into_any_element()
}

/// An unfinished lesson's row, which opens the lesson: its space's mark with a lesson glyph (a plain
/// glyph with no space), its title, and its steps.
fn lesson_row(model: &HomeModel, lesson: &LessonItem, at: usize, picked: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = format!("unfinished-{at}");
	let mark = match lesson.colour {
		Some(colour) => mark(colour, Some(IconName::BookOpen), px(MARK), cx),
		None => plain_mark(IconName::BookOpen, px(MARK), cx),
	};
	let tone = lesson.colour.map_or(cx.look().tokens.text.two, |colour| cx.look().tokens.spaces[colour % 8].fill);
	let steps = lesson.steps.map(|steps| segments(&thing, steps.total as usize, steps.done as usize, tone, window, cx));
	let title = Words::new(lesson.title.clone(), Role::Ui, cx.look().tokens.text.one);
	row(&thing, mark, title, picked, cx).children(steps).on_click(go_to(&model.frame, Place::Lesson, window)).into_any_element()
}

/// A topic's row, which picks it: its space's mark with a node glyph, its name, and its strength as
/// three steps, weak lighting one in the wrong colour, shaky two in the late colour, strong three.
fn topic_row(model: &HomeModel, topic: &TopicRow, at: usize, picked: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = format!("work-on-{at}");
	let (wrong, late, right) = {
		let status = &cx.look().tokens.status;
		(status.wrong, status.late, status.right)
	};
	let (lit, tone) = match topic.status {
		TopicStatus::Weak => (1, wrong),
		TopicStatus::Shaky => (2, late),
		TopicStatus::Strong => (3, right),
		TopicStatus::Untested => (0, right),
	};
	let ramp = segments(&thing, STRENGTH_SEGMENTS, lit, tone, window, cx);
	let title = Words::new(topic.name.clone(), Role::Ui, cx.look().tokens.text.one);
	let (page, id) = (model.page.clone(), topic.id.clone());
	let key = row(&thing, mark(topic.colour, Some(IconName::Network), px(MARK), cx), title, picked, cx).child(ramp);
	key.on_click(move |_, _, cx| page.update(cx, |page, cx| page.pick(Some(id.clone()), cx))).into_any_element()
}

/// "Show all 11" under the folded deadlines, or "Show less" once they are unfolded.
fn show_all(model: &HomeModel, count: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let words = if model.unfolded { "Show less".to_owned() } else { format!("Show all {count}") };
	let chevron = Icon::new(if model.unfolded { IconName::ChevronUp } else { IconName::ChevronDown }).size(px(14.)).text_color(tokens.text.two);
	let page = model.page.clone();
	Key::new(ctl("home", "show-all"), KeyKind::Flat).w_full().h(tokens.size.starter_row).px(px(10.)).gap(px(8.)).child(Words::new(words, Role::Ui, tokens.text.two).named("home", "show-all")).child(chevron).on_click(move |_, _, cx| page.update(cx, |page, cx| page.unfold(cx))).into_any_element()
}

/// Home's list, with the lane `lane_width` wide.
pub(super) fn list(model: &HomeModel, next: &Next, week: &Week, lane_width: Pixels, window: &mut Window, cx: &mut App) -> List {
	let lead: Option<SharedString> = match &next.lead {
		Lead::Week { .. } => next.lead.names().cloned(),
		Lead::Next { .. } | Lead::Nothing => None,
	};
	let (mut top, mut rows, mut picked) = (Vec::new(), Vec::new(), None);
	let groups = day_groups(&week.columns);
	let count: usize = groups.iter().map(|(_, items)| items.len()).sum();
	if count > 0 {
		top.push(group_head("Due", count, Some(add_deadline(model, window, cx)), true, cx));
		if week.has_this_week() {
			top.push(div().w_full().px(px(6.)).pb(px(8.)).child(lane(model, week, lead.as_ref(), lane_width, cx)).into_any_element());
		}
		let mut shown = 0;
		for (head, items) in &groups {
			let room = if model.unfolded { items.len() } else { FOLDED.saturating_sub(shown).min(items.len()) };
			if room == 0 {
				continue;
			}
			rows.push(day_head(head, cx));
			for item in &items[..room] {
				let is_lead = lead.as_ref() == Some(item.thing.id());
				picked = picked.or(is_lead.then_some(rows.len()));
				rows.push(deadline_row(model, week, item, is_lead, window, cx));
			}
			shown += room;
		}
		if count > FOLDED {
			rows.push(show_all(model, count, cx));
		}
	}
	let first = |top: &Vec<AnyElement>, rows: &Vec<AnyElement>| top.is_empty() && rows.is_empty();
	if !next.unfinished.is_empty() {
		rows.push(group_head("Unfinished", next.unfinished.len(), None, first(&top, &rows), cx));
		for (at, lesson) in next.unfinished.iter().enumerate() {
			let is_lead = next.lead.listed() == Some(Listed::Lesson(at));
			picked = picked.or(is_lead.then_some(rows.len()));
			rows.push(lesson_row(model, lesson, at, is_lead, window, cx));
		}
	}
	if !next.topics.is_empty() {
		rows.push(group_head("Work on next", next.topics.len(), None, first(&top, &rows), cx));
		for (at, topic) in next.topics.iter().enumerate() {
			let is_lead = next.lead.listed() == Some(Listed::Topic(at));
			picked = picked.or(is_lead.then_some(rows.len()));
			rows.push(topic_row(model, topic, at, is_lead, window, cx));
		}
	}
	List { top, rows, picked }
}

/// The list's parts as one column with one selected fill, `id` naming its fill.
pub(super) fn column(id: &str, top: Vec<AnyElement>, rows: Vec<AnyElement>, picked: Option<usize>, window: &mut Window, cx: &mut App) -> AnyElement {
	let at = picked.map(|picked| picked + top.len());
	let selected = cx.look().tokens.surface.selected;
	sliding(id, v_flex().w_full().children(top).children(rows), at, selected, window, cx)
}
