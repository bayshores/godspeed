//! The wait, at the end of the reading column while the teacher works: its sentence, with a light
//! sweeping across it; under it, while Activity is closed, the teacher's steps in the server's
//! words, the newest turning; the page being read; and a request to allow something as a card.
//! It rises in as the turn starts, and its sentence fades and folds as the reply begins.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::shimmer::ShimmerText;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::figure::reading_row;
use crate::derive::lesson::wait_sentence;
use crate::kit::keys;
use crate::kit::reg;
use crate::kit::words::{Role, Words, in_role};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::glide::glide;
use crate::pages::lesson::{LessonPage, Work};
use crate::trial::teacher::allow_card;

/// One sweep of the light across the sentence.
const SWEEP: Duration = Duration::from_millis(2400);

/// The wait for `work`, with `steps` listed unless Activity lists them. Folded to nothing once the
/// teacher is done.
pub(crate) fn wait_block(page: &Entity<LessonPage>, work: Option<&Work>, steps: &[SharedString], teacher: &str, steps_here: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let content = work.map(|work| {
		let moves = cx.look().moves.lesson;
		let risen = work.since.at(moves.wait, Duration::ZERO, Travel::Place, window, cx);
		let faded = work.since.at(moves.wait, Duration::ZERO, Travel::Tone, window, cx);
		let gone = work.writing.map_or(0., |began| began.at(moves.sentence, Duration::ZERO, Travel::Tone, window, cx));
		let sentence = (gone < 1.).then(|| div().opacity(1. - gone).child(sentence(&wait_sentence(teacher, work.cause, !steps.is_empty()), cx)));
		let steps = steps_here.then(|| step_rows(steps, cx));
		let reading = (work.reads && steps_here).then(|| reading_row(cx));
		let card = work.allow.then(|| allow(page, teacher, cx));
		v_flex()
			.id(reg("lesson:wait"))
			.w_full()
			.gap(px(12.))
			.pt(moves.rise * (1. - risen))
			.opacity(faded)
			.children(sentence)
			.children(steps)
			.children(reading)
			.children(card)
			.test_support()
	});
	glide("lesson:wait", div().w_full().children(content), window, cx)
}

/// The wait's sentence, with the light sweeping across it unless motion is reduced.
fn sentence(words: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let line = Words::new(words.to_owned(), Role::Talk, tokens.text.two).named("lesson", "wait-sentence").wraps();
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

/// The request to search, in the server's words: what it is about on a well, then "Deny" and
/// "Allow", the view's one bright key while the card waits.
fn allow(page: &Entity<LessonPage>, teacher: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (said, subject) = allow_card(teacher);
	let well = div().w_full().px(px(12.)).py(px(8.)).rounded(tokens.radius.block).bg(tokens.surface.page).child(Words::new(subject, Role::Code, tokens.text.one).named("lesson", "allow-subject").wraps());
	let (denied, allowed) = (page.clone(), page.clone());
	let deny = keys::quiet("lesson", "deny", "Deny", cx).on_click(move |_, _, cx| denied.update(cx, |page, cx| page.answer_allow(false, cx)));
	let allow = keys::main("lesson", "allow", "Allow", cx).on_click(move |_, _, cx| allowed.update(cx, |page, cx| page.answer_allow(true, cx)));
	v_flex()
		.id(reg("lesson:allow"))
		.w_full()
		.p(px(16.))
		.gap(px(12.))
		.rounded(px(10.))
		.bg(tokens.surface.raised)
		.shadow(tokens.shadow.lift.clone())
		.child(Words::new(said, Role::Body, tokens.text.one).named("lesson", "allow-said").wraps())
		.child(well)
		.child(h_flex().gap(px(8.)).justify_end().child(deny).child(allow))
		.test_support()
		.into_any_element()
}
