//! Answer controls in Your turn: glass choice plates (`56px` min height) with staggered
//! `110ms + 45ms * i` rise-in, lit glass when picked, deep emerald/crimson glass plates with
//! check/cross badges and crisp verdict words once judged, "How sure?" 1-5 picker, plus dispatch
//! to `code_question` and `review`.

use std::time::Duration;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, KeyDownEvent, Pixels, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::session::question_core::choice_letter;

pub(crate) use super::choice_keys::{ChoiceKeyEffect, ChoiceKeyInput, ChoiceKeyState, parse_choice_key, step_choice_keys};
use super::choice_keys::how_sure;
use super::verdict::verdict_ink;
use super::{code_question, review};
use crate::derive::lesson::{Verdict, answer_was};
use crate::kit::focus;
use crate::kit::glass::{self, pushed};
use crate::kit::rise_in::rise_since;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::press::{self, Hold};
use crate::kit::tool_words::tool_words;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::glass::{Glass, Rim};
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};
use crate::pages::lesson::{Answer, Asking, LessonPage};

/// The least width a choice takes beside the others at the usual text size; narrower, the four make
/// a two by two grid.
const SIDE_BY_SIDE: f32 = 150.;
const APART: f32 = 8.;
/// The least width of a row that holds the verdict's word at its end at the usual text size;
/// narrower, the word sits under the choice's words.
const WORD_BESIDE: f32 = 210.;
/// Base delay (`110ms`) + per-row stagger (`45ms`) for choices rising into view (`globals.css:2154`).
pub(crate) const CHOICE_BASE_DELAY_MS: u64 = 110;
pub(crate) const CHOICE_STAGGER_MS: u64 = 45;

/// How a choice row is drawn once the answer is sent.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
	None,
	Right,
	Wrong,
}

/// Computes the stagger delay in ms for choice row `index` (`110ms + 45ms * index`).
pub(crate) fn choice_rise_delay_ms(index: usize) -> u64 {
	CHOICE_BASE_DELAY_MS + CHOICE_STAGGER_MS * (index as u64)
}

/// Draws the answer control above the writing box for `asking`: code editor, settled From earlier
/// card, or single/multi-select choice plates with optional "How sure?" and verdict lines.
pub(crate) fn choices(page: &Entity<LessonPage>, asking: &Asking, busy: bool, width: Pixels, _space_color: Option<usize>, window: &mut Window, cx: &mut App) -> AnyElement {
	if asking.question.is_code() {
		return code_question::draw(page, asking, busy, window, cx);
	}
	if let Some(row) = asking.review_row.as_deref() {
		return review::answered_card(page, row, asking.why_open, window, cx);
	}

	let judged = asking.sent.as_ref().zip(asking.judged);
	let options = asking.question.choices();
	let right = asking.question.right_indices();
	let multi = asking.question.is_multi();
	let has_descriptions = (0..options.len()).any(|at| asking.question.option_description(at).is_some());
	let short_only = !multi && !has_descriptions && options.len() <= 4 && options.iter().all(|o| o.label.len() <= 12);
	let max_per_row = if short_only { options.len().clamp(1, 4) } else { 1 };
	// Both widths hold words, so a larger text size widens them as much as it grows its words.
	let tokens = &cx.look().tokens;
	let per_row = if max_per_row <= 2 || (width - px(APART) * (max_per_row - 1) as f32) / max_per_row as f32 >= px(tokens.widen(SIDE_BY_SIDE)) { max_per_row } else { 2 };
	let beside = (width - px(APART) * (per_row - 1) as f32) / per_row as f32 >= px(tokens.widen(WORD_BESIDE));
	let open = asking.sent.is_none() && (!busy || asking.question.is_review());
	let moves = cx.look().moves.lesson;
	let opened = asking.opened;

	let rows: Vec<AnyElement> = options
		.iter()
		.enumerate()
		.map(|(at, option)| {
			let picked = match &asking.sent {
				Some((Answer::Picked(p), _)) => *p == at,
				Some((Answer::PickedMany(ps), _)) => ps.contains(&at),
				Some(_) => false,
				None => asking.is_picked(at),
			};
			let mark = match judged {
				Some(((Answer::Picked(p), Verdict::Right), _)) if *p == at => Mark::Right,
				Some(((Answer::Picked(p), _), _)) if *p == at => Mark::Wrong,
				Some(((Answer::PickedMany(ps), Verdict::Right), _)) if ps.contains(&at) => Mark::Right,
				Some(((Answer::PickedMany(ps), _), _)) if ps.contains(&at) => {
					if right.contains(&at) { Mark::Right } else { Mark::Wrong }
				}
				Some(_) if right.contains(&at) => Mark::Right,
				_ => Mark::None,
			};
			let delay = Duration::from_millis(choice_rise_delay_ms(at));
			let (rise_alpha, rise_place) = opened.map_or((1., 1.), |m| (m.at(moves.turn, delay, Travel::Tone, window, cx), m.at(moves.turn, delay, Travel::Place, window, cx)));
			let desc = asking.question.option_description(at).map(AsRef::as_ref);
			let walked = open && asking.walked == Some(at);
			let inner = row(page, at, option.label.as_ref(), desc, (picked, multi, open, walked), (mark, judged.map(|(_, moment)| moment), beside), window, cx);
			div().w_full().flex_1().flex().flex_col().pt(px(6. * (1. - rise_place))).opacity(rise_alpha).child(inner).into_any_element()
		})
		.collect();

	let mut rows = rows.into_iter();
	let lines = (0..options.len().div_ceil(per_row))
		.map(|_| h_flex().w_full().items_stretch().gap(px(APART)).children(rows.by_ref().take(per_row).map(|r| div().flex_1().min_w_0().flex().flex_col().child(r))));

	let review_head = asking.question.review_topic().map(|topic| review::banner(page, topic, busy, cx));
	let quiet = cx.look().tokens.text.two;
	let details = asking.question.details().map(|details| tool_words("lesson", "question-details", details, (Role::Body, quiet), window, cx));
	let tokens = &cx.look().tokens;
	let multi_hint = (multi && asking.sent.is_none()).then(|| Words::new("Select all that apply", Role::Ui, tokens.text.three).named("lesson", "multi-hint"));
	// While open, `How sure?` takes `Stuck?`'s left slot inside `check_card`'s footer; keep the
	// settled confidence blocks visible here only after submission.
	let sure = (asking.sent.is_some() && asking.question.show_confidence() && asking.sure.is_some()).then(|| how_sure(page, asking, width, window, cx));
	let after = judged.and_then(|((answer, verdict), _)| after_line(asking, answer, *verdict, window, cx));

	let page_keys = page.clone();
	v_flex()
		.id(reg("lesson:choices"))
		.w_full()
		.gap(px(APART))
		.on_key_down(move |event: &KeyDownEvent, window, cx| {
			if let Some(input) = parse_choice_key(event) {
				let handled = page_keys.update(cx, |page, cx| page.handle_choice_key(input, true, window, cx));
				if handled {
					cx.stop_propagation();
				}
			}
		})
		.children(review_head)
		.children(details)
		.children(multi_hint)
		.children(lines)
		.children(sure)
		.children(after)
		.test_support()
		.into_any_element()
}

#[expect(clippy::too_many_arguments, reason = "a row's place, words and state are all it is drawn from")]
fn row(
	page: &Entity<LessonPage>,
	at: usize,
	label: &str,
	description: Option<&str>,
	(picked, multi, open, walked): (bool, bool, bool, bool),
	(mark, judged, beside): (Mark, Option<Moment>, bool),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let thing = format!("choice-{at}");
	let moves = cx.look().moves.lesson;
	let tokens = &cx.look().tokens;
	let shown = judged.map_or(1., |j| j.at(moves.verdict, Duration::ZERO, Travel::Tone, window, cx));
	let to_glass = judged_plate_glass(mark, picked, tokens);
	let mark_ink = if open && picked { tokens.text.one } else { tokens.text.two };
	let text_ink = if !open && !picked && mark == Mark::None {
		tokens.text.two
	} else {
		tokens.text.one
	};
	let desc_ink = tokens.text.two;
	let lead_mark: AnyElement = match mark {
		Mark::None if multi && picked && open => PixelIcon::new(PixelGlyph::Check).color(mark_ink).into_any_element(),
		Mark::None => Words::new(choice_letter(at).to_string(), Role::Count, mark_ink).named("lesson", &format!("{thing}-letter")).into_any_element(),
		Mark::Right => div()
			.size(px(20.))
			.rounded_full()
			.bg(tokens.status.right)
			.opacity(shown)
			.flex()
			.items_center()
			.justify_center()
			.child(PixelIcon::new(PixelGlyph::Check).size(px(12.)).color(tokens.text.on_space))
			.into_any_element(),
		Mark::Wrong => div()
			.size(px(20.))
			.rounded_full()
			.bg(tokens.status.wrong)
			.opacity(shown)
			.flex()
			.items_center()
			.justify_center()
			.child(PixelIcon::new(PixelGlyph::Close).size(px(11.)).color(tokens.text.on_space))
			.into_any_element(),
	};
	let lead = div().w(px(20.)).flex_none().flex().items_center().justify_center().child(lead_mark);
	let label_el = tool_words("lesson", &thing, &SharedString::from(label.to_owned()), (Role::Talk, text_ink), window, cx);
	let desc_el = description.map(|d| tool_words("lesson", &format!("{thing}-desc"), &SharedString::from(d.to_owned()), (Role::Body, desc_ink), window, cx));
	let word = (picked && mark != Mark::None).then(|| choice_verdict(&thing, mark, to_glass, judged, window, cx));
	let (words, word) = if beside {
		(v_flex().flex_1().min_w_0().gap(px(2.)).child(label_el).children(desc_el), word)
	} else {
		(v_flex().flex_1().min_w_0().gap(px(2.)).child(label_el).children(desc_el).children(word), None)
	};
	let parts: Vec<AnyElement> = [lead.into_any_element(), words.into_any_element()].into_iter().chain(word).collect();

	if open {
		let a11y_label = format!("{}, {label}", choice_letter(at));
		return open_choice_plate(page, at, (&thing, &a11y_label), (picked, multi, walked), parts, window, cx);
	}

	let tokens = &cx.look().tokens;
	let from_glass = if picked {
		Glass { radius: tokens.radius.block, ..tokens.glass.lit }
	} else {
		Glass { radius: tokens.radius.block, ..tokens.glass.tile }
	};
	let plate_glass = glass::between(from_glass, to_glass, shown);
	h_flex()
		.id(reg(&format!("lesson:{thing}")))
		.relative()
		.w_full()
		.flex_1()
		.items_center()
		.min_h(px(56.))
		.px(px(16.))
		.py(px(14.))
		.gap(px(12.))
		.child(glass::backdrop(plate_glass))
		.children(parts)
		.test_support()
		.into_any_element()
}

/// The target glass of a closed choice plate: rich emerald glass for a right choice (softer when
/// revealed unpicked), deep crimson glass for a wrong pick, lit glass for an ungraded pick, and
/// quiet rimless recessed glass for unpicked rows so the verdict stands out cleanly.
fn judged_plate_glass(mark: Mark, picked: bool, tokens: &crate::look::tokens::Tokens) -> Glass {
	match mark {
		Mark::Right if picked => Glass { radius: tokens.radius.block, ..tokens.glass.right },
		Mark::Right => Glass {
			fill: tokens.glass.right.fill.opacity(0.28),
			rim: Some(Rim { top: tokens.status.right.opacity(0.46), bottom: tokens.status.right.opacity(0.14) }),
			radius: tokens.radius.block,
			..tokens.glass.right
		},
		Mark::Wrong => Glass { radius: tokens.radius.block, ..tokens.glass.wrong },
		Mark::None if picked => Glass { radius: tokens.radius.block, ..tokens.glass.lit },
		Mark::None => Glass { radius: tokens.radius.block, ..tokens.glass.well },
	}
}

/// The glass of a choice's plate: the tile, gliding to the lit glass as the choice is picked and
/// back as it is let go, on the key's hover move. The check's choices and the problem's share it.
pub(crate) fn blended_glass(id: &ElementId, picked: bool, window: &mut Window, cx: &mut App) -> Glass {
	let (mv, tile, lit) = {
		let look = cx.look();
		let t = &look.tokens;
		(look.moves.hover.enter, Glass { radius: t.radius.block, ..t.glass.tile }, Glass { radius: t.radius.block, ..t.glass.lit })
	};
	window.with_element_namespace(id.clone(), |window| {
		let picked_t = motion::to("choice-picked", if picked { 1. } else { 0. }, mv, Travel::Tone, window, cx).clamp(0., 1.);
		glass::between(tile, lit, picked_t)
	})
}

/// An open choice's plate, pressed as a key is: a key's glass that the pointer whitens and a press
/// squeezes, the lit glass once picked, and a ring while the keys walk on it unpicked.
fn open_choice_plate(
	page: &Entity<LessonPage>,
	at: usize,
	(thing, a11y_label): (&str, &str),
	(picked, multi, walked): (bool, bool, bool),
	parts: Vec<AnyElement>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let id = ctl("lesson", thing);
	let hold = Hold::new(&id, window, cx);
	let over = hold.over(cx);
	let (hover_mv, radius, push, walked_ring) = {
		let look = cx.look();
		let t = &look.tokens;
		(look.moves.hover, t.radius.block, t.glass.push, t.text.three)
	};
	let held = hold.amount(window, cx);
	// A key's glass, lit from above: the tile at rest, the lit glass picked, the pointer's and then
	// the press's white over it, and a squeeze about its center held.
	let blended = blended_glass(&id, picked, window, cx);
	let plate_glass = window.with_element_namespace(id.clone(), |window| {
		let mv = if over { hover_mv.enter } else { hover_mv.leave };
		let hover_t = motion::to("choice-hover", if over { 1. } else { 0. }, mv, Travel::Tone, window, cx).clamp(0., 1.);
		pushed(blended, &push, hover_t + held)
	});
	let ring = (walked && !picked).then(|| div().absolute().inset_0().rounded(radius).border_2().border_color(walked_ring));
	let plate = h_flex()
		.relative()
		.w_full()
		.flex_1()
		.min_h(px(56.))
		.px(px(16.))
		.py(px(14.))
		.gap(px(12.))
		.items_center()
		.child(glass::backdrop(plate_glass))
		.children(ring)
		.children(parts);
	let page = page.clone();
	let role = if multi { gpui_kit::Role::CheckBox } else { gpui_kit::Role::Button };
	let toggled = if picked { gpui_kit::Toggled::True } else { gpui_kit::Toggled::False };
	let outer = div()
		.id(id.clone())
		.role(role)
		.aria_label(a11y_label.to_owned())
		.aria_toggled(toggled)
		.w_full()
		.flex_1()
		.flex()
		.flex_col()
		.cursor_pointer()
		.on_click(move |_, _, cx| page.update(cx, |page, cx| page.pick(at, cx)))
		.child(glass::scaled(plate, press::scale(held, cx)))
		.test_support();
	focus::take(hold.wire(outer), &id, radius, window, cx).into_any_element()
}

/// Verdict label (`Right` / `Wrong`) rendered cleanly inside the judged glass choice plate
/// (no box-in-box), rising in when the answer was just judged.
fn choice_verdict(thing: &str, mark: Mark, plate_glass: Glass, judged: Option<Moment>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (said, base) = if mark == Mark::Right {
		(Verdict::Right.word(), tokens.status.right)
	} else {
		(Verdict::Wrong.word(), tokens.error_ink())
	};
	let fg = verdict_ink(base, glass::as_drawn(plate_glass), tokens);
	let label = div()
		.flex_none()
		.flex()
		.items_center()
		.child(Words::new(said, Role::Key, fg).named("lesson", &format!("{thing}-verdict")).medium());
	rise_since(label, judged, window, cx)
}

fn after_line(asking: &Asking, answer: &Answer, verdict: Verdict, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let line = match (answer, verdict) {
		(Answer::DontKnow, _) => SharedString::from(Verdict::DidntKnow.word()),
		(_, Verdict::Wrong) => {
			let options = asking.question.choices();
			let right: Vec<(usize, &str)> = asking.question.right_indices().iter().filter_map(|at| options.get(*at).map(|opt| (*at, opt.label.as_ref()))).collect();
			answer_was(&right)?.into()
		}
		_ => return None,
	};
	let ink = cx.look().tokens.text.two;
	Some(tool_words("lesson", "answer-was", &line, (Role::Body, ink), window, cx))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn choice_plates_stagger_matches_spec() {
		assert_eq!(choice_rise_delay_ms(0), 110);
		assert_eq!(choice_rise_delay_ms(1), 155);
		assert_eq!(choice_rise_delay_ms(3), 245);
	}
}
