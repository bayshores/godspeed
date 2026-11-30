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

use super::figure::reading_row;
use crate::derive::lesson::wait_sentence;
use crate::kit::keys;
use crate::kit::reg;
use crate::kit::words::{Role, Words, in_role};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::glide::glide;
use crate::pages::lesson::{LessonPage, Work};
use crate::records::lesson::ApprovalItem;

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
		let cards: Vec<AnyElement> = work.approvals.iter().enumerate().map(|(at, item)| approval_card(page, item, at, cx)).collect();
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

/// One tool approval card: what it is about on a well, then "Deny" and "Allow".
fn approval_card(page: &Entity<LessonPage>, item: &ApprovalItem, at: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let suffix = if at == 0 { String::new() } else { format!("-{at}") };
	let deny_name = format!("deny{suffix}");
	let allow_name = format!("allow{suffix}");
	let well = (!item.subject.is_empty()).then(|| div().w_full().px(px(12.)).py(px(8.)).rounded(tokens.radius.block).bg(tokens.surface.page).child(Words::new(item.subject.clone(), Role::Code, tokens.text.one).named("lesson", &format!("allow-subject{suffix}")).wraps()));
	let (deny_page, deny_id) = (page.clone(), item.id.clone());
	let deny = keys::quiet("lesson", &deny_name, "Deny", cx).on_click(move |_, _, cx| deny_page.update(cx, |page, cx| page.answer_allow(deny_id.clone(), false, cx)));
	let (allow_page, allow_id) = (page.clone(), item.id.clone());
	let allow = keys::main("lesson", &allow_name, "Allow", cx).on_click(move |_, _, cx| allow_page.update(cx, |page, cx| page.answer_allow(allow_id.clone(), true, cx)));
	v_flex()
		.id(reg(&format!("lesson:allow{suffix}")))
		.w_full()
		.p(px(16.))
		.gap(px(12.))
		.rounded(tokens.radius.raised)
		.bg(tokens.surface.raised)
		.shadow(tokens.shadow.raised.clone())
		.child(Words::new(item.text.clone(), Role::Body, tokens.text.one).named("lesson", &format!("allow-ask{suffix}")).wraps())
		.children(well)
		.child(h_flex().w_full().gap(px(8.)).justify_end().child(deny).child(allow))
		.test_support()
		.into_any_element()
}
