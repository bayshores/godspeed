//! What the reading column keeps of the learner's side: their own words as a plate at the right,
//! and an answered question with the answer given and, once the teacher has said it, the verdict.
//! A typed math answer is drawn, never shown as its source.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, Pixels, SharedString, TestSupportExt as _, Window, div, px, relative};

use crate::derive::lesson::Verdict;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::math::Formula;
use crate::motion::Travel;
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::pages::lesson::{AnsweredBlock, LessonPage};
use crate::reading::math_line;
use crate::writing::TypedMath;

/// Drawn math beside a line of `Talk`, at its size and a little more.
const MATH_SIZE: f32 = 18.;

/// The learner's words, `at` in the column, as wide as they need up to 82 % of it, on a `.lh-sheet` plate.
pub(crate) fn plate(words: &SharedString, at: usize, space_color: Option<usize>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let plate = sheet(space_color, cx)
		.id(reg(&format!("lesson:plate-{at}")))
		.max_w(relative(0.82))
		.px(px(16.))
		.py(px(10.))
		.child(Words::new(words.clone(), Role::Reading, tokens.text.one).named("lesson", &format!("plate-{at}")).wraps())
		.test_support();
	h_flex().w_full().justify_end().child(plate).into_any_element()
}

/// An answered question on a `.lh-sheet` card: its verdict tag, question line, given answer, right
/// answer when missed, and any saved learner thinking behind a collapsible toggle.
pub(crate) fn answered(page: &Entity<LessonPage>, block: &AnsweredBlock, at: usize, space_color: Option<usize>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let line = in_role(Role::Talk, tokens.text.two, cx).w_full().child(math_line(("lesson-asked", at), block.question.clone()));
	let word = block.verdict.map(|verdict| {
		let (bg, fg) = match verdict {
			Verdict::Right => (tokens.status.right_wash, tokens.status.right),
			Verdict::Wrong => (tokens.status.wrong_wash, tokens.status.wrong),
			Verdict::DidntKnow => (tokens.surface.selected, tokens.text.two),
		};
		div()
			.h(tokens.size.chip)
			.px(px(8.))
			.flex()
			.items_center()
			.rounded(tokens.radius.block)
			.bg(bg)
			.child(Words::new(verdict.word(), Role::Small, fg).named("lesson", &format!("answered-{at}-verdict")).medium())
	});
	// Once judged, "I don't know" is said by its verdict, "Didn't know", alone.
	let shown = (!(block.dont_know && block.verdict.is_some())).then(|| shown_answer(block, at, cx)).flatten();
	let given = h_flex().items_center().flex_wrap().gap(px(10.)).children(word).children(shown);
	let right = block.verdict.filter(|verdict| *verdict != Verdict::Right).and_then(|_| {
		let right_el = if let Some(text) = &block.right_text {
			Words::new(text.clone(), Role::Talk, tokens.text.one).named("lesson", &format!("answered-{at}-right")).into_any_element()
		} else if let Some(typed) = &block.typed_right {
			drawn(typed, tokens.text.one)
		} else {
			return None;
		};
		Some(h_flex().items_center().gap(px(8.)).child(Icon::new(IconName::Check).size(px(14.)).text_color(tokens.status.right)).child(right_el))
	});
	let thinking = block
		.thinking
		.as_ref()
		.map(|text| thinking_row(page, &block.tool_call_id, &format!("answered-thinking-{at}"), text, false, true, cx));
	sheet(space_color, cx)
		.id(reg(&format!("lesson:answered-{at}")))
		.w_full()
		.flex()
		.flex_col()
		.px(px(16.))
		.py(px(12.))
		.gap(px(8.))
		.child(line)
		.child(given)
		.children(right)
		.children(thinking)
		.test_support()
		.into_any_element()
}

/// Unified Quiet "Your thinking" collapsible row shared across earlier answered turns, standalone
/// practice-thinking rows, and the active question in Your turn. Per-row clicks toggle this row;
/// `⌘T` overrides every row in the lesson together.
pub(crate) fn thinking_row(
	page: &Entity<LessonPage>,
	key: &SharedString,
	thing: &str,
	text: &SharedString,
	default_open: bool,
	in_card: bool,
	cx: &App,
) -> AnyElement {
	let open = page.read(cx).is_thinking_open(key.as_ref(), default_open);
	let tokens = &cx.look().tokens;
	let chevron = if open { IconName::ChevronDown } else { IconName::ChevronRight };
	let toggle_page = page.clone();
	let toggle_key = key.clone();
	let trigger = Key::new(ctl("lesson", thing), KeyKind::Flat)
		.h(px(28.))
		.px(px(6.))
		.gap(px(6.))
		.child(Icon::new(chevron).size(px(13.)).text_color(tokens.text.three))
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

	let mut box_el = v_flex().id(reg(&format!("lesson:{thing}"))).w_full().gap(px(4.)).child(h_flex().w_full().child(trigger)).children(body);
	if !in_card {
		box_el = box_el
			.px(px(14.))
			.py(px(10.))
			.rounded(tokens.radius.row)
			.bg(tokens.surface.sheet)
			.border_1()
			.border_color(tokens.surface.border);
	}
	box_el.test_support().into_any_element()
}

fn shown_answer(block: &AnsweredBlock, at: usize, cx: &App) -> Option<AnyElement> {
	let tokens = &cx.look().tokens;
	if block.dont_know {
		return Some(Words::new(gs_core::session::turn_cause::DONT_KNOW, Role::Talk, tokens.text.two).named("lesson", &format!("answered-{at}")).into_any_element());
	}
	if let Some(typed) = &block.typed_answer {
		return Some(drawn(typed, tokens.text.one));
	}
	block.answer_text.as_ref().map(|text| Words::new(text.clone(), Role::Talk, tokens.text.one).named("lesson", &format!("answered-{at}")).into_any_element())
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

/// One open-page step block (`max_w 760px`), optionally headed by its number on a solid space-color
/// block (`#6f9a7e` etc. + `#0c0c0c` ink) and step name (`docs/ui-rules.md`).
pub(crate) fn step_block(label: Option<&SharedString>, plan_steps: &[SharedString], content: AnyElement, (measure, color): (f32, Hsla), cx: &App) -> gpui_kit::Div {
	let tokens = &cx.look().tokens;
	let heading = label.map(|label| {
		let step_name = label.as_ref().parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|i| plan_steps.get(i)).cloned();
		let block = div()
			.h(px(28.))
			.min_w(px(36.))
			.px(px(8.))
			.flex_none()
			.rounded(tokens.radius.block)
			.bg(color)
			.flex()
			.items_center()
			.justify_center()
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
		.h(tokens.size.bar_key)
		.px(px(10.))
		.gap(px(6.))
		.tip("Jump to latest")
		.child(Icon::new(IconName::ArrowDown).size(px(14.)).text_color(tokens.text.one))
		.child(Words::new("Latest", Role::Key, tokens.text.one).named("lesson", "jump-end"))
		.on_click(move |_, _, cx| page.update(cx, LessonPage::jump_to_end));
	h_flex().w_full().flex_none().justify_end().px(side).py(px(4.)).child(key).into_any_element()
}
