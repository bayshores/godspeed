//! Your turn's content: what waits (a question with its answer control, or "Your turn" with the
//! "Try asking" lines), the stuck keys, the key that moves the lesson on (with 9-step `print_reveal`
//! on the lesson-complete line), any turn failure line with "Try again", and the framed
//! `.lh-answer-box` writing row with its `110ms` frame transition and checkerboard focus shadow.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, FontWeight, Hsla, Pixels, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::session::turn_cause::{DONT_KNOW, HINT_LINE, SIMPLER_LINE};

pub(crate) use super::answer_box::well;
use super::choices::choices;
use super::end_notes::end_notes;
use super::record::drawn;
use crate::derive::lesson::Verdict;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pencil::print_reveal;
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::pages::lesson::{Answer, Asking, LessonPage, Waits};
use crate::pages::lesson_next::NextKey;
use crate::pages::lesson_state::{BoxView, TRY_ASKING};
use crate::reading::math_line;
use crate::records::lesson_sheets::EndNotesData;
use crate::writing::{TypedMath, WritingBox};

/// What Your turn is drawn from.
pub(crate) struct TurnParts<'a> {
	pub(crate) page: &'a Entity<LessonPage>,
	/// Tracks what waits, where it scrolls above the writing box.
	pub(crate) scroll: &'a ScrollHandle,
	pub(crate) waits: &'a Waits,
	pub(crate) busy: bool,
	/// An Allow card waits, and holds the bright key.
	pub(crate) allow: bool,
	/// Error line from the last failed turn or refused input.
	pub(crate) failure: Option<&'a SharedString>,
	/// End-of-lesson vault notes shown at the last topic when notes arrive.
	pub(crate) end_notes: Option<&'a EndNotesData>,
	/// Active space color index for `.lh-sheet` bottom lips and focused well accent.
	pub(crate) space_color: Option<usize>,
	/// Space accent color for end-of-lesson note bands.
	pub(crate) accent: Hsla,
	pub(crate) view: BoxView,
	pub(crate) writing: &'a Entity<WritingBox>,
	/// Docked at the page's foot, with the key that folds it to its well.
	pub(crate) docked: Option<bool>,
	/// When what waits last changed.
	pub(crate) changed: Option<crate::motion::moment::Moment>,
	/// The width its content has.
	pub(crate) width: Pixels,
}

/// Everything above the well, coming in as what waits changes.
pub(crate) fn above(parts: &TurnParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let moves = cx.look().moves.lesson;
	let (shown, risen) = parts.changed.map_or((1., 1.), |changed| (changed.at(moves.turn, Duration::ZERO, Travel::Tone, window, cx), changed.at(moves.turn, Duration::ZERO, Travel::Place, window, cx)));
	let tokens = &cx.look().tokens;
	let label = match parts.waits {
		Waits::Nothing(_) if parts.docked == Some(true) => Some(Words::new("Your turn", Role::Ui, tokens.text.two).named("lesson", "your-turn").into_any_element()),
		_ => None,
	};
	let folded = parts.docked == Some(true);
	let fold = parts.docked.map(|folded| {
		let page = parts.page.clone();
		let icon = PixelIcon::new(PixelGlyph::Chevron).rotate(if folded { 270 } else { 90 });
		keys::icon("lesson", "fold", icon, if folded { "Show Your turn" } else { "Fold Your turn" }, cx).on_click(move |_, _, cx| page.update(cx, LessonPage::toggle_fold))
	});
	// While a question waits, the fold key sits beside its first line; otherwise it heads the panel.
	let (fold_head, fold_beside) = if label.is_some() || folded || matches!(parts.waits, Waits::Nothing(_)) { (fold, None) } else { (None, fold) };
	let head = (label.is_some() || fold_head.is_some()).then(|| h_flex().w_full().min_h(tokens.size.bar_key).gap(px(8.)).children(label).child(div().flex_1()).children(fold_head));
	if folded {
		return v_flex().w_full().children(head).into_any_element();
	}
	let mut body: Vec<AnyElement> = match parts.waits {
		Waits::Asking(asking) => asking_parts(parts, asking, fold_beside, window, cx),
		Waits::Nothing(next) => {
			let notes = parts.end_notes.map(|notes| end_notes(notes, parts.accent, cx));
			let next_el = next
				.as_ref()
				.filter(|_| !parts.busy)
				.map(|next| next_row(parts.page, next, parts.changed, window, cx));
			let ideas = (!parts.busy && !matches!(next, Some(NextKey::Start))).then(|| try_asking(parts.page, cx));
			notes.into_iter().chain(next_el).chain(ideas).collect()
		}
	};
	if let Some(error) = parts.failure.filter(|_| !parts.busy) {
		body.push(error_row(parts.page, error, cx));
	}
	v_flex().w_full().gap(px(16.)).pt(cx.look().moves.lesson.rise * (1. - risen)).opacity(shown).children(head).children(body).into_any_element()
}

/// The failed-turn error line with its "Try again" key on a notched `.lh-well`.
fn error_row(page: &Entity<LessonPage>, error: &SharedString, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let page = page.clone();
	let retry = keys::main("lesson", "retry", "Try again", cx).small().on_click(move |_, _, cx| page.update(cx, LessonPage::retry));
	h_flex()
		.id(reg("lesson:error"))
		.relative()
		.w_full()
		.px(px(14.))
		.py(px(10.))
		.gap(px(12.))
		.items_center()
		.child(pixel::notched_backdrop(tokens.surface.page_well, None))
		.child(div().flex_1().min_w_0().child(Words::new(error.clone(), Role::Ui, tokens.status.wrong).named("lesson", "error").wraps()))
		.child(retry)
		.test_support()
		.into_any_element()
}

/// A waiting question: large `28px` (`34px` on `>= 1280` own page) Literata Light prompt + `.lh-kind`
/// notched tag under it, its choices or drawn answer, and the `"Stuck?"` row.
fn asking_parts(parts: &TurnParts, asking: &Asking, fold: Option<Key>, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let tokens = &cx.look().tokens;
	let short = asking.question.question.len() <= 140;
	let own_wide = parts.docked.is_none() && window.viewport_size().width >= px(1280.);
	let (q_size, q_line) = if short && own_wide {
		(px(34.), px(44.))
	} else if short {
		(px(28.), px(36.))
	} else {
		(px(22.), px(31.))
	};
	let q_ink = if asking.sent.is_some() { tokens.text.two } else { tokens.text.one };
	let prompt = in_role(Role::Question, q_ink, cx)
		.id(reg("lesson:question"))
		.flex_1()
		.min_w_0()
		.font_family(tokens.fonts.display)
		.text_size(q_size)
		.line_height(q_line)
		.font_weight(FontWeight::LIGHT)
		.child(math_line("lesson-question", asking.question.question.clone()))
		.test_support();
	let kind_tag = asking.question.tag().map(|tag| {
		div()
			.relative()
			.px(px(8.))
			.py(px(2.))
			.child(pixel::notched_backdrop(tokens.surface.highlight, None))
			.child(Words::new(tag, Role::Count, tokens.text.one).named("lesson", "question-kind"))
	});
	let question = v_flex()
		.w_full()
		.items_start()
		.gap(px(10.))
		.child(h_flex().w_full().items_start().gap(px(8.)).child(prompt).children(fold))
		.children(kind_tag)
		.into_any_element();
	let control = if asking.question.is_choice() {
		Some(choices(parts.page, asking, parts.busy, parts.width, parts.space_color, window, cx))
	} else {
		asking.sent.as_ref().map(|(answer, _)| typed_answer(answer, asking.judged.and(asking.sent.as_ref()).map(|(_, verdict)| *verdict), asking.typed_right.as_ref(), cx))
	};
	let stuck = (asking.sent.is_none() || parts.busy).then(|| stuck_keys(parts.page, parts.busy || asking.sent.is_some(), cx));
	[question].into_iter().chain(control).chain(stuck).collect()
}

/// A typed answer as it was sent, drawn on a notched well, with the verdict beside it once given
/// and, for a wrong one, the right answer drawn under it.
fn typed_answer(answer: &Answer, verdict: Option<Verdict>, typed_right: Option<&TypedMath>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let given = match answer {
		Answer::Typed(source) => drawn(source, tokens.text.one),
		_ => Words::new(DONT_KNOW, Role::Talk, tokens.text.two).named("lesson", "typed-answer").into_any_element(),
	};
	let word = verdict.map(|verdict| {
		let color = match verdict {
			Verdict::Right => tokens.status.right,
			Verdict::Wrong => tokens.status.wrong,
			Verdict::DidntKnow => tokens.text.two,
		};
		Words::new(verdict.word(), Role::Key, color).named("lesson", "typed-verdict")
	});
	let right = verdict
		.filter(|verdict| *verdict != Verdict::Right)
		.and(typed_right)
		.map(|right| h_flex().gap(px(8.)).child(PixelIcon::new(PixelGlyph::Check).color(tokens.status.right)).child(drawn(right, tokens.text.one)));
	v_flex()
		.id(reg("lesson:typed-answer"))
		.relative()
		.w_full()
		.p(px(14.))
		.gap(px(8.))
		.child(pixel::notched_backdrop(tokens.surface.page_well, None))
		.child(h_flex().gap(px(12.)).child(given).children(word))
		.children(right)
		.test_support()
		.into_any_element()
}

/// `"Stuck?"` row over the writing well: "I don't know", "Give me a hint", and "Make it simpler".
fn stuck_keys(page: &Entity<LessonPage>, off: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let label = Words::new("Stuck?", Role::Ui, tokens.text.two).named("lesson", "stuck-label");
	let key = |thing: &str, words: &str| keys::quiet("lesson", thing, words.to_owned(), cx).small();
	let dont_know = key("dont-know", DONT_KNOW);
	let hint = (HINT_LINE, key("hint", HINT_LINE));
	let simpler = (SIMPLER_LINE, key("simpler", SIMPLER_LINE));
	let keys_row = h_flex().flex_1().min_w_0().flex_wrap().items_center().gap(px(6.));
	let keys_row = if off {
		keys_row.opacity(0.5).child(dont_know).child(hint.1).child(simpler.1)
	} else {
		let said = |line: &'static str| {
			let page = page.clone();
			move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| page.update(cx, |page, cx| page.say(line.into(), cx))
		};
		let knows = page.clone();
		keys_row
			.child(dont_know.on_click(move |_, _, cx| knows.update(cx, LessonPage::dont_know)))
			.child(hint.1.on_click(said(hint.0)))
			.child(simpler.1.on_click(said(simpler.0)))
	};
	h_flex().w_full().items_baseline().gap(px(10.)).child(label).child(keys_row).into_any_element()
}

/// The key that moves the lesson on, at the right, with the line of what comes next before it.
/// When the lesson finishes (`DoneForToday`), the completion line prints in 9 steps (`print_reveal`).
fn next_row(page: &Entity<LessonPage>, next: &NextKey, changed: Option<crate::motion::moment::Moment>, window: &mut Window, cx: &mut App) -> AnyElement {
	let text_one = cx.look().tokens.text.one;
	let page = page.clone();
	let key = keys::main("lesson", "next", next.words(), cx).on_click(move |_, _, cx| page.update(cx, LessonPage::press_next));
	let line = next.line().map(|line| {
		let words = Words::new(line, Role::Section, text_one).named("lesson", "next-line").wraps().into_any_element();
		let shown = if matches!(next, NextKey::DoneForToday) {
			print_reveal("lesson:complete-line", changed, 0, words, window, cx)
		} else {
			words
		};
		div().flex_1().min_w_0().child(shown)
	});
	h_flex().w_full().items_center().gap(px(12.)).justify_end().children(line).child(key).into_any_element()
}

/// `"Try asking"` row over the writing well: compact quiet keys that send their prompt on click.
fn try_asking(page: &Entity<LessonPage>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let icons = [IconName::Pencil, IconName::Play, IconName::Globe, IconName::CircleCheck];
	let keys = TRY_ASKING.iter().zip(icons).enumerate().map(|(at, (line, icon))| {
		let page = page.clone();
		let thing = format!("try-{at}");
		Key::new(ctl("lesson", &thing), KeyKind::Quiet)
			.small()
			.child(Icon::new(icon).size(px(14.)).flex_none().text_color(tokens.text.two))
			.child(Words::new(*line, Role::Key, tokens.text.two).named("lesson", &thing))
			.on_click(move |_, _, cx| page.update(cx, |page, cx| page.say(SharedString::from(*line), cx)))
	});
	h_flex()
		.w_full()
		.items_baseline()
		.gap(px(10.))
		.child(Words::new("Try asking", Role::Ui, tokens.text.two).named("lesson", "try-asking"))
		.child(h_flex().flex_1().min_w_0().flex_wrap().items_center().gap(px(6.)).children(keys))
		.into_any_element()
}
