//! Home's next card: the deadline Home picks, its time left in a block of its space's color flush
//! with the card's left edge (a strip over it when narrow), a check box to mark it done beside its
//! name, one line, and the page's one main key (across the foot when narrow). One ticked done shows
//! the Done stamp, its name struck through, and its box checked; clicking the box again undoes it.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::home_change_date::change_date_key;
use super::home::run_starter;
use crate::frame::{go_to, mark_done};
use crate::kit::ctl;
use crate::kit::deadlines::cards::{BlockSize, done_block};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::check_box;
use crate::kit::pixel::{self, SheetEdge};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, width_of};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::home::{Card, HomeModel};
use crate::pages::home_next::{Starter, StarterAction};

/// The count block's width beside the words; a card narrower than `CARD_STRIP_BELOW` puts it above them as a strip.
pub(super) const COUNT_BLOCK_W: f32 = 208.;
pub(super) const CARD_STRIP_BELOW: Pixels = px(720.);

fn count_parts(detail: &str) -> (&str, &str) {
	let trimmed = detail.strip_prefix("in ").unwrap_or(detail);
	trimmed.split_once(' ').unwrap_or((trimmed, ""))
}

/// The time left in a block of the space's color (`color_index`; the track's grey with none), flush
/// with the card's left edge, or a strip over the card when `narrow`. `thing` names its words.
pub(super) fn count_block(detail: &str, color_index: Option<usize>, narrow: bool, thing: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let block_bg = color_index.map_or(tokens.surface.track, |idx| tokens.spaces[idx].fill);
	let block_ink = if color_index.is_some() { tokens.text.on_space } else { tokens.text.one };
	let (num, unit) = count_parts(detail);
	let num_el = div()
		.id(ElementId::Name(format!("txt:home:{thing}-when").into()))
		.font_family(tokens.fonts.pixel)
		.text_size(px(48.))
		.line_height(px(52.))
		.text_color(block_ink)
		.whitespace_nowrap()
		.flex_none()
		.child(num.to_owned())
		.test_support();
	let unit_el = (!unit.is_empty()).then(|| Words::new(unit.to_owned(), Role::Count, block_ink).named("home", &format!("{thing}-unit")));
	if narrow {
		let fill = pixel::sheet_edge_fill(block_bg, SheetEdge::Top);
		h_flex().relative().w_full().items_baseline().justify_center().gap(px(12.)).py(px(8.)).px(px(16.)).child(fill).child(num_el).children(unit_el).into_any_element()
	} else {
		let fill = pixel::sheet_edge_fill(block_bg, SheetEdge::Left);
		v_flex().relative().w(px(COUNT_BLOCK_W)).flex_none().items_center().justify_center().px(px(12.)).py(px(14.)).child(fill).child(num_el).children(unit_el).into_any_element()
	}
}

pub(super) fn next_deadline_sheet(model: &HomeModel, starter: &Starter, column: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let narrow = column < CARD_STRIP_BELOW;
	let deadline_id = match &starter.action {
		StarterAction::Deadline { deadline_id, .. } => Some(deadline_id.clone()),
		_ => None,
	};
	// Ticked done on the card: the stamp where the time left was, as on a space's Deadlines list.
	let stamp = deadline_id.as_ref().filter(|_| starter.done).map(|id| done_block("home", "starter-deadline-done", BlockSize::Card, (&format!("home:{id}"), None), window, cx).into_any_element());
	let tokens = &cx.look().tokens;
	let color_index = starter.color_index;
	let count_block = stamp.unwrap_or_else(|| count_block(&starter.detail, color_index, narrow, "starter-deadline", cx));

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

	let title_words = Words::new(title_text, Role::Ask, tokens.text.one).named("home", "starter-deadline-title").wraps();
	let title_words = if starter.done { title_words.struck() } else { title_words };
	let title_el: AnyElement = match &card_words {
		Some((deadline_id, _)) => Key::new(ctl("home", "starter-deadline-open"), KeyKind::Flat)
			.px(px(2.))
			.child(title_words)
			.on_click(go_to(&model.frame, Place::Deadline(deadline_id.clone()), window))
			.into_any_element(),
		None => title_words.into_any_element(),
	};
	// The box sits on the name's first line, however many lines the name wraps to.
	let title_el = h_flex().w_full().min_w_0().items_start().gap(px(8.)).children(done_check(model, starter, deadline_id.clone(), cx).map(|check| div().pt(px(7.)).child(check))).child(div().flex_1().min_w_0().child(title_el));
	// The line runs on with its chip beside it, as words in a paragraph do; where the two would not
	// fit beside the keys, the line wraps and the chip drops under it.
	let text_two = tokens.text.two;
	let date_key = card_words.as_ref().filter(|_| !starter.done).and_then(|(id, _)| change_date_key(model, id, color_index, narrow, window, cx));
	let date_w = if date_key.is_some() { width_of("Change date", Role::Key, window, cx) + px(44.) } else { px(0.) };
	let line_room = column - px(COUNT_BLOCK_W + 48. + 24. + 56.) - width_of(key_words, Role::Section, window, cx) - date_w;
	let chip_w = card_words.as_ref().and_then(|(_, w)| w.ready.as_ref()).map_or(px(0.), |ready| width_of(ready, Role::Small, window, cx) + px(28.));
	let line_fits = line_text.as_ref().is_none_or(|line| narrow || width_of(line, Role::Section, window, cx) + chip_w <= line_room);
	let sub_el = (line_text.is_some() || ready_chip.is_some()).then(|| {
		h_flex()
			.w_full()
			.flex_wrap()
			.items_center()
			.gap(px(12.))
			.children(line_text.map(|l| {
				let line = Words::new(l, Role::Section, text_two).named("home", "starter-deadline-line");
				if line_fits { line } else { line.wraps() }
			}))
			.children(ready_chip)
	});

	let main_key = (!starter.done).then(|| keys::big(KeyKind::Main, "home", "starter-deadline", key_words, cx).on_click(run_starter(starter.action.clone(), model.frame.clone())));

	let body = if narrow {
		v_flex().w_full().px(px(20.)).py(px(16.)).gap(px(12.)).child(title_el).children(sub_el).children(date_key).children(main_key.map(|key| key.w_full().justify_center())).into_any_element()
	} else {
		h_flex()
			.flex_1()
			.min_w_0()
			.items_center()
			.gap(px(24.))
			.px(px(24.))
			.py(px(12.))
			.child(v_flex().flex_1().min_w_0().gap(px(4.)).pb(px(8.)).child(title_el).children(sub_el))
			.child(h_flex().flex_none().items_center().gap(px(8.)).children(date_key).children(main_key))
			.into_any_element()
	};

	let card_color = (!starter.done).then_some(color_index).flatten();
	let base = sheet(card_color, cx).w_full().min_h(px(104.)).overflow_hidden();
	if narrow {
		base.flex().flex_col().child(count_block).child(body).into_any_element()
	} else {
		base.flex().flex_row().items_stretch().child(count_block).child(body).into_any_element()
	}
}

/// The box that marks the deadline done, checked in its space's color once ticked; a click on a
/// checked box undoes it.
fn done_check(model: &HomeModel, starter: &Starter, deadline_id: Option<SharedString>, cx: &App) -> Option<AnyElement> {
	let id = deadline_id?;
	let tokens = &cx.look().tokens;
	let on = starter.color_index.map_or(tokens.text.one, |at| tokens.spaces[at].fill);
	let mark = if starter.color_index.is_some() { tokens.text.on_space } else { tokens.surface.sheet };
	let (frame, page, done) = (model.frame.clone(), model.page.clone(), !starter.done);
	let (thing, tip) = if done { ("starter-deadline-done", "Mark done") } else { ("starter-deadline-undo", "Undo") };
	let key = Key::new(ctl("home", thing), KeyKind::Flat)
		.size(px(28.))
		.flex_none()
		.justify_center()
		.tip(tip)
		.child(check_box(starter.done, (on, tokens.surface.border, mark), cx))
		.on_click(move |_, _, cx| {
			mark_done(&frame, &id, done, cx);
			page.update(cx, |page, cx| {
				page.ticked = Some(id.clone());
				cx.notify();
			});
		});
	Some(key.into_any_element())
}
