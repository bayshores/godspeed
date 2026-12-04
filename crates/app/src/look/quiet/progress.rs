//! Quiet's Progress, a space's main page: a side column of what to do
//! (Continue, the deadline or what to do without one, the path, the most needed topic) beside the
//! record (the teacher's note, the notes pages, the lessons, the facts, the confidence bars), with
//! the side column on top on a narrow page; or, for a new space, one centred group of ways to
//! start. Side by side, the side column stays pinned while the record scrolls and scrolls on its
//! own if its cards are taller than the window. Placeholders stand at the parts' sizes while the
//! space's progress is read, and the error line is in their place if it failed.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Div, ElementId, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::corner_room;
use crate::kit::scroll_edges::{EndRoom, SCROLL_GUTTER, with_edge_fades_past};
use super::home::COLUMN;
use super::progress_continue::continue_card;
use super::progress_dialogs::progress_dialog;
use super::progress_lessons::{detail_view, lessons};
use super::progress_now::{ask_words, now_object};
use super::progress_side::{SECTIONS, record_foot, record_head, side_cards};
use super::sparse;
use crate::derive::progress::{PATH_LINE, START_LINES};
use crate::frame::go_to;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::placeholder::{block, part};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::motion::Travel;
use crate::pages::progress::{ProgressForm, ProgressModel, Shown};
use crate::pages::{Place, SpacePage};
use crate::records::Read;

/// The page part of Progress's ids, which every part of the page names its keys and words with.
pub(super) const PAGE: &str = "progress";
/// The side column beside the record once both fit, and from a wider page on (`@[762px]`,
/// `@[1200px]`).
const SIDE: f32 = 280.;
const SIDE_ON_WIDE: f32 = 340.;
const TWO_COLUMNS: f32 = 762.;
const WIDE_FROM: f32 = 1200.;
/// The page's widest content (`--lh-page-w`).
const PAGE_MOST: f32 = 1460.;
/// Between the columns, and under the space tab bar before the first card (`--lh-gap`).
const APART: f32 = 24.;
const TOP: f32 = 24.;
/// Room at the page's foot, before the corner cards' room (`corner_room`).
const PAGE_END: f32 = 64.;
/// What a new space's group, as wide as Home's box, keeps off a narrow page's sides.
const START_NARROW_SIDES: f32 = 32.;

/// The page's content width, whether the side column stands beside the record, and how wide each is.
#[derive(Clone)]
struct Layout {
	page: Pixels,
	beside: bool,
	side: Pixels,
	record: Pixels,
}

impl Layout {
	fn of(inner: Pixels) -> Layout {
		let page = inner.min(px(PAGE_MOST));
		let beside = page >= px(TWO_COLUMNS);
		let (side, record) = if beside {
			let side = px(if page >= px(WIDE_FROM) { SIDE_ON_WIDE } else { SIDE });
			(side, page - side - px(APART))
		} else {
			(page, page)
		};
		Layout { page, beside, side, record }
	}
}

fn has_side(model: &ProgressModel, shown: &Shown) -> bool {
	model.has_space || shown.continue_card.is_some() || shown.detail.is_some()
}

fn no_space_has_lessons(shown: &Shown) -> bool {
	shown.lessons.total_count > 0 || shown.continue_card.is_some()
}

fn has_two_columns(model: &ProgressModel, shown: &Shown) -> bool {
	match shown.form {
		ProgressForm::WithData | ProgressForm::NoDeadlineNoPath => has_side(model, shown),
		ProgressForm::NoSpace => no_space_has_lessons(shown) && has_side(model, shown),
		ProgressForm::NewSpace => false,
	}
}

pub(crate) fn progress(model: &ProgressModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (side, page_end, surface) = (tokens.space.page_side.at(room.width), px(PAGE_END), tokens.surface.page);
	let inner = room.size.width - side * 2.;
	let layout = Layout::of(inner);
	let modal = progress_dialog(model, window, cx);
	let scroll = model.scroll.clone();
	let single_scroll = |inner_el: AnyElement, cx: &App| {
		let id = ElementId::Name(format!("reg:scroll:progress:{}", room.width.name()).into());
		let scroll_el = div()
			.id(id)
			.size_full()
			.overflow_y_scroll()
			.track_scroll(&scroll)
			// The scrollbar's gutter beside the region comes out of the right side, so the content stays centered.
			.child(v_flex().id(reg("progress:content")).w_full().pl(side).pr(side - px(SCROLL_GUTTER)).pt(px(TOP)).pb(page_end).child(inner_el).test_support())
			.child(corner_room::foot(cx))
			.test_support();
		let end_room = EndRoom { top: px(TOP), bottom: page_end + corner_room::height(cx) };
		with_edge_fades_past(scroll_el, &scroll, surface, end_room).w_full().h(room.size.height)
	};
	let content = |shown: &Shown, window: &mut Window, cx: &mut App| {
		Some(if layout.beside && has_two_columns(model, shown) {
			two_columns(model, shown, &layout, (room, side, page_end, surface), window, cx)
		} else {
			let page_el = match shown.form {
				ProgressForm::NewSpace => new_space(model, shown, room, inner, window, cx),
				ProgressForm::NoSpace => no_space_page(model, shown, &layout, window, cx),
				ProgressForm::WithData | ProgressForm::NoDeadlineNoPath => columns(model, shown, &layout, window, cx),
			};
			single_scroll(page_el, cx).into_any_element()
		})
	};
	let page = part((PAGE, "page"), &model.shown, |cx| single_scroll(waiting(&layout, cx).into_any_element(), cx), content, ("Couldn't load this space's progress.", &model.frame), window, cx);
	let body: Option<AnyElement> = match (&model.shown, page) {
		(Read::Failed(_), Some(err)) => Some(single_scroll(err, cx).into_any_element()),
		(_, other) => other,
	};
	div().size_full().relative().children(body).children(modal).into_any_element()
}

/// Side-by-side Progress: the side column stays pinned at the top (scrolling independently only
/// when its own cards exceed the window height), while the record scrolls on its own beside it.
fn two_columns(model: &ProgressModel, shown: &Shown, layout: &Layout, (room, side_pad, page_end, surface): (Room, Pixels, Pixels, gpui_kit::Hsla), window: &mut Window, cx: &mut App) -> AnyElement {
	let extra_margin = ((room.size.width - layout.page) / 2.).max(side_pad);
	let corner = corner_room::height(cx);
	let side_scroll = model.side_scroll.clone();
	let side_scroll_el = div()
		.id(reg("scroll:progress-side"))
		.size_full()
		.overflow_y_scroll()
		.track_scroll(&side_scroll)
		.child(v_flex().w_full().pl(extra_margin).pt(px(TOP)).pb(px(TOP)).child(side_column(model, shown, layout, window, cx)))
		.child(corner_room::foot(cx))
		.test_support();
	let side_end = EndRoom { top: px(TOP), bottom: px(TOP) + corner };
	let side_pane = with_edge_fades_past(side_scroll_el, &side_scroll, surface, side_end).w(extra_margin + layout.side + px(SCROLL_GUTTER)).h_full().flex_none();

	let record = record_column(model, shown, layout.record, window, cx);
	let record_scroll = model.scroll.clone();
	let record_id = ElementId::Name(format!("reg:scroll:progress:{}", room.width.name()).into());
	let record_scroll_el = div()
		.id(record_id)
		.size_full()
		.overflow_y_scroll()
		.track_scroll(&record_scroll)
		// The side column's gutter already used `SCROLL_GUTTER` of the `APART` gap between columns.
		.child(
			v_flex()
				.id(reg("progress:content"))
				.w_full()
				.pl(px(APART - SCROLL_GUTTER))
				.pr((extra_margin - px(SCROLL_GUTTER)).max(px(0.)))
				.pt(px(TOP))
				.pb(page_end)
				.child(record)
				.test_support(),
		)
		.child(corner_room::foot(cx))
		.test_support();
	let record_end = EndRoom { top: px(TOP), bottom: page_end + corner };
	let record_pane = with_edge_fades_past(record_scroll_el, &record_scroll, surface, record_end).flex_1().min_w_0().h_full();
	h_flex().w_full().h(room.size.height).child(side_pane).child(record_pane).into_any_element()
}

/// Blocks where Continue, the deadline, the lessons and the facts will be.
fn waiting(layout: &Layout, cx: &App) -> Div {
	let gap = px(SECTIONS);
	let side = v_flex().gap(gap).child(block(layout.side, px(300.), cx)).child(block(layout.side, px(120.), cx));
	let record = v_flex().gap(gap).child(block(layout.record, px(280.), cx)).child(block(layout.record, px(240.), cx));
	centred(if layout.beside { h_flex().w(layout.page).items_start().gap(px(APART)).child(side).child(record) } else { v_flex().w(layout.page).gap(gap).child(side).child(record) })
}

/// The page's content in the middle of a window wider than `--lh-page-w`.
fn centred(content: impl IntoElement) -> Div {
	h_flex().w_full().justify_center().child(content)
}

/// The wide record column (note, notes, lessons, facts, confidence), `width` wide.
fn record_column(model: &ProgressModel, shown: &Shown, width: Pixels, window: &mut Window, cx: &mut App) -> Div {
	v_flex()
		.w(width)
		.flex_none()
		.gap(px(SECTIONS))
		.children(record_head(model, shown, width, cx))
		.child(lessons(model, &shown.lessons, window, cx))
		.children(record_foot(model, shown, width, window, cx))
}

/// Single-column Progress: the side column stacked over the record on a narrow page, a narrow
/// lesson detail taking the whole column with "Back", or the record alone with no side cards.
fn columns(model: &ProgressModel, shown: &Shown, layout: &Layout, window: &mut Window, cx: &mut App) -> AnyElement {
	if let (false, Some(detail)) = (layout.beside, &shown.detail) {
		// On a narrow page a finished lesson's detail takes the whole column, with "Back".
		return detail_view(model, detail, false, window, cx);
	}
	let record = record_column(model, shown, layout.page, window, cx);
	if !has_side(model, shown) {
		return centred(record).into_any_element();
	}
	let side = side_content(model, shown, layout, window, cx);
	centred(v_flex().w(layout.page).gap(px(SECTIONS)).children(side).child(record)).into_any_element()
}

/// The side column's cards, top to bottom: Continue, the Now card, the path and the most needed topic.
fn side_content(model: &ProgressModel, shown: &Shown, layout: &Layout, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let mut cards: Vec<AnyElement> = shown.continue_card.as_ref().map(|data| continue_card(model, data, layout.side, window, cx)).into_iter().collect();
	if model.has_space {
		cards.push(now_object(model, &shown.now, (layout.side, shown.continue_card.is_none()), window, cx));
	}
	cards.extend(side_cards(model, shown, cx));
	cards
}

/// "Lessons with no space" Progress view: the Continue card beside the finished lessons and the
/// confidence bars, or "Pick a space to see how it's going." when no unspaced lessons exist.
fn no_space_page(model: &ProgressModel, shown: &Shown, layout: &Layout, window: &mut Window, cx: &mut App) -> AnyElement {
	if no_space_has_lessons(shown) {
		return columns(model, shown, layout, window, cx);
	}
	let tokens = &cx.look().tokens;
	let chips = model.open_spaces.iter().map(|sp| {
		Key::new(ctl(PAGE, &format!("pick-space-{}", sp.id)), KeyKind::Plain)
			.h(tokens.size.key)
			.px(tokens.space.key_side)
			.gap(px(8.))
			.child(square(sp.color_index, cx))
			.child(Words::new(sp.name.clone(), Role::Key, tokens.text.one).named(PAGE, &format!("pick-space-{}", sp.id)))
			.on_click(go_to(&model.frame, Place::Space { id: sp.id.clone(), page: SpacePage::Progress }, window))
	});
	sheet(None, cx)
		.id(reg("progress:pick-space"))
		.flex()
		.flex_col()
		.w_full()
		.max_w(px(COLUMN))
		.mx_auto()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(16.))
		.child(Words::new("Pick a space to see how it's going.", Role::Section, tokens.text.one).named(PAGE, "pick-space").wraps())
		.child(h_flex().w_full().flex_wrap().gap(px(8.)).children(chips))
		.test_support()
		.into_any_element()
}

/// The side column beside the record: its cards, or a picked lesson's detail, which comes in from
/// the right over their place and goes back the same way.
fn side_column(model: &ProgressModel, shown: &Shown, layout: &Layout, window: &mut Window, cx: &mut App) -> AnyElement {
	let content = match &shown.detail {
		Some(detail) => detail_view(model, detail, true, window, cx),
		None => v_flex().w_full().gap(px(SECTIONS)).children(side_content(model, shown, layout, window, cx)).into_any_element(),
	};
	let moves = cx.look().moves.next;
	let (opacity, travel) = match model.detail_changed {
		Some(moment) => (moment.at(moves.enter, Duration::ZERO, Travel::Tone, window, cx), moment.at(moves.enter, Duration::ZERO, Travel::Place, window, cx)),
		None => (1., 1.),
	};
	div()
		.id(reg("progress:side"))
		.w(layout.side)
		.flex_none()
		.relative()
		.left(moves.from.0 * (1. - travel))
		.opacity(opacity)
		.child(content)
		.test_support()
		.into_any_element()
}

/// A new space: "Start this space" and its description, "Add files" as the main key with its line
/// beside it, and the other ways to start as rows under it. The group's top sits at the look's
/// share of the height left over.
fn new_space(model: &ProgressModel, shown: &Shown, room: Room, inner: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let width = if room.width == Width::Narrow { (inner - px(START_NARROW_SIDES)).min(px(COLUMN)) } else { px(COLUMN) };
	let files = Place::Space { id: model.space.id.clone(), page: SpacePage::Files };
	let description = shown.description.clone().map(|said| div().pt(px(4.)).child(Words::new(said, Role::Body, tokens.text.two).named(PAGE, "start-description").wraps()));
	let add_files = h_flex()
		.w_full()
		.pt(px(24.))
		.gap(px(12.))
		.child(keys::main(PAGE, "start-files", "Add files", cx).on_click(go_to(&model.frame, files, window)))
		.child(div().flex_1().min_w_0().child(Words::new(START_LINES[0], Role::Body, tokens.text.two).named(PAGE, "start-files-line").wraps()));
	let frame = model.frame.clone();
	let ask = move |_: &ClickEvent, _: &mut Window, cx: &mut App| frame.update(cx, |frame, cx| frame.stay_and_watch(PATH_LINE.into(), cx));
	let space = model.space.id.clone();
	let frame = model.frame.clone();
	let study = move |_: &ClickEvent, _: &mut Window, cx: &mut App| frame.update(cx, |frame, cx| frame.study_in(space.clone(), cx));
	let deadlines = Place::Space { id: model.space.id.clone(), page: SpacePage::Deadlines };
	let rows_width = (width - px(48.)).max(px(220.));
	let rows = v_flex()
		.w_full()
		.pt(px(16.))
		.child(start_row(model, ("start-deadline", IconName::CalendarClock, "Add a deadline".into(), START_LINES[1]), rows_width, cx).on_click(go_to(&model.frame, deadlines, window)))
		.child(start_row(model, ("start-path", IconName::Route, ask_words(PATH_LINE, &model.teacher).into(), START_LINES[2]), rows_width, cx).on_click(ask))
		.child(start_row(model, ("start-study", IconName::Pencil, "Study something new".into(), START_LINES[3]), rows_width, cx).on_click(study));
	let group = sheet(Some(model.space.color_index), cx)
		.id(reg("progress:start"))
		.flex()
		.flex_col()
		.w(width)
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.child(Words::new("Start this space", Role::Display, tokens.text.one).named(PAGE, "start-title").wraps())
		.children(description)
		.child(add_files)
		.child(rows)
		.test_support();
	// The column fills the page's room inside its padding, so the group is placed in that height.
	let column = v_flex().w_full().min_h(room.size.height - px(TOP) - tokens.space.section).items_center();
	sparse(column, group, px(0.), cx).into_any_element()
}

/// A way to start, as Home's starter rows: its icon in the space's color, its name and its line.
fn start_row(model: &ProgressModel, (thing, icon, name, said): (&str, IconName, SharedString, &'static str), width: Pixels, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let line = Words::new(said, Role::Body, tokens.text.three).named(PAGE, &format!("{thing}-line")).into_any_element();
	keys::starter_row(PAGE, thing, (icon, tokens.spaces[model.space.color_index].fill), (name, line), width, cx)
}
