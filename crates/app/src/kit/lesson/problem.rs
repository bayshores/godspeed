//! The open homework or practice problem pane:
//! - In wide rooms (`TurnPlace::Left`, `>= 1000` pt): 58% left split from under the step line to
//!   the room's foot level with the writing row, scrolling internally.
//! - In single-column rooms (`TurnPlace::Pinned`): pinned under the step line, folding to
//!   `fold_room` after the learner sends once, with a `"Whole problem"` / `"Less"` toggle key
//!   (`ctl("lesson", "turn-whole")`) gliding height via `motion::glide::glide`.
//! - Printed PDF problems reuse `kit/lesson/figure::inked_image` with Quiet's `"As printed"` toggle.

use gpui_kit::base::Selectable as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, ImageSource, KeyDownEvent, ScrollHandle, SharedString, TestSupportExt as _, Window, div, img, px};

use super::figure::inked_image;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::lesson::choices::parse_choice_key;
use crate::kit::pixel;
use crate::kit::scroll_edges::with_edge_fades;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::pages::lesson::LessonPage;
use crate::reading::math_line;
use crate::records::lesson_sheets::{OpenProblem, ProblemChoices};

/// Inputs for rendering the open homework problem pane.
pub(crate) struct ProblemPane<'a> {
	pub(crate) page: &'a Entity<LessonPage>,
	pub(crate) problem: &'a OpenProblem,
	pub(crate) scroll: &'a ScrollHandle,
	pub(crate) printed: bool,
	/// True when `"As printed"` is already shown at the end of the step line above.
	pub(crate) printed_in_step_line: bool,
	/// The picked choices and the row the keys walked to.
	pub(crate) picked: (&'a [usize], Option<usize>),
	pub(crate) space_color: Option<usize>,
	/// `Some(max_height)` in `TurnPlace::Pinned` when folded; `None` in `TurnPlace::Left` or when whole.
	pub(crate) pinned_fold: Option<PinnedFold>,
}

/// Folding controls when the problem is pinned above the lesson text on single-column rooms.
#[derive(Clone, Copy)]
pub(crate) struct PinnedFold {
	pub(crate) folded: bool,
	pub(crate) fold_height: f32,
	/// Maximum height even when unfolded so the reading column below remains usable.
	pub(crate) open_height: f32,
	/// Show `"Whole problem"` / `"Less"` only when the problem exceeds its folded room.
	pub(crate) overflows: bool,
}

/// Estimates whether a problem exceeds `fold_height` so `"Whole problem"` / `"Less"` shows only when needed.
pub(crate) fn problem_exceeds_fold(problem: &OpenProblem, fold_height: f32) -> bool {
	if problem.choices.is_some() {
		return false;
	}
	if problem.piece.as_ref().and_then(|p| p.bytes.as_ref()).is_some() {
		return true;
	}
	let line_count = problem.statement.lines().map(|l| (l.len() / 56).max(1)).sum::<usize>();
	(line_count as f32 * 28.0 + 32.0) > fold_height
}

/// Renders the open problem plate for `TurnPlace::Left` (wide 58% split) or `TurnPlace::Pinned` (narrow).
pub(crate) fn open_problem_pane(pane: &ProblemPane<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let problem = pane.problem;
	let spot = tokens.spot(pane.space_color);
	let heading = problem.heading().map(|title| {
		div()
			.relative()
			.px(px(8.))
			.py(px(2.))
			.child(pixel::notched_backdrop(tokens.surface.highlight, None))
			.child(Words::new(title, Role::Count, tokens.text.one).named("lesson", "problem-head"))
	});
	let part_tag = problem.part.as_ref().map(|part| {
		div()
			.relative()
			.px(px(8.))
			.py(px(2.))
			.child(pixel::notched_backdrop(tokens.surface.well, None))
			.child(Words::new(format!("Part {part}"), Role::Count, spot).named("lesson", "problem-part"))
	});
	let has_printed_piece = problem.piece.as_ref().and_then(|p| p.bytes.as_ref()).is_some();
	let printed_key = (has_printed_piece && !pane.printed_in_step_line).then(|| {
		let page = pane.page.clone();
		Key::new(ctl("lesson", "piece-printed"), KeyKind::OnRaised)
			.h(tokens.size.small_key)
			.px(px(10.))
			.selected(pane.printed)
			.child(Words::new("As printed", Role::Key, tokens.text.one).named("lesson", "piece-printed"))
			.on_click(move |_, _, cx| page.update(cx, LessonPage::toggle_printed))
	});
	let fold_key = pane.pinned_fold.filter(|f| f.overflows).map(|fold| {
		let page = pane.page.clone();
		let label = if fold.folded { "Whole problem" } else { "Less" };
		Key::new(ctl("lesson", "turn-whole"), KeyKind::OnRaised)
			.h(tokens.size.small_key)
			.px(px(10.))
			.child(Words::new(label, Role::Key, tokens.text.one).named("lesson", "turn-whole"))
			.on_click(move |_, _, cx| page.update(cx, LessonPage::toggle_problem_whole))
	});
	let head = (heading.is_some() || part_tag.is_some() || printed_key.is_some() || fold_key.is_some()).then(|| {
		h_flex()
			.w_full()
			.gap(px(8.))
			.items_center()
			.children(heading)
			.children(part_tag)
			.child(div().flex_1())
			.children(printed_key)
			.children(fold_key)
	});

	let body = problem_body(problem, pane.printed, spot, cx);
	let choices = problem.choices.as_ref().map(|choices| problem_choices(pane.page, choices, pane.picked, cx));
	let inner = v_flex().w_full().gap(px(14.)).child(body).children(choices);
	let sheet_bg = cx.look().tokens.surface.sheet;

	if let Some(fold) = pane.pinned_fold {
		let limit = if fold.folded { px(fold.fold_height) } else { px(fold.open_height) };
		let scroller = div()
			.id(reg("scroll:lesson:problem"))
			.w_full()
			.max_h(limit)
			.overflow_y_scroll()
			.track_scroll(pane.scroll)
			.child(inner)
			.test_support();
		let framed = with_edge_fades(scroller, pane.scroll, sheet_bg);
		let card = sheet(pane.space_color, cx)
			.id(reg("lesson:problem-pinned"))
			.w_full()
			.flex()
			.flex_col()
			.p(px(20.))
			.gap(px(12.))
			.children(head)
			.child(glide("lesson:problem-pin", framed, window, cx))
			.test_support();
		return card.into_any_element();
	}

	// Wide `TurnPlace::Left`: fills the 58% left split from under the step line to the foot.
	let scroller = div()
		.id(reg_fills("scroll:lesson:problem", "scrolls the open homework problem inside the 58% left split"))
		.w_full()
		.flex_1()
		.min_h_0()
		.overflow_y_scroll()
		.track_scroll(pane.scroll)
		.child(inner)
		.test_support();
	sheet(pane.space_color, cx)
		.id(reg_fills("lesson:problem-left", "fills the 58% left split beside the lesson reading column"))
		.size_full()
		.flex()
		.flex_col()
		.p(px(24.))
		.gap(px(14.))
		.children(head)
		.child(with_edge_fades(scroller, pane.scroll, sheet_bg).flex_1())
		.test_support()
		.into_any_element()
}

fn problem_body(problem: &OpenProblem, printed: bool, accent: Hsla, cx: &mut App) -> AnyElement {
	if let Some(piece) = &problem.piece
		&& let Some(bytes) = &piece.bytes
		&& let Some(picture) = inked_image(bytes, printed, cx)
	{
		let tokens = &cx.look().tokens;
		let aspect = piece.aspect.clamp(0.4, 3.0);
		return v_flex()
			.id(reg("lesson:problem-piece"))
			.w_full()
			.gap(px(8.))
			.child(div().id(reg("lesson:problem-piece-image")).w_full().aspect_ratio(aspect).rounded(tokens.radius.row).overflow_hidden().child(img(ImageSource::Render(picture)).size_full()).test_support())
			.child(Words::new(piece.caption.clone(), Role::Ui, tokens.text.three).named("lesson", "problem-piece-caption"))
			.test_support()
			.into_any_element();
	}
	let text_one = cx.look().tokens.text.one;
	let paragraphs: Vec<AnyElement> = problem
		.statement
		.split("\n\n")
		.filter(|p| !p.trim().is_empty())
		.enumerate()
		.map(|(i, para)| {
			let trimmed = para.trim();
			let active_part = problem.part.as_deref().is_some_and(|part| matches_part_prefix(trimmed, part));
			let line = in_role(Role::Reading, text_one, cx).w_full().child(math_line(("lesson-problem", i), SharedString::from(trimmed.to_owned())));
			if active_part {
				div().w_full().pl(px(12.)).border_l_2().border_color(accent).child(line).into_any_element()
			} else {
				line.into_any_element()
			}
		})
		.collect();
	v_flex().id(reg("lesson:problem-statement")).w_full().gap(px(10.)).children(paragraphs).test_support().into_any_element()
}

fn matches_part_prefix(paragraph: &str, part: &str) -> bool {
	let lower = paragraph.to_ascii_lowercase();
	let target = part.trim().trim_matches(|c| c == '(' || c == ')' || c == '.').to_ascii_lowercase();
	if target.is_empty() {
		return false;
	}
	lower.starts_with(&format!("({target})")) || lower.starts_with(&format!("{target})")) || lower.starts_with(&format!("{target}.")) || lower.starts_with(&format!("part {target}"))
}

fn problem_choices(page: &Entity<LessonPage>, choices: &ProblemChoices, (picked, walked): (&[usize], Option<usize>), cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let hint = choices.multi_select.then(|| Words::new("Select all that apply", Role::Ui, tokens.text.two).named("lesson", "problem-multi-hint"));
	let rows = choices.labels.iter().enumerate().map(|(at, label)| {
		let selected = picked.contains(&at);
		let letter = char::from(b'A' + (at as u8 % 26)).to_string();
		let page = page.clone();
		let ink = if selected { tokens.surface.page } else { tokens.text.one };
		let mark_ink = if selected { tokens.surface.page } else { tokens.text.two };
		let mark = div()
			.w(px(20.))
			.flex_none()
			.child(Words::new(letter, Role::Count, mark_ink).named("lesson", &format!("problem-choice-letter-{at}")));
		let plate_bg = if selected { tokens.text.one } else { tokens.surface.well };
		let mut key = Key::new(ctl("lesson", &format!("problem-choice-{at}")), KeyKind::Flat)
			.w_full()
			.min_h(px(56.))
			.px(px(16.))
			.py(px(14.))
			.gap(px(12.))
			.corner(tokens.radius.block)
			.selected(selected)
			.child(mark)
			.child(div().flex_1().min_w_0().child(in_role(Role::Talk, ink, cx).child(math_line(("lesson-problem-choice", at), label.clone()))))
			.on_click(move |_, _, cx| page.update(cx, |page, cx| page.pick_problem_choice(at, cx)));
		if selected {
			key = key.fill(tokens.text.one);
		}
		let ring = (walked == Some(at) && !selected).then_some(tokens.text.three);
		div().relative().w_full().child(pixel::notched_backdrop(plate_bg, ring)).child(key)
	});
	let page_keys = page.clone();
	v_flex()
		.id(reg("lesson:problem-choices"))
		.w_full()
		.gap(px(8.))
		.on_key_down(move |event: &KeyDownEvent, window, cx| {
			if let Some(input) = parse_choice_key(event)
				&& page_keys.update(cx, |page, cx| page.handle_choice_key(input, true, window, cx))
			{
				cx.stop_propagation();
			}
		})
		.children(hint)
		.children(rows)
		.test_support()
		.into_any_element()
}
