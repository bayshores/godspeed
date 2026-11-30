//! Quiet's Home: the wordmark, the box and the starter rows in the box's column, then the band of
//! the week and the spaces across the page. The group sits a little above the middle while it is
//! shorter than the page, and scrolls as one when it is taller. Each part shows placeholders while
//! its read is out and the error line if it failed.

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, IntoElement, Pixels, TestSupportExt as _, Window, div, px};

use super::home_box::{study_box, wordmark};
use super::home_sparse::new_learner_row;
use super::sparse;
use crate::frame::{Frame, go_to};
use crate::kit::countdown::countdown;
use crate::kit::deadline_keys::{add_deadline, no_deadlines};
use crate::kit::home_continue::continue_card;
use crate::kit::home_overdue::{OverdueModel, overdue_notice};
use crate::kit::home_spaces::{CHIP_SIDE, chip_words, files_chip, space_meter};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::placeholder::{block, part};
use crate::kit::week::{WeekForm, week};
use crate::kit::words::{Role, Words, width_of};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::motion::swap::Swap;
use crate::pages::home::{HomeForm, HomeModel, SpaceRow};
use crate::pages::home_next::{Starter, StarterKind};
use crate::pages::{Place, SpacePage};

/// The box's column on a medium page, and on a wider one, which the starter rows share, as does
/// a new space's group on its Progress.
const COLUMN_MEDIUM: f32 = 640.;
pub(super) const COLUMN: f32 = 680.;
/// The band of the week and the spaces is at most this wide, centred.
const BAND: f32 = 1280.;
/// The spaces beside the week, and on a very wide page.
const SPACES_BESIDE: f32 = 320.;
const SPACES_VERY_WIDE: f32 = 380.;
/// The group never starts nearer the head than this.
const TOP: f32 = 48.;
/// The week and the spaces beside it.
const BAND_GAP: f32 = 48.;
/// A space item's side padding.
const ITEM_SIDE: f32 = 12.;
/// The color square before a space's name.
const SQUARE: Pixels = px(8.);

pub(crate) fn home(model: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let side = tokens.space.page_side.at(room.width);
	let inner = room.size.width - side * 2.;
	let column = match room.width {
		Width::Narrow => inner,
		Width::Medium => inner.min(px(COLUMN_MEDIUM)),
		Width::Wide | Width::VeryWide => inner.min(px(COLUMN)),
	};
	let (section, inside) = (tokens.space.section, tokens.space.inside);
	let studied = model.studied.as_ref().map(|line| {
		div()
			.pt(px(6.))
			.child(Words::new(line.clone(), Role::Ui, tokens.text.two).named("home", "studied"))
	});
	let mut stack = v_flex().w_full().items_center().child(wordmark(room.width == Width::Narrow, cx)).children(studied).child(div().h(inside).flex_none()).child(study_box(model, column, window, cx));
	stack = match model.form {
		HomeForm::NewLearner => {
			let cont = continue_card(&model.continue_lessons, &model.frame, window, cx).map(|card| div().w(column).child(card));
			stack.child(div().h(inside).flex_none()).child(new_learner_row(column, cx)).children(cont.map(|c| v_flex().pt(section).child(c)))
		}
		HomeForm::WithData | HomeForm::NoDeadlines => {
			let starters = starters(model, column, window, cx);
			let band = band(model, room.width, inner.min(px(BAND)), window, cx);
			stack.child(div().h(px(8.)).flex_none()).children(starters).child(div().h(section).flex_none()).child(band)
		}
	};
	let id = ElementId::Name(format!("reg:scroll:home:{}", room.width.name()).into());
	div()
		.id(id)
		.size_full()
		.overflow_y_scroll()
		.child(sparse(v_flex().w_full().min_h_full().px(side), stack, px(TOP), cx))
		.test_support()
		.into_any_element()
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
	let part = part(("home", "starters"), &model.starters, |cx| block(column, height, cx), content, ("Couldn't load your deadlines.", &model.frame), window, cx)?;
	Some(div().id(reg("home:starters")).w(column).child(part).test_support().into_any_element())
}

fn starter_row(starter: &Starter, frame: &Entity<Frame>, width: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (thing, icon) = match starter.kind {
		StarterKind::Deadline => ("starter-deadline", IconName::CalendarClock),
		StarterKind::Lesson => ("starter-lesson", IconName::CircleDashed),
		StarterKind::Topic => ("starter-topic", IconName::Target),
	};
	let tint = starter.color_index.map_or(tokens.text.three, |color_index| tokens.spaces[color_index].fill);
	let when = if starter.late { tokens.status.wrong } else { tokens.text.three };
	let detail = countdown("home", &format!("{thing}-when"), starter.detail.clone().into(), (Role::Body, when), window, cx);
	let frame = frame.clone();
	let action = starter.action.clone();
	keys::starter_row("home", thing, (icon, tint), (starter.label.clone().into(), detail), width, cx)
		.on_click(move |_, _, cx| match &action {
			crate::pages::home_next::StarterAction::Deadline { space_id, deadline_id, homework } => {
				frame.update(cx, |frame, cx| frame.start_deadline_lesson(space_id.clone(), deadline_id.clone(), *homework, cx));
			}
			crate::pages::home_next::StarterAction::Lesson { chat_id } => {
				frame.update(cx, |frame, cx| frame.go(Place::SavedLesson(chat_id.clone()), cx));
			}
			crate::pages::home_next::StarterAction::Topic { space_id, topic_id } => {
				frame.update(cx, |frame, cx| frame.start_topics_lesson(space_id.clone(), vec![topic_id.clone()], cx));
			}
		})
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
	let cont = continue_card(&model.continue_lessons, &model.frame, window, cx);
	let band_box = div().id(reg("home:band")).w(band).flex_none();
	if model.form == HomeForm::NoDeadlines {
		return band_box
			.child(v_flex().gap(section).child(no_deadlines(model, window, cx)).children(cont).children(spaces))
			.test_support()
			.into_any_element();
	}
	let overdue = overdue_notice(
		OverdueModel {
			frame: model.frame.clone(),
			deadlines: model.overdue.clone(),
			ticked: model.overdue_ticked.clone(),
			busy: model.overdue_busy,
			error: model.overdue_error.clone(),
			floating: false,
		},
		None,
		cx,
	);
	let form = if width == Width::Narrow { WeekForm::Agenda } else { WeekForm::Band };
	let label = h_flex().w_full().child(Words::new("This week", Role::Body, two).named("home", "this-week")).child(div().flex_1()).child(add_deadline(model, window, cx));
	let blocks = |cx: &App| v_flex().w_full().gap(px(8.)).child(block(px(96.), px(20.), cx)).child(block(px(240.), cx.look().tokens.size.block, cx));
	let shown = part(("home", "week"), &model.week, blocks, |shown, window, cx| Some(week(model, shown, form, window, cx)), ("Couldn't load your deadlines.", &model.frame), window, cx);
	let week_part = v_flex()
		.flex_1()
		.min_w_0()
		.gap(inside)
		.child(label)
		.children(shown)
		.children(overdue.map(|card| div().w_full().pt(px(4.)).child(card)))
		.children(cont.map(|card| div().w_full().pt(inside).child(card)));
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
	let part = part(("home", "spaces"), &model.spaces, blocks, content, ("Couldn't load your spaces.", &model.frame), window, cx)?;
	Some(div().id(reg("home:spaces")).w(width).flex_none().child(part).test_support().into_any_element())
}

/// Under a space's name: its topics as a meter as long as its share of the most any space has,
/// with the path's next topic after it, or what to add, or that its progress could not be read;
/// and at its right the chip, when it does not fit beside the name.
fn space_line(space: &SpaceRow, thing: &str, chip: Option<AnyElement>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (two, three) = (cx.look().tokens.text.two, cx.look().tokens.text.three);
	let drawn = space_meter(space, thing, three, window, cx);
	// With a meter drawn, the path's next topic follows it.
	let next = space.next_up.as_ref().filter(|_| !space.segments.is_empty()).map(|next| Words::new(format!("Next up: {next}"), Role::Ui, two).named("home", &format!("{thing}-next")).cut());
	h_flex().w_full().min_w_0().gap(px(12.)).child(drawn).children(next).children(chip).into_any_element()
}

/// A space's item, `width` wide: a row's last items keep their column's width. Its name and chip
/// share the first line when both fit whole; else the chip goes to the line under the name.
fn space_item(space: &SpaceRow, width: Pixels, frame: &Entity<Frame>, window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = format!("space-{}", space.id);
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	let words = chip_words(space);
	let beside = words.as_ref().is_some_and(|words| {
		let chip = width_of(words, Role::Ui, window, cx) + px(2. * CHIP_SIDE);
		SQUARE + px(8.) + width_of(&space.name, Role::Body, window, cx) + px(8.) + chip <= width - px(2. * ITEM_SIDE)
	});
	let chip = words.map(|words| files_chip(space, words, &thing, frame, window, cx));
	let (first, under) = if beside { (chip, None) } else { (None, chip) };
	let line = space_line(space, &thing, under, window, cx);
	let tokens = &cx.look().tokens;
	let name = h_flex().w_full().min_w_0().gap(px(8.)).child(square(space.color_index, cx)).child(div().flex_1().min_w_0().flex().child(Words::new(space.name.clone(), Role::Body, tokens.text.one).named("home", &thing).cut())).children(first);
	Key::new(ctl("home", &thing), KeyKind::Flat)
		.flex_col()
		.items_stretch()
		.justify_center()
		.gap(px(2.))
		.w(width)
		.min_w_0()
		.h(tokens.size.spaces_row)
		.px(px(ITEM_SIDE))
		.child(name)
		.child(line)
		.on_click(go_to(frame, progress, window))
		.into_any_element()
}
