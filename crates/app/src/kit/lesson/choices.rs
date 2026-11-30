//! Answer controls in Your turn: single-select and multi-select choice rows with keyboard walking
//! (`1`-`9`, Up/Down, Space, Enter, Tab, Left/Right confidence), "How sure?" 1-5 picker, verdict
//! washes, plus dispatch to the code editor (`code_question`) and From earlier (`review`) cards.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, KeyDownEvent, Pixels, TestSupportExt as _, Window, div, px};

use super::{code_question, review};
use crate::derive::lesson::{Verdict, answer_was, letter};
use crate::derive::progress::CONFIDENCE_WORDS;
use crate::kit::focus;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel, glide::glide};
use crate::pages::lesson::{Answer, Asking, LessonPage};
use crate::reading::math_line;

/// The least width a choice takes beside the others; narrower, the four make a two by two grid.
const SIDE_BY_SIDE: f32 = 150.;
const APART: f32 = 8.;
/// The least width of a row that holds the verdict's word at its end; narrower, the word sits under
/// the choice's words.
const WORD_BESIDE: f32 = 300.;
/// Stagger delay between choice rows rising into view.
const ROW_STAGGER_MS: u64 = 45;
/// The room "How sure?", its blocks and the widest level's word take in one row; narrower, the
/// label sits on its own line above the blocks.
const SURE_ONE_ROW: f32 = 372.;
/// The room held for the level's word, so picking a level moves nothing.
const SURE_WORD: f32 = 116.;

/// How a choice row is drawn once the answer is sent.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
	None,
	Right,
	Wrong,
}

/// Pure keyboard walking state for a choice list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ChoiceKeyState {
	pub(crate) walked: Option<usize>,
}

/// Inputs to `step_choice_keys`, mirroring `use-choice-keys.ts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChoiceKeyInput {
	Digit(usize),
	ArrowDown,
	ArrowUp,
	Space,
	Enter,
	Tab,
	ArrowLeft,
	ArrowRight,
}

/// Action produced by `step_choice_keys`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChoiceKeyEffect {
	None,
	Walk(usize),
	Toggle(usize),
	Submit,
	LeaveRows,
	Rate(usize),
}

/// Steps the 1-5 confidence meter by `dir` (-1 or +1). Unrated starts from the middle level (3),
/// matching `stepConfidence` in `question-dock-state.ts`.
pub(crate) fn step_confidence(current: Option<usize>, dir: i32) -> usize {
	let base = current.unwrap_or(3) as i32;
	(base + dir).clamp(1, 5) as usize
}

/// Pure keyboard reducer for choice lists, matching `use-choice-keys.ts` and confidence arrows.
#[expect(clippy::too_many_arguments, reason = "pure reducer taking the full keyboard context without side effects")]
pub(crate) fn step_choice_keys(
	state: &mut ChoiceKeyState,
	input: ChoiceKeyInput,
	count: usize,
	in_rows: bool,
	in_text_field: bool,
	has_modifier: bool,
	can_submit: bool,
	show_confidence: bool,
	has_pick: bool,
	sure: Option<usize>,
) -> ChoiceKeyEffect {
	if count == 0 || has_modifier {
		return ChoiceKeyEffect::None;
	}
	if matches!(input, ChoiceKeyInput::Tab) {
		if in_rows {
			return ChoiceKeyEffect::LeaveRows;
		}
		if !in_text_field {
			let next = state.walked.unwrap_or(0).min(count - 1);
			state.walked = Some(next);
			return ChoiceKeyEffect::Walk(next);
		}
		return ChoiceKeyEffect::None;
	}
	if in_text_field {
		return ChoiceKeyEffect::None;
	}
	match input {
		ChoiceKeyInput::Digit(n) if (1..=count).contains(&n) => {
			let idx = n - 1;
			state.walked = Some(idx);
			ChoiceKeyEffect::Toggle(idx)
		}
		ChoiceKeyInput::ArrowDown => {
			let next = state.walked.map_or(0, |w| (w + 1).min(count - 1));
			state.walked = Some(next);
			ChoiceKeyEffect::Walk(next)
		}
		ChoiceKeyInput::ArrowUp => {
			let next = state.walked.map_or(count - 1, |w| w.saturating_sub(1));
			state.walked = Some(next);
			ChoiceKeyEffect::Walk(next)
		}
		ChoiceKeyInput::Space => match state.walked {
			Some(idx) if idx < count => ChoiceKeyEffect::Toggle(idx),
			_ => ChoiceKeyEffect::None,
		},
		ChoiceKeyInput::Enter => {
			if state.walked.is_some() && can_submit {
				ChoiceKeyEffect::Submit
			} else {
				ChoiceKeyEffect::None
			}
		}
		ChoiceKeyInput::ArrowLeft if show_confidence && has_pick => ChoiceKeyEffect::Rate(step_confidence(sure, -1)),
		ChoiceKeyInput::ArrowRight if show_confidence && has_pick => ChoiceKeyEffect::Rate(step_confidence(sure, 1)),
		_ => ChoiceKeyEffect::None,
	}
}

/// Parses a GPUI `KeyDownEvent` into a `ChoiceKeyInput` when unmodified.
pub(crate) fn parse_choice_key(event: &KeyDownEvent) -> Option<ChoiceKeyInput> {
	let m = &event.keystroke.modifiers;
	if m.platform || m.control || m.alt || m.shift {
		return None;
	}
	match event.keystroke.key.as_str() {
		"down" => Some(ChoiceKeyInput::ArrowDown),
		"up" => Some(ChoiceKeyInput::ArrowUp),
		"left" => Some(ChoiceKeyInput::ArrowLeft),
		"right" => Some(ChoiceKeyInput::ArrowRight),
		"space" => Some(ChoiceKeyInput::Space),
		"enter" => Some(ChoiceKeyInput::Enter),
		"tab" => Some(ChoiceKeyInput::Tab),
		key if key.len() == 1 => {
			let b = key.as_bytes()[0];
			b.is_ascii_digit().then(|| (b - b'0') as usize).filter(|n| (1..=9).contains(n)).map(ChoiceKeyInput::Digit)
		}
		_ => None,
	}
}

/// Draws the answer control above the writing box for `asking`: code editor, settled From earlier
/// card, or single/multi-select choices with optional "How sure?" and verdict lines.
pub(crate) fn choices(page: &Entity<LessonPage>, asking: &Asking, busy: bool, width: Pixels, space_color: Option<usize>, window: &mut Window, cx: &mut App) -> AnyElement {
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
			let delay = Duration::from_millis(ROW_STAGGER_MS * at as u64);
			let (rise_alpha, rise_place) = opened.map_or((1., 1.), |m| (m.at(moves.turn, delay, Travel::Tone, window, cx), m.at(moves.turn, delay, Travel::Place, window, cx)));
			let desc = asking.question.option_description(at).map(AsRef::as_ref);
			let walked = open && asking.walked == Some(at);
			let inner = row(page, at, option.label.as_ref(), desc, (picked, multi, open, walked), (mark, judged.map(|(_, moment)| moment), beside, space_color), window, cx);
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
	let thinking = thinking_note(page, asking, cx);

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

fn thinking_note(page: &Entity<LessonPage>, asking: &Asking, cx: &App) -> Option<AnyElement> {
	let note = asking.thinking_sent.as_ref()?;
	Some(super::record::thinking_row(page, &asking.question.tool_call_id, "thinking-note", note, false, true, cx))
}

#[expect(clippy::too_many_arguments, reason = "a row's place, words and state are all it is drawn from")]
fn row(
	page: &Entity<LessonPage>,
	at: usize,
	label: &str,
	description: Option<&str>,
	(picked, multi, open, walked): (bool, bool, bool, bool),
	(mark, judged, beside, space_color): (Mark, Option<Moment>, bool, Option<usize>),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let thing = format!("choice-{at}");
	let moves = cx.look().moves.lesson;
	let tokens = &cx.look().tokens;
	let on_ink = open && picked;
	let (shown, slid) = judged.map_or((1., 1.), |j| (j.at(moves.verdict, Duration::ZERO, Travel::Tone, window, cx), j.at(moves.verdict, Duration::ZERO, Travel::Place, window, cx)));
	let mark_ink = if on_ink { tokens.text.on_main } else { tokens.text.two };
	let text_ink = if on_ink {
		tokens.text.on_main
	} else if !open && !picked && mark == Mark::None {
		tokens.text.two
	} else {
		tokens.text.one
	};
	let desc_ink = if on_ink { tokens.text.on_main.opacity(0.78) } else { tokens.text.two };
	let lead_mark: AnyElement = match mark {
		Mark::None if multi && picked && open => Icon::new(IconName::Check).size(px(14.)).text_color(mark_ink).into_any_element(),
		Mark::None => Words::new(letter(at).to_string(), Role::Count, mark_ink).named("lesson", &format!("{thing}-letter")).into_any_element(),
		Mark::Right => div().opacity(shown).child(Icon::new(IconName::Check).size(px(14.)).text_color(tokens.status.right)).into_any_element(),
		Mark::Wrong => div().opacity(shown).child(Icon::new(IconName::Close).size(px(14.)).text_color(tokens.status.wrong)).into_any_element(),
	};
	let lead = div().w(px(20.)).flex_none().flex().items_center().justify_center().child(lead_mark);
	let has_math = label.contains('$') || label.contains("\\(") || label.contains("\\[");
	let label_el: AnyElement = if has_math {
		in_role(Role::Talk, text_ink, cx).child(math_line(("lesson-choice", at), label.to_owned())).into_any_element()
	} else {
		Words::new(label.to_owned(), Role::Talk, text_ink).named("lesson", &thing).wraps().into_any_element()
	};
	let desc_el = description.map(|d| Words::new(d.to_owned(), Role::Body, desc_ink).named("lesson", &format!("{thing}-desc")).wraps());
	let word = (picked && mark != Mark::None).then(|| choice_verdict(&thing, mark, slid, shown, cx));
	let (words, word) = if beside {
		(v_flex().flex_1().min_w_0().gap(px(2.)).child(label_el).children(desc_el), word)
	} else {
		(v_flex().flex_1().min_w_0().gap(px(2.)).child(label_el).children(desc_el).children(word), None)
	};
	let parts: Vec<AnyElement> = [lead.into_any_element(), words.into_any_element()].into_iter().chain(word.map(IntoElement::into_any_element)).collect();
	if open {
		let page = page.clone();
		let mut key = Key::new(ctl("lesson", &thing), KeyKind::Flat)
			.selected(picked)
			.w_full()
			.min_h(px(56.))
			.px(px(16.))
			.py(px(14.))
			.gap(px(12.))
			.corner(tokens.radius.raised)
			.children(parts)
			.on_click(move |_, _, cx| page.update(cx, |page, cx| page.pick(at, cx)));
		if picked {
			key = key.fill(tokens.text.one);
			return div()
				.w_full()
				.flex_1()
				.flex()
				.flex_col()
				.rounded(tokens.radius.raised)
				.border_1()
				.border_color(tokens.text.one)
				.child(key.flex_1())
				.into_any_element();
		}
		let plate = sheet(space_color, cx)
			.w_full()
			.flex_1()
			.flex()
			.flex_col()
			.when(walked, |el| el.border_2().border_color(tokens.text.three))
			.child(key.flex_1());
		return plate.into_any_element();
	}
	let wash = match mark {
		Mark::Right => tokens.status.right_wash,
		Mark::Wrong => tokens.status.wrong_wash,
		Mark::None if picked => tokens.surface.selected,
		Mark::None => tokens.surface.sheet,
	};
	let fill = window.with_element_namespace(ctl("lesson", &thing), |window| motion::to("wash", wash, moves.verdict, Travel::Tone, window, cx));
	sheet(space_color, cx)
		.id(reg(&format!("lesson:{thing}")))
		.w_full()
		.flex_1()
		.flex()
		.items_center()
		.min_h(px(56.))
		.px(px(16.))
		.py(px(14.))
		.gap(px(12.))
		.bg(fill)
		.children(parts)
		.test_support()
		.into_any_element()
}

fn choice_verdict(thing: &str, mark: Mark, slid: f32, shown: f32, cx: &App) -> gpui_kit::Div {
	let tokens = &cx.look().tokens;
	let (said, bg, fg) = if mark == Mark::Right {
		(Verdict::Right.word(), tokens.status.right_wash, tokens.status.right)
	} else {
		(Verdict::Wrong.word(), tokens.status.wrong_wash, tokens.status.wrong)
	};
	div()
		.flex_none()
		.ml(px(4. * (1. - slid)))
		.opacity(shown)
		.h(tokens.size.chip)
		.px(px(8.))
		.rounded(tokens.radius.block)
		.bg(bg)
		.flex()
		.items_center()
		.child(Words::new(said, Role::Small, fg).named("lesson", &format!("{thing}-verdict")).medium())
}

fn how_sure(page: &Entity<LessonPage>, asking: &Asking, width: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let shown = !asking.picked_all.is_empty();
	let target = if shown { 1. } else { 0. };
	let share = motion::to("lesson:how-sure", target, cx.look().moves.lesson.turn, Travel::Tone, window, cx);
	let risen = motion::to("lesson:how-sure-rise", target, cx.look().moves.lesson.turn, Travel::Place, window, cx);
	let blocks: Vec<AnyElement> = if shown { (1..=5).map(|level| sure_block(page, asking, level, window, cx)).collect() } else { Vec::new() };
	let tokens = &cx.look().tokens;
	let content = shown.then(|| {
		let word = asking.sure.map(|sure| Words::new(CONFIDENCE_WORDS[sure - 1], Role::Body, tokens.text.two).named("lesson", "sure-word"));
		let label = Words::new("How sure?", Role::Body, tokens.text.two).named("lesson", "how-sure");
		let rating = h_flex().gap(px(12.)).child(h_flex().flex_none().gap(px(4.)).children(blocks)).child(div().w(px(SURE_WORD)).flex_none().children(word));
		let rows = if width >= px(SURE_ONE_ROW) { h_flex().gap(px(12.)).child(label).child(rating) } else { v_flex().gap(px(8.)).child(label).child(rating) };
		rows.pt(px(4. + 4. * (1. - risen))).opacity(share)
	});
	glide("lesson:how-sure", div().w_full().children(content), window, cx)
}

fn sure_block(page: &Entity<LessonPage>, asking: &Asking, level: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let lit = asking.sure.is_some_and(|sure| level <= sure);
	let fill: Hsla = if lit { tokens.text.one } else { tokens.surface.border };
	let block = div().w(px(28.)).h(px(16.)).rounded(tokens.radius.block).bg(fill);
	let id = ctl("lesson", &format!("sure-{level}"));
	if asking.sent.is_some() {
		return div().id(reg(&format!("lesson:sure-{level}"))).child(block).test_support().into_any_element();
	}
	let (page, tip) = (page.clone(), format!("{level}, {}", CONFIDENCE_WORDS[level - 1]));
	let key = div()
		.id(id.clone())
		.cursor_pointer()
		.child(block)
		.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
		.on_click(move |_, _, cx| page.update(cx, |page, cx| page.rate(level, cx)))
		.test_support();
	focus::take(key, &id, tokens.radius.block, window, cx).into_any_element()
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
	fn choice_keys_walk_toggle_submit_tab_and_step_confidence() {
		let mut state = ChoiceKeyState::default();
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::Space, 4, false, false, false, false, true, false, None), ChoiceKeyEffect::None, "plain space before walk keeps scrolling");
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::Digit(2), 4, false, false, false, false, true, false, None), ChoiceKeyEffect::Toggle(1));
		assert_eq!(state.walked, Some(1));
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::ArrowDown, 4, true, false, false, true, true, true, None), ChoiceKeyEffect::Walk(2));
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::ArrowDown, 4, true, false, false, true, true, true, None), ChoiceKeyEffect::Walk(3));
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::ArrowDown, 4, true, false, false, true, true, true, None), ChoiceKeyEffect::Walk(3), "clamped at last row");
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::Space, 4, true, false, false, true, true, true, None), ChoiceKeyEffect::Toggle(3));
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::ArrowRight, 4, true, false, false, true, true, true, None), ChoiceKeyEffect::Rate(4));
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::ArrowLeft, 4, true, false, false, true, true, true, Some(4)), ChoiceKeyEffect::Rate(3));
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::Enter, 4, true, false, false, true, true, true, Some(3)), ChoiceKeyEffect::Submit);
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::Tab, 4, true, false, false, true, true, true, Some(3)), ChoiceKeyEffect::LeaveRows);
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::Digit(1), 4, false, true, false, true, true, true, Some(3)), ChoiceKeyEffect::None, "keys ignored in text fields");
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::Digit(1), 4, true, false, true, true, true, true, Some(3)), ChoiceKeyEffect::None, "modified keys ignored");
	}

	#[test]
	fn step_confidence_starts_from_middle_and_clamps() {
		assert_eq!(step_confidence(None, 1), 4);
		assert_eq!(step_confidence(None, -1), 2);
		assert_eq!(step_confidence(Some(1), -1), 1);
		assert_eq!(step_confidence(Some(5), 1), 5);
	}
}
