//! The lesson's foot: the always-chat writing row with Ideas at its left (`Teach me this` first),
//! model picker, Stop while the teacher works, optional non-checkpoint Next key, and ONE Send key
//! (`ctl:lesson:send`) that always emits `ChatInput::Text` (or mid-turn steer) and never grades a
//! check card.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, Window, div, px};

use super::turn::TurnParts;
use crate::derive::ideas::{Idea, IdeaGroup};
use crate::derive::lesson::{idea_words, is_warm_up, open_problem_name};
use crate::kit::ideas_card::ideas_card;
use crate::kit::model_key::{ModelKeySpec, model_key};
use crate::kit::pencil::print_reveal;
use crate::kit::words::{Role, Words};
use crate::kit::writing_row::{Failure, RowKey, WritingRow, space_row_key, writing_row};
use crate::look::ActiveLook as _;
use crate::motion::swap::Swap;
use crate::pages::lesson::{LessonPage, Waits};
use crate::pages::lesson_next::NextKey;
use crate::pages::lesson_state::{BoxAction, BrightKey, TRY_ASKING};

const PAGE: &str = "lesson";

/// The writing row at the lesson's foot.
pub(crate) fn foot(parts: &TurnParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let next = match parts.waits {
		Waits::Nothing(next) if !parts.has_checkpoint => next.as_ref(),
		_ => None,
	};
	let ideas = (!parts.view.busy).then(|| foot_ideas_card(parts, window, cx));

	// Continue becoming Next problem swaps its words, and the line with them.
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
	if let Some(next) = &drawn.content {
		trailing.extend(next_line(next, parts, window, cx).map(|line| div().relative().left(drawn.off.0).top(drawn.off.1).opacity(drawn.opacity).flex_shrink(1.).min_w_0().child(line).into_any_element()));
	}
	trailing.extend(foot_model_key(parts, window, cx));
	if parts.view.busy {
		let page = parts.page.clone();
		trailing.push(space_row_key(PAGE, RowKey { thing: "stop", words: "Stop".into(), bright: false, off: false, on_press: Rc::new(move |_, cx| page.update(cx, LessonPage::stop)) }, parts.space_color, window, cx));
	}
	if !parts.view.busy
		&& let Some(next) = &drawn.content
	{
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
		trailing.push(div().flex_none().relative().left(drawn.off.0).top(drawn.off.1).opacity(drawn.opacity).child(made).into_any_element());
	}
	let send_page = parts.page.clone();
	trailing.push(space_row_key(
		PAGE,
		RowKey {
			thing: "send",
			words: "Send".into(),
			bright: parts.view.bright == BrightKey::Send,
			off: !parts.view.can_send,
			on_press: Rc::new(move |_, cx| send_page.update(cx, |page, cx| page.press(BoxAction::Send, cx))),
		},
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

fn foot_ideas_card(parts: &TurnParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let page = parts.page.clone();
	let group = IdeaGroup { name: "Try asking".into(), ideas: TRY_ASKING.iter().map(|line| Idea { line: (*line).into(), needs: None }).collect() };
	let pick = Rc::new(move |line: SharedString, _: &mut Window, cx: &mut App| {
		page.update(cx, |page, cx| {
			let open = page.homework.open_problem.as_ref().map(|problem| open_problem_name(problem.number.as_deref(), is_warm_up(problem.number.as_deref(), page.has_problem_list())));
			page.say(idea_words(&line, open.as_deref()).into(), cx);
		});
	});
	ideas_card(PAGE, vec![group], pick, window, cx)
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

/// The line of what comes next, beside the keys: shown only when the turn sheet has room beside
/// Ideas, the model key and the action keys, so narrow sheets never stack it vertically.
fn next_line(next: &NextKey, parts: &TurnParts, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if parts.width < px(640.) {
		return None;
	}
	let line = next.line()?;
	let ink = cx.look().tokens.text.two;
	if matches!(next, NextKey::DoneForToday) {
		let words = Words::new(line, Role::Ui, ink).named(PAGE, "next-line").wraps().into_any_element();
		return Some(print_reveal("lesson:complete-line", parts.changed, 0, words, window, cx));
	}
	Some(div().w_full().min_w(px(0.)).flex().justify_end().child(Words::new(line, Role::Ui, ink).named(PAGE, "next-line").cut()).into_any_element())
}
