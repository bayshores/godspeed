//! What the reading column keeps of the learner's side: their own words as a plate at the right,
//! collapsible 1-line answered cards with subtle wash flash on submit, glass verdict chips, and
//! smooth height-glide thinking rows with rotating `PixelIcon::Chevron`.

use std::ops::Range;
use std::time::Duration;

use gpui_kit::base::{ElementExt as _, Interpolate as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, Entity, HighlightStyle, Hsla, Pixels, SharedString, TestSupportExt as _, Window, div, px, relative};
use gs_core::messages::content_reader::{SpanKind, read_content_spans};

use super::unfold::unfold_for_find;
use super::verdict::verdict_chip;
use crate::derive::learner_files::LearnerFile;
use crate::derive::lesson::{ANSWER_WAS, Verdict};
use crate::derive::lesson_layout::SheetLabel;
use crate::kit::glass;
use crate::kit::message_files::message_files;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::tool_words::{has_markup, is_plain, tool_words};
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{clipping, ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::moves::{Curve, Move};
use crate::look::tint;
use crate::math::{Formula, on_its_own_line};
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::motion::{Travel, easing};
use crate::pages::lesson::{AnsweredBlock, LessonPage};
use crate::pages::lesson_homework::OpenPart;
use crate::reading::{Lights, fitted_math, has_math, one_line_math};
use crate::writing::TypedMath;

/// Drawn math beside a line of `Talk`, at its size and a little more.
const MATH_SIZE: f32 = 18.;
/// The room above and below the parts of an answered card or a closed problem's, which the keys at
/// its edge reach over, and the room between an answered card's parts.
pub(super) const CARD_Y: f32 = 10.;
const CARD_GAP: f32 = 6.;
/// Inverse flash duration: holds solid right/wrong for 110 ms, then settles over 110 ms.
pub(crate) const FLASH_MS: u64 = 220;

/// Inverse flash intensity (`1.0` during first `110ms`, easing to `0.0` by `220ms`, `0.0` under reduced motion).
pub(crate) fn flash_share(linear: f32, reduced: bool) -> f32 {
	if reduced || linear >= 1. {
		return 0.;
	}
	if linear <= 0.5 {
		return 1.;
	}
	let settle = ((linear - 0.5) * 2.).clamp(0., 1.);
	(1. - easing(Curve::Bezier(0.2, 0., 0., 1.)).sample(settle)).clamp(0., 1.)
}

/// The learner's words and files, `at` in the column, as wide as they need up to 82 % of it, on a
/// glass tile, with the places Find lights in the words.
pub(crate) fn plate(page: &Entity<LessonPage>, words: &SharedString, files: &[LearnerFile], at: usize, lit: Vec<(Range<usize>, HighlightStyle)>, cx: &mut App) -> AnyElement {
	let files = message_files(page, at, files, cx);
	let tokens = &cx.look().tokens;
	let words = (!words.is_empty()).then(|| Words::new(words.clone(), Role::Reading, tokens.text.one).named("lesson", &format!("plate-{at}")).wraps().selectable().highlighted(lit));
	let plate = div()
		.id(reg(&format!("lesson:plate-{at}")))
		.max_w(relative(0.82))
		.relative()
		.child(glass::backdrop(tokens.glass.card))
		.flex()
		.flex_col()
		.gap(px(8.))
		.px(px(16.))
		.py(px(10.))
		.children(words)
		.children(files)
		.test_support();
	h_flex().w_full().justify_end().child(plate).into_any_element()
}

/// Collapsible 1-line `.lh-well` answered question card: high-contrast verdict chip that stays
/// legible from frame 0, soft wash flash on fresh submit, 1-line summary that expands smoothly via
/// `glide`, and saved learner thinking behind a collapsible toggle. Returns `(card_bg, element)`
/// so the caller's `glide_card` paints the notched card backdrop once across the gliding height.
/// Find lights its places in the question and the answer: `lit` holds them for the question, then
/// for the answer; `going` is the place Find has just gone to in them, if it has.
pub(crate) fn answered(page: &Entity<LessonPage>, block: &AnsweredBlock, at: usize, released: Option<Moment>, (lit, going): (Lights, Option<(usize, Range<usize>)>), window: &mut Window, cx: &mut App) -> (Hsla, AnyElement) {
	let mut lit = lit.into_iter();
	let (question_lit, answer_lit) = (lit.next().unwrap_or_default(), lit.next().unwrap_or_default());
	let part = OpenPart::Answer(block.tool_call_id.clone());
	let rooms = unfold_for_find(page, block, going, &part, window, cx);
	let open = page.read(cx).homework.open_parts.contains(&part);

	let (flash_tone, flash) = card_flash(block, released, window, cx);

	let (plate_fill, right_fill, wrong_fill, a_ink, q_ink) = {
		let t = &cx.look().tokens;
		(t.glass.card.fill, t.glass.right.fill, t.glass.wrong.fill, t.text.one, t.text.two)
	};
	let rest_fill = match block.verdict {
		Some(Verdict::Right) => tint::over(right_fill.opacity(0.14), plate_fill),
		Some(Verdict::Wrong) => tint::over(wrong_fill.opacity(0.12), plate_fill),
		_ => plate_fill,
	};
	let card_bg = flash_tone.map_or(rest_fill, |tone| rest_fill.interpolate(&tone, flash));

	let verdict_chip = block.verdict.map(|verdict| {
		let opacity = match (released, verdict == Verdict::Skipped) {
			(Some(moment), false) => {
				let t = moment.at(cx.look().moves.hover.enter, Duration::ZERO, Travel::Tone, window, cx);
				0.72 + 0.28 * t
			}
			_ => 1.,
		};
		verdict_chip(verdict, &format!("answered-{at}-verdict"), opacity, cx)
	});

	let role = if open { Role::Talk } else { Role::Ui };
	// Open, the question may take many lines: the badge and the arrow stand beside its first.
	let line = role.of(&cx.look().tokens).line;
	let verdict_chip = verdict_chip.map(|chip| if open { beside_first(chip, line).into_any_element() } else { chip });
	let summary_question = tool_text(&format!("answered-{at}-q"), &block.question, (role, q_ink, !open), question_lit, window, cx);

	let show_given = block.shows_given();
	let answer_room = rooms.clone();
	let compact_answer = (!open && show_given).then(|| given_answer(block, at, (Role::Ui, a_ink, true), answer_lit.clone(), window, cx)).flatten();
	let compact_answer = compact_answer.map(|answer| div().max_w(relative(0.42)).min_w_0().child(answer).on_prepaint(move |drawn, _, _| answer_room.set([answer_room.get()[0], Some(drawn.size.width)])));

	let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(if open { 270 } else { 90 }).color(q_ink).into_any_element();
	let toggle_page = page.clone();
	// A missed prediction has no tag, so the folded card itself names the right answer.
	let missed = (!open && block.verdict.is_none()).then(|| right_answer(block, at, true, window, cx)).flatten();
	// The key reaches below over the card's room only when nothing follows its line.
	let below = if open || missed.is_some() || block.thinking.is_some() { CARD_GAP } else { CARD_Y };
	// Folded, the arrow is centered in the key: where the key reaches less far below the line than
	// above it, the difference goes above the arrow, so the arrow stays on the line.
	let chevron = if open { beside_first(chevron, line).mt(px(CARD_Y)) } else { div().flex_none().mt(px(CARD_Y - below)).child(chevron) };
	let tip = if open { "Hide details" } else { "Show details" };
	let toggle_btn = Key::new(ctl("lesson", &format!("answered-toggle-{at}")), KeyKind::Row)
		.held(px(CARD_Y))
		.mb(px(-below))
		.w(cx.look().tokens.size.key)
		.justify_center()
		.when(open, |key| key.items_start())
		.tip(tip)
		.aria_label(format!("{tip}: {}", block.question))
		.child(chevron)
		.on_click(move |_, _, cx| toggle_page.update(cx, |page, cx| page.toggle_part(part.clone(), cx)));

	let head = h_flex()
		.w_full()
		.min_w_0()
		.map(|row| if open { row.items_start() } else { row.items_center() })
		.gap(px(10.))
		.children(verdict_chip)
		.child(div().flex_1().min_w_0().child(summary_question).on_prepaint(move |drawn, _, _| rooms.set([Some(drawn.size.width), rooms.get()[1]])))
		.children(compact_answer)
		.child(toggle_btn);

	let details = open.then(|| answered_details(block, (at, show_given), a_ink, answer_lit, window, cx));
	let thinking = block
		.thinking
		.as_ref()
		.map(|text| thinking_row(page, &block.tool_call_id, &format!("answered-thinking-{at}"), text, (false, true), window, cx));

	let card = v_flex()
		.id(reg(&format!("lesson:answered-{at}")))
		.relative()
		.w_full()
		.min_h(px(44.))
		.justify_center()
		.px(px(16.))
		.py(px(CARD_Y))
		.gap(px(CARD_GAP))
		.child(head)
		.children(missed)
		.children(details)
		.children(thinking)
		.test_support()
		.into_any_element();
	(card_bg, card)
}

/// `part` centered in the height of one `line`, so it stands beside the first line of words that wrap.
pub(super) fn beside_first(part: AnyElement, line: Pixels) -> Div {
	div().flex_none().h(line).flex().items_center().child(part)
}

/// The wash a right or wrong answer's card flashes with, and how much of it shows now, from the
/// moment the answer was released.
fn card_flash(block: &AnsweredBlock, released: Option<Moment>, window: &mut Window, cx: &mut App) -> (Option<Hsla>, f32) {
	let flash_tone = match block.verdict {
		Some(Verdict::Right) => Some(cx.look().tokens.glass.right.fill),
		Some(Verdict::Wrong) => Some(cx.look().tokens.glass.wrong.fill),
		_ => None,
	};
	let flash = match (released, flash_tone) {
		(Some(moment), Some(_)) => {
			let linear = moment.at(Move::ms(FLASH_MS, Curve::Linear), Duration::ZERO, Travel::Place, window, cx);
			flash_share(linear, cx.reduce_motion())
		}
		_ => 0.,
	};
	(flash_tone, flash)
}

/// A quiet line of what happened to the lesson itself, such as "Problem 3 discarded" or "Stopped".
pub(crate) fn aside(line: &SharedString, at: usize, lit: Vec<(Range<usize>, HighlightStyle)>, cx: &App) -> AnyElement {
	let ink = cx.look().tokens.text.two;
	div().id(reg(&format!("lesson:aside-{at}"))).w_full().child(Words::new(line.clone(), Role::Ui, ink).named("lesson", &format!("aside-{at}")).wraps().highlighted(lit)).test_support().into_any_element()
}

/// What the opened card shows under its question: what it came with, what kind it was, the learner's
/// answer, the right one when the learner missed it or wrote it otherwise, the other options in a
/// quieter ink, and why.
fn answered_details(block: &AnsweredBlock, (at, show_given): (usize, bool), a_ink: Hsla, answer_lit: Vec<(Range<usize>, HighlightStyle)>, window: &mut Window, cx: &mut App) -> AnyElement {
	let quiet = cx.look().tokens.text.two;
	let more = block.more.as_ref();
	let asked_with = block.details.as_ref().map(|details| tool_words("lesson", &format!("answered-{at}-details"), details, (Role::Body, quiet), window, cx));
	let kind = more.map(|more| Words::new(more.kind.clone(), Role::Ui, quiet).named("lesson", &format!("answered-{at}-kind")));
	let given_ink = if block.dont_know { quiet } else { a_ink };
	let given = show_given.then(|| given_answer(block, at, (Role::Talk, given_ink, false), answer_lit, window, cx)).flatten();
	let right = right_answer(block, at, false, window, cx);
	let others = more.map_or(&[][..], |more| more.others.as_slice()).iter().enumerate();
	let others: Vec<AnyElement> = others.map(|(nth, other)| tool_text(&format!("answered-{at}-other-{nth}"), other, (Role::Talk, quiet, false), Vec::new(), window, cx)).collect();
	let explanation = more.and_then(|more| more.explanation.as_ref()).map(|text| tool_text(&format!("answered-{at}-explanation"), text, (Role::Talk, a_ink, false), Vec::new(), window, cx));
	v_flex().w_full().pt(px(6.)).gap(px(8.)).children(asked_with).children(kind).children(given).children(right).children(others).children(explanation).into_any_element()
}

/// The right answer, after a miss or a right answer written otherwise. A missed prediction is not
/// marked, so words stand before its right answer instead of the check. `folded` puts it on one line.
fn right_answer(block: &AnsweredBlock, at: usize, folded: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let named = match block.verdict {
		Some(Verdict::Right) => block.typed_right.as_deref().is_some_and(|right| block.typed_answer.as_ref() != Some(right)),
		verdict => verdict != Some(Verdict::Skipped),
	};
	if !named {
		return None;
	}
	let (ink, quiet, status_right) = (cx.look().tokens.text.one, cx.look().tokens.text.two, cx.look().tokens.status.right);
	let name = format!("answered-{at}-right");
	let role = if folded { Role::Ui } else { Role::Talk };
	let words = match (&block.right_text, &block.typed_right) {
		(Some(text), _) => tool_text(&name, text, (role, ink, folded), Vec::new(), window, cx),
		(None, Some(typed)) => typed_part(typed, &name, (role, ink, folded), Vec::new(), window, cx),
		(None, None) => return None,
	};
	let row = h_flex().w_full().gap(px(8.));
	let row = if block.verdict.is_some() {
		row.items_center().child(PixelIcon::new(PixelGlyph::Check).color(status_right))
	} else {
		let label = Words::new(ANSWER_WAS, role, quiet).named("lesson", &format!("{name}-was"));
		row.items_start().child(div().flex_none().child(label))
	};
	Some(row.child(div().flex_1().min_w_0().child(words)).into_any_element())
}

/// The learner's answer: on the one line of a folded card, cut to its room, or wrapping. Typed words
/// show after the options picked with them.
fn given_answer(block: &AnsweredBlock, at: usize, (role, ink, one_line): (Role, Hsla, bool), lit: Vec<(Range<usize>, HighlightStyle)>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let name = format!("answered-{at}");
	let look = (role, ink, one_line);
	if block.dont_know || (block.answer_text.is_some() && block.typed_answer.is_some()) {
		if let Some(words) = block.answer_words() {
			return Some(as_written(&name, &words, look, lit));
		}
		let picked = block.answer_text.as_ref().map(|text| tool_text(&name, text, look, Vec::new(), window, cx));
		let own = block.typed_answer.as_ref().map(|typed| typed_part(typed, &format!("{name}-own"), look, Vec::new(), window, cx));
		let parts = [picked, own].into_iter().flatten().map(|part| div().min_w_0().child(part));
		let row = if one_line { h_flex() } else { v_flex() };
		return Some(row.w_full().gap(px(8.)).children(parts).into_any_element());
	}
	if let Some(typed) = &block.typed_answer {
		return Some(typed_part(typed, &name, look, lit, window, cx));
	}
	block.answer_text.as_ref().map(|text| tool_text(&name, text, look, lit, window, cx))
}

/// A typed answer in an answered card, on the one line of a folded one or on lines of its own.
fn typed_part(typed: &TypedMath, name: &str, (role, ink, one_line): (Role, Hsla, bool), lit: Vec<(Range<usize>, HighlightStyle)>, window: &mut Window, cx: &mut App) -> AnyElement {
	let answer = drawn(typed, name, (role, ink, one_line), lit, window, cx);
	if typed.laid.is_none() || !one_line {
		return answer;
	}
	// Drawn math has no ellipsis: the row shows its start and clips the rest, on purpose.
	clipping(div(), &format!("lesson:{name}-typed")).w_full().min_w_0().child(answer).test_support().into_any_element()
}

/// Converts simple inline TeX (percentages, conditional bars, basic operators/Greek letters) into
/// a readable single-line string so folded check summaries truncate cleanly with an ellipsis (`…`).
/// Returns `None` for any other command (`\begin{...}`, `\frac`, `\sqrt`, etc.) and for a power, an
/// index or a group, so these still render with real math layout.
fn simple_inline_math_text(text: &str) -> Option<String> {
	// Only the dollars around math go: a price keeps its own.
	let words = read_content_spans(text).into_iter().map(|span| match span.kind {
		SpanKind::Math => (!span.raw.contains(['^', '_', '{', '}'])).then(|| span.raw.trim_matches('$').to_owned()),
		_ => Some(span.raw),
	});
	let text = words.collect::<Option<String>>()?;
	let mut parts = text.split('\\');
	let mut plain = parts.next()?.to_owned();
	for part in parts {
		// A command is read by its whole name: `\neg` also starts with `\ne`, and `\cdots` with `\cdot`.
		let (name, rest) = part.split_at(part.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(part.len()));
		if !name.is_empty() {
			plain.push_str(simple_symbol(name)?);
		} else if !rest.starts_with('%') {
			return None;
		}
		plain.push_str(rest);
	}
	Some(plain.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The character that shows the TeX command `name` in a line of plain text.
fn simple_symbol(name: &str) -> Option<&'static str> {
	Some(match name {
		"mid" => "|",
		"cdot" => "·",
		"times" => "×",
		"approx" => "≈",
		"leq" | "le" => "≤",
		"geq" | "ge" => "≥",
		"neq" | "ne" => "≠",
		"neg" => "¬",
		"rightarrow" | "to" => "→",
		"pm" => "±",
		"alpha" => "α",
		"beta" => "β",
		"lambda" => "λ",
		"theta" => "θ",
		"pi" => "π",
		"sigma" => "σ",
		"mu" => "μ",
		_ => return None,
	})
}

/// Words with nothing in them to draw: on one line cut to its room, or wrapping, with the places
/// Find lights in them, `lit`.
fn as_written(name: &str, text: &SharedString, (role, ink, one_line): (Role, Hsla, bool), lit: Vec<(Range<usize>, HighlightStyle)>) -> AnyElement {
	// Each line break gives way to one space, so the places keep their offsets.
	let text = if one_line { SharedString::from(text.replace(['\r', '\n'], " ")) } else { text.clone() };
	let words = Words::new(text, role, ink).named("lesson", name).highlighted(lit);
	let words = if one_line { words.cut() } else { words.wraps() };
	words.into_any_element()
}

/// Words a tool wrote, with any math in them drawn: on one line cut to its room, or wrapping with
/// the math fitted to the card. Plain words carry the places Find lights in them, `lit`.
pub(super) fn tool_text(name: &str, text: &SharedString, (role, ink, one_line): (Role, Hsla, bool), lit: Vec<(Range<usize>, HighlightStyle)>, window: &mut Window, cx: &mut App) -> AnyElement {
	if is_plain(text) {
		return as_written(name, text, (role, ink, one_line), lit);
	}
	if !one_line {
		return tool_words("lesson", name, text, (role, ink), window, cx);
	}
	// Plain words would show the signs of markup, so only math may be written as words.
	if !has_markup(text) && let Some(plain) = simple_inline_math_text(text) {
		return Words::new(plain, role, ink).named("lesson", name).cut().into_any_element();
	}
	let type_role = role.of(&cx.look().tokens);
	let (line, min_h) = one_line_math(SharedString::from(format!("lesson-{name}")), text.clone(), type_role.size, type_role.line);
	// Complex math (such as matrices) keeps real math layout tall enough for its first row.
	clipping(in_role(role, ink, cx).line_height(min_h), &format!("lesson:{name}")).w_full().min_w_0().min_h(min_h).child(line).test_support().into_any_element()
}

/// Unified Quiet "Your thinking" collapsible row shared across earlier answered turns, standalone
/// practice-thinking rows, and the active question in Your turn. Smooth height-glide collapse and
/// rotating `PixelIcon::Chevron`; `⌘T` overrides every row in the lesson together.
pub(crate) fn thinking_row(
	page: &Entity<LessonPage>,
	key: &SharedString,
	thing: &str,
	text: &SharedString,
	(default_open, in_card): (bool, bool),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let open = page.read(cx).is_thinking_open(key.as_ref(), default_open);
	let tokens = &cx.look().tokens;
	let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(if open { 90 } else { 0 }).color(tokens.text.three);
	let toggle_page = page.clone();
	let toggle_key = key.clone();
	let trigger = Key::new(ctl("lesson", thing), KeyKind::Row)
		.aria_expanded(open)
		.h(cx.look().tokens.size.key)
		.px(px(6.))
		.gap(px(6.))
		.child(chevron)
		.child(Words::new("Your thinking", Role::Ui, tokens.text.two).named("lesson", &format!("{thing}-label")))
		.on_click(move |_, _, cx| toggle_page.update(cx, |p, cx| p.toggle_thinking_row(toggle_key.clone(), default_open, cx)));
	let math = (open && has_math(text)).then(|| fitted_math(&format!("{thing}-math"), text.clone(), window, cx));
	let tokens = &cx.look().tokens;
	let body = open.then(|| {
		let words: AnyElement = if let Some(math) = math {
			in_role(Role::Body, tokens.text.two, cx)
				.w_full()
				.child(math)
				.into_any_element()
		} else {
			Words::new(text.clone(), Role::Body, tokens.text.two).named("lesson", &format!("{thing}-text")).wraps().into_any_element()
		};
		div()
			.id(reg(&format!("lesson:{thing}-body")))
			.w_full()
			.pl(px(12.))
			.ml(px(6.))
			.border_l_2()
			.border_color(tokens.surface.track)
			.child(words)
			.test_support()
	});
	let body_el = if in_card {
		// Cards live inside the shared `glide("check:{tool_call_id}")` box; avoid nested gliders.
		div().w_full().children(body).into_any_element()
	} else {
		glide(&format!("lesson:thinking-glide-{thing}"), div().w_full().children(body), window, cx)
	};
	let box_el = if in_card {
		// Folded, the row is the card's last line, and its key reaches over the card's room.
		v_flex().id(reg(&format!("lesson:{thing}"))).relative().w_full().when(!open, |row| row.mb(px(-CARD_Y))).gap(px(4.)).child(h_flex().w_full().child(trigger)).child(body_el)
	} else {
		let well_bg = cx.look().tokens.surface.well;
		v_flex()
			.id(reg(&format!("lesson:{thing}")))
			.relative()
			.w_full()
			.px(px(14.))
			.py(px(10.))
			.gap(px(4.))
			.child(pixel::notched_backdrop(well_bg, None))
			.child(h_flex().w_full().child(trigger))
			.child(body_el)
	};
	box_el.test_support().into_any_element()
}

/// A typed answer: math is drawn as the writing box's band drew it, on a line of its own, words
/// have the math in them drawn, and anything else shows as it was typed.
pub(super) fn drawn(typed: &TypedMath, name: &str, (role, ink, one_line): (Role, Hsla, bool), lit: Vec<(Range<usize>, HighlightStyle)>, window: &mut Window, cx: &mut App) -> AnyElement {
	match (&typed.laid, &typed.markdown) {
		(Some(laid), _) => {
			let formula = Formula::new(laid.clone(), px(MATH_SIZE), ink);
			// The one line of a folded card clips what is past its end.
			if one_line { div().flex_none().child(formula).into_any_element() } else { on_its_own_line(name, formula) }
		}
		(None, Some(markdown)) => tool_text(name, markdown, (role, ink, one_line), lit, window, cx),
		(None, None) => as_written(name, &typed.source, (role, ink, one_line), lit),
	}
}

/// One open-page step block (`max_w 760px`), optionally headed by its number on the lit glass and
/// step name (`docs/ui-rules.md`). The number comes with the block's place in the column: a plan
/// that goes back to a step shows its number twice, and each heading needs an id of its own.
pub(crate) fn step_block(label: Option<(&SheetLabel, usize)>, content: AnyElement, measure: f32, cx: &App) -> gpui_kit::Div {
	let tokens = &cx.look().tokens;
	let heading = label.map(|(label, at)| {
		let block = div()
			.relative()
			.min_h(px(28.))
			.min_w(px(36.))
			.px(px(8.))
			.flex_none()
			.flex()
			.items_center()
			.justify_center()
			.child(glass::backdrop(tokens.glass.lit))
			.child(Words::new(label.number.clone(), Role::Count, tokens.text.one).named("lesson", &format!("step-number-{at}")));
		h_flex()
			.w_full()
			.items_center()
			.gap(px(12.))
			.pb(px(12.))
			.child(block)
			.children(label.title.clone().map(|name| div().flex_1().min_w_0().child(Words::new(name, Role::Section, tokens.text.two).named("lesson", &format!("step-name-{at}")).wraps())))
	});
	v_flex().w_full().max_w(px(measure)).children(heading).child(content)
}

/// Quiet's jump-to-end key shown cleanly at the foot of the reading column when scrolled above rest.
/// Once the chat is back at its end the key is leaving, and it names nothing: a tip does not open
/// on a part that is going.
pub(crate) fn jump_to_end_row(page: &Entity<LessonPage>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let leaving = !page.read(cx).homework.scrolled_up;
	let page = page.clone();
	let key = Key::new(ctl("lesson", "jump-end"), KeyKind::Tile)
		.snug()
		.tip(if leaving { "" } else { "Jump to latest" })
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(90).color(tokens.text.one))
		.child(Words::new("Latest", Role::Key, tokens.text.one).named("lesson", "jump-end"))
		.on_click(move |_, _, cx| page.update(cx, |page, cx| page.set_scrolled_up(false, cx)));
	h_flex().w_full().flex_none().justify_end().py(px(4.)).child(key).into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn inverse_flash_holds_for_110_ms_settles_over_220_ms_and_skips_under_reduced_motion() {
		assert_eq!(flash_share(0., false), 1.);
		assert_eq!(flash_share(0.5, false), 1., "holds full inverse through 110 ms");
		let mid = flash_share(0.75, false);
		assert!(mid > 0. && mid < 1., "settles smoothly during second half: {mid}");
		assert_eq!(flash_share(1., false), 0., "settled by 220 ms");
		assert_eq!(flash_share(0.2, true), 0., "reduced motion skips inverse flash");
	}

	#[test]
	fn simple_math_reads_each_command_by_its_whole_name() {
		for (tex, plain) in [
			("$\\neg p$", "¬ p"),
			("$p \\to q$", "p → q"),
			("$x \\ne y$ and $x \\neq z$", "x ≠ y and x ≠ z"),
			("$$P(A \\mid B)$$ is 50\\%", "P(A | B) is 50%"),
			("$2\\pi$", "2π"),
			("file_name costs $5", "file_name costs $5"),
		] {
			assert_eq!(simple_inline_math_text(tex).as_deref(), Some(plain), "{tex}");
		}
		assert_eq!(simple_inline_math_text("$5").as_deref(), Some("$5"), "a price keeps its dollar");
		assert_eq!(simple_inline_math_text("$5 and then $10").as_deref(), Some("$5 and then $10"));
		// These only start like a simple command, or need real math layout.
		for tex in ["$1 \\cdots n$", "$p \\leftrightarrow q$", "$x \\leftarrow y$", "$a \\pmod n$", "$\\top$", "$x \\gets 1$", "$\\frac{1}{2}$", "$\\{1\\}$"] {
			assert_eq!(simple_inline_math_text(tex), None, "{tex}");
		}
		// A power, an index or a group shows its signs in plain words.
		for tex in ["$x^2$", "$x^{2}$", "$a_{n-1}$", "$\\lambda_{1}$", "$10{,}000$"] {
			assert_eq!(simple_inline_math_text(tex), None, "{tex}");
		}
	}
}
