//! Inline Quick check card rendered inside Study's New Session column when the learner clicks
//! `"Quick check (N due)"`: lets the learner answer 1-3 due spaced-repetition questions inline
//! with instant grading, without leaving Study or opening a separate Review page.

use gpui_kit::base::Selectable as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, SharedString, TestSupportExt as _, Toggled, Window, div, px};
use gs_core::session::question_core::choice_letter;

use super::PAGE;
use crate::derive::lesson::Verdict;
use crate::kit::changing::crossing;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::reg;
use crate::kit::rise_in::rise_in;
use crate::kit::sheet::inset;
use crate::kit::tool_words::tool_words;
use crate::kit::words::{Role, Words, heard_words};
use crate::look::ActiveLook as _;
use crate::motion::room::Presence;
use crate::motion::rows::{drawn_last_frame, enter};
use crate::motion::{Travel, to};
use crate::pages::ask::{AskModel, AskPage};
use crate::pages::ask_quick_check::{QuickAnswered, QuickCheckResult};
use crate::records::lesson::PendingQuestion;

/// What lies between the parts of a question.
const GAP: f32 = 10.;

/// Renders the inline Quick check card when open and at least one due question is available. Each
/// answered question stays in it with its verdict and explanation, and the next question shows
/// right under them.
pub(crate) fn quick_check_card(model: &AskModel, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let page = model.ask.read(cx);
	let qc = &page.quick_check;
	if !qc.shown() {
		return None;
	}
	let total = qc.items.len();
	let shown = qc.items.get(qc.index.min(total - 1))?;
	let topic = shown.review_topic().cloned().unwrap_or_else(|| SharedString::from("Quick check"));
	let pos = (qc.index + 1).min(total);
	let (answered, current, picked, busy, error) = (qc.answered.clone(), qc.current().cloned(), qc.picked.clone(), qc.busy, qc.error.clone());
	let index = qc.index;

	let three = cx.look().tokens.text.three;
	let counted = div().w_auto().flex_none().child(crossing(PAGE, "quick-count", &SharedString::from(format!("{pos} of {total}")), |words, named| Some(named.words(Words::new(words.clone(), Role::Count, three), "quick-count")), window, cx));
	let tokens = &cx.look().tokens;
	let ask_close = model.ask.clone();
	let close = keys::quiet(PAGE, "quick-close", "Close", cx)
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
				.child(counted),
		)
		.child(close);

	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.error_ink()).named(PAGE, "quick-err").wraps());
	// A verdict that comes while the card shows opens its room; the ones it had when it first drew do not.
	let before = drawn_last_frame("quick-check", answered.iter().map(|entry| format!("a{}", entry.index).into()).collect(), window, cx);
	let done: Vec<AnyElement> = answered.iter().map(|entry| answered_block(model, entry, before.as_ref().is_some_and(|before| !before.contains(&format!("a{}", entry.index).into())), window, cx)).collect();
	let next = current.map(|question| {
		let block = open_block(model, (&question, index), &picked, busy, window, cx);
		if index == 0 { block.into_any_element() } else { rise_in(block, &format!("quick-q:{index}"), window, cx).into_any_element() }
	});

	Some(
		inset(cx)
			.id(reg("study:quick-check"))
			.w_full()
			.flex()
			.flex_col()
			.p(px(14.))
			.gap(px(14.))
			.child(head)
			.children(done)
			.children(err_el)
			.children(next)
			.test_support()
			.into_any_element(),
	)
}

/// The words of `question`, with the code or table it asks about under them. `scope` keeps the names
/// of an answered question's parts apart from the open question's (`""`).
fn question_words(question: &PendingQuestion, scope: &str, window: &mut Window, cx: &mut App) -> AnyElement {
	let (ink, quiet) = (cx.look().tokens.text.one, cx.look().tokens.text.two);
	let asked = tool_words(PAGE, &format!("quick-{scope}q"), &question.question, (Role::Question, ink), window, cx);
	let details = question.details().map(|details| tool_words(PAGE, &format!("quick-{scope}details"), details, (Role::Body, quiet), window, cx));
	v_flex().w_full().gap(px(GAP)).child(asked).children(details).into_any_element()
}

/// An answered question: its choices marked right and wrong, its verdict and its explanation.
fn answered_block(model: &AskModel, entry: &QuickAnswered, arrives: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (question, of) = (&entry.question, entry.index);
	let scope = format!("a{of}-");
	let rows = choice_rows(model, question.choices(), (&entry.picked, question.right_indices()), (of, &scope, true), false, window, cx);
	// The keys the question had fade out where they stand, then their room shuts.
	let foot_id = foot_id(of);
	let foot_room = Presence::of(&foot_id, false, window, cx);
	let foot = foot_room.drawn().then(|| open_foot(model, (&entry.picked, question.is_multi()), (of, &scope, false, true), cx)).and_then(|foot| foot_room.row(&foot_id, px(GAP), foot, window, cx));
	let verdict_id = ElementId::Name(format!("room:quick:{scope}verdict").into());
	let verdict = enter(&verdict_id, true, arrives, window, cx).row(&verdict_id, px(GAP), verdict_lines(&entry.result, &scope, window, cx), window, cx);
	v_flex().w_full().gap(px(GAP)).child(question_words(question, &scope, window, cx)).child(v_flex().w_full().gap(px(6.)).children(rows)).children(foot).children(verdict).into_any_element()
}

/// The open question, the `of`th of the check: its choices to pick from, and Skip, I don't know
/// and, for several right answers, Check.
fn open_block(model: &AskModel, (question, of): (&PendingQuestion, usize), picked: &[usize], busy: bool, window: &mut Window, cx: &mut App) -> Div {
	let rows = choice_rows(model, question.choices(), (picked, question.right_indices()), (of, "", false), busy, window, cx);
	let foot_id = foot_id(of);
	let foot = Presence::of(&foot_id, true, window, cx).row(&foot_id, px(GAP), open_foot(model, (picked, question.is_multi()), (of, "", busy, false), cx), window, cx);
	v_flex()
		.w_full()
		.gap(px(GAP))
		.child(question_words(question, "", window, cx))
		.child(v_flex().w_full().gap(px(6.)).children(rows))
		.children(foot)
}

fn choice_rows(
	model: &AskModel,
	choices: &[crate::records::lesson::ChoiceOption],
	(picked, right): (&[usize], &[usize]),
	(of, scope, graded): (usize, &str, bool),
	busy: bool,
	window: &mut Window,
	cx: &mut App,
) -> Vec<AnyElement> {
	choices
		.iter()
		.enumerate()
		.map(|(at, opt)| {
			let tokens = &cx.look().tokens;
			let is_picked = picked.contains(&at);
			let is_right = right.contains(&at);
			let (bg, ink) = match (graded, is_right, is_picked) {
				(true, true, _) => (tokens.status.right_wash, tokens.status.right),
				(true, false, true) => (tokens.status.wrong_wash, tokens.status.wrong),
				(false, _, true) => (tokens.surface.selected, tokens.text.one),
				_ => (tokens.glass.tile.fill, tokens.text.one),
			};
			// The same transitions for the open row and the graded one, so the grade glides on from the pick:
			// the fill, the words, the letter and the pick's ring and check, which fade out.
			let (key, picked_now) = (cx.look().moves.key, f32::from(!graded && is_picked));
			let (letter_to, one) = (if !graded && is_picked { tokens.text.one } else { tokens.text.two }, tokens.text.one);
			let (bg, ink, letter_color, pick) = window.with_element_namespace(ElementId::Name(format!("quick-fill:{of}-{at}").into()), |window| {
				(to("fill", bg, key, Travel::Tone, window, cx), to("ink", ink, key, Travel::Tone, window, cx), to("letter", letter_to, key, Travel::Tone, window, cx), to("pick", picked_now, key, Travel::Tone, window, cx))
			});
			let label_el = div().flex_1().min_w_0().child(tool_words(PAGE, &format!("quick-{scope}opt-{at}"), &opt.label, (Role::Body, ink), window, cx));
			let tokens = &cx.look().tokens;
			let id = crate::kit::ctl(PAGE, &format!("quick-{scope}choice-{at}"));
			let letter_el = Words::new(choice_letter(at).to_string(), Role::Count, letter_color).named(PAGE, &format!("quick-{scope}letter-{at}"));
			let picked_ring = (pick > 0.).then(|| pixel::notched_backdrop(bg.opacity(0.), Some(one.opacity(pick))));
			let picked_mark = (pick > 0.).then(|| PixelIcon::new(PixelGlyph::Check).size(px(12.)).color(one.opacity(pick)));
			let body = h_flex().w_full().min_h(px(40.)).px(px(12.)).py(px(8.)).gap(px(10.)).items_center().child(letter_el).child(label_el).children(picked_mark);
			// The open row and the graded one let go of the pointer's white as one key does.
			let row = Key::new(id, KeyKind::Row)
				.lets_go_as(hover_id(of, &format!("choice-{at}")))
				.selected(!graded && is_picked)
				.fill(bg)
				.w_full()
				.p(px(0.))
				.corner(tokens.radius.row)
				.disabled(busy)
				.children(picked_ring)
				.child(body);
			if graded {
				let grade = if is_right { Some("right") } else { is_picked.then_some("wrong") };
				let grade = grade.map(|grade| heard_words(PAGE, &format!("quick-{scope}grade-{at}"), grade).absolute());
				row.children(grade).leaving(true).into_any_element()
			} else {
				let ask_pick = model.ask.clone();
				row.aria_toggled(if is_picked { Toggled::True } else { Toggled::False }).on_click(move |_, _, cx| ask_pick.update(cx, |p, cx| p.pick_quick_choice(at, cx))).into_any_element()
			}
		})
		.collect()
}

/// The verdict and, when the question has one, its explanation.
fn verdict_lines(res: &QuickCheckResult, scope: &str, window: &mut Window, cx: &mut App) -> AnyElement {
	let ink = cx.look().tokens.text.two;
	let explain = res.explanation.as_ref().map(|text| tool_words(PAGE, &format!("quick-{scope}explain"), text, (Role::Body, ink), window, cx));
	let tokens = &cx.look().tokens;
	let (tone, wash) = match res.verdict {
		Verdict::Right => (tokens.status.right, tokens.status.right_wash),
		Verdict::Partial => (tokens.status.soon, tokens.status.soon.opacity(0.16)),
		Verdict::Wrong => (tokens.status.wrong, tokens.status.wrong_wash),
		Verdict::DidntKnow | Verdict::Skipped => (tokens.text.two, tokens.surface.track),
	};
	let badge = div()
		.h(tokens.size.chip)
		.px(px(8.))
		.rounded(tokens.radius.block)
		.bg(wash)
		.flex()
		.items_center()
		.child(Words::new(res.verdict.word(), Role::Small, tone).medium().named(PAGE, &format!("quick-{scope}verdict")));
	v_flex().w_full().gap(px(10.)).child(h_flex().w_full().items_center().child(badge)).children(explain).into_any_element()
}

/// The name the hover and press of the key `name` of question `of` move under, shared by the key
/// and the copy of it that is left when the question is answered, so the copy lets go of its white
/// over the hover move.
fn hover_id(of: usize, name: &str) -> ElementId {
	ElementId::Name(format!("quick-hover:{of}-{name}").into())
}

/// The id of the room of the keys under question `of`.
fn foot_id(of: usize) -> ElementId {
	ElementId::Name(format!("room:quick:foot-{of}").into())
}

/// The keys under a question: Skip, I don't know and, for several right answers, Check. `scope`
/// keeps the names of the keys of an answered question apart from the open question's, and
/// `leaving` keys take no press, focus or tip.
fn open_foot(model: &AskModel, (picked, multi): (&[usize], bool), (of, scope, busy, leaving): (usize, &str, bool, bool), cx: &App) -> AnyElement {
	let ask_skip = model.ask.clone();
	let ask_idk = model.ask.clone();
	let skip = keys::quiet(PAGE, &format!("quick-{scope}skip"), "Skip", cx).lets_go_as(hover_id(of, "skip")).leaving(leaving).on_click(move |_, _, cx| ask_skip.update(cx, AskPage::advance_quick_check));
	let idk = keys::quiet(PAGE, &format!("quick-{scope}idk"), "I don't know", cx).lets_go_as(hover_id(of, "idk")).leaving(leaving).on_click(move |_, _, cx| ask_idk.update(cx, |p, cx| p.submit_quick_answer(true, cx)));
	let check = multi.then(|| {
		let ask_sub = model.ask.clone();
		keys::main(PAGE, &format!("quick-{scope}submit"), "Check", cx)
			.lets_go_as(hover_id(of, "submit"))
			.disabled(picked.is_empty() || busy)
			.leaving(leaving)
			.on_click(move |_, _, cx| ask_sub.update(cx, |p, cx| p.submit_quick_answer(false, cx)))
	});
	h_flex().w_full().items_center().justify_between().gap(px(8.)).child(h_flex().items_center().gap(px(6.)).child(idk).child(skip)).children(check).into_any_element()
}
