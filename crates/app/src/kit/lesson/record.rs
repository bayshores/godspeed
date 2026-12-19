//! What the reading column keeps of the learner's side: their own words as a plate at the right,
//! collapsible 1-line `.lh-well` answered cards with subtle wash flash on submit, solid verdict
//! chips, and smooth height-glide thinking rows with rotating `PixelIcon::Chevron`.

use std::ops::Range;
use std::time::Duration;

use gpui_kit::base::{ElementExt as _, Interpolate as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, HighlightStyle, Hsla, SharedString, TestSupportExt as _, Window, div, px, relative};

use super::unfold::unfold_for_find;
use crate::derive::learner_files::LearnerFile;
use crate::derive::lesson::Verdict;
use crate::kit::glass;
use crate::kit::message_files::message_files;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::tool_words::{is_plain, tool_words};
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{clipping, ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::derive_theme::ensure_contrast;
use crate::look::moves::{Curve, Move};
use crate::math::Formula;
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::motion::{Travel, easing};
use crate::pages::lesson::{AnsweredBlock, LessonPage};
use crate::records::lesson_items::ConcludedRecord;
use crate::reading::{Lights, fitted_math, has_math, math_line, one_line_math};
use crate::writing::TypedMath;

/// Drawn math beside a line of `Talk`, at its size and a little more.
const MATH_SIZE: f32 = 18.;
/// The answered card's room above and below its parts, and between them, which its Show details key
/// reaches over.
const CARD_Y: f32 = 10.;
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
pub(crate) fn plate(words: &SharedString, files: &[LearnerFile], at: usize, lit: Vec<(Range<usize>, HighlightStyle)>, window: &mut Window, cx: &mut App) -> AnyElement {
	let files = message_files("lesson", at, files, window, cx);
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
	let open_state = window.use_keyed_state(ElementId::Name(format!("answered-open:{}", block.tool_call_id).into()), cx, |_, _| false);
	let rooms = unfold_for_find(page, block, going, &open_state, window, cx);
	let open = *open_state.read(cx);

	let (flash_tone, flash) = card_flash(block, released, window, cx);

	let (plate_fill, text_one, text_two, (right, soon, wrong), (right_wash, wrong_wash), selected, chip_h, window_page) = {
		let t = &cx.look().tokens;
		(t.glass.card.fill, t.text.one, t.text.two, (t.status.right, t.status.soon, t.status.wrong), (t.status.right_wash, t.status.wrong_wash), t.surface.selected, t.size.chip, t.page())
	};
	let card_bg = flash_tone.map_or(plate_fill, |tone| plate_fill.interpolate(&tone, flash));
	let q_ink = text_two;
	let a_ink = text_one;

	let verdict_chip = block.verdict.map(|verdict| {
		let (bg, fg) = match verdict {
			Verdict::Right => (right_wash, right),
			Verdict::Partial => (soon.opacity(0.16), soon),
			Verdict::Wrong => (wrong_wash, wrong),
			Verdict::DidntKnow | Verdict::Skipped => (selected, text_two),
		};
		let fg = chip_ink(fg, bg, window_page);
		let opacity = match (released, verdict == Verdict::Skipped) {
			(Some(moment), false) => {
				let t = moment.at(cx.look().moves.hover.enter, Duration::ZERO, Travel::Tone, window, cx);
				0.72 + 0.28 * t
			}
			_ => 1.,
		};
		div()
			.relative()
			.flex_none()
			.h(chip_h)
			.px(px(8.))
			.opacity(opacity)
			.flex()
			.items_center()
			.child(pixel::notched_backdrop(bg, None))
			.child(Words::new(verdict.word(), Role::Small, fg).named("lesson", &format!("answered-{at}-verdict")).medium())
			.into_any_element()
	});

	let role = if open { Role::Talk } else { Role::Ui };
	let summary_question = tool_text(&format!("answered-{at}-q"), &block.question, (role, q_ink, !open), question_lit, window, cx);

	let show_given = block.shows_given();
	let answer_room = rooms.clone();
	let compact_answer = (!open && show_given).then(|| summary_answer(block, at, a_ink, answer_lit.clone(), window, cx)).flatten();
	let compact_answer = compact_answer.map(|answer| div().max_w(relative(0.42)).min_w_0().child(answer).on_prepaint(move |drawn, _, _| answer_room.set([answer_room.get()[0], Some(drawn.size.width)])));

	let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(if open { 270 } else { 90 }).color(q_ink);
	let toggle_state = open_state.clone();
	// It reaches below over the card's room only when nothing follows its line.
	let below = if open || block.thinking.is_some() { CARD_GAP } else { CARD_Y };
	let toggle_btn = Key::new(ctl("lesson", &format!("answered-toggle-{at}")), KeyKind::Row)
		.held(px(CARD_Y))
		.mb(px(-below))
		.w(cx.look().tokens.size.key)
		.justify_center()
		.tip(if open { "Hide details" } else { "Show details" })
		.child(chevron)
		.on_click(move |_, _, cx| {
			toggle_state.update(cx, |v, cx| {
				*v = !*v;
				cx.notify();
			});
		});

	let head = h_flex()
		.w_full()
		.min_w_0()
		.items_center()
		.gap(px(10.))
		.children(verdict_chip)
		.child(div().flex_1().min_w_0().child(summary_question).on_prepaint(move |drawn, _, _| rooms.set([Some(drawn.size.width), rooms.get()[1]])))
		.children(compact_answer)
		.child(toggle_btn);

	let details = open.then(|| answered_details(block, (at, show_given), (a_ink, right), answer_lit, window, cx));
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
		.children(details)
		.children(thinking)
		.test_support()
		.into_any_element();
	(card_bg, card)
}

/// The wash a right or wrong answer's card flashes with, and how much of it shows now, from the
/// moment the answer was released.
fn card_flash(block: &AnsweredBlock, released: Option<Moment>, window: &mut Window, cx: &mut App) -> (Option<Hsla>, f32) {
	let flash_tone = match block.verdict {
		Some(Verdict::Right) => Some(cx.look().tokens.status.right_wash),
		Some(Verdict::Wrong) => Some(cx.look().tokens.status.wrong_wash),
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

/// A chip's words keep the panel's 4.5 on its wash, judged as the wash is seen over the page.
fn chip_ink(ink: Hsla, wash: Hsla, page: Hsla) -> Hsla {
	ensure_contrast(ink, &[wash], 4.5, page)
}

/// How the teacher closed a problem, under the learner's answer, in the answered card's well: the
/// outcome chip and verdict, and the model solution folded behind "Show solution".
pub(crate) fn concluded(block: &ConcludedRecord, at: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let open_state = window.use_keyed_state(ElementId::Name(format!("solution-open:{}", block.tool_call_id).into()), cx, |_, _| false);
	let open = *open_state.read(cx);
	let (plate_fill, text_one, text_two, (status_right, right_wash), selected, chip_h, window_page) = {
		let t = &cx.look().tokens;
		(t.glass.card.fill, t.text.one, t.text.two, (t.status.right, t.status.right_wash), t.surface.selected, t.size.chip, t.page())
	};
	let chip = block.outcome.map(|outcome| {
		let (bg, fg) = if outcome.solved() { (right_wash, status_right) } else { (selected, text_two) };
		let fg = chip_ink(fg, bg, window_page);
		div()
			.relative()
			.flex_none()
			.h(chip_h)
			.px(px(8.))
			.flex()
			.items_center()
			.child(pixel::notched_backdrop(bg, None))
			.child(Words::new(outcome.label(), Role::Small, fg).named("lesson", &format!("concluded-{at}-outcome")).medium())
	});
	let verdict = block.verdict.as_ref().map(|verdict| {
		let line = fitted_math(&format!("lesson-verdict-{at}"), verdict.clone(), window, cx);
		in_role(Role::Talk, text_one, cx).w_full().child(line)
	});
	let toggle = block.solution.as_ref().map(|_| {
		let tokens = &cx.look().tokens;
		let text_two = tokens.panel_ink(text_two, plate_fill, gpui_kit::white().opacity(tokens.glass.push.hover));
		let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(if open { 270 } else { 90 }).color(text_two);
		let words = if open { "Hide solution" } else { "Show solution" };
		Key::new(ctl("lesson", &format!("solution-{at}")), KeyKind::Row)
			.items_center()
			.gap(px(6.))
			.px(px(8.))
			.child(chevron)
			.child(Words::new(words, Role::Ui, text_two))
			.on_click(move |_, _, cx| {
				open_state.update(cx, |v, cx| {
					*v = !*v;
					cx.notify();
				});
			})
	});
	let solution = block.solution.as_ref().filter(|_| open).map(|solution| {
		let line = fitted_math(&format!("lesson-solution-{at}"), solution.clone(), window, cx);
		in_role(Role::Talk, text_one, cx).w_full().pt(px(4.)).child(line)
	});
	let solution = glide(&format!("lesson:solution-{at}"), div().w_full().children(solution), window, cx);
	v_flex()
		.id(reg(&format!("lesson:concluded-{at}")))
		.relative()
		.w_full()
		.px(px(16.))
		.py(px(10.))
		.gap(px(8.))
		.child(pixel::notched_backdrop(plate_fill, None))
		.child(h_flex().w_full().min_w_0().items_start().gap(px(10.)).children(chip).child(div().flex_1().min_w_0().children(verdict)))
		.children(toggle.map(|toggle| h_flex().child(toggle)))
		.child(solution)
		.test_support()
		.into_any_element()
}

/// A quiet line of what happened to the lesson itself, such as "Problem 3 discarded" or "Stopped".
pub(crate) fn aside(line: &SharedString, at: usize, lit: Vec<(Range<usize>, HighlightStyle)>, cx: &App) -> AnyElement {
	let ink = cx.look().tokens.text.two;
	div().id(reg(&format!("lesson:aside-{at}"))).w_full().child(Words::new(line.clone(), Role::Ui, ink).named("lesson", &format!("aside-{at}")).wraps().highlighted(lit)).test_support().into_any_element()
}

fn answered_details(block: &AnsweredBlock, (at, show_given): (usize, bool), (a_ink, status_right): (Hsla, Hsla), answer_lit: Vec<(Range<usize>, HighlightStyle)>, window: &mut Window, cx: &mut App) -> AnyElement {
	let given = show_given.then(|| shown_answer(block, at, a_ink, answer_lit, window, cx)).flatten();
	let right = block.verdict.filter(|verdict| !matches!(*verdict, Verdict::Right | Verdict::Skipped)).and_then(|_| {
		let right_el = if let Some(text) = &block.right_text {
			tool_text(&format!("answered-{at}-right"), text, (Role::Talk, a_ink, false), Vec::new(), window, cx)
		} else if let Some(typed) = &block.typed_right {
			drawn(typed, a_ink)
		} else {
			return None;
		};
		Some(h_flex().items_center().gap(px(8.)).child(PixelIcon::new(PixelGlyph::Check).color(status_right)).child(div().flex_1().min_w_0().child(right_el)))
	});
	v_flex().w_full().pt(px(6.)).gap(px(8.)).children(given).children(right).into_any_element()
}

/// The folded card's answer, on one line cut to its room.
fn summary_answer(block: &AnsweredBlock, at: usize, ink: Hsla, lit: Vec<(Range<usize>, HighlightStyle)>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if block.dont_know {
		return Some(Words::new(gs_core::session::turn_cause::DONT_KNOW, Role::Ui, ink).named("lesson", &format!("answered-{at}")).cut().highlighted(lit).into_any_element());
	}
	if let Some(typed) = &block.typed_answer {
		// Drawn math has no ellipsis: the row shows its start and clips the rest, on purpose.
		return Some(clipping(div(), &format!("lesson:answered-{at}-typed")).w_full().min_w_0().child(drawn(typed, ink)).test_support().into_any_element());
	}
	block.answer_text.as_ref().map(|text| tool_text(&format!("answered-{at}"), text, (Role::Ui, ink, true), lit, window, cx))
}

/// Converts simple inline TeX (percentages, conditional bars, basic operators/Greek letters) into
/// a readable single-line string so folded check summaries truncate cleanly with an ellipsis (`…`).
/// Returns `None` for structural TeX (`\begin{...}`, `\frac`, `\sqrt`, etc.) so matrices and tall
/// formulas still render with real math layout.
fn simple_inline_math_text(text: &str) -> Option<String> {
	const COMPLEX: [&str; 12] = ["\\begin{", "\\frac", "\\sqrt", "\\sum", "\\int", "\\prod", "\\lim", "\\matrix", "\\cases", "\\overline", "\\hat", "\\vec"];
	if COMPLEX.iter().any(|cmd| text.contains(cmd)) {
		return None;
	}
	let stripped = text
		.replace("$$", "")
		.replace('$', "")
		.replace("\\%", "%")
		.replace("\\mid", "|")
		.replace("\\cdot", "·")
		.replace("\\times", "×")
		.replace("\\approx", "≈")
		.replace("\\leq", "≤")
		.replace("\\le", "≤")
		.replace("\\geq", "≥")
		.replace("\\ge", "≥")
		.replace("\\neq", "≠")
		.replace("\\ne", "≠")
		.replace("\\neg", "¬")
		.replace("\\rightarrow", "→")
		.replace("\\to", "→")
		.replace("\\pm", "±")
		.replace("\\alpha", "α")
		.replace("\\beta", "β")
		.replace("\\lambda", "λ")
		.replace("\\theta", "θ")
		.replace("\\pi", "π")
		.replace("\\sigma", "σ")
		.replace("\\mu", "μ");
	if stripped.contains('\\') {
		return None;
	}
	Some(stripped.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Words a tool wrote, with any math in them drawn: on one line cut to its room, or wrapping with
/// the math fitted to the card. Plain words carry the places Find lights in them, `lit`.
fn tool_text(name: &str, text: &SharedString, (role, ink, one_line): (Role, Hsla, bool), lit: Vec<(Range<usize>, HighlightStyle)>, window: &mut Window, cx: &mut App) -> AnyElement {
	if is_plain(text) {
		let words = Words::new(text.clone(), role, ink).named("lesson", name).highlighted(lit);
		return if one_line { words.cut() } else { words.wraps() }.into_any_element();
	}
	if !one_line {
		return tool_words("lesson", name, text, (role, ink), window, cx);
	}
	if !has_math(text) {
		return Words::new(text.clone(), role, ink).named("lesson", name).cut().into_any_element();
	}
	if let Some(plain) = simple_inline_math_text(text) {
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
		.h(cx.look().tokens.size.key)
		.px(px(6.))
		.gap(px(6.))
		.child(chevron)
		.child(Words::new("Your thinking", Role::Ui, tokens.text.two).named("lesson", &format!("{thing}-label")))
		.on_click(move |_, _, cx| toggle_page.update(cx, |p, cx| p.toggle_thinking_row(toggle_key.clone(), default_open, cx)));
	let body = open.then(|| {
		let words: AnyElement = if has_math(text) {
			in_role(Role::Body, tokens.text.two, cx)
				.w_full()
				.child(math_line(SharedString::from(format!("{thing}-math")), text.clone()))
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
		v_flex().id(reg(&format!("lesson:{thing}"))).relative().w_full().gap(px(4.)).child(h_flex().w_full().child(trigger)).child(body_el)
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

fn shown_answer(block: &AnsweredBlock, at: usize, ink: Hsla, lit: Vec<(Range<usize>, HighlightStyle)>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let tokens = &cx.look().tokens;
	if block.dont_know {
		return Some(Words::new(gs_core::session::turn_cause::DONT_KNOW, Role::Talk, tokens.text.two).named("lesson", &format!("answered-{at}")).highlighted(lit).into_any_element());
	}
	if let Some(typed) = &block.typed_answer {
		return Some(drawn(typed, ink));
	}
	block.answer_text.as_ref().map(|text| tool_text(&format!("answered-{at}"), text, (Role::Talk, ink, false), lit, window, cx))
}

/// Math typed as an answer, drawn as the writing box's band drew it, on a line of its own; source
/// that cannot be drawn shows as it was typed.
pub(crate) fn drawn(typed: &TypedMath, color: Hsla) -> AnyElement {
	match &typed.laid {
		Some(laid) => div().flex_none().child(Formula::new(laid.clone(), px(MATH_SIZE), color)).into_any_element(),
		None => div().flex_none().text_color(color).child(typed.source.clone()).into_any_element(),
	}
}

/// One open-page step block (`max_w 760px`), optionally headed by its number on the lit glass and
/// step name (`docs/ui-rules.md`).
pub(crate) fn step_block(label: Option<&SharedString>, plan_steps: &[SharedString], content: AnyElement, measure: f32, cx: &App) -> gpui_kit::Div {
	let tokens = &cx.look().tokens;
	let heading = label.map(|label| {
		let step_name = label.as_ref().parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|i| plan_steps.get(i)).cloned();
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
			.child(Words::new(label.clone(), Role::Count, tokens.text.one).named("lesson", &format!("step-number-{label}")));
		h_flex()
			.w_full()
			.items_center()
			.gap(px(12.))
			.pb(px(12.))
			.child(block)
			.children(step_name.map(|name| div().flex_1().min_w_0().child(Words::new(name, Role::Section, tokens.text.two).named("lesson", &format!("step-name-{label}")).wraps())))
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
}
