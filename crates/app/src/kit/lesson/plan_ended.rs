//! Inline glass card rendered in the chat timeline where the learner ended a study plan.
//! Active (`can_resume == true`): shows `"Study plan ended"`, `"You are in free chat."`, and a
//! label-width `40 pt` `Resume plan` tile on the right. Settled (`can_resume == false`): smoothly
//! fades out the subline and button via `motion::to` + `motion::inert`, leaving a single quiet
//! `"Study plan ended"` line with zero frames at rest.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::glass;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};
use crate::pages::lesson::LessonPage;

/// Draws one `Block::PlanEnded` card at index `at` in the reading column.
pub(crate) fn plan_ended_card(
	page: &Entity<LessonPage>,
	id: &SharedString,
	can_resume: bool,
	at: usize,
	disabled: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let active_op = motion::to(
		ElementId::Name(format!("plan-ended-active:{id}").into()),
		if can_resume { 1. } else { 0. },
		cx.look().moves.key,
		Travel::Tone,
		window,
		cx,
	);
	let show_active = can_resume || active_op > 0.001;
	let (card_glass, tile_glass, text_one, text_two, key_h) = {
		let tokens = &cx.look().tokens;
		(tokens.glass.card, tokens.glass.tile, tokens.text.one, tokens.text.two, tokens.size.key)
	};

	let title = if can_resume {
		Words::new("Study plan ended", Role::Ui, text_one).medium().named("lesson", &format!("plan-ended-title-{at}")).wraps()
	} else {
		Words::new("Study plan ended", Role::Ui, text_two).named("lesson", &format!("plan-ended-title-{at}")).wraps()
	};

	let subline = show_active.then(|| {
		let line = Words::new("You are in free chat.", Role::Ui, text_two).named("lesson", &format!("plan-ended-sub-{at}")).wraps();
		if can_resume {
			div().w_full().when(active_op < 1., |el| el.opacity(active_op)).child(line).into_any_element()
		} else {
			motion::inert(div().w_full().opacity(active_op).child(line)).into_any_element()
		}
	});

	let action = show_active.then(|| {
		if can_resume {
			let resume_page = page.clone();
			let mut key = Key::new(ctl("lesson", "resume-plan"), KeyKind::Tile)
				.px(px(14.))
				.disabled(disabled)
				.child(Words::new("Resume plan", Role::Key, text_one).named("lesson", "resume-plan"));
			if !disabled {
				key = key.on_click(move |_, _, cx| resume_page.update(cx, LessonPage::resume_plan));
			}
			div().flex_none().when(active_op < 1., |el| el.opacity(active_op)).child(key).into_any_element()
		} else {
			// Inert fading ghost drawn through the glass painter (no `ctl:lesson:resume-plan` id so a newer card never collides).
			let ghost = h_flex()
				.relative()
				.flex_none()
				.h(key_h)
				.px(px(14.))
				.items_center()
				.opacity(active_op)
				.child(glass::backdrop(tile_glass))
				.child(Words::new("Resume plan", Role::Key, text_one));
			motion::inert(ghost).into_any_element()
		}
	});

	let row = if show_active {
		h_flex()
			.w_full()
			.min_w_0()
			.px(px(16.))
			.py(px(12.))
			.min_h(px(56.))
			.gap(px(12.))
			.items_center()
			.justify_between()
			.child(v_flex().flex_1().min_w_0().gap(px(2.)).child(title).children(subline))
			.children(action)
	} else {
		h_flex().w_full().min_w_0().px(px(16.)).py(px(10.)).min_h(px(44.)).items_center().child(div().flex_1().min_w_0().child(title))
	};

	div()
		.id(reg(&format!("lesson:plan-ended-{at}")))
		.w_full()
		.relative()
		.child(glass::backdrop(card_glass))
		.child(row)
		.test_support()
		.into_any_element()
}
