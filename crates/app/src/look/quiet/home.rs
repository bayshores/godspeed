//! `v0.6.83` Home (`/`): `.lh-page` column (`max_w 1460`, `pt 40`, `gap 24`), left-aligned
//! `64 px`/`44 px` Literata Light `"godspeed"` title beside the 7-day studied summary and `.lh-well`
//! study box, followed by `.lh-sheet` cards: featured Next deadline sheet with solid space-color
//! DotGothic16 count block flush on its edge, Deadlines week sheet beside Your spaces sheet at
//! equal height, and Continue beside Work on next at equal height.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, IntoElement, Pixels, TestSupportExt as _, Window, div, px};

use super::home_box::{study_box, wordmark};
use super::home_sparse::new_learner_row;
use crate::frame::{Frame, go_to};
use crate::kit::deadline_keys::{add_deadline, no_deadlines};
use crate::kit::home_continue::continue_card;
use crate::kit::home_overdue::{OverdueModel, overdue_notice};
use crate::kit::home_spaces::{CHIP_SIDE, chip_words, files_chip, space_meter};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::placeholder::{block, part};
use crate::kit::sheet::sheet;
use crate::kit::week::{WeekForm, week};
use crate::kit::words::{Role, Words, width_of};
use crate::kit::pixel::{self, SheetEdge};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::motion::swap::Swap;
use crate::pages::home::{Card, HomeForm, HomeModel, SpaceRow};
use crate::pages::home_next::{Starter, StarterAction, StarterKind};
use crate::pages::{Place, SpacePage};

/// Column width shared with a new space's sparse group on Progress.
pub(super) const COLUMN: f32 = 680.;
const SPACES_BESIDE: f32 = 340.;
const SPACES_VERY_WIDE: f32 = 360.;
const STUDY_LINE_W: f32 = 560.;
/// The count block's width beside the words; a card narrower than `CARD_STRIP_BELOW` puts it above them as a strip.
const COUNT_BLOCK_W: f32 = 208.;
const CARD_STRIP_BELOW: Pixels = px(540.);
const ITEM_SIDE: f32 = 12.;
const SQUARE: Pixels = px(10.);

pub(crate) fn home(model: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let (side, page_max_w, text_two) = {
		let tokens = &cx.look().tokens;
		(tokens.space.page_side.at(room.width), tokens.size.page_max_w, tokens.text.two)
	};
	let narrow = room.width == Width::Narrow;
	let page_w = (room.size.width - side * 2.).min(page_max_w);

	let studied = model.studied.as_ref().map(|line| {
		div()
			.min_w_0()
			.flex_1()
			.child(Words::new(line.clone(), Role::Ui, text_two).named("home", "studied").wraps())
	});
	let inline_study = room.size.width >= px(1300.);
	let study_w = if inline_study { px(STUDY_LINE_W) } else { page_w };
	let study = study_box(model, study_w, narrow, window, cx);
	let header: AnyElement = if inline_study {
		h_flex()
			.w_full()
			.items_center()
			.gap(px(24.))
			.child(wordmark(narrow, cx))
			.children(studied)
			.child(study)
			.into_any_element()
	} else {
		let top = h_flex().w_full().flex_wrap().items_baseline().gap(px(20.)).child(wordmark(narrow, cx)).children(studied);
		v_flex().w_full().gap(px(16.)).child(top).child(study).into_any_element()
	};

	let body: AnyElement = match model.form {
		HomeForm::NewLearner => {
			let cont = continue_card(&model.continue_lessons, &model.frame, false, window, cx);
			v_flex().w_full().gap(px(24.)).child(new_learner_row(page_w, cx)).children(cont).into_any_element()
		}
		HomeForm::NoDeadlines => {
			let deadlines_card = sheet(None, cx)
				.w_full()
				.flex()
				.flex_col()
				.pt(px(20.))
				.px(px(24.))
				.pb(px(24.))
				.gap(px(12.))
				.child(card_head("Deadlines", "this-week", Some(add_deadline(model, window, cx)), cx))
				.child(no_deadlines(model, cx));
			let spaces_el = spaces_card(model, page_w, if narrow { 1 } else { 2 }, false, window, cx);
			let lower = lower_cards(model, room.width, true, window, cx);
			v_flex()
				.id(reg("home:band"))
				.w_full()
				.gap(px(24.))
				.child(deadlines_card)
				.children(spaces_el)
				.children(lower)
				.test_support()
				.into_any_element()
		}
		HomeForm::WithData => with_data_body(model, room.width, page_w, window, cx),
	};

	let page = v_flex()
		.w_full()
		.max_w(page_max_w + side * 2.)
		.mx_auto()
		.px(side)
		.pt(px(40.))
		.pb(px(64.))
		.gap(px(32.))
		.child(header)
		.child(body);

	let id = ElementId::Name(format!("reg:scroll:home:{}", room.width.name()).into());
	div().id(id).size_full().overflow_y_scroll().child(page).test_support().into_any_element()
}

fn with_data_body(model: &HomeModel, width: Width, page_w: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let beside = matches!(width, Width::Wide | Width::VeryWide);
	let spaces_w = if !beside {
		page_w
	} else if width == Width::VeryWide {
		px(SPACES_VERY_WIDE)
	} else {
		px(SPACES_BESIDE)
	};
	let left_w = if beside { (page_w - spaces_w - px(24.)).max(px(360.)) } else { page_w };

	let featured = featured_deadline(model, left_w, window, cx);
	let has_main_above = featured.is_some();
	let deadlines_el = deadlines_sheet(model, width, left_w, window, cx);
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
	let left = v_flex().flex_1().min_w_0().gap(px(24.)).children(featured).child(deadlines_el).children(overdue);
	let per_row = match (beside, width) {
		(true, _) | (_, Width::Narrow) => 1,
		(false, Width::Medium) => 2,
		(false, _) => 3,
	};
	let spaces_el = spaces_card(model, spaces_w, per_row, beside, window, cx);
	let top_band: AnyElement = if beside {
		h_flex().w_full().items_stretch().gap(px(24.)).child(left).children(spaces_el).into_any_element()
	} else {
		v_flex().w_full().gap(px(24.)).child(left).children(spaces_el).into_any_element()
	};
	let lower = lower_cards(model, width, !has_main_above, window, cx);
	v_flex().id(reg("home:band")).w_full().gap(px(24.)).child(top_band).children(lower).test_support().into_any_element()
}

/// Featured next-deadline `.lh-sheet` card with solid space-color DotGothic16 count block flush on
/// its left edge, title, supporting line + ready chip, and Home's one bright main key.
fn featured_deadline(model: &HomeModel, column: Pixels, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let content = |rows: &Vec<Starter>, window: &mut Window, cx: &mut App| {
		let swap = window.use_keyed_state("home:starters-swap", cx, |_, _| Swap::new(rows.clone()));
		let moves = cx.look().moves.next;
		let drawn = swap.update(cx, |swap, cx| {
			let same = swap.shown().iter().map(|row| &row.label).eq(rows.iter().map(|row| &row.label));
			if same { swap.renew(rows.clone()) } else { swap.swap_to(rows.clone(), cx) }
			swap.drawn(moves, window, cx)
		});
		let deadline = drawn.content.iter().find(|s| s.kind == StarterKind::Deadline)?;
		let card = next_deadline_sheet(model, deadline, column, window, cx);
		Some(div().w_full().relative().left(drawn.off.0).top(drawn.off.1).opacity(drawn.opacity).child(card).into_any_element())
	};
	let part = part(("home", "starters"), &model.starters, |cx| block(column, px(104.), cx), content, ("Couldn't load your deadlines.", &model.frame), window, cx)?;
	Some(div().id(reg("home:starters")).w_full().child(part).test_support().into_any_element())
}

fn count_parts(detail: &str) -> (&str, &str) {
	let trimmed = detail.strip_prefix("in ").unwrap_or(detail);
	trimmed.split_once(' ').unwrap_or((trimmed, ""))
}

fn next_deadline_sheet(model: &HomeModel, starter: &Starter, column: Pixels, window: &Window, cx: &App) -> AnyElement {
	let narrow = column < CARD_STRIP_BELOW;
	let tokens = &cx.look().tokens;
	let color_index = starter.color_index;
	let block_bg = color_index.map_or(tokens.surface.track, |idx| tokens.spaces[idx].fill);
	let block_ink = if color_index.is_some() { tokens.text.on_space } else { tokens.text.one };
	let (num, unit) = count_parts(&starter.detail);
	let num_el = div()
		.id(ElementId::Name("txt:home:starter-deadline-when".into()))
		.font_family(tokens.fonts.pixel)
		.text_size(px(48.))
		.line_height(px(52.))
		.text_color(block_ink)
		.whitespace_nowrap()
		.flex_none()
		.child(num.to_owned())
		.test_support();
	let unit_el = (!unit.is_empty()).then(|| Words::new(unit.to_owned(), Role::Count, block_ink).named("home", "starter-deadline-unit"));
	let count_block = if narrow {
		let fill = pixel::sheet_edge_fill(block_bg, SheetEdge::Top);
		h_flex().relative().w_full().items_baseline().justify_center().gap(px(12.)).py(px(8.)).px(px(16.)).child(fill).child(num_el).children(unit_el).into_any_element()
	} else {
		let fill = pixel::sheet_edge_fill(block_bg, SheetEdge::Left);
		v_flex().relative().w(px(COUNT_BLOCK_W)).flex_none().items_center().justify_center().px(px(12.)).py(px(14.)).child(fill).child(num_el).children(unit_el).into_any_element()
	};

	let card_words = match &starter.action {
		StarterAction::Deadline { deadline_id, .. } => model.week.ready().and_then(|w| match w.cards.get(deadline_id) {
			Some(Card::Deadline { words, .. }) => Some((deadline_id.clone(), words.clone())),
			_ => None,
		}),
		_ => None,
	};
	let title_text = card_words.as_ref().map_or_else(|| starter.label.clone(), |(_, w)| w.title.to_string());
	let line_text = card_words.as_ref().map(|(_, w)| w.line.clone());
	let ready_chip = card_words.as_ref().and_then(|(_, w)| w.ready.clone()).map(|ready| {
		h_flex()
			.relative()
			.h(px(24.))
			.px(px(8.))
			.items_center()
			.flex_none()
			.child(pixel::notched_backdrop(tokens.surface.highlight, None))
			.child(Words::new(ready, Role::Small, tokens.text.one).named("home", "starter-deadline-ready").medium())
	});
	let key_words = card_words.as_ref().and_then(|(_, w)| w.key.map(|k| k.words())).unwrap_or("Study");

	let title_el: AnyElement = match &card_words {
		Some((deadline_id, _)) => Key::new(ctl("home", "starter-deadline-open"), KeyKind::Flat)
			.px(px(2.))
			.child(Words::new(title_text, Role::Ask, tokens.text.one).named("home", "starter-deadline-title").wraps())
			.on_click(go_to(&model.frame, Place::Deadline(deadline_id.clone()), window))
			.into_any_element(),
		None => Words::new(title_text, Role::Ask, tokens.text.one).named("home", "starter-deadline-title").wraps().into_any_element(),
	};
	// The line runs on with its chip beside it, as words in a paragraph do; where the two would not
	// fit beside the key, the line wraps and the chip drops under it.
	let line_room = column - px(COUNT_BLOCK_W + 48. + 24. + 56.) - width_of(key_words, Role::Section, window, cx);
	let chip_w = card_words.as_ref().and_then(|(_, w)| w.ready.as_ref()).map_or(px(0.), |ready| width_of(ready, Role::Small, window, cx) + px(28.));
	let line_fits = line_text.as_ref().is_none_or(|line| narrow || width_of(line, Role::Section, window, cx) + chip_w <= line_room);
	let sub_el = (line_text.is_some() || ready_chip.is_some()).then(|| {
		h_flex()
			.w_full()
			.flex_wrap()
			.items_center()
			.gap(px(12.))
			.children(line_text.map(|l| {
				let line = Words::new(l, Role::Section, tokens.text.two).named("home", "starter-deadline-line");
				if line_fits { line } else { line.wraps() }
			}))
			.children(ready_chip)
	});

	let main_btn = keys::big(KeyKind::Main, "home", "starter-deadline", key_words, cx)
		.on_click(run_starter(starter.action.clone(), model.frame.clone()));

	let body = if narrow {
		v_flex().w_full().px(px(20.)).py(px(16.)).gap(px(12.)).child(title_el).children(sub_el).child(h_flex().w_full().justify_end().child(main_btn)).into_any_element()
	} else {
		h_flex()
			.flex_1()
			.min_w_0()
			.items_center()
			.gap(px(24.))
			.px(px(24.))
			.py(px(12.))
			.child(v_flex().flex_1().min_w_0().gap(px(4.)).pb(px(8.)).child(title_el).children(sub_el))
			.child(div().flex_none().child(main_btn))
			.into_any_element()
	};

	let base = sheet(color_index, cx).w_full().min_h(px(104.)).overflow_hidden();
	if narrow {
		base.flex().flex_col().child(count_block).child(body).into_any_element()
	} else {
		base.flex().flex_row().items_stretch().child(count_block).child(body).into_any_element()
	}
}

fn deadlines_sheet(model: &HomeModel, width: Width, card_w: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	// The week fills the card less its 24 px sides; from 1000 px it sets names larger (`@min-[1000px]`).
	let form = if width == Width::Narrow { WeekForm::Agenda } else { WeekForm::Band { wide: card_w - px(48.) >= px(1000.) } };
	let head = card_head("Deadlines", "this-week", Some(add_deadline(model, window, cx)), cx);
	let blocks = |cx: &App| v_flex().w_full().gap(px(8.)).child(block(px(96.), px(20.), cx)).child(block(px(240.), cx.look().tokens.size.block, cx));
	let shown = part(("home", "week"), &model.week, blocks, |shown, window, cx| Some(week(model, shown, form, window, cx)), ("Couldn't load your deadlines.", &model.frame), window, cx);
	sheet(None, cx)
		.w_full()
		.flex()
		.flex_col()
		.pt(px(20.))
		.px(px(24.))
		.pb(px(24.))
		.gap(px(12.))
		.child(head)
		.children(shown)
		.into_any_element()
}

/// Bottom row under deadlines: Continue and Work on next `.lh-sheet` cards side-by-side at equal
/// height on medium/wide pages, or full-width when only one is present.
fn lower_cards(model: &HomeModel, width: Width, continue_main: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let cont = continue_card(&model.continue_lessons, &model.frame, continue_main, window, cx);
	let work = work_on_next_card(model, window, cx);
	match (cont, work) {
		(None, None) => None,
		(Some(only), None) | (None, Some(only)) => Some(only),
		(Some(c), Some(w)) if width != Width::Narrow => Some(
			h_flex()
				.w_full()
				.items_stretch()
				.gap(px(24.))
				.child(div().flex_1().min_w_0().child(c))
				.child(div().flex_1().min_w_0().child(w))
				.into_any_element(),
		),
		(Some(c), Some(w)) => Some(v_flex().w_full().gap(px(24.)).child(c).child(w).into_any_element()),
	}
}

fn work_on_next_card(model: &HomeModel, _window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let rows = model.starters.ready()?;
	let items: Vec<&Starter> = rows.iter().filter(|s| s.kind != StarterKind::Deadline).collect();
	let first = *items.first()?;
	let tokens = &cx.look().tokens;
	let study_btn = keys::plain("home", "work-study", "Study", cx).on_click(run_starter(first.action.clone(), model.frame.clone()));
	let head = card_head("Work on next", "work-on-next", Some(study_btn.into_any_element()), cx);
	let list: Vec<AnyElement> = items
		.iter()
		.map(|starter| {
			let thing = match starter.kind {
				StarterKind::Lesson => "starter-lesson",
				StarterKind::Topic => "starter-topic",
				StarterKind::Deadline => "starter-deadline",
			};
			let detail_role = if starter.kind == StarterKind::Lesson { Role::Count } else { Role::Ui };
			let detail_color = if starter.late { tokens.status.wrong } else { tokens.text.two };
			let accent = starter.color_index.map_or(tokens.active_spot, |idx| tokens.spaces[idx % tokens.spaces.len()].spot);
			Key::new(ctl("home", thing), KeyKind::Flat)
				.fill(tokens.surface.hover)
				.row_accent(accent)
				.w_full()
				.min_w_0()
				.min_h(px(44.))
				.px(px(12.))
				.py(px(8.))
				.gap(px(10.))
				.children(starter.color_index.map(|idx| square(idx, cx).size(SQUARE)))
				.child(div().flex_1().min_w_0().flex().child(Words::new(starter.label.clone(), Role::Section, tokens.text.one).named("home", thing).cut()))
				.child(Words::new(starter.detail.clone(), detail_role, detail_color).named("home", &format!("{thing}-when")))
				.on_click(run_starter(starter.action.clone(), model.frame.clone()))
				.into_any_element()
		})
		.collect();
	Some(
		sheet(None, cx)
			.id(reg("home:work-on-next"))
			.w_full()
			.h_full()
			.flex()
			.flex_col()
			.pt(px(20.))
			.px(px(24.))
			.pb(px(24.))
			.gap(px(12.))
			.child(head)
			.child(v_flex().w_full().gap(px(6.)).children(list))
			.test_support()
			.into_any_element(),
	)
}

fn run_starter(action: StarterAction, frame: Entity<Frame>) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
	move |_, _, cx| match &action {
		StarterAction::Deadline { space_id, deadline_id, homework } => {
			frame.update(cx, |frame, cx| frame.start_deadline_lesson(space_id.clone(), deadline_id.clone(), *homework, cx));
		}
		StarterAction::Lesson { chat_id } => {
			frame.update(cx, |frame, cx| frame.go(Place::SavedLesson(chat_id.clone()), cx));
		}
		StarterAction::Topic { space_id, topic_id } => {
			frame.update(cx, |frame, cx| frame.start_topics_lesson(space_id.clone(), vec![topic_id.clone()], cx));
		}
	}
}

fn card_head(title: &'static str, thing: &'static str, action: Option<AnyElement>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	h_flex()
		.w_full()
		.min_h(tokens.size.head.max(px(48.)))
		.items_center()
		.justify_between()
		.gap(tokens.space.inside)
		.child(Words::new(title, Role::Display, tokens.text.one).named("home", thing))
		.children(action)
		.into_any_element()
}

fn spaces_card(model: &HomeModel, width: Pixels, per_row: usize, fill_height: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let inner_w = (width - px(48.)).max(px(180.));
	let item_w = (inner_w - px(6.) * (per_row - 1) as f32) / per_row as f32;
	let blocks = |cx: &App| {
		v_flex()
			.gap(px(12.))
			.w_full()
			.child(block(px(120.), px(34.), cx))
			.child(h_flex().gap(px(6.)).children((0..per_row).map(|_| block(item_w, px(72.), cx))))
	};
	let content = |rows: &Vec<SpaceRow>, window: &mut Window, cx: &mut App| {
		let lines: Vec<AnyElement> = rows
			.chunks(per_row)
			.map(|chunk| h_flex().gap(px(6.)).w_full().children(chunk.iter().map(|space| space_item(space, item_w, &model.frame, window, cx))).into_any_element())
			.collect();
		Some(v_flex().gap(px(12.)).w_full().child(card_head("Your spaces", "spaces", None, cx)).child(v_flex().w_full().gap(px(6.)).children(lines)).into_any_element())
	};
	let part = part(("home", "spaces"), &model.spaces, blocks, content, ("Couldn't load your spaces.", &model.frame), window, cx)?;
	let mut card = sheet(None, cx)
		.id(reg("home:spaces"))
		.w(width)
		.flex_none()
		.flex()
		.flex_col()
		.pt(px(20.))
		.px(px(24.))
		.pb(px(24.))
		.child(part);
	if fill_height {
		card = card.h_full();
	}
	Some(card.test_support().into_any_element())
}

fn space_line(space: &SpaceRow, thing: &str, chip: Option<AnyElement>, window: &mut Window, cx: &mut App) -> AnyElement {
	let two = cx.look().tokens.text.two;
	let drawn = space_meter(space, thing, two, window, cx);
	let next = space.next_up.as_ref().filter(|_| !space.segments.is_empty()).map(|next| Words::new(format!("Next up: {next}"), Role::Ui, two).named("home", &format!("{thing}-next")).wraps());
	let summary = (!space.segments.is_empty()).then(|| Words::new(space.line.clone(), Role::Ui, two).named("home", &format!("{thing}-summary")).wraps());
	v_flex()
		.w_full()
		.min_w_0()
		.gap(px(8.))
		.child(h_flex().w_full().min_w_0().items_center().gap(px(8.)).child(drawn).children(chip))
		.children(next.or(summary))
		.into_any_element()
}

fn space_item(space: &SpaceRow, width: Pixels, frame: &Entity<Frame>, window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = format!("space-{}", space.id);
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	let words = chip_words(space);
	let beside = words.as_ref().is_some_and(|words| {
		let chip = width_of(words, Role::Small, window, cx) + px(2. * CHIP_SIDE + 20.);
		SQUARE + px(8.) + width_of(&space.name, Role::Section, window, cx) + px(8.) + chip <= width - px(2. * ITEM_SIDE)
	});
	let chip = words.map(|words| files_chip(space, words, &thing, frame, window, cx));
	let (first, under) = if beside { (chip, None) } else { (None, chip) };
	let line = space_line(space, &thing, under, window, cx);
	let tokens = &cx.look().tokens;
	let name = h_flex()
		.w_full()
		.min_w_0()
		.items_center()
		.gap(px(8.))
		.child(square(space.color_index, cx).size(SQUARE))
		.child(div().flex_1().min_w_0().flex().child(Words::new(space.name.clone(), Role::Section, tokens.text.one).named("home", &thing).cut()))
		.children(first);
	Key::new(ctl("home", &thing), KeyKind::Flat)
		.fill(tokens.surface.hover)
		.row_accent(tokens.spaces[space.color_index % tokens.spaces.len()].spot)
		.flex_col()
		.items_stretch()
		.justify_center()
		.gap(px(8.))
		.w(width)
		.min_w_0()
		.min_h(tokens.size.spaces_row)
		.px(px(ITEM_SIDE))
		.py(px(10.))
		.child(name)
		.child(line)
		.on_click(go_to(frame, progress, window))
		.into_any_element()
}
