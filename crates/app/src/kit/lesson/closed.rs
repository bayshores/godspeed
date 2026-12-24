//! What the reading column keeps of a problem once it closed: the problem as it was posed, then how
//! the teacher closed it.

use std::ops::Range;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, HighlightStyle, Hsla, Pixels, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::session::question_core::choice_letter;

use super::figure::visual_figure;
use super::problem::problem_picture;
use super::record::{CARD_Y, beside_first, tool_text};
use super::verdict::outcome_chip;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::pages::lesson::LessonPage;
use crate::pages::lesson_homework::OpenPart;
use crate::reading::{Lights, fitted_math};
use crate::records::lesson_items::ConcludedRecord;
use crate::records::lesson_sheets::PosedProblem;

/// The room for a choice's letter, as the open problem gives it.
const LETTER_W: f32 = 20.;

/// A closed problem, `at` in the column: its printed page, or its words while that picture is not
/// here, then its figure and its choices as a lettered list. Find lights its places in the words and
/// then in each choice, `lit`.
pub(crate) fn closed_problem(page: &Entity<LessonPage>, posed: &PosedProblem, at: usize, (printed, accent): (bool, Hsla), lit: Lights, window: &mut Window, cx: &mut App) -> AnyElement {
	let mut lit = lit.into_iter();
	let words_lit = lit.next().unwrap_or_default();
	let (plate_fill, ink, quiet) = {
		let t = &cx.look().tokens;
		(t.glass.card.fill, t.text.one, t.text.two)
	};
	let bytes = page.read(cx).homework.closed_page(posed);
	let picture = posed.piece.as_ref().zip(bytes).and_then(|(piece, bytes)| problem_picture(piece, &bytes, &format!("problem-{at}-piece"), (printed, accent), cx));
	// A page whose words were not read still says which page it is.
	let words = if posed.statement.is_empty() { posed.piece.as_ref().map(|piece| piece.caption.clone()).unwrap_or_default() } else { posed.statement.clone() };
	let body = picture.or_else(|| (!words.is_empty()).then(|| tool_text(&format!("problem-{at}-words"), &words, (Role::Talk, ink, false), words_lit, window, cx)));
	let figure = posed.figure.as_ref().map(|fig| visual_figure(page, fig, &format!("problem-{at}-figure"), accent, cx));
	let line = Role::Talk.of(&cx.look().tokens).line;
	let choices = posed.choices.as_ref().map(|choices| {
		let rows: Vec<AnyElement> = choices.labels.iter().enumerate().map(|(nth, label)| choice_row((at, nth), label, (ink, quiet), (line, lit.next().unwrap_or_default()), window, cx)).collect();
		v_flex().w_full().gap(px(6.)).children(rows)
	});
	v_flex()
		.id(reg(&format!("lesson:problem-{at}")))
		.relative()
		.w_full()
		.px(px(16.))
		.py(px(CARD_Y))
		.gap(px(8.))
		.child(pixel::notched_backdrop(plate_fill, None))
		.children(body)
		.children(figure)
		.children(choices)
		.test_support()
		.into_any_element()
}

/// One choice of a closed problem, `nth` in its list: its letter beside the first line of its words.
fn choice_row((at, nth): (usize, usize), label: &SharedString, (ink, quiet): (Hsla, Hsla), (line, lit): (Pixels, Vec<(Range<usize>, HighlightStyle)>), window: &mut Window, cx: &mut App) -> AnyElement {
	let letter = Words::new(choice_letter(nth).to_string(), Role::Count, quiet).named("lesson", &format!("problem-{at}-letter-{nth}")).into_any_element();
	let words = tool_text(&format!("problem-{at}-choice-{nth}"), label, (Role::Talk, ink, false), lit, window, cx);
	h_flex().w_full().items_start().child(beside_first(letter, line).w(px(LETTER_W))).child(div().flex_1().min_w_0().child(words)).into_any_element()
}

/// How the teacher closed a problem, under the learner's answer, in the answered card's well: the
/// outcome chip and verdict, and the model solution folded behind "Show solution".
pub(crate) fn concluded(page: &Entity<LessonPage>, block: &ConcludedRecord, at: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let part = OpenPart::Solution(block.tool_call_id.clone());
	let open = page.read(cx).homework.open_parts.contains(&part);
	let (plate_fill, text_one, text_two) = {
		let t = &cx.look().tokens;
		(t.glass.card.fill, t.text.one, t.text.two)
	};
	let line = Role::Talk.of(&cx.look().tokens).line;
	let chip = block.outcome.map(|outcome| beside_first(outcome_chip(outcome.label(), outcome.solved(), &format!("concluded-{at}-outcome"), cx), line));
	let verdict = block.verdict.as_ref().map(|verdict| {
		let line = fitted_math(&format!("lesson-verdict-{at}"), verdict.clone(), window, cx);
		in_role(Role::Talk, text_one, cx).w_full().child(line)
	});
	let toggle = block.solution.as_ref().map(|_| {
		let tokens = &cx.look().tokens;
		let text_two = tokens.panel_ink(text_two, plate_fill, gpui_kit::white().opacity(tokens.glass.push.hover));
		let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(if open { 270 } else { 90 }).color(text_two);
		let words = if open { "Hide solution" } else { "Show solution" };
		let toggle_page = page.clone();
		Key::new(ctl("lesson", &format!("solution-{at}")), KeyKind::Row)
			.aria_expanded(open)
			.items_center()
			.gap(px(6.))
			.px(px(8.))
			.child(chevron)
			.child(Words::new(words, Role::Ui, text_two).named("lesson", &format!("solution-{at}-label")))
			.on_click(move |_, _, cx| toggle_page.update(cx, |page, cx| page.toggle_part(part.clone(), cx)))
	});
	let solution = block.solution.as_ref().filter(|_| open).map(|solution| {
		let line = fitted_math(&format!("lesson-solution-{at}"), solution.clone(), window, cx);
		// The key above reaches over the card's room, so the solution brings that room back.
		in_role(Role::Talk, text_one, cx).w_full().pt(px(CARD_Y + 4.)).child(line)
	});
	let solution = glide(&format!("lesson:solution-{at}"), div().w_full().children(solution), window, cx);
	v_flex()
		.id(reg(&format!("lesson:concluded-{at}")))
		.relative()
		.w_full()
		.px(px(16.))
		.py(px(CARD_Y))
		.gap(px(8.))
		.child(pixel::notched_backdrop(plate_fill, None))
		.child(h_flex().w_full().min_w_0().items_start().gap(px(10.)).children(chip).child(div().flex_1().min_w_0().children(verdict)))
		.children(toggle.map(|toggle| h_flex().mb(px(-CARD_Y)).child(toggle)))
		.child(solution)
		.test_support()
		.into_any_element()
}
