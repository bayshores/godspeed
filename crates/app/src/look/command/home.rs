//! Command's Home: the list column beside a right column of two panels, the detail of the picked
//! thing at the height it needs (at most 60 % of the column) over the spaces panel, which takes the
//! rest. The list grows from 320 points at medium to 480 at very wide. At a narrow page everything
//! is one column that scrolls as one: the list's head and lane, the detail, the rest of the list and
//! the spaces. A sparse Home is composed, not listed: with fewer than five rows there is no list
//! column, and the detail takes the page's width with the few rows under its content and its keys
//! inside it; a new learner's Home is one panel around "Add a space". The panels' content arrives
//! rising as the app opens.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, Hsla, Pixels, TestSupportExt as _, Window, div, px, relative};

use super::detail::{detail, edge};
use super::foot::{Keys, picked_keys};
use super::home_list::{column, list, row_count};
use super::marks::mark;
use super::palette;
use super::spaces::spaces_panel;
use super::tokens::{ink, panel_shadow, space_key};
use crate::frame::go_to;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::marks::EDGE;
use crate::kit::placeholder::{block, part};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::motion::Travel;
use crate::pages::Place;
use crate::pages::home::{HomeForm, HomeModel};
use crate::pages::home_next::Next;
use crate::records::Read;

/// Fewer rows than this make a composed Home.
const SPARSE_UNDER: usize = 5;
const LIST_MEDIUM: f32 = 320.;
const LIST_WIDE: f32 = 400.;
const LIST_MOST: f32 = 480.;
/// The list grows from `LIST_WIDE` at the wide class's start to `LIST_MOST` at its end.
const WIDE_FROM: f32 = 1180.;
const WIDE_TO: f32 = 1799.;
/// The list column's own padding, inside which rows reach.
const LIST_PADDING: f32 = 6.;
/// The detail's share of the right column at most, and the spaces panel's least height.
const DETAIL_SHARE: f32 = 0.6;
const SPACES_LEAST: f32 = 240.;
/// The detail's content column, and on a very wide page.
const CONTENT: f32 = 760.;
const CONTENT_VERY_WIDE: f32 = 880.;
/// The new learner's slab.
const SLAB: f32 = 640.;
const SLAB_VERY_WIDE: f32 = 720.;
/// Between one panel's arrival and the next, and how far each rises.
const APART: Duration = Duration::from_millis(40);
const RISE: f32 = 6.;

/// The look's Home lists its rows, so the foot bar holds the picked thing's keys.
pub(super) fn listed(model: &HomeModel) -> bool {
	model.form != HomeForm::NewLearner && row_count(model).is_none_or(|rows| rows >= SPARSE_UNDER)
}

pub(super) fn home(model: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let inset = cx.look().tokens.space.inset.at(room.width);
	let body = if model.form == HomeForm::NewLearner {
		new_learner(model, room, window, cx)
	} else if listed(model) {
		listed_page(model, room, window, cx)
	} else {
		composed_page(model, room, window, cx)
	};
	div().id(reg(&format!("home:{}", room.width.name()))).size_full().pb(inset).child(body).test_support().into_any_element()
}

/// A panel: the panel tone lifted by its lit edge and soft shadow, with no outline.
fn panel(cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	div().relative().bg(tokens.surface.side).rounded(tokens.radius.panel).shadow(panel_shadow()).overflow_hidden()
}

/// The `at`th panel's content in reading order, fading in and rising as Home first opens.
fn arrive(model: &HomeModel, at: u32, content: impl IntoElement, window: &mut Window, cx: &App) -> Div {
	let (moves, delay) = (cx.look().moves.arrive, APART * at);
	let (shown, risen) = (model.opened.at(moves, delay, Travel::Tone, window, cx), model.opened.at(moves, delay, Travel::Place, window, cx));
	div().w_full().relative().top(px(RISE) * (1. - risen)).opacity(shown).child(content)
}

fn list_width(room: Room) -> Pixels {
	match room.width {
		Width::Narrow => room.size.width,
		Width::Medium => px(LIST_MEDIUM),
		Width::Wide => px(LIST_WIDE + (LIST_MOST - LIST_WIDE) * ((f32::from(room.size.width) - WIDE_FROM) / (WIDE_TO - WIDE_FROM)).clamp(0., 1.)),
		Width::VeryWide => px(LIST_MOST),
	}
}

/// The detail's panel, with its edge in the picked thing's space's colour and its content column
/// capped; `centred` in a composed Home. None where nothing could be read to show.
fn detail_panel(model: &HomeModel, room: Room, centred: bool, keys: bool, window: &mut Window, cx: &mut App) -> Option<Div> {
	if matches!(model.next, Read::Failed(_)) {
		return None;
	}
	let side = cx.look().tokens.space.page_side.at(room.width);
	let most = px(if room.width == Width::VeryWide { CONTENT_VERY_WIDE } else { CONTENT });
	let wide = matches!(room.width, Width::Wide | Width::VeryWide);
	let height = cx.look().tokens.type_.count_lead.line;
	let blocks = |cx: &App| v_flex().gap(px(16.)).child(block(px(320.), px(36.), cx)).child(block(px(200.), px(20.), cx)).child(block(px(200.), height, cx));
	let content = |next: &Next, window: &mut Window, cx: &mut App| {
		let keys = if keys { picked_keys(model, Keys::InPage, window, cx) } else { Vec::new() };
		let rows = centred.then(|| composed_rows(model, next, most - side * 2., window, cx)).flatten();
		Some(v_flex().w_full().gap(px(24.)).child(detail(model, next, wide, keys, window, cx)).children(rows).into_any_element())
	};
	let shown = part("detail", &model.next, blocks, content, ("", &model.frame), window, cx)?;
	let tone = model.next.ready().and_then(|next| edge(&next.lead, cx));
	let radius = cx.look().tokens.radius.panel;
	let edge = tone.map(|tone: Hsla| div().absolute().left_0().top(radius).bottom(radius).w(px(EDGE)).bg(tone));
	let column = div().w_full().max_w(most).when(centred, |column| column.mx_auto()).child(shown);
	let scroll = div().id(reg("scroll:home-detail")).w_full().max_h_full().overflow_y_scroll().p(side).child(column).test_support();
	Some(panel(cx).w_full().min_h_0().child(scroll).children(edge))
}

/// A composed Home's few rows, under the detail's content as one short group.
fn composed_rows(model: &HomeModel, next: &Next, width: Pixels, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let week = model.week.ready()?;
	let parts = list(model, next, week, width - px(12.), window, cx);
	(!parts.top.is_empty() || !parts.rows.is_empty()).then(|| column("home:list", parts.top, parts.rows, parts.picked, window, cx))
}

/// The list column's panel, or at a narrow page its rows apart from its head and lane.
fn list_panel(model: &HomeModel, width: Pixels, part_of: ListPart, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	// At a narrow page the head's part stands for the whole list while it waits or failed.
	if part_of == ListPart::Rows && model.next.ready().is_none() {
		return None;
	}
	let height = cx.look().tokens.size.starter_row;
	let blocks = |cx: &App| v_flex().gap(px(8.)).p(px(10.)).child(block(px(80.), px(20.), cx)).child(block(width - px(40.), px(72.), cx)).children((0..5).map(|_| block(width * 0.6, height, cx)));
	let content = |next: &Next, window: &mut Window, cx: &mut App| {
		let week = model.week.ready()?;
		let parts = list(model, next, week, width - px(LIST_PADDING * 2. + 12.), window, cx);
		Some(match part_of {
			ListPart::Whole => column("home:list", parts.top, parts.rows, parts.picked, window, cx),
			ListPart::Top => (!parts.top.is_empty()).then(|| v_flex().w_full().children(parts.top).into_any_element())?,
			ListPart::Rows => (!parts.rows.is_empty()).then(|| column("home:list", Vec::new(), parts.rows, parts.picked, window, cx))?,
		})
	};
	let name = if part_of == ListPart::Top { "list-top" } else { "list" };
	let shown = part(name, &model.next, blocks, content, ("Couldn't load your deadlines.", &model.frame), window, cx)?;
	Some(shown)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListPart {
	Whole,
	Top,
	Rows,
}

/// Home with its list column, or at a narrow page in one column.
fn listed_page(model: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let inset = cx.look().tokens.space.inset.at(room.width);
	if room.width == Width::Narrow {
		let top = list_panel(model, room.size.width, ListPart::Top, window, cx).map(|top| panel(cx).w_full().p(px(LIST_PADDING)).child(top));
		let detail = detail_panel(model, room, false, false, window, cx);
		let rows = list_panel(model, room.size.width, ListPart::Rows, window, cx).map(|rows| panel(cx).w_full().p(px(LIST_PADDING)).child(rows));
		let spaces = spaces_panel(model, room.size.width, false, window, cx).map(|spaces| panel(cx).w_full().child(spaces));
		let parts = [top, detail, rows, spaces].into_iter().flatten().enumerate().map(|(at, panel)| arrive(model, at as u32, panel, window, cx)).collect::<Vec<_>>();
		return v_flex().id(reg("scroll:home")).size_full().overflow_y_scroll().gap(inset).children(parts).test_support().into_any_element();
	}
	let width = list_width(room);
	let list = list_panel(model, width, ListPart::Whole, window, cx);
	let list = list.map(|list| div().id(reg("scroll:home-list")).size_full().overflow_y_scroll().p(px(LIST_PADDING)).child(list).test_support());
	let list = arrive(model, 0, panel(cx).w(width).h_full().children(list), window, cx).w(width).h_full().flex_none();
	let right = room.size.width - width - inset;
	let detail = detail_panel(model, room, false, false, window, cx).map(|detail| arrive(model, 1, detail, window, cx).flex_none().max_h(relative(DETAIL_SHARE)).flex().flex_col());
	let spaces = spaces_panel(model, right, true, window, cx).map(|spaces| arrive(model, 2, panel(cx).size_full().child(spaces), window, cx).flex_1().min_h(px(SPACES_LEAST)));
	let column = v_flex().flex_1().min_w_0().h_full().gap(inset).children(detail).children(spaces);
	h_flex().size_full().gap(inset).child(list).child(column).into_any_element()
}

/// Home with fewer than five rows: the detail takes the page's width, centred, with the rows and
/// keys inside it, over the spaces panel.
fn composed_page(model: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let inset = cx.look().tokens.space.inset.at(room.width);
	let detail = detail_panel(model, room, true, true, window, cx).map(|detail| arrive(model, 0, detail, window, cx).flex_none().flex().flex_col());
	let narrow = room.width == Width::Narrow;
	let spaces = spaces_panel(model, room.size.width, !narrow, window, cx).map(|spaces| {
		let shown = arrive(model, 1, panel(cx).size_full().child(spaces), window, cx);
		if narrow { shown } else { shown.flex_1().min_h(px(SPACES_LEAST)) }
	});
	let column = v_flex().size_full().gap(inset).children(detail.map(|detail| if narrow { detail } else { detail.max_h(relative(DETAIL_SHARE)) })).children(spaces);
	let id = ElementId::Name("reg:scroll:home".into());
	if narrow { v_flex().id(id).size_full().overflow_y_scroll().child(column).test_support().into_any_element() } else { column.into_any_element() }
}

/// A new learner's Home: one panel, with the slab that starts a space centred in it at the look's
/// share of its height, and under the slab a way to study something new at once.
fn new_learner(model: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let very_wide = room.width == Width::VeryWide;
	let width = match room.width {
		Width::Narrow => room.size.width - px(32.),
		Width::VeryWide => px(SLAB_VERY_WIDE),
		Width::Medium | Width::Wide => px(SLAB),
	};
	let top = room.size.height * if very_wide { 0.3 } else { tokens.space.sparse_top };
	let first = 0;
	let square = mark(first, Some(IconName::Plus), px(40.), cx);
	let title = Words::new("Add a space", Role::Mark { narrow: false }, tokens.text.one).named("home", "lead-title");
	let line = Words::new("A space holds one subject's files, deadlines and lessons.", Role::Body, tokens.text.two).named("home", "lead-line").wraps();
	let head = h_flex().w_full().items_start().gap(px(16.)).child(square).child(v_flex().flex_1().min_w_0().gap(px(4.)).child(title).child(line));
	let add = Key::new(ctl("home", "add-space"), KeyKind::Plain).tones(space_key(first, cx)).h(tokens.size.key).px(tokens.space.key_side).child(Words::new("Add space", Role::Strong, ink(first)).named("home", "add-space"));
	let add = add.on_click(go_to(&model.frame, Place::Outside("New space"), window));
	let slab = v_flex().w(width).p(px(32.)).gap(px(24.)).rounded(tokens.radius.menu).bg(tokens.surface.raised).shadow(tokens.shadow.raised.clone()).child(head).child(h_flex().w_full().justify_end().child(add));
	let study = Key::new(ctl("home", "study-new"), KeyKind::Flat).h(tokens.size.bar_key).px(tokens.space.key_side).ml(-tokens.space.key_side).child(Words::new("Study something new", Role::Key, tokens.text.one).named("home", "study-new"));
	let study = study.on_click(|_, window, cx| palette::show(window, cx));
	let study_line = h_flex().w(width).gap(px(12.)).child(study).child(div().min_w_0().flex().child(Words::new("One lesson on any topic, right now.", Role::Body, tokens.text.two).named("home", "study-line").cut()));
	let slab = arrive(model, 0, slab, window, cx).w(width);
	let study_line = arrive(model, 1, study_line, window, cx).w(width);
	let inner = v_flex().size_full().items_center().pt(top).gap(px(32.)).child(slab).child(study_line);
	panel(cx).size_full().child(inner).into_any_element()
}
