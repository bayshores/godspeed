//! What the reading column keeps of the learner's side: their own words as a plate at the right,
//! collapsible 1-line `.lh-well` answered cards with inverse green/red flash (`.lh-flash-right`/
//! `.lh-flash-wrong`), solid verdict chips revealed with 9-step `print_reveal`, and smooth
//! height-glide thinking rows with rotating `PixelIcon::Chevron`.

use std::time::Duration;

use gpui_kit::base::Interpolate as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Hsla, Pixels, SharedString, TestSupportExt as _, Window, div, px, relative};

use crate::derive::learner_files::LearnerFile;
use crate::derive::lesson::Verdict;
use crate::kit::message_files::message_files;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pencil::print_reveal;
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::moves::{Curve, Move};
use crate::math::Formula;
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::motion::{Travel, easing};
use crate::pages::lesson::{AnsweredBlock, LessonPage};
use crate::reading::math_line;
use crate::writing::TypedMath;

/// Drawn math beside a line of `Talk`, at its size and a little more.
const MATH_SIZE: f32 = 18.;
/// Inverse flash duration: holds solid right/wrong for 110 ms, then settles over 110 ms (`globals.css:2844-2859`).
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
/// `.lh-sheet` plate.
pub(crate) fn plate(words: &SharedString, files: &[LearnerFile], at: usize, space_color: Option<usize>, window: &mut Window, cx: &mut App) -> AnyElement {
	let files = message_files("lesson", at, files, window, cx);
	let tokens = &cx.look().tokens;
	let words = (!words.is_empty()).then(|| Words::new(words.clone(), Role::Reading, tokens.text.one).named("lesson", &format!("plate-{at}")).wraps().selectable());
	let plate = sheet(space_color, cx)
		.id(reg(&format!("lesson:plate-{at}")))
		.max_w(relative(0.82))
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

/// Collapsible 1-line `.lh-well` answered question card: solid high-contrast verdict chip revealed
/// with 9-step `print_reveal`, inverse green/red flash on fresh submit, 1-line summary that expands
/// smoothly via `glide`, and saved learner thinking behind a collapsible toggle.
pub(crate) fn answered(page: &Entity<LessonPage>, block: &AnsweredBlock, at: usize, released: Option<Moment>, window: &mut Window, cx: &mut App) -> AnyElement {
	let open_state = window.use_keyed_state(ElementId::Name(format!("answered-open:{}", block.tool_call_id).into()), cx, |_, _| false);
	let open = *open_state.read(cx);

	let flash_tone = match block.verdict {
		Some(Verdict::Right) => Some(cx.look().tokens.status.right),
		Some(Verdict::Wrong) => Some(cx.look().tokens.status.wrong),
		_ => None,
	};
	let flash = match (released, flash_tone) {
		(Some(moment), Some(_)) => {
			let linear = moment.at(Move::ms(FLASH_MS, Curve::Linear), Duration::ZERO, Travel::Place, window, cx);
			flash_share(linear, cx.reduce_motion())
		}
		_ => 0.,
	};

	let (page_well, surface_page, text_one, text_two, status_right, status_wrong, selected, on_main, chip_h) = {
		let t = &cx.look().tokens;
		(t.surface.page_well, t.surface.page, t.text.one, t.text.two, t.status.right, t.status.wrong, t.surface.selected, t.text.on_main, t.size.chip)
	};
	let card_bg = flash_tone.map_or(page_well, |tone| page_well.interpolate(&tone, flash));
	let q_ink = text_two.interpolate(&surface_page, flash);
	let a_ink = text_one.interpolate(&surface_page, flash);

	let verdict_chip = block.verdict.map(|verdict| {
		let (bg, fg) = match verdict {
			Verdict::Right => (status_right, on_main),
			Verdict::Wrong => (status_wrong, on_main),
			Verdict::DidntKnow => (selected, text_two),
		};
		let chip = div()
			.relative()
			.flex_none()
			.h(chip_h)
			.px(px(8.))
			.flex()
			.items_center()
			.child(pixel::notched_backdrop(bg, None))
			.child(Words::new(verdict.word(), Role::Small, fg).named("lesson", &format!("answered-{at}-verdict")).medium())
			.into_any_element();
		print_reveal(&format!("answered-verdict-{at}"), released, 0, chip, window, cx)
	});

	let has_math = block.question.contains('$') || block.question.contains("\\(") || block.question.contains("\\[");
	let summary_question: AnyElement = if open {
		if has_math {
			in_role(Role::Talk, q_ink, cx).w_full().child(math_line(("lesson-asked", at), block.question.clone())).into_any_element()
		} else {
			Words::new(block.question.clone(), Role::Talk, q_ink).named("lesson", &format!("answered-{at}-q")).wraps().into_any_element()
		}
	} else {
		Words::new(block.question.clone(), Role::Ui, q_ink).named("lesson", &format!("answered-{at}-q")).cut().into_any_element()
	};

	let show_given = !(block.dont_know && block.verdict.is_some());
	let compact_answer = (!open && show_given).then(|| summary_answer_text(block)).flatten().map(|text| {
		div().max_w(relative(0.42)).min_w_0().child(Words::new(text, Role::Ui, a_ink).named("lesson", &format!("answered-{at}")).cut())
	});

	let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(if open { 270 } else { 90 }).color(q_ink);
	let toggle_state = open_state.clone();
	let toggle_btn = Key::new(ctl("lesson", &format!("answered-toggle-{at}")), KeyKind::Flat)
		.size(px(26.))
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
		.child(div().flex_1().min_w_0().child(summary_question))
		.children(compact_answer)
		.child(toggle_btn);

	let details = open.then(|| answered_details(block, at, show_given, a_ink, status_right, cx));
	let details_glided = glide(&format!("lesson:answered-details-{at}"), div().w_full().children(details), window, cx);
	let thinking = block
		.thinking
		.as_ref()
		.map(|text| thinking_row(page, &block.tool_call_id, &format!("answered-thinking-{at}"), text, (false, true), window, cx));

	v_flex()
		.id(reg(&format!("lesson:answered-{at}")))
		.relative()
		.w_full()
		.px(px(16.))
		.py(px(10.))
		.gap(px(4.))
		.child(pixel::notched_backdrop(card_bg, None))
		.child(head)
		.child(details_glided)
		.children(thinking)
		.test_support()
		.into_any_element()
}

fn answered_details(block: &AnsweredBlock, at: usize, show_given: bool, a_ink: Hsla, status_right: Hsla, cx: &App) -> AnyElement {
	let given = show_given.then(|| shown_answer(block, at, a_ink, cx)).flatten();
	let right = block.verdict.filter(|verdict| *verdict != Verdict::Right).and_then(|_| {
		let right_el = if let Some(text) = &block.right_text {
			Words::new(text.clone(), Role::Talk, a_ink).named("lesson", &format!("answered-{at}-right")).wraps().into_any_element()
		} else if let Some(typed) = &block.typed_right {
			drawn(typed, a_ink)
		} else {
			return None;
		};
		Some(h_flex().items_center().gap(px(8.)).child(PixelIcon::new(PixelGlyph::Check).color(status_right)).child(div().flex_1().min_w_0().child(right_el)))
	});
	v_flex().w_full().pt(px(6.)).gap(px(8.)).children(given).children(right).into_any_element()
}

fn summary_answer_text(block: &AnsweredBlock) -> Option<SharedString> {
	if block.dont_know {
		return Some(SharedString::from(gs_core::session::turn_cause::DONT_KNOW));
	}
	if let Some(typed) = &block.typed_answer {
		return Some(typed.source.clone());
	}
	block.answer_text.clone()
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
	let trigger = Key::new(ctl("lesson", thing), KeyKind::Flat)
		.h(px(28.))
		.px(px(6.))
		.gap(px(6.))
		.child(chevron)
		.child(Words::new("Your thinking", Role::Ui, tokens.text.two).named("lesson", &format!("{thing}-label")))
		.on_click(move |_, _, cx| toggle_page.update(cx, |p, cx| p.toggle_thinking_row(toggle_key.clone(), default_open, cx)));

	let body = open.then(|| {
		let has_math = text.contains('$') || text.contains("\\(") || text.contains("\\[");
		let words: AnyElement = if has_math {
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
	let body_glided = glide(&format!("lesson:thinking-glide-{thing}"), div().w_full().children(body), window, cx);
	let box_el = if in_card {
		v_flex().id(reg(&format!("lesson:{thing}"))).relative().w_full().gap(px(4.)).child(h_flex().w_full().child(trigger)).child(body_glided)
	} else {
		let well_bg = cx.look().tokens.surface.page_well;
		v_flex()
			.id(reg(&format!("lesson:{thing}")))
			.relative()
			.w_full()
			.px(px(14.))
			.py(px(10.))
			.gap(px(4.))
			.child(pixel::notched_backdrop(well_bg, None))
			.child(h_flex().w_full().child(trigger))
			.child(body_glided)
	};
	box_el.test_support().into_any_element()
}

fn shown_answer(block: &AnsweredBlock, at: usize, ink: Hsla, cx: &App) -> Option<AnyElement> {
	let tokens = &cx.look().tokens;
	if block.dont_know {
		return Some(Words::new(gs_core::session::turn_cause::DONT_KNOW, Role::Talk, tokens.text.two).named("lesson", &format!("answered-{at}")).into_any_element());
	}
	if let Some(typed) = &block.typed_answer {
		return Some(drawn(typed, ink));
	}
	block.answer_text.as_ref().map(|text| Words::new(text.clone(), Role::Talk, ink).named("lesson", &format!("answered-{at}")).wraps().into_any_element())
}

/// Wraps a task card released from Your turn into the reading column: glides in over 220 ms
/// (or appears immediately under reduced motion or when it was already filed on open).
pub(crate) fn filed_card(id: &SharedString, released: Option<Moment>, content: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let Some(moment) = released else {
		return content;
	};
	let moves = cx.look().moves.lesson;
	let opacity = moment.at(moves.turn, Duration::ZERO, Travel::Tone, window, cx);
	let wrapped = div().w_full().opacity(opacity).child(content);
	glide(&format!("lesson:filed-{id}"), wrapped, window, cx)
}

/// Math typed as an answer, drawn as the writing box's band drew it, on a line of its own; source
/// that cannot be drawn shows as it was typed.
pub(crate) fn drawn(typed: &TypedMath, color: Hsla) -> AnyElement {
	match &typed.laid {
		Some(laid) => div().flex_none().child(Formula::new(laid.clone(), px(MATH_SIZE), color)).into_any_element(),
		None => div().flex_none().text_color(color).child(typed.source.clone()).into_any_element(),
	}
}

/// One open-page step block (`max_w 760px`), optionally headed by its number on a notched space-color
/// block (`#6f9a7e` etc. + `#0c0c0c` ink) and step name (`docs/ui-rules.md`).
pub(crate) fn step_block(label: Option<&SharedString>, plan_steps: &[SharedString], content: AnyElement, (measure, color): (f32, Hsla), cx: &App) -> gpui_kit::Div {
	let tokens = &cx.look().tokens;
	let heading = label.map(|label| {
		let step_name = label.as_ref().parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|i| plan_steps.get(i)).cloned();
		let block = div()
			.relative()
			.h(px(28.))
			.min_w(px(36.))
			.px(px(8.))
			.flex_none()
			.flex()
			.items_center()
			.justify_center()
			.child(pixel::notched_backdrop(color, None))
			.child(Words::new(label.clone(), Role::Count, tokens.text.on_space).named("lesson", &format!("step-number-{label}")));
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
pub(crate) fn jump_to_end_row(page: &Entity<LessonPage>, side: Pixels, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let page = page.clone();
	let key = Key::new(ctl("lesson", "jump-end"), KeyKind::Plain)
		.small()
		.tip("Jump to latest")
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(90).color(tokens.text.one))
		.child(Words::new("Latest", Role::Key, tokens.text.one).named("lesson", "jump-end"))
		.on_click(move |_, _, cx| page.update(cx, LessonPage::jump_to_end));
	h_flex().w_full().flex_none().justify_end().px(side).py(px(4.)).child(key).into_any_element()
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
