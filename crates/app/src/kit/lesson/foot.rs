//! The lesson's foot: the always-chat writing row with Ideas at its left,
//! model picker, Stop while the teacher works, the line that marks the lesson's end, the Next key
//! after a problem given up or a failed start, and ONE Send key (`ctl:lesson:send`) that always
//! emits `ChatInput::Text` (or mid-turn steer) and never grades a check card. A chat in no space
//! has, in its place, the key that moves it into one.

use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, Window, div, px};
use gs_core::contracts::ideas::{IdeaOn, IdeaPick};

use super::turn::TurnParts;
use crate::kit::ideas_card::{IdeasSpec, OnAsk, ideas_card};
use crate::kit::model_key::{ModelKeySpec, model_key};
use crate::kit::pencil::print_reveal;
use crate::kit::words::{Role, Words};
use crate::kit::writing_row::{Failure, KEYS_GAP, RowKey, WritingRow, send_key, space_row_key, writing_row};
use crate::look::ActiveLook as _;
use crate::motion::glide::comes_and_goes;
use crate::motion::swap::Swap;
use crate::motion::{self, Travel};
use crate::pages::lesson::{LessonPage, Waits};
use crate::pages::lesson_next::NextKey;
use crate::derive::lesson::LAST_TOPIC;
use crate::pages::lesson_state::LessonDialogKind;
use crate::derive::lesson_box::{BoxAction, BrightKey};

const PAGE: &str = "lesson";
/// Said at the foot of a chat in no space, beside the key that moves it.
const READ_ONLY_LINE: &str = "This chat is read-only.";
/// The key that moves a chat in no space into one, in its foot and its More menu.
pub(super) const MOVE_TO_A_SPACE: &str = "Move to a space";

/// The writing row at the lesson's foot.
pub(crate) fn foot(parts: &TurnParts, window: &mut Window, cx: &mut App) -> AnyElement {
	if parts.unsorted {
		return unsorted_foot(parts, window, cx);
	}
	let next = match parts.waits {
		Waits::Nothing(next) => next.as_ref(),
		_ => None,
	};
	let ideas = {
		let (page, (facts, chat)) = (parts.page.clone(), parts.ideas);
		let on_ask: OnAsk = Rc::new(move |pick: IdeaPick, on: IdeaOn, _: SharedString, cx: &mut App| page.update(cx, |page, cx| page.send_idea(pick, on, cx)));
		// While the teacher works it waits, inactive in its place, so the keys beside it never move.
		let spec = IdeasSpec { page: PAGE, facts: facts.clone(), chat: Some(chat.clone()), writing: parts.writing.clone(), frame: parts.frame.clone(), on_ask, off: parts.view.busy };
		ideas_card(spec, window, cx)
	};

	// A key that changes its words swaps them.
	let shown = next.filter(|_| !parts.view.busy).cloned();
	let swap = window.use_keyed_state("lesson:next-swap", cx, |_, _| Swap::new(shown.clone()));
	let moves = cx.look().moves.next;
	let drawn = swap.update(cx, |swap, cx| {
		if swap.shown().is_some() && shown.is_some() && *swap.shown() != shown {
			swap.swap_to(shown.clone(), cx);
		} else {
			swap.renew(shown.clone());
		}
		swap.drawn(moves, window, cx)
	});

	let mut trailing = Vec::new();
	// The end line fades as the teacher starts and ends a turn; what stands after it holds still.
	let ending = parts.at_end && !parts.view.busy;
	let end_shown = window.with_element_namespace("lesson:end-line", |window| motion::to("shown", if ending { 1. } else { 0. }, cx.look().moves.key, Travel::Tone, window, cx));
	if end_shown > 0. && parts.at_end {
		let line = div().flex_shrink(1.).min_w_0().opacity(end_shown).child(end_line(parts, window, cx));
		trailing.push(if ending { line } else { motion::inert(line) }.into_any_element());
	}
	trailing.extend(foot_model_key(parts, window, cx));
	let page = parts.page.clone();
	let stop = space_row_key(PAGE, RowKey { thing: "stop", words: "Stop".into(), bright: false, off: false, on_press: Rc::new(move |_, cx| page.update(cx, LessonPage::stop)) }, parts.space_color, window, cx);
	trailing.extend(comes_and_goes("lesson:stop", parts.view.busy, KEYS_GAP, stop, window, cx));
	// Going as the teacher starts, Next keeps the words it last had.
	let kept = window.use_keyed_state("lesson:next-kept", cx, |_, _| None::<NextKey>);
	if let Some(next) = &drawn.content {
		kept.update(cx, |kept, _| *kept = Some(next.clone()));
	}
	if let Some(next) = drawn.content.clone().or_else(|| kept.read(cx).clone()) {
		let page = parts.page.clone();
		let made = space_row_key(
			PAGE,
			RowKey {
				thing: "next",
				words: next.words(),
				bright: parts.view.bright == BrightKey::Continue,
				off: false,
				on_press: Rc::new(move |_, cx| page.update(cx, |page, cx| page.press(BoxAction::Next, cx))),
			},
			parts.space_color,
			window,
			cx,
		);
		let made = div().flex_none().relative().left(drawn.off.0).top(drawn.off.1).opacity(drawn.opacity).child(made);
		trailing.extend(comes_and_goes("lesson:next", drawn.content.is_some() && !parts.view.busy, KEYS_GAP, made, window, cx));
	}
	let send_page = parts.page.clone();
	trailing.push(send_key(
		PAGE,
		RowKey {
			thing: "send",
			words: "Send".into(),
			bright: parts.view.bright == BrightKey::Send,
			off: !parts.view.can_send,
			on_press: Rc::new(move |_, cx| send_page.update(cx, |page, cx| page.press(BoxAction::Send, cx))),
		},
		parts.view.nothing_to_send,
		parts.space_color,
		window,
		cx,
	));

	let failure = parts.failure.filter(|_| !parts.view.busy).map(|sentence| {
		let page = parts.page.clone();
		let retry = RowKey {
			thing: "retry",
			words: "Try again".into(),
			bright: parts.view.bright == BrightKey::Retry,
			off: false,
			on_press: Rc::new(move |_, cx| page.update(cx, LessonPage::retry)),
		};
		Failure { sentence: sentence.clone(), retry: Some(retry) }
	});
	writing_row(
		WritingRow { page: PAGE, writing: parts.writing.clone(), leading: ideas, trailing, failure, dim: false, allow_one_row: parts.width >= px(520.), framed: 1. },
		window,
		cx,
	)
}

/// A chat in no space reads as it was; to go on with it the learner first moves it into a space.
fn unsorted_foot(parts: &TurnParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let page = parts.page.clone();
	let move_key = RowKey {
		thing: "move-to-space",
		words: MOVE_TO_A_SPACE.into(),
		bright: true,
		off: false,
		on_press: Rc::new(move |window, cx| page.update(cx, |page, cx| page.open_dialog(LessonDialogKind::MoveSpace { picked: None }, window, cx))),
	};
	let line = Words::new(READ_ONLY_LINE, Role::Ui, cx.look().tokens.text.two).named(PAGE, "read-only-line").wraps();
	h_flex()
		.w_full()
		.gap(px(12.))
		.items_center()
		.child(div().flex_1().min_w_0().child(line))
		.child(div().flex_none().child(space_row_key(PAGE, move_key, parts.space_color, window, cx)))
		.into_any_element()
}

fn foot_model_key(parts: &TurnParts, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let page_model = parts.page.clone();
	let page_effort = parts.page.clone();
	model_key(
		ModelKeySpec {
			page: PAGE,
			models: parts.models,
			current_model: parts.current_model,
			current_effort: parts.current_effort,
			on_pick_model: Rc::new(move |next, _, cx| page_model.update(cx, |page, cx| page.pick_model(next, cx))),
			on_pick_effort: Rc::new(move |level, _, cx| page_effort.update(cx, |page, cx| page.pick_effort(level, cx))),
		},
		window,
		cx,
	)
}

/// The line that marks the lesson's end, beside the keys. It prints in when the end arrives.
fn end_line(parts: &TurnParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let words = Words::new(LAST_TOPIC, Role::Ui, cx.look().tokens.text.two).named(PAGE, "end-line").wraps().into_any_element();
	div().flex_shrink(1.).min_w_0().child(print_reveal("lesson:complete-line", parts.changed, 0, words, window, cx)).into_any_element()
}
