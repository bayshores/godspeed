//! Quiet's Progress, a space's main page: a side column of what to do
//! (Continue, the deadline or what to do without one, the path, the most needed topic) beside the
//! record (the teacher's note, the notes pages, the lessons, the facts, the confidence bars), with
//! the side column on top on a narrow page; or, for a new space, one centred group of ways to
//! start. The page scrolls as one, and the side column stays in sight under the head while it fits
//! in the page's height. Placeholders stand at the parts' sizes while the space's progress is
//! read, and the error line is in their place if it failed.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Div, ElementId, Pixels, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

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

/// The page's content width, whether the side column stands beside the record and how wide each
/// is; and the page's height and scroll, for the side column to stay in sight.
#[derive(Clone)]
struct Layout {
	page: Pixels,
	beside: bool,
	side: Pixels,
	record: Pixels,
	height: Pixels,
	scroll: ScrollHandle,
}

/// Where the side column sits in the page's content when the page has not moved it and how tall
/// it is, as measured the last time it was laid out, and how tall its cards were when it last
/// held them, which a lesson's detail in their place does not change.
#[derive(Clone, Default, PartialEq)]
struct Stick {
	top: Pixels,
	height: Pixels,
	cards: Pixels,
}

/// How far the page moves the side column down, `scrolled` into a page with `room` for it, and
/// never past `most`, where its foot would leave the page's content. One that fits keeps its top
/// under the head, as a lesson's `detail` always does. Taller cards are not moved, so the page
/// scrolls as one.
fn shift_of(kept: &Stick, scrolled: Pixels, room: Pixels, detail: bool, most: Pixels) -> Pixels {
	let pinned = (scrolled - (kept.top - px(TOP))).max(px(0.));
	let shift = if detail || kept.cards <= room { pinned } else { px(0.) };
	shift.min(most).max(px(0.))
}

impl Layout {
	fn of((inner, height): (Pixels, Pixels), scroll: ScrollHandle) -> Layout {
		let page = inner.min(px(PAGE_MOST));
		let beside = page >= px(TWO_COLUMNS);
		let (side, record) = if beside {
			let side = px(if page >= px(WIDE_FROM) { SIDE_ON_WIDE } else { SIDE });
			(side, page - side - px(APART))
		} else {
			(page, page)
		};
		Layout { page, beside, side, record, height, scroll }
	}
}

pub(crate) fn progress(model: &ProgressModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (side, page_end, surface) = (tokens.space.page_side.at(room.width), px(PAGE_END), tokens.surface.page);
	let inner = room.size.width - side * 2.;
	let scroll = model.scroll.clone();
	let layout = Layout::of((inner, room.size.height), scroll.clone());
	let content = |shown: &Shown, window: &mut Window, cx: &mut App| {
		Some(match shown.form {
			ProgressForm::NewSpace => new_space(model, shown, room, inner, window, cx),
			ProgressForm::NoSpace => no_space_page(model, shown, &layout, window, cx),
			ProgressForm::WithData | ProgressForm::NoDeadlineNoPath => columns(model, shown, &layout, window, cx),
		})
	};
	let page = part((PAGE, "page"), &model.shown, |cx| waiting(&layout, cx), content, ("Couldn't load this space's progress.", &model.frame), window, cx);
	let modal = progress_dialog(model, window, cx);
	let id = ElementId::Name(format!("reg:scroll:progress:{}", room.width.name()).into());
	let scroll_el = div()
		.id(id)
		.size_full()
		.overflow_y_scroll()
		.track_scroll(&scroll)
		// The scrollbar's gutter beside the region comes out of the right side, so the content stays centered.
		.child(v_flex().id(reg("progress:content")).w_full().pl(side).pr(side - px(SCROLL_GUTTER)).pt(px(TOP)).pb(page_end).children(page).test_support())
		.child(corner_room::foot(cx))
		.test_support();
	let end_room = EndRoom { top: px(TOP), bottom: page_end + corner_room::height(cx) };
	let body = with_edge_fades_past(scroll_el, &scroll, surface, end_room).size_full();
	div().size_full().relative().child(body).children(modal).into_any_element()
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

/// The side column and the record: side by side once both fit, the side column on top on a narrow
/// page, and the record across the page with nothing to put beside it.
fn columns(model: &ProgressModel, shown: &Shown, layout: &Layout, window: &mut Window, cx: &mut App) -> AnyElement {
	let gap = px(SECTIONS);
	if let (false, Some(detail)) = (layout.beside, &shown.detail) {
		// On a narrow page a finished lesson's detail takes the whole column, with "Back".
		return detail_view(model, detail, None, window, cx);
	}
	let has_side = model.has_space || shown.continue_card.is_some() || shown.detail.is_some();
	let record_w = if has_side { layout.record } else { layout.page };
	let record = v_flex()
		.w(record_w)
		.flex_none()
		.gap(gap)
		.children(record_head(model, shown, record_w, cx))
		.child(lessons(model, &shown.lessons, window, cx))
		.children(record_foot(model, shown, record_w, window, cx));
	if !has_side {
		return centred(record).into_any_element();
	}
	if !layout.beside {
		let side = side_content(model, shown, layout, window, cx);
		return centred(v_flex().w(layout.page).gap(gap).children(side).child(record)).into_any_element();
	}
	centred(h_flex().w(layout.page).items_start().gap(px(APART)).child(side_column(model, shown, layout, window, cx)).child(record)).into_any_element()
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
	if shown.lessons.total_count > 0 || shown.continue_card.is_some() {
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
/// the right over their place and goes back the same way. While it fits in the page's height it
/// moves down as the page scrolls past its top, so it stays in sight under the head.
fn side_column(model: &ProgressModel, shown: &Shown, layout: &Layout, window: &mut Window, cx: &mut App) -> AnyElement {
	let width = layout.side;
	// The corner cards' room is no place for it: a key there could not be clicked.
	let corner = corner_room::height(cx);
	let room = layout.height - px(TOP * 2.) - corner;
	let content = match &shown.detail {
		Some(detail) => detail_view(model, detail, Some(room), window, cx),
		None => v_flex().w_full().gap(px(SECTIONS)).children(side_content(model, shown, layout, window, cx)).into_any_element(),
	};
	let moves = cx.look().moves.next;
	let (opacity, travel) = match model.detail_changed {
		Some(moment) => (moment.at(moves.enter, Duration::ZERO, Travel::Tone, window, cx), moment.at(moves.enter, Duration::ZERO, Travel::Place, window, cx)),
		None => (1., 1.),
	};
	let stick = window.use_keyed_state("progress:stick", cx, |_, _| None::<Stick>);
	let detail = shown.detail.is_some();
	// The page's content, its bottom padding and the cards' room left out, as tall as the scroll says it is.
	let max_scroll = layout.scroll.max_offset().y.max(px(0.));
	let bottom = max_scroll + layout.scroll.bounds().size.height - px(PAGE_END) - corner;
	// Clamp the scroll offset so trackpad overscroll at the top or foot never pulls the column out of place.
	let scrolled = (-layout.scroll.offset().y).clamp(px(0.), max_scroll);
	let shift = stick.read(cx).as_ref().map_or(px(0.), |kept| shift_of(kept, scrolled, room, detail, bottom - kept.top - kept.height));
	let scroll = layout.scroll.clone();
	// Measured where the page has not moved it: its place on screen less the shift, back up by the scroll.
	let measure = move |children: Vec<gpui_kit::Bounds<Pixels>>, _: &mut Window, cx: &mut App| {
		let Some(side) = children.first() else { return };
		let height = side.size.height;
		let cards = if detail { stick.read(cx).as_ref().map_or(px(0.), |kept| kept.cards) } else { height };
		let found = Stick { top: side.top() - shift - scroll.bounds().top() - scroll.offset().y, height, cards };
		let near = |a: Pixels, b: Pixels| (f32::from(a) - f32::from(b)).abs() <= 0.5;
		let changed = stick.read(cx).as_ref().is_none_or(|kept| !near(kept.top, found.top) || !near(kept.height, found.height) || !near(kept.cards, found.cards));
		let next_max_scroll = scroll.max_offset().y.max(px(0.));
		let next_bottom = next_max_scroll + scroll.bounds().size.height - px(PAGE_END) - corner;
		let next_scrolled = (-scroll.offset().y).clamp(px(0.), next_max_scroll);
		let next_shift = shift_of(&found, next_scrolled, room, detail, next_bottom - found.top - found.height);
		// Notify only when the rendered shift actually needs to move; silent updates avoid extra scroll frames.
		let needs_redraw = !near(next_shift, shift);
		if changed || needs_redraw {
			stick.update(cx, |kept, cx| {
				if changed {
					*kept = Some(found);
				}
				if needs_redraw {
					cx.notify();
				}
			});
		}
	};
	let inner = div().id(reg("progress:side")).w(width).relative().top(shift).left(moves.from.0 * (1. - travel)).opacity(opacity).child(content).test_support();
	div().w(width).flex_none().on_children_prepainted(measure).child(inner).into_any_element()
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

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_side_column_keeps_its_top_in_sight_while_it_fits_and_a_tall_one_scrolls_with_the_page() {
		let kept = |cards: f32| Stick { top: px(TOP), height: px(cards), cards: px(cards) };
		let far = px(5000.);
		// One that fits: its top stays under the head however far the page scrolls.
		assert_eq!(shift_of(&kept(400.), px(300.), px(800.), false, far), px(300.));
		assert_eq!(shift_of(&kept(400.), px(0.), px(800.), false, far), px(0.));
		// A tall one is never moved: it scrolls with the page, to the page's end.
		assert_eq!(shift_of(&kept(1200.), px(300.), px(800.), false, far), px(0.));
		assert_eq!(shift_of(&kept(1200.), px(600.), px(800.), false, far), px(0.));
		// A lesson's detail over tall cards keeps its top in sight, as far as the page's content reaches.
		assert_eq!(shift_of(&kept(1200.), px(600.), px(800.), true, far), px(600.));
		assert_eq!(shift_of(&kept(1200.), px(600.), px(800.), true, px(150.)), px(150.));
	}

	#[test]
	fn shift_of_clamps_overscroll_and_tall_sidebars() {
		let kept = |cards: f32| Stick { top: px(TOP), height: px(cards), cards: px(cards) };
		let far = px(5000.);
		// Negative overscroll above the top never lifts the side column above its resting place.
		assert_eq!(shift_of(&kept(400.), px(-60.), px(800.), false, far), px(0.));
		assert_eq!(shift_of(&kept(400.), px(-60.), px(800.), true, far), px(0.));
		// Past-bottom overscroll stops at `most`, and a negative `most` (short page) stays at zero.
		assert_eq!(shift_of(&kept(400.), px(1200.), px(800.), false, px(500.)), px(500.));
		assert_eq!(shift_of(&kept(400.), px(1200.), px(800.), false, px(-40.)), px(0.));
		// A tall sidebar never shifts even under negative or past-bottom overscroll.
		assert_eq!(shift_of(&kept(1200.), px(-60.), px(800.), false, far), px(0.));
		assert_eq!(shift_of(&kept(1200.), px(1200.), px(800.), false, px(500.)), px(0.));
		// When a lesson detail opens over a tall sidebar, it still clamps to `[0, most]`.
		assert_eq!(shift_of(&kept(1200.), px(-60.), px(800.), true, px(500.)), px(0.));
		assert_eq!(shift_of(&kept(1200.), px(1200.), px(800.), true, px(500.)), px(500.));
		assert_eq!(shift_of(&kept(1200.), px(1200.), px(800.), true, px(-40.)), px(0.));
	}
}
