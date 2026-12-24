//! The lesson's foot: the always-chat writing row with Ideas at its left,
//! model picker, Stop while the teacher works, the line that marks the lesson's end, the Next key
//! after a problem given up or a failed start, and ONE Send key (`ctl:lesson:send`) that always
//! emits `ChatInput::Text` (or mid-turn steer) and never grades a check card. While the agent cannot
//! run, its setup card stands above the row, in place of a failed reply's line. A chat in no space has, in
//! the row's place, the key that moves it into one.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, Window, div, px};
use gs_core::contracts::ideas::{IdeaOn, IdeaPick};

use super::turn::TurnParts;
use crate::kit::agent_card::draw_agent_compact;
use crate::kit::ideas_card::{IdeasSpec, OnAsk, ideas_card};
use crate::kit::model_key::{ModelKeySpec, model_key};
use crate::kit::rise_in::rise_since;
use crate::kit::words::{Role, Words};
use crate::kit::writing_row::{Failure, KEYS_GAP, RowKey, WritingRow, send_key, space_row_key, writing_row};
use crate::look::ActiveLook as _;
use crate::motion::glide::{comes_and_goes, glide_open_held};
use crate::motion::swap::Swap;
use crate::look::moves::Move;
use crate::motion::{self, Travel};
use crate::pages::lesson::{LessonPage, Waits};
use crate::derive::lesson::LAST_TOPIC;
use crate::pages::lesson_state::LessonDialogKind;
use crate::derive::lesson_box::{BoxAction, BrightKey};

pub(crate) const PAGE: &str = "lesson";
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

	let mut trailing: Vec<AnyElement> = end_line(parts, window, cx).into_iter().collect();
	trailing.extend(foot_model_key(parts, window, cx));
	let page = parts.page.clone();
	let busy = parts.view.busy;
	let stop = space_row_key(PAGE, RowKey { thing: "stop", words: "Stop".into(), bright: false, off: false, on_press: Rc::new(move |_, cx| page.update(cx, LessonPage::stop)) }, !busy, parts.space_color, window, cx);
	trailing.extend(comes_and_goes("lesson:stop", busy, KEYS_GAP, Some(stop), window, cx));
	// Going as the teacher starts, Next keeps the words and the light it last had.
	let showing = drawn.content.clone().filter(|_| !busy);
	let now = showing.clone().map(|next| (next, parts.view.bright == BrightKey::Continue));
	let next = motion::held("lesson:next", now, window, cx).map(|(next, bright)| {
		let page = parts.page.clone();
		let made = space_row_key(
			PAGE,
			RowKey { thing: "next", words: next.words(), bright, off: false, on_press: Rc::new(move |_, cx| page.update(cx, |page, cx| page.press(BoxAction::Next, cx))) },
			showing.is_none(),
			parts.space_color,
			window,
			cx,
		);
		div().flex_none().relative().left(drawn.off.0).top(drawn.off.1).opacity(drawn.opacity).child(made).into_any_element()
	});
	trailing.extend(comes_and_goes("lesson:next", showing.is_some(), KEYS_GAP, next, window, cx));
	let send_page = parts.page.clone();
	trailing.extend(send_key(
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

	let failed = parts.failure.filter(|_| !parts.view.busy);
	let setup = parts.page.read(cx).setup.clone();
	let cannot_run = setup.read(cx).cannot_run();
	let setup_card = glide_open_held(
		"lesson:setup",
		cannot_run.then_some(setup),
		|setup, window, cx| div().w_full().pb(px(10.)).children(draw_agent_compact(&setup, window, cx)).into_any_element(),
		window,
		cx,
	);
	let failure = failed.filter(|failed| !(cannot_run && failed.is_reply())).map(|failed| {
		let page = parts.page.clone();
		let off = page.read(cx).retry_waits(cx);
		let retry = failed.has_key().then(|| RowKey {
			thing: "retry",
			words: "Try again".into(),
			bright: parts.view.bright == BrightKey::Retry,
			off,
			on_press: Rc::new(move |_, cx| page.update(cx, LessonPage::retry)),
		});
		Failure { sentence: failed.line.clone(), retry }
	});
	let row = writing_row(
		WritingRow { page: PAGE, writing: parts.writing.clone(), leading: ideas, trailing, failure, dim: false, allow_one_row: parts.width >= px(520.), framed: 1. },
		window,
		cx,
	);
	v_flex().w_full().flex_none().child(setup_card).child(row).into_any_element()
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
		.child(div().flex_none().child(space_row_key(PAGE, move_key, false, parts.space_color, window, cx)))
		.into_any_element()
}

fn foot_model_key(parts: &TurnParts, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let page_model = parts.page.clone();
	let page_effort = parts.page.clone();
	let (setup, feed) = {
		let page = parts.page.read(cx);
		(page.setup.clone(), page.feed.clone())
	};
	model_key(
		ModelKeySpec {
			page: PAGE,
			agent_models: parts.agent_models,
			current_model: parts.current_model,
			current_effort: parts.current_effort,
			setup: &setup,
			on_pick_model: Rc::new(move |next, _, cx| page_model.update(cx, |page, cx| page.pick_model(next, cx))),
			on_pick_effort: Rc::new(move |level, _, cx| page_effort.update(cx, |page, cx| page.pick_effort(level, cx))),
			feed: &feed,
		},
		window,
		cx,
	)
}

/// The line that marks the lesson's end, beside the keys. It rises in when the end arrives, and
/// fades out, inert, as the teacher starts a turn after it; what stands after it holds still.
fn end_line(parts: &TurnParts, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let ending = parts.at_end && !parts.view.busy;
	// Its rise fades it in, so only its leaving fades here.
	let mv = if ending { Move::NONE } else { cx.look().moves.key };
	let shown = window.with_element_namespace("lesson:end-line", |window| motion::to("shown", if ending { 1. } else { 0. }, mv, Travel::Tone, window, cx));
	if shown <= 0. || !parts.at_end {
		return None;
	}
	let words = Words::new(LAST_TOPIC, Role::Ui, cx.look().tokens.text.two).named(PAGE, "end-line").wraps();
	let line = div().flex_shrink(1.).min_w_0().opacity(shown);
	// Leaving, it never rises again, whatever changed.
	Some(if ending { line.child(rise_since(div().child(words), parts.changed, window, cx)) } else { motion::inert(line.child(words)) }.into_any_element())
}
