//! Pure keyboard walking reducer for lesson choice lists (`1`-`9`, Up/Down, Space, Enter,
//! Left/Right confidence), and the keys of the choice rows on screen.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, FocusHandle, Hsla, KeyDownEvent, Pixels, TestSupportExt as _, Window, div, px};

use crate::derive::progress::CONFIDENCE_WORDS;
use crate::kit::focus;
use crate::kit::glass;
use crate::kit::press::{self, Hold};
use crate::kit::pixel;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};
use crate::pages::lesson::{Asking, LessonPage};

const SURE_ONE_ROW: f32 = 240.;

/// Pure keyboard walking state for a choice list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ChoiceKeyState {
	pub(crate) walked: Option<usize>,
}

/// Inputs to `step_choice_keys`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChoiceKeyInput {
	Digit(usize),
	ArrowDown,
	ArrowUp,
	Space,
	Enter,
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
	Rate(usize),
}

/// Steps the 1-5 confidence meter by `dir` (-1 or +1). Unrated starts from the middle level (3).
pub(crate) fn step_confidence(current: Option<usize>, dir: i32) -> usize {
	let base = current.unwrap_or(3) as i32;
	(base + dir).clamp(1, 5) as usize
}

/// Pure keyboard reducer for choice lists and confidence arrows.
#[expect(clippy::too_many_arguments, reason = "pure reducer taking the full keyboard context without side effects")]
pub(crate) fn step_choice_keys(
	state: &mut ChoiceKeyState,
	input: ChoiceKeyInput,
	count: usize,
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
		key if key.len() == 1 => {
			let b = key.as_bytes()[0];
			b.is_ascii_digit().then(|| (b - b'0') as usize).filter(|n| (1..=9).contains(n)).map(ChoiceKeyInput::Digit)
		}
		_ => None,
	}
}

/// The keys of the `count` choice rows whose controls are named `thing-<n>`.
pub(super) fn row_focuses(thing: &str, count: usize, window: &mut Window, cx: &mut App) -> Vec<FocusHandle> {
	(0..count).map(|at| focus::handle(&ctl("lesson", &format!("{thing}-{at}")), window, cx)).collect()
}

/// The choice keys while one of `rows` has the keys. They start from that row and take the keys to
/// the row walked to, so the row Space and Enter act on is always the one with the ring. Heard on
/// the way down, before the row takes Enter as its own press. Space stays that press.
pub(super) fn row_keys(page: Entity<LessonPage>, rows: Vec<FocusHandle>) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
	move |event, window, cx| {
		let Some(input) = parse_choice_key(event).filter(|input| *input != ChoiceKeyInput::Space) else { return };
		let Some(at) = rows.iter().position(|row| row.is_focused(window)) else { return };
		if !page.update(cx, |page, cx| page.handle_choice_key(input, Some(at), cx)) {
			return;
		}
		cx.stop_propagation();
		if let Some(row) = page.read(cx).walked_choice().and_then(|walked| rows.get(walked)) {
			row.focus(window, cx);
		}
	}
}

/// Confidence 1-5 picker shown in `Stuck?`'s slot once a choice is picked.
pub(super) fn how_sure(page: &Entity<LessonPage>, asking: &Asking, width: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let shown = !asking.picked_all.is_empty();
	let target = if shown { 1. } else { 0. };
	let share = motion::to("lesson:how-sure", target, cx.look().moves.lesson.turn, Travel::Tone, window, cx);
	let risen = motion::to("lesson:how-sure-rise", target, cx.look().moves.lesson.turn, Travel::Place, window, cx);
	let blocks: Vec<AnyElement> = if shown { (1..=5).map(|level| sure_block(page, asking, level, window, cx)).collect() } else { Vec::new() };
	let tokens = &cx.look().tokens;
	let content = shown.then(|| {
		let word = asking.sure.map(|sure| Words::new(CONFIDENCE_WORDS[sure - 1], Role::Ui, tokens.text.two).named("lesson", "sure-word"));
		let label = Words::new("How sure?", Role::Ui, tokens.text.two).named("lesson", "how-sure");
		let rating = h_flex().items_center().gap(px(8.)).child(h_flex().flex_none().gap(px(4.)).children(blocks)).children(word);
		let rows = if width >= px(SURE_ONE_ROW) {
			h_flex().flex_wrap().items_center().gap(px(10.)).child(label).child(rating)
		} else {
			v_flex().gap(px(6.)).child(label).child(rating)
		};
		rows.pt(px(2. * (1. - risen))).opacity(share)
	});
	// The enclosing in-stream check card owns the shared `glide("check:{tool_call_id}")` box, so
	// `how_sure` avoids a nested glider that would fight the card's height transition.
	div().flex_none().children(content).into_any_element()
}

fn sure_block(page: &Entity<LessonPage>, asking: &Asking, level: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let lit = asking.sure.is_some_and(|sure| level <= sure);
	let (fill, key_h, block_radius): (Hsla, _, _) = {
		let tokens = &cx.look().tokens;
		(if lit { tokens.text.one } else { tokens.surface.border }, tokens.size.key, tokens.radius.block)
	};
	let id = ctl("lesson", &format!("sure-{level}"));
	if asking.sent.is_some() {
		let block = div().relative().w(px(28.)).h(px(16.)).child(pixel::notched_backdrop(fill, None));
		return div().id(reg(&format!("lesson:sure-{level}"))).child(block).test_support().into_any_element();
	}
	// Held, a lit block steps toward the glass and a dim one takes the press's white.
	let hold = Hold::new(&id, window, cx);
	let held = hold.amount(window, cx);
	let shown = if lit { press::solid_step(fill, held, cx) } else { press::pressed_fill(fill, fill, held, cx) };
	let block = div().relative().w(px(28.)).h(px(16.)).child(pixel::notched_backdrop(shown, None));
	let block = glass::scaled(block, press::scale(held, cx));
	let (page, tip) = (page.clone(), format!("{level}, {}", CONFIDENCE_WORDS[level - 1]));
	let aria_label = tip.clone();
	let toggled = if lit { gpui_kit::Toggled::True } else { gpui_kit::Toggled::False };
	let key = div()
		.id(id.clone())
		.role(gpui_kit::Role::Button)
		.aria_label(aria_label)
		.aria_toggled(toggled)
		.h(key_h)
		.flex()
		.items_center()
		.cursor_pointer()
		.child(block)
		.tooltip(move |window, cx| crate::kit::words::tip(tip.clone(), window, cx))
		.on_click(move |_, _, cx| page.update(cx, |page, cx| page.rate(level, cx)))
		.test_support();
	focus::take(hold.wire(key), &id, block_radius, window, cx).into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn choice_keys_walk_toggle_submit_and_step_confidence() {
		let mut state = ChoiceKeyState::default();
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::Space, 4, false, false, false, true, false, None), ChoiceKeyEffect::None, "plain space before walk keeps scrolling");
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::Digit(2), 4, false, false, false, true, false, None), ChoiceKeyEffect::Toggle(1));
		assert_eq!(state.walked, Some(1));
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::ArrowDown, 4, false, false, true, true, true, None), ChoiceKeyEffect::Walk(2));
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::ArrowDown, 4, false, false, true, true, true, None), ChoiceKeyEffect::Walk(3));
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::ArrowDown, 4, false, false, true, true, true, None), ChoiceKeyEffect::Walk(3), "clamped at last row");
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::Space, 4, false, false, true, true, true, None), ChoiceKeyEffect::Toggle(3));
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::ArrowRight, 4, false, false, true, true, true, None), ChoiceKeyEffect::Rate(4));
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::ArrowLeft, 4, false, false, true, true, true, Some(4)), ChoiceKeyEffect::Rate(3));
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::Enter, 4, false, false, true, true, true, Some(3)), ChoiceKeyEffect::Submit);
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::Digit(1), 4, true, false, true, true, true, Some(3)), ChoiceKeyEffect::None, "keys ignored in text fields");
		assert_eq!(step_choice_keys(&mut state, ChoiceKeyInput::Digit(1), 4, false, true, true, true, true, Some(3)), ChoiceKeyEffect::None, "modified keys ignored");
	}

	#[test]
	fn step_confidence_starts_from_middle_and_clamps() {
		assert_eq!(step_confidence(None, 1), 4);
		assert_eq!(step_confidence(None, -1), 2);
		assert_eq!(step_confidence(Some(1), -1), 1);
		assert_eq!(step_confidence(Some(5), 1), 5);
	}
}
