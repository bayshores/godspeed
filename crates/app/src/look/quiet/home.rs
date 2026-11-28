//! Quiet's Home: the wordmark, the box and the starter rows in the box's column, then the band of
//! the week and the spaces across the page. The group sits a little above the middle while it is
//! shorter than the page, and scrolls as one when it is taller. Each part shows placeholders while
//! its read is out and the error line if it failed.

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, Entity, Hsla, IntoElement, Pixels, TestSupportExt as _, Window, div, px};

use super::home_box::{study_box, wordmark};
use super::home_sparse::{add_deadline, new_learner_row, no_deadlines};
use crate::frame::{Frame, go_to};
use crate::kit::countdown::countdown;
use crate::kit::error_line::error_line;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::meters::{meter, status_colour};
use crate::kit::placeholder::{self, block};
use crate::kit::week::{WeekForm, week};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::motion::swap::Swap;
use crate::pages::home::{HomeForm, HomeModel, SpaceRow, Starter, StarterKind};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Feed;

/// The box's column on a medium page, and on a wider one, which the starter rows share.
const COLUMN_MEDIUM: f32 = 640.;
const COLUMN: f32 = 680.;
/// The band of the week and the spaces is at most this wide, centred.
const BAND: f32 = 1280.;
/// The spaces beside the week, and on a very wide page.
const SPACES_BESIDE: f32 = 320.;
const SPACES_VERY_WIDE: f32 = 380.;
/// The group never starts nearer the head than this.
const TOP: f32 = 48.;
/// The week and the spaces beside it.
const BAND_GAP: f32 = 48.;

pub(in crate::look) fn home(model: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	model.page.update(cx, |page, cx| page.take_focus(window, cx));
	let tokens = &cx.look().tokens;
	let side = tokens.space.page_side.at(room.width);
	let inner = room.size.width - side * 2.;
	let column = match room.width {
		Width::Narrow => inner,
		Width::Medium => inner.min(px(COLUMN_MEDIUM)),
		Width::Wide | Width::VeryWide => inner.min(px(COLUMN)),
	};
	let (section, inside, top_share) = (tokens.space.section, tokens.space.inside, tokens.space.sparse_top);
	let mut stack = v_flex().w_full().items_center().child(wordmark(room.width == Width::Narrow, cx)).child(div().h(inside).flex_none()).child(study_box(model, column, window, cx));
	stack = match model.form {
		HomeForm::NewLearner => stack.child(div().h(inside).flex_none()).child(new_learner_row(model, column, window, cx)),
		HomeForm::WithData | HomeForm::NoDeadlines => {
			let starters = starters(model, column, window, cx);
			let band = band(model, room.width, inner.min(px(BAND)), window, cx);
			stack.child(div().h(px(8.)).flex_none()).children(starters).child(div().h(section).flex_none()).child(band)
		}
	};
	let id = ElementId::Name(format!("reg:scroll:home:{}", room.width.name()).into());
	// The free height splits around the group, so its top sits at the look's share of it.
	v_flex()
		.id(id)
		.size_full()
		.overflow_y_scroll()
		.child(v_flex().w_full().min_h_full().px(side).child(grow(top_share)).child(stack).child(grow(1. - top_share)))
		.test_support()
		.into_any_element()
}

/// A spacer taking `share` of the free height, never under `TOP`.
fn grow(share: f32) -> Div {
	let mut spacer = div().w_full().min_h(px(TOP));
	spacer.style().flex_grow = Some(share);
	spacer
}

/// Reads again every read that failed.
fn retry(frame: &Entity<Frame>) -> impl Fn(&mut Window, &mut App) + 'static {
	let frame = frame.clone();
	move |_, cx| {
		let feed = frame.read(cx).feed().clone();
		feed.update(cx, Feed::retry);
	}
}

/// A part of the page by its read: placeholders while it waits, the content once it lands, the
/// error line `failed` if it failed. Nothing when `content` gives nothing.
fn part<T>(name: &str, read: &Read<T>, blocks: impl FnOnce(&App) -> Div, content: impl FnOnce(&T, &mut Window, &mut App) -> Option<AnyElement>, (failed, frame): (&'static str, &Entity<Frame>), window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let page_part = format!("home:{name}");
	Some(match read {
		Read::Waiting { since } => {
			let blocks = blocks(cx);
			placeholder::waiting(&page_part, *since, blocks, window, cx)
		}
		Read::Ready(value) => {
			let content = content(value, window, cx)?;
			placeholder::landed(&page_part, div().w_full().child(content), window, cx)
		}
		Read::Failed(_) => error_line("home", &format!("{name}-failed"), failed, retry(frame), cx),
	})
}

/// The starter rows. When the next thing becomes another one (a label changes, as after the picked
/// deadline is marked done) they swap; a new detail on the same rows rolls in place.
fn starters(model: &HomeModel, column: Pixels, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let height = cx.look().tokens.size.starter_row;
	let content = |rows: &Vec<Starter>, window: &mut Window, cx: &mut App| {
		let swap = window.use_keyed_state("home:starters-swap", cx, |_, _| Swap::new(rows.clone()));
		let moves = cx.look().moves.next;
		let drawn = swap.update(cx, |swap, cx| {
			let same = swap.shown().iter().map(|row| &row.label).eq(rows.iter().map(|row| &row.label));
			if same { swap.renew(rows.clone()) } else { swap.swap_to(rows.clone(), cx) }
			swap.drawn(moves, window, cx)
		});
		let shown = drawn.content.iter().map(|starter| starter_row(starter, &model.frame, column, window, cx)).collect::<Vec<_>>();
		(!shown.is_empty()).then(|| v_flex().w(column).relative().left(drawn.off.0).top(drawn.off.1).opacity(drawn.opacity).children(shown).into_any_element())
	};
	let part = part("starters", &model.starters, |cx| block(column, height, cx), content, ("Couldn't load your deadlines.", &model.frame), window, cx)?;
	Some(div().id(reg("home:starters")).w(column).child(part).test_support().into_any_element())
}

fn starter_row(starter: &Starter, frame: &Entity<Frame>, width: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (thing, icon) = match starter.kind {
		StarterKind::Deadline => ("starter-deadline", IconName::CalendarClock),
		StarterKind::Lesson => ("starter-lesson", IconName::CircleDashed),
		StarterKind::Topic => ("starter-topic", IconName::Target),
	};
	let tint = starter.colour.map_or(tokens.text.three, |colour| tokens.spaces[colour].fill);
	let label = Words::new(starter.label.clone(), Role::Body, tokens.text.one).named("home", thing).cut();
	let when = if starter.late { tokens.status.wrong } else { tokens.text.three };
	let height = tokens.size.starter_row;
	let detail = countdown("home", &format!("{thing}-when"), starter.detail.clone().into(), (Role::Body, when), window, cx);
	Key::new(ctl("home", thing), KeyKind::Flat)
		.w(width)
		.min_w_0()
		.h(height)
		.px(px(12.))
		.gap(px(12.))
		.child(Icon::new(icon).size(px(16.)).flex_none().text_color(tint))
		.child(div().flex_1().min_w_0().flex().child(label))
		.child(detail)
		.on_click(go_to(frame, Place::Lesson, window))
		.into_any_element()
}

/// The lower band: the week and the spaces side by side on a wide page, the spaces under the week
/// on a narrower one, and with no deadline anywhere the line in the week's place and the spaces
/// across the whole band.
fn band(model: &HomeModel, width: Width, band: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let (inside, section, two) = (cx.look().tokens.space.inside, cx.look().tokens.space.section, cx.look().tokens.text.two);
	let beside = matches!(width, Width::Wide | Width::VeryWide) && model.form == HomeForm::WithData;
	let spaces_width = if !beside { band } else if width == Width::VeryWide { px(SPACES_VERY_WIDE) } else { px(SPACES_BESIDE) };
	let per_row = match (beside, width) {
		(true, _) | (_, Width::Narrow) => 1,
		(false, Width::Medium) => 2,
		(false, _) => 3,
	};
	let spaces = spaces(model, spaces_width, per_row, window, cx);
	let band_box = div().id(reg("home:band")).w(band).flex_none();
	if model.form == HomeForm::NoDeadlines {
		return band_box.child(v_flex().gap(section).child(no_deadlines(model, window, cx)).children(spaces)).test_support().into_any_element();
	}
	let form = if width == Width::Narrow { WeekForm::Agenda } else { WeekForm::Band };
	let label = h_flex().w_full().child(Words::new("This week", Role::Body, two).named("home", "this-week")).child(div().flex_1()).child(add_deadline(model, window, cx));
	let blocks = |cx: &App| v_flex().w_full().gap(px(8.)).child(block(px(96.), px(20.), cx)).child(block(px(240.), cx.look().tokens.size.block, cx));
	let shown = part("week", &model.week, blocks, |shown, window, cx| Some(week(model, shown, form, window, cx)), ("Couldn't load your deadlines.", &model.frame), window, cx);
	let week_part = v_flex().flex_1().min_w_0().gap(inside).child(label).children(shown);
	let layout = if beside { h_flex().items_start().gap(px(BAND_GAP)) } else { v_flex().gap(section) };
	band_box.child(layout.w_full().child(week_part).children(spaces)).test_support().into_any_element()
}

fn spaces(model: &HomeModel, width: Pixels, per_row: usize, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let tokens = &cx.look().tokens;
	let (inside, height, label) = (tokens.space.inside, tokens.size.spaces_row, tokens.type_.body.line);
	let item = (width - inside * (per_row - 1) as f32) / per_row as f32;
	let blocks = |cx: &App| v_flex().gap(inside).w(width).child(block(px(64.), label, cx)).child(h_flex().gap(inside).children((0..per_row).map(|_| block(item, height, cx))));
	let content = |rows: &Vec<SpaceRow>, window: &mut Window, cx: &mut App| {
		let lines: Vec<AnyElement> = rows.chunks(per_row).map(|chunk| h_flex().gap(inside).w(width).children(chunk.iter().map(|space| space_item(space, item, &model.frame, window, cx))).into_any_element()).collect();
		let label = Words::new("Spaces", Role::Body, cx.look().tokens.text.two).named("home", "spaces");
		Some(v_flex().gap(inside).w(width).child(label).children(lines).into_any_element())
	};
	let part = part("spaces", &model.spaces, blocks, content, ("Couldn't load your spaces.", &model.frame), window, cx)?;
	Some(div().id(reg("home:spaces")).w(width).flex_none().child(part).test_support().into_any_element())
}

/// A chip at a space's right: its new files, or "Add files" while it has none; both lead to Files.
fn chip(space: &SpaceRow, thing: &str, frame: &Entity<Frame>, window: &Window, cx: &App) -> Option<AnyElement> {
	let words = space.new_files.clone().or_else(|| space.no_files.then(|| "Add files".to_owned()))?;
	let tokens = &cx.look().tokens;
	let files = Place::Space { id: space.id.clone(), page: SpacePage::Files };
	let chip = Key::new(ctl("home", &format!("{thing}-files")), KeyKind::Plain).h(tokens.size.chip).px(px(8.)).corner(tokens.radius.block).child(Words::new(words, Role::Ui, tokens.text.two).named("home", &format!("{thing}-files")));
	Some(keys::own_press(chip.on_click(go_to(frame, files, window))).into_any_element())
}

/// Under a space's name: its topics as a meter as long as its share of the most any space has,
/// with the path's next topic after it, or what to add, or that its progress could not be read.
fn space_line(space: &SpaceRow, thing: &str, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (two, three) = (tokens.text.two, tokens.text.three);
	if space.segments.is_empty() {
		return Words::new(space.line.clone(), Role::Ui, three).named("home", &format!("{thing}-line")).cut().into_any_element();
	}
	let parts: Vec<(f32, Hsla)> = space.segments.iter().map(|(status, count)| (*count as f32, status_colour(*status, space.colour, cx))).collect();
	let line = space.line.clone();
	let drawn = div().id(ctl("home", &format!("{thing}-meter"))).flex_1().min_w_0().py(px(4.)).child(meter(thing, &parts, space.share, window, cx)).tooltip(move |window, cx| Tooltip::new(line.clone()).build(window, cx)).test_support();
	let next = space.next_up.as_ref().map(|next| Words::new(format!("Next up: {next}"), Role::Ui, two).named("home", &format!("{thing}-next")).cut());
	h_flex().w_full().min_w_0().gap(px(12.)).child(drawn).children(next).into_any_element()
}

/// A space's item, `width` wide: a row's last items keep their column's width.
fn space_item(space: &SpaceRow, width: Pixels, frame: &Entity<Frame>, window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = format!("space-{}", space.id);
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	let chip = chip(space, &thing, frame, window, cx);
	let line = space_line(space, &thing, window, cx);
	let tokens = &cx.look().tokens;
	let name = h_flex().w_full().min_w_0().gap(px(8.)).child(square(space.colour, cx)).child(div().flex_1().min_w_0().flex().child(Words::new(space.name.clone(), Role::Body, tokens.text.one).named("home", &thing).cut())).children(chip);
	Key::new(ctl("home", &thing), KeyKind::Flat)
		.flex_col()
		.items_stretch()
		.justify_center()
		.gap(px(2.))
		.w(width)
		.min_w_0()
		.h(tokens.size.spaces_row)
		.px(px(12.))
		.child(name)
		.child(line)
		.on_click(go_to(frame, progress, window))
		.into_any_element()
}
