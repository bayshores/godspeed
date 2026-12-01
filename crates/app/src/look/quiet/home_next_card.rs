//! Home's next card, as Tauri's `NextCard`: the deadline Home picks, its time left in a block of
//! its space's color flush with the card's left edge, its name and one line, and at the row's end
//! "Mark done" and the page's one main key. One ticked done shows the Done stamp, its name struck
//! through, and Undo.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::home::run_starter;
use crate::frame::{go_to, mark_done};
use crate::kit::ctl;
use crate::kit::deadlines::cards::{BlockSize, done_block};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel::{self, SheetEdge};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, width_of};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::home::{Card, HomeModel};
use crate::pages::home_next::{Starter, StarterAction};

/// The count block's width beside the words; a card narrower than `CARD_STRIP_BELOW` puts it above them as a strip.
const COUNT_BLOCK_W: f32 = 208.;
const CARD_STRIP_BELOW: Pixels = px(540.);

fn count_parts(detail: &str) -> (&str, &str) {
	let trimmed = detail.strip_prefix("in ").unwrap_or(detail);
	trimmed.split_once(' ').unwrap_or((trimmed, ""))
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
	let count_block = if let Some(stamp) = stamp {
		stamp
	} else if narrow {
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
	// The line runs on with its chip beside it, as words in a paragraph do; where the two would not
	// fit beside the key, the line wraps and the chip drops under it.
	let line_room = column - px(COUNT_BLOCK_W + 48. + 24. + 56. + 28.) - width_of(key_words, Role::Section, window, cx) - width_of("Mark done", Role::Key, window, cx);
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

	let keys_el = next_card_keys(model, starter, deadline_id, key_words, cx);

	let body = if narrow {
		v_flex().w_full().px(px(20.)).py(px(16.)).gap(px(12.)).child(title_el).children(sub_el).child(h_flex().w_full().justify_end().child(keys_el)).into_any_element()
	} else {
		h_flex()
			.flex_1()
			.min_w_0()
			.items_center()
			.gap(px(24.))
			.px(px(24.))
			.py(px(12.))
			.child(v_flex().flex_1().min_w_0().gap(px(4.)).pb(px(8.)).child(title_el).children(sub_el))
			.child(keys_el)
			.into_any_element()
	};

	let base = sheet(color_index, cx).w_full().min_h(px(104.)).overflow_hidden();
	if narrow {
		base.flex().flex_col().child(count_block).child(body).into_any_element()
	} else {
		base.flex().flex_row().items_stretch().child(count_block).child(body).into_any_element()
	}
}

/// "Mark done" and the main key, or once ticked done only Undo, as Tauri's next card has them.
fn next_card_keys(model: &HomeModel, starter: &Starter, deadline_id: Option<SharedString>, key_words: &'static str, cx: &App) -> gpui_kit::Div {
	let done_key = deadline_id.map(|id| {
		let (frame, page, done) = (model.frame.clone(), model.page.clone(), !starter.done);
		let (thing, words) = if done { ("starter-deadline-done", "Mark done") } else { ("starter-deadline-undo", "Undo") };
		keys::quiet("home", thing, words, cx).on_click(move |_, _, cx| {
			mark_done(&frame, &id, done, cx);
			page.update(cx, |page, cx| {
				page.ticked = Some(id.clone());
				cx.notify();
			});
		})
	});
	let main_btn = (!starter.done).then(|| keys::big(KeyKind::Main, "home", "starter-deadline", key_words, cx).on_click(run_starter(starter.action.clone(), model.frame.clone())));
	h_flex().flex_none().items_center().gap(px(8.)).children(done_key).children(main_btn)
}
