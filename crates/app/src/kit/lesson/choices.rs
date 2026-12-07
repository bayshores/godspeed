//! Answer controls in Your turn: borderless `.lh-well` notched choice plates (`56px` min height)
//! rising `-3px` on hover (`110ms`) with a `3px` bottom hover-bridge skirt, staggered
//! `110ms + 45ms * i` rise-in, bright solid ink when picked, "How sure?" 1-5 picker, solid verdict
//! chips with 9-step `print_reveal`, plus dispatch to `code_question` and `review`.

use std::time::Duration;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, KeyDownEvent, MouseButton, Pixels, TestSupportExt as _, Window, div, px};

pub(crate) use super::choice_keys::{ChoiceKeyEffect, ChoiceKeyInput, ChoiceKeyState, parse_choice_key, step_choice_keys};
use super::choice_keys::how_sure;
use super::{code_question, review};
use crate::derive::lesson::{Verdict, answer_was, letter};
use crate::kit::focus;
use crate::kit::pencil::print_reveal;
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};
use crate::pages::lesson::{Answer, Asking, LessonPage};
use crate::reading::{has_math, math_line};

/// The least width a choice takes beside the others; narrower, the four make a two by two grid.
const SIDE_BY_SIDE: f32 = 150.;
const APART: f32 = 8.;
/// The least width of a row that holds the verdict's word at its end; narrower, the word sits under
/// the choice's words.
const WORD_BESIDE: f32 = 300.;
/// Base delay (`110ms`) + per-row stagger (`45ms`) for choices rising into view (`globals.css:2154`).
pub(crate) const CHOICE_BASE_DELAY_MS: u64 = 110;
pub(crate) const CHOICE_STAGGER_MS: u64 = 45;
/// Hover rise distance in points (matched by the stationary 3 px bottom hover-bridge skirt).
pub(crate) const CHOICE_HOVER_RISE: f32 = 3.;

/// Pointer state kept per interactive choice plate for `-3px` lift and `+1px` press.
#[derive(Clone, Copy, Default)]
struct PlatePointer {
	over: bool,
	held: bool,
}

/// How a choice row is drawn once the answer is sent.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
	None,
	Right,
	Wrong,
}

/// Computes `(top_pad, bottom_pad)` for a choice plate inside its stationary hover-bridge wrapper:
/// resting at `(3, 0)`, rising to `(0, 3)` on hover (leaving a 3 px hit-tested skirt underneath),
/// and sinking `+1px` on press (`globals.css:2206-2221`).
pub(crate) fn choice_plate_pads(lift: f32, press: f32) -> (f32, f32) {
	let rise = CHOICE_HOVER_RISE;
	let top = (rise * (1. - lift) + press).max(0.);
	let bottom = (rise * lift - press).max(0.);
	(top, bottom)
}

/// Computes the stagger delay in ms for choice row `index` (`110ms + 45ms * index`).
pub(crate) fn choice_rise_delay_ms(index: usize) -> u64 {
	CHOICE_BASE_DELAY_MS + CHOICE_STAGGER_MS * (index as u64)
}

/// Draws the answer control above the writing box for `asking`: code editor, settled From earlier
/// card, or single/multi-select choice plates with optional "How sure?" and verdict lines.
pub(crate) fn choices(page: &Entity<LessonPage>, asking: &Asking, busy: bool, width: Pixels, _space_color: Option<usize>, window: &mut Window, cx: &mut App) -> AnyElement {
	if asking.question.is_code() {
		return code_question::draw(page, asking, busy, cx);
	}
	if let Some(row) = asking.review_row.as_deref() {
		return review::answered_card(page, row, asking.why_open, cx);
	}

	let judged = asking.sent.as_ref().zip(asking.judged);
	let options = asking.question.choices();
	let right = asking.question.right_indices();
	let multi = asking.question.is_multi();
	let has_descriptions = (0..options.len()).any(|at| asking.question.option_description(at).is_some());
	let short_only = !multi && !has_descriptions && options.len() <= 4 && options.iter().all(|o| o.label.len() <= 12);
	let max_per_row = if short_only { options.len().clamp(1, 4) } else { 1 };
	let per_row = if max_per_row <= 2 || (width - px(APART) * (max_per_row - 1) as f32) / max_per_row as f32 >= px(SIDE_BY_SIDE) { max_per_row } else { 2 };
	let beside = (width - px(APART) * (per_row - 1) as f32) / per_row as f32 >= px(WORD_BESIDE);
	let open = asking.sent.is_none() && (!busy || asking.question.is_review());
	let moves = cx.look().moves.lesson;
	let opened = asking.opened;

	let rows: Vec<AnyElement> = options
		.iter()
		.enumerate()
		.map(|(at, option)| {
			let picked = asking.is_picked(at);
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
	let tokens = &cx.look().tokens;
	let details = asking.question.details().map(|d| Words::new(d.clone(), Role::Body, tokens.text.two).named("lesson", "question-details").wraps());
	let multi_hint = (multi && asking.sent.is_none()).then(|| Words::new("Select all that apply", Role::Ui, tokens.text.three).named("lesson", "multi-hint"));
	let sure = asking.question.show_confidence().then(|| how_sure(page, asking, width, window, cx));
	let after = judged.and_then(|((answer, verdict), _)| after_line(asking, answer, *verdict, cx));
	let thinking = thinking_note(page, asking, window, cx);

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
		.children(thinking)
		.test_support()
		.into_any_element()
}

fn thinking_note(page: &Entity<LessonPage>, asking: &Asking, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let note = asking.thinking_sent.as_ref()?;
	Some(super::record::thinking_row(page, &asking.question.tool_call_id, "thinking-note", note, (false, true), window, cx))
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
	let on_ink = open && picked;
	let shown = judged.map_or(1., |j| j.at(moves.verdict, Duration::ZERO, Travel::Tone, window, cx));
	let mark_ink = if on_ink { tokens.surface.page } else { tokens.text.two };
	let text_ink = if on_ink {
		tokens.surface.page
	} else if !open && !picked && mark == Mark::None {
		tokens.text.two
	} else {
		tokens.text.one
	};
	let desc_ink = if on_ink { tokens.surface.page.opacity(0.78) } else { tokens.text.two };
	let lead_mark: AnyElement = match mark {
		Mark::None if multi && picked && open => PixelIcon::new(PixelGlyph::Check).color(mark_ink).into_any_element(),
		Mark::None => Words::new(letter(at).to_string(), Role::Count, mark_ink).named("lesson", &format!("{thing}-letter")).into_any_element(),
		Mark::Right => div().opacity(shown).child(PixelIcon::new(PixelGlyph::Check).color(tokens.status.right)).into_any_element(),
		Mark::Wrong => div().opacity(shown).child(PixelIcon::new(PixelGlyph::Close).color(tokens.status.wrong)).into_any_element(),
	};
	let lead = div().w(px(20.)).flex_none().flex().items_center().justify_center().child(lead_mark);
	let label_el: AnyElement = if has_math(label) {
		in_role(Role::Talk, text_ink, cx).child(math_line(("lesson-choice", at), label.to_owned())).into_any_element()
	} else {
		Words::new(label.to_owned(), Role::Talk, text_ink).named("lesson", &thing).wraps().into_any_element()
	};
	let desc_el = description.map(|d| Words::new(d.to_owned(), Role::Body, desc_ink).named("lesson", &format!("{thing}-desc")).wraps());
	let word = (picked && mark != Mark::None).then(|| choice_verdict(&thing, mark, judged, window, cx));
	let (words, word) = if beside {
		(v_flex().flex_1().min_w_0().gap(px(2.)).child(label_el).children(desc_el), word)
	} else {
		(v_flex().flex_1().min_w_0().gap(px(2.)).child(label_el).children(desc_el).children(word), None)
	};
	let parts: Vec<AnyElement> = [lead.into_any_element(), words.into_any_element()].into_iter().chain(word).collect();

	if open {
		let a11y_label = format!("{}, {label}", letter(at));
		return open_choice_plate(page, at, (&thing, &a11y_label), (picked, multi, walked), parts, window, cx);
	}

	let tokens = &cx.look().tokens;
	let wash = match mark {
		Mark::Right => tokens.status.right_wash,
		Mark::Wrong => tokens.status.wrong_wash,
		Mark::None if picked => tokens.surface.selected,
		Mark::None => tokens.surface.well,
	};
	let fill = window.with_element_namespace(ctl("lesson", &thing), |window| motion::to("wash", wash, moves.verdict, Travel::Tone, window, cx));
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
		.child(pixel::notched_backdrop(fill, None))
		.children(parts)
		.test_support()
		.into_any_element()
}

/// Interactive open choice plate: borderless `.lh-well` notched surface rising `-3px` on hover
/// (`110ms`) inside a stationary hit-tested box so the `3px` bottom skirt never flickers.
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
	let pointer = window.use_keyed_state(id.clone(), cx, |_, _| PlatePointer::default());
	let PlatePointer { over, held } = *pointer.read(cx);
	let (hover_mv, press_mv, well_bg, hover_bg, ink_bg, walked_ring, radius) = {
		let look = cx.look();
		(look.moves.hover, look.moves.press, look.tokens.keys.on_raised.face.rest, look.tokens.keys.on_raised.face.hover, look.tokens.text.one, look.tokens.text.three, look.tokens.radius.block)
	};
	let (lift, press, bg) = window.with_element_namespace(id.clone(), |window| {
		let mv = if over { hover_mv.enter } else { hover_mv.leave };
		let lift = motion::to("choice-lift", if over && !held { 1. } else { 0. }, mv, Travel::Place, window, cx).clamp(0., 1.);
		let press = motion::pressed(held, &press_mv, window, cx).clamp(0., 1.);
		let target_bg = if picked { ink_bg } else if over { hover_bg } else { well_bg };
		let bg = motion::to("choice-bg", target_bg, mv, Travel::Tone, window, cx);
		(lift, press, bg)
	});
	let (pad_top, pad_bottom) = choice_plate_pads(lift, press);
	let plate = h_flex()
		.relative()
		.w_full()
		.flex_1()
		.min_h(px(56.))
		.px(px(16.))
		.py(px(14.))
		.gap(px(12.))
		.items_center()
		.child(pixel::notched_backdrop(bg, (walked && !picked).then_some(walked_ring)))
		.children(parts);
	let set = move |change: fn(&mut PlatePointer)| {
		let pointer = pointer.clone();
		move |cx: &mut App| {
			pointer.update(cx, |p, cx| {
				change(p);
				cx.notify();
			});
		}
	};
	let (enter, leave, down, up, up_out) = (set(|p| p.over = true), set(|p| p.over = false), set(|p| p.held = true), set(|p| p.held = false), set(|p| p.held = false));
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
		.pt(px(pad_top))
		.pb(px(pad_bottom))
		.cursor_pointer()
		.on_hover(move |over, _, cx| if *over { enter(cx) } else { leave(cx) })
		.on_mouse_down(MouseButton::Left, move |_, _, cx| down(cx))
		.on_mouse_up(MouseButton::Left, move |_, _, cx| up(cx))
		.on_mouse_up_out(MouseButton::Left, move |_, _, cx| up_out(cx))
		.on_click(move |_, _, cx| page.update(cx, |page, cx| page.pick(at, cx)))
		.child(plate)
		.test_support();
	focus::take(outer, &id, radius, window, cx).into_any_element()
}

/// High-contrast solid verdict chip (`Right` / `Wrong`) revealed with 9-step `print_reveal`.
fn choice_verdict(thing: &str, mark: Mark, judged: Option<Moment>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let fg = if tokens.is_light { tokens.text.on_main } else { tokens.text.on_space };
	let (said, bg) = if mark == Mark::Right {
		(Verdict::Right.word(), tokens.status.right)
	} else {
		(Verdict::Wrong.word(), tokens.status.wrong)
	};
	let chip = div()
		.relative()
		.flex_none()
		.h(tokens.size.chip)
		.px(px(8.))
		.flex()
		.items_center()
		.child(pixel::notched_backdrop(bg, None))
		.child(Words::new(said, Role::Small, fg).named("lesson", &format!("{thing}-verdict")).medium())
		.into_any_element();
	print_reveal(&format!("choice-verdict-{thing}"), judged, 0, chip, window, cx)
}

fn after_line(asking: &Asking, answer: &Answer, verdict: Verdict, cx: &App) -> Option<AnyElement> {
	let tokens = &cx.look().tokens;
	let line = match (answer, verdict) {
		(Answer::DontKnow, _) => Words::new(Verdict::DidntKnow.word(), Role::Body, tokens.text.two),
		(_, Verdict::Wrong) => {
			let options = asking.question.choices();
			let right: Vec<(usize, &str)> = asking.question.right_indices().iter().filter_map(|at| options.get(*at).map(|opt| (*at, opt.label.as_ref()))).collect();
			Words::new(answer_was(&right)?, Role::Body, tokens.text.two)
		}
		_ => return None,
	};
	Some(line.named("lesson", "answer-was").wraps().into_any_element())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn choice_plates_hover_rise_and_stagger_match_spec() {
		assert_eq!(choice_plate_pads(0., 0.), (3., 0.), "rest leaves 3 px headroom");
		assert_eq!(choice_plate_pads(1., 0.), (0., 3.), "hover rises -3 px keeping 3 px bottom skirt");
		assert_eq!(choice_plate_pads(0., 1.), (4., 0.), "press sinks +1 px from rest");
		assert_eq!(choice_rise_delay_ms(0), 110);
		assert_eq!(choice_rise_delay_ms(1), 155);
		assert_eq!(choice_rise_delay_ms(3), 245);
	}
}
