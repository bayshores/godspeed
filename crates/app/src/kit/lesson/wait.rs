//! The wait, at the end of the reading column while the teacher works: its sentence, with a light
//! sweeping across it; under it, while Activity is closed, the teacher's steps in the server's
//! words, the newest turning; the page being read; and any approval card with Deny and Allow.
//! It rises in as the turn starts, and its sentence fades and folds as the reply begins.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::shimmer::ShimmerText;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::approvals::approval_card;
use super::figure::reading_row;
use crate::derive::lesson::wait_sentence;
use crate::kit::reg;
use crate::kit::words::{Role, Words, in_role};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::glide::glide;
use crate::pages::lesson::{LessonPage, Work};

/// One sweep of the light across the sentence.
const SWEEP: Duration = Duration::from_millis(2400);

/// Controls which parts of the wait block appear inline vs in Activity / open problem pane.
#[derive(Clone, Copy)]
pub(crate) struct WaitShow {
	pub(crate) steps_here: bool,
	pub(crate) show_reading: bool,
}

/// The wait for `work`, with `steps` listed unless Activity lists them. Folded to nothing once the
/// teacher is done. `show_reading` is false while an open problem stands in `Left` or `Pinned`.
pub(crate) fn wait_block(page: &Entity<LessonPage>, work: Option<&Work>, steps: &[SharedString], teacher: &str, show: WaitShow, window: &mut Window, cx: &mut App) -> AnyElement {
	let content = work.map(|work| {
		let moves = cx.look().moves.lesson;
		let risen = work.opened.at(moves.wait, Duration::ZERO, Travel::Place, window, cx);
		let faded = work.opened.at(moves.wait, Duration::ZERO, Travel::Tone, window, cx);
		let gone = work.writing.map_or(0., |began| began.at(moves.sentence, Duration::ZERO, Travel::Tone, window, cx));
		let sentence = (gone < 1.).then(|| div().opacity(1. - gone).child(sentence(&wait_sentence(teacher, work.cause, !steps.is_empty()), cx)));
		let steps = (show.steps_here && !steps.is_empty()).then(|| step_rows(steps, cx));
		let reading = work.reading.as_ref().filter(|_| show.steps_here && show.show_reading).map(|figure| reading_row(figure, cx));
		let cards: Vec<AnyElement> = work.approvals.iter().enumerate().map(|(at, item)| approval_card(page, item, at, window, cx)).collect();
		v_flex()
			.id(reg("lesson:wait"))
			.w_full()
			.gap(px(12.))
			.pt(moves.rise * (1. - risen))
			.opacity(faded)
			.children(sentence)
			.children(steps)
			.children(reading)
			.children(cards)
			.test_support()
	});
	glide("lesson:wait", div().w_full().children(content), window, cx)
}

/// The wait's sentence, with the light sweeping across it unless motion is reduced.
fn sentence(words: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let line = Words::new(words.to_owned(), Role::Talk, tokens.text.two).italic().named("lesson", "wait-sentence").wraps();
	if cx.reduce_motion() {
		return line.into_any_element();
	}
	in_role(Role::Talk, tokens.text.two, cx)
		.id(gpui_kit::ElementId::Name("txt:lesson:wait-sentence".into()))
		.w_full()
		.child(ShimmerText::new(words.to_owned()).duration(SWEEP).highlight_color(tokens.text.one))
		.test_support()
		.into_any_element()
}

/// The steps: done ones with a check, the newest turning, since the teacher works on it.
fn step_rows(steps: &[SharedString], cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let newest = steps.len().checked_sub(1);
	v_flex()
		.gap(px(6.))
		.children(steps.iter().enumerate().map(|(at, step)| {
			let current = Some(at) == newest;
			let mark = if current { Spinner::new().color(tokens.text.one).with_size(px(12.)).into_any_element() } else { Icon::new(IconName::Check).size(px(12.)).text_color(tokens.text.three).into_any_element() };
			let words = Words::new(step.clone(), Role::Ui, if current { tokens.text.one } else { tokens.text.three }).named("lesson", &format!("step-{at}")).wraps();
			h_flex().gap(px(8.)).child(div().size(px(12.)).flex_none().child(mark)).child(div().flex_1().min_w_0().child(words))
		}))
		.into_any_element()
}
