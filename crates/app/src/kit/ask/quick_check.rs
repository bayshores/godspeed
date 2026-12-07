//! Inline Quick check card rendered inside Study's New Session column when the learner clicks
//! `"Quick check (N due)"`: lets the learner answer 1-3 due spaced-repetition questions inline
//! with instant grading, without leaving Study or opening a separate Review page.

use gpui_kit::base::Selectable as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Toggled, div, px, white};

use super::PAGE;
use crate::derive::lesson::{Verdict, letter};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::reg;
use crate::kit::sheet::inset;
use crate::kit::words::{Role, Words, in_role};
use crate::look::ActiveLook as _;
use crate::pages::ask::{AskModel, AskPage};
use crate::reading::{has_math, math_line};

/// Renders the inline Quick check card when open and at least one due question is available.
pub(crate) fn quick_check_card(model: &AskModel, cx: &App) -> Option<AnyElement> {
	let page = model.ask.read(cx);
	let qc = &page.quick_check;
	if !qc.open {
		return None;
	}
	let question = qc.current()?;
	let total = qc.items.len();
	let pos = qc.index + 1;
	let topic = question.review_topic().cloned().unwrap_or_else(|| SharedString::from("Quick check"));
	let choices = question.choices();
	let multi = question.is_multi();
	let right = question.right_indices();
	let graded = qc.result.is_some();
	let picked = qc.picked.clone();
	let busy = qc.busy;

	let tokens = &cx.look().tokens;
	let ask_close = model.ask.clone();
	let close = keys::quiet(PAGE, "quick-close", "Close", cx)
		.small()
		.disabled(busy)
		.on_click(move |_, _, cx| ask_close.update(cx, AskPage::close_quick_check));

	let head = h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(
			h_flex()
				.flex_1()
				.min_w_0()
				.items_baseline()
				.gap(px(10.))
				.child(Words::new(topic, Role::Section, tokens.text.one).medium().named(PAGE, "quick-topic").cut())
				.child(Words::new(format!("{pos} of {total}"), Role::Count, tokens.text.three).named(PAGE, "quick-count")),
		)
		.child(close);

	let q_el: AnyElement = if has_math(&question.question) {
		in_role(Role::Question, tokens.text.one, cx)
			.w_full()
			.child(math_line("study:quick-q", question.question.clone()))
			.into_any_element()
	} else {
		Words::new(question.question.clone(), Role::Question, tokens.text.one)
			.named(PAGE, "quick-q")
			.wraps()
			.into_any_element()
	};

	let rows = choice_rows(model, choices, &picked, right, graded, busy, cx);
	let foot = quick_check_foot(model, pos, total, multi, cx);

	Some(
		inset(cx)
			.id(reg("study:quick-check"))
			.w_full()
			.flex()
			.flex_col()
			.p(px(14.))
			.gap(px(10.))
			.child(head)
			.child(q_el)
			.child(v_flex().w_full().gap(px(6.)).children(rows))
			.child(foot)
			.test_support()
			.into_any_element(),
	)
}

fn choice_rows(
	model: &AskModel,
	choices: &[crate::records::lesson::ChoiceOption],
	picked: &[usize],
	right: &[usize],
	graded: bool,
	busy: bool,
	cx: &App,
) -> Vec<AnyElement> {
	let tokens = &cx.look().tokens;
	choices
		.iter()
		.enumerate()
		.map(|(at, opt)| {
			let is_picked = picked.contains(&at);
			let is_right = right.contains(&at);
			let (bg, ink) = match (graded, is_right, is_picked) {
				(true, true, _) => (tokens.status.right_wash, tokens.status.right),
				(true, false, true) => (tokens.status.wrong_wash, tokens.status.wrong),
				(false, _, true) => (
					if tokens.is_light { tokens.surface.sheet.blend(white().opacity(0.38)) } else { tokens.surface.selected },
					tokens.text.one,
				),
				_ => (tokens.keys.on_raised.face.rest, tokens.text.one),
			};
			let label_el: AnyElement = if has_math(&opt.label) {
				in_role(Role::Body, ink, cx)
					.flex_1()
					.min_w_0()
					.child(math_line(SharedString::from(format!("study:quick-opt-{at}")), opt.label.clone()))
					.into_any_element()
			} else {
				div()
					.flex_1()
					.min_w_0()
					.child(Words::new(opt.label.clone(), Role::Body, ink).named(PAGE, &format!("quick-opt-{at}")).wraps())
					.into_any_element()
			};
			let id = crate::kit::ctl(PAGE, &format!("quick-choice-{at}"));
			let letter_color = if !graded && is_picked { tokens.text.one } else { tokens.text.two };
			let letter_el = Words::new(letter(at).to_string(), Role::Count, letter_color).named(PAGE, &format!("quick-letter-{at}"));
			if graded {
				h_flex()
					.id(id)
					.bg(bg)
					.w_full()
					.min_h(px(40.))
					.px(px(12.))
					.py(px(8.))
					.gap(px(10.))
					.rounded(tokens.radius.row)
					.items_center()
					.child(letter_el)
					.child(label_el)
					.into_any_element()
			} else {
				let ask_pick = model.ask.clone();
				let picked_ring = is_picked.then(|| pixel::notched_backdrop(bg.opacity(0.), Some(tokens.text.one)));
				let picked_mark = is_picked.then(|| PixelIcon::new(PixelGlyph::Check).size(px(12.)).color(tokens.text.one));
				let body = h_flex()
					.w_full()
					.min_h(px(40.))
					.px(px(12.))
					.py(px(8.))
					.gap(px(10.))
					.items_center()
					.child(letter_el)
					.child(label_el)
					.children(picked_mark);
				Key::new(id, KeyKind::Flat)
					.selected(is_picked)
					.aria_toggled(if is_picked { Toggled::True } else { Toggled::False })
					.fill(bg)
					.w_full()
					.p(px(0.))
					.corner(tokens.radius.row)
					.disabled(busy)
					.children(picked_ring)
					.child(body)
					.on_click(move |_, _, cx| ask_pick.update(cx, |p, cx| p.pick_quick_choice(at, cx)))
					.into_any_element()
			}
		})
		.collect()
}

fn quick_check_foot(model: &AskModel, pos: usize, total: usize, multi: bool, cx: &App) -> AnyElement {
	let (picked, result, busy, error) = {
		let qc = &model.ask.read(cx).quick_check;
		(qc.picked.clone(), qc.result.clone(), qc.busy, qc.error.clone())
	};
	let tokens = &cx.look().tokens;
	if let Some(res) = result.as_ref() {
		let (tone, wash) = match res.verdict {
			Verdict::Right => (tokens.status.right, tokens.status.right_wash),
			Verdict::Partial => (tokens.status.soon, tokens.surface.page),
			Verdict::Wrong => (tokens.status.wrong, tokens.status.wrong_wash),
			Verdict::DidntKnow | Verdict::Skipped => (tokens.text.two, tokens.surface.page),
		};
		let badge = div()
			.h(tokens.size.chip)
			.px(px(8.))
			.rounded(tokens.radius.block)
			.bg(wash)
			.flex()
			.items_center()
			.child(Words::new(res.verdict.word(), Role::Small, tone).medium().named(PAGE, "quick-verdict"));
		let explain = res.explanation.as_ref().map(|text| {
			Words::new(text.clone(), Role::Body, tokens.text.two).named(PAGE, "quick-explain").wraps()
		});
		let ask_next = model.ask.clone();
		let next_label = if pos < total { "Next question" } else { "Done" };
		let next_btn = keys::main(PAGE, "quick-next", next_label, cx)
			.disabled(busy)
			.on_click(move |_, _, cx| ask_next.update(cx, AskPage::advance_quick_check));
		let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "quick-err").wraps());
		v_flex()
			.w_full()
			.gap(px(10.))
			.child(h_flex().w_full().items_center().justify_between().gap(px(8.)).child(badge).child(next_btn))
			.children(explain)
			.children(err_el)
			.into_any_element()
	} else {
		let ask_skip = model.ask.clone();
		let ask_idk = model.ask.clone();
		let skip = keys::quiet(PAGE, "quick-skip", "Skip", cx)
			.small()
			.on_click(move |_, _, cx| ask_skip.update(cx, AskPage::advance_quick_check));
		let idk = keys::quiet(PAGE, "quick-idk", "I don't know", cx)
			.small()
			.on_click(move |_, _, cx| ask_idk.update(cx, |p, cx| p.submit_quick_answer(true, cx)));
		let check = multi.then(|| {
			let ask_sub = model.ask.clone();
			keys::main(PAGE, "quick-submit", "Check", cx)
				.disabled(picked.is_empty() || busy)
				.on_click(move |_, _, cx| ask_sub.update(cx, |p, cx| p.submit_quick_answer(false, cx)))
		});
		h_flex()
			.w_full()
			.items_center()
			.justify_between()
			.gap(px(8.))
			.child(h_flex().items_center().gap(px(6.)).child(idk).child(skip))
			.children(check)
			.into_any_element()
	}
}
