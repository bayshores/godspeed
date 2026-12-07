//! The open homework or practice problem on its own sheet:
//! - On wide rooms (`TurnPlace::Left`), a full-height card left of the conversation sheet,
//!   scrolling inside when longer (never truncated to a 1-line strip).
//! - On narrow rooms or beside a side dock (`TurnPlace::Pinned`), a strip over the lesson sheet.
//!   Folded it is a still excerpt of the current part; "Whole problem" glides it open up to its
//!   cap so the conversation below never collapses.
//! - A printed problem page carries "As printed" and "Enlarge" in the sheet's head row.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, ImageSource, KeyDownEvent, ScrollHandle, SharedString, TestSupportExt as _, Window, div, img, px};

use super::figure::visual_figure;
use super::figure_image::picture_on;
use crate::derive::lesson::WARM_UP;
use crate::kit::figure_sheet::figure_key;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::lesson::choices::parse_choice_key;
use crate::kit::pixel;
use crate::kit::scroll_edges::{SCROLL_GUTTER, with_edge_fades};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{clipping, ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::pages::lesson::{Enlarged, LessonPage};
use crate::reading::{column_width, math_line, math_line_within, prompt_code_style, width_sensor};
use crate::records::lesson_sheets::{OpenProblem, ProblemChoices};

/// Inputs for drawing the open problem's sheet.
pub(crate) struct ProblemPane<'a> {
	pub(crate) page: &'a Entity<LessonPage>,
	pub(crate) problem: &'a OpenProblem,
	pub(crate) scroll: &'a ScrollHandle,
	pub(crate) printed: bool,
	/// The picked choices and the row the keys walked to.
	pub(crate) picked: (&'a [usize], Option<usize>),
	pub(crate) space_color: Option<usize>,
	/// `Some` for the pinned strip on narrow rooms; `None` for the full-height side card on wide rooms.
	pub(crate) strip: Option<StripFold>,
	/// Not one of the lesson's listed problems, which its tag says (`WARM_UP`).
	pub(crate) warm_up: bool,
}

/// The strip's padding at its top and foot, and the gap under its head row.
pub(crate) const STRIP_TOP: f32 = 16.;
pub(crate) const STRIP_FOOT: f32 = 20.;
pub(crate) const STRIP_GAP: f32 = 12.;

/// How the strip folds.
#[derive(Clone, Copy)]
pub(crate) struct StripFold {
	pub(crate) folded: bool,
	/// The most the problem takes open; past it the problem scrolls inside the strip.
	pub(crate) open_cap: f32,
	/// The whole lines of the current part the folded strip shows, never fewer than two.
	pub(crate) lines: usize,
}

/// The logical paragraphs of a problem's statement, keeping fenced code blocks intact even when
/// they contain blank lines.
fn paragraphs(problem: &OpenProblem) -> Vec<String> {
	let mut out = Vec::new();
	let mut current = String::new();
	let mut in_fence = false;
	for line in problem.statement.lines() {
		let trimmed = line.trim();
		if trimmed.starts_with("```") {
			in_fence = !in_fence;
		}
		if !in_fence && trimmed.is_empty() {
			let chunk = current.trim();
			if !chunk.is_empty() {
				out.push(chunk.to_owned());
			}
			current.clear();
		} else {
			if !current.is_empty() {
				current.push('\n');
			}
			current.push_str(line);
		}
	}
	let tail = current.trim();
	if !tail.is_empty() {
		out.push(tail.to_owned());
	}
	out
}

/// The paragraph the folded strip shows: the part the learner is on, else the statement's first.
fn current_paragraph<'a>(problem: &OpenProblem, paras: &'a [String]) -> Option<(usize, &'a str)> {
	let on_part = |(_, para): &(usize, &String)| problem.part.as_deref().is_some_and(|part| matches_part_prefix(para, part));
	paras
		.iter()
		.enumerate()
		.find(on_part)
		.or_else(|| paras.iter().enumerate().next())
		.map(|(at, p)| (at, p.as_str()))
}

/// Whether the folded excerpt of `lines` lines, `line_h` tall each, leaves part of the problem
/// unseen, so "Whole problem" shows: other paragraphs, a printed page or a figure, or the current part
/// drawn taller than the excerpt on the last frame (`part_h`, none before it is first drawn). A
/// problem with choices never folds.
pub(crate) fn excerpt_hides(problem: &OpenProblem, lines: usize, line_h: f32, part_h: Option<f32>) -> bool {
	if problem.choices.is_some() {
		return false;
	}
	if paragraphs(problem).len() > 1 || problem.figure.is_some() || problem.piece.as_ref().and_then(|p| p.bytes.as_ref()).is_some() {
		return true;
	}
	part_h.is_none_or(|drawn| drawn > line_h * lines as f32 + 1.)
}

/// The current part's height as the last frame drew it, in the folded excerpt or the open problem.
fn part_height(window: &mut Window, cx: &mut App) -> Entity<Option<f32>> {
	window.use_keyed_state("lesson:problem-part-h", cx, |_, _| None)
}

/// The current part's mark: its rule and the gap after it.
const PART_INDENT: f32 = 14.;

/// What a problem's text is drawn with: the current part's mark, and the width of its column,
/// measured into `width` (telling `page` when it changes) so its math fits the sheet.
#[derive(Clone, Copy)]
struct TextColumn<'a> {
	accent: Hsla,
	width: &'a Arc<AtomicU32>,
	page: &'a Entity<LessonPage>,
}

impl TextColumn<'_> {
	fn sensor(self) -> AnyElement {
		width_sensor(self.width.clone(), self.page.downgrade())
	}
}

/// `part` at its whole height, which is written to `part_h` after each layout.
fn measured(part: AnyElement, part_h: Entity<Option<f32>>) -> AnyElement {
	v_flex()
		.w_full()
		.child(div().flex_none().w_full().child(part))
		.on_children_prepainted(move |children, window, cx| {
			let Some(drawn) = children.first().map(|part| f32::from(part.size.height)) else { return };
			if *part_h.read(cx) != Some(drawn) {
				part_h.update(cx, |part_h, _| {
					*part_h = Some(drawn);
				});
				crate::motion::redraw_next_frame(window);
			}
		})
		.into_any_element()
}

fn problem_head(pane: &ProblemPane<'_>, spot: Hsla, line_h: f32, drawn: Option<f32>, cx: &App) -> Option<AnyElement> {
	let tokens = &cx.look().tokens;
	let problem = pane.problem;
	let tag = match (&problem.part, pane.warm_up) {
		(Some(part), _) => Some((format!("Part {part}"), "problem-part")),
		(None, true) => Some((WARM_UP.to_owned(), "problem-warm-up")),
		(None, false) => None,
	};
	let part_tag = tag.map(|(words, name)| {
		div()
			.relative()
			.px(px(8.))
			.py(px(2.))
			.child(pixel::notched_backdrop(tokens.surface.well, None))
			.child(Words::new(words, Role::Count, spot).named("lesson", name))
	});
	let printed_keys = problem.piece.as_ref().and_then(|p| p.bytes.clone()).map(|bytes| {
		let tone = tokens.text.two;
		let (toggle_page, enlarge_page) = (pane.page.clone(), pane.page.clone());
		let as_printed = figure_key("lesson", "piece-printed", IconName::File, "As printed", tone).selected(pane.printed).on_click(move |_, _, cx| toggle_page.update(cx, LessonPage::toggle_printed));
		let enlarge = figure_key("lesson", "piece-enlarge", IconName::Maximize, "Enlarge", tone).on_click(move |_, window, cx| enlarge_page.update(cx, |page, cx| page.enlarge(Enlarged::Page(bytes.clone()), window, cx)));
		[as_printed, enlarge]
	});
	let fold_key = pane.strip.filter(|fold| excerpt_hides(problem, fold.lines, line_h, drawn)).map(|fold| {
		let page = pane.page.clone();
		let label = if fold.folded { "Whole problem" } else { "Less" };
		Key::new(ctl("lesson", "turn-whole"), KeyKind::OnRaised)
			.h(tokens.size.small_key)
			.px(px(10.))
			.child(Words::new(label, Role::Key, tokens.text.one).named("lesson", "turn-whole"))
			.on_click(move |_, _, cx| page.update(cx, LessonPage::toggle_problem_whole))
	});
	(part_tag.is_some() || printed_keys.is_some() || fold_key.is_some()).then(|| {
		h_flex()
			.w_full()
			.flex_none()
			.gap(px(8.))
			.items_center()
			.children(part_tag)
			.child(div().flex_1())
			.children(printed_keys.into_iter().flatten())
			.children(fold_key)
			.into_any_element()
	})
}

/// The open problem's sheet: the card in a wide room, the strip in one column.
pub(crate) fn open_problem_pane(pane: &ProblemPane<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let part_h = part_height(window, cx);
	let width = column_width("lesson:problem-text-w", window, cx);
	let drawn = *part_h.read(cx);
	let tokens = &cx.look().tokens;
	let line_h = f32::from(tokens.type_.reading.line);
	let problem = pane.problem;
	let spot = tokens.spot(pane.space_color);
	let head = problem_head(pane, spot, line_h, drawn, cx);

	let column = TextColumn { accent: spot, width: &width, page: pane.page };
	let paras = paragraphs(problem);
	let body = problem_body(problem, &paras, pane.printed, column, &part_h, cx);
	// The folded strip shows text only, so its figure is not drawn.
	let folded = pane.strip.is_some_and(|fold| fold.folded);
	let figure = problem.figure.as_ref().filter(|_| !folded).map(|fig| visual_figure(pane.page, fig, "problem-figure", spot, cx));
	let choices = problem.choices.as_ref().map(|choices| problem_choices(pane.page, choices, pane.picked, cx));
	let inner = v_flex().w_full().gap(px(14.)).child(body).children(figure).children(choices);
	let sheet_bg = cx.look().tokens.surface.sheet;

	if let Some(fold) = pane.strip {
		let shown = if fold.folded {
			excerpt(problem, &paras, pane.printed, column, (fold.lines, &part_h), cx)
		} else {
			let scroller = div().id(reg("scroll:lesson:problem")).w_full().max_h(px(fold.open_cap)).overflow_y_scroll().track_scroll(pane.scroll).child(inner).test_support();
			Some(with_edge_fades(scroller, pane.scroll, sheet_bg).into_any_element())
		};
		let body = div().mr(px(-SCROLL_GUTTER)).pr(px(if fold.folded { SCROLL_GUTTER } else { 0. })).children(shown);
		return sheet(pane.space_color, cx)
			.id(reg("lesson:problem-strip"))
			.w_full()
			.flex_none()
			.flex()
			.flex_col()
			.px(px(24.))
			.pt(px(STRIP_TOP))
			.pb(px(STRIP_FOOT))
			.gap(px(STRIP_GAP))
			.children(head)
			.child(glide("lesson:problem-pin", body, window, cx))
			.test_support()
			.into_any_element();
	}

	let scroller = div()
		.id(reg_fills("scroll:lesson:problem", "scrolls the open problem inside its card"))
		.w_full()
		.flex_1()
		.min_h_0()
		.overflow_y_scroll()
		.track_scroll(pane.scroll)
		.child(inner)
		.test_support();
	sheet(pane.space_color, cx)
		.id(reg_fills("lesson:problem-card", "reaches the lesson sheet's foot beside it"))
		.size_full()
		.flex()
		.flex_col()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(14.))
		.children(head)
		.child(with_edge_fades(scroller, pane.scroll, sheet_bg).flex_1().mr(px(-SCROLL_GUTTER)))
		.test_support()
		.into_any_element()
}

/// The folded strip's still excerpt: `lines` whole lines of the current part (or the top of a
/// printed page), cut at a line's foot with no fade. None for a problem with no text.
fn excerpt(problem: &OpenProblem, paras: &[String], printed: bool, column: TextColumn<'_>, (lines, part_h): (usize, &Entity<Option<f32>>), cx: &mut App) -> Option<AnyElement> {
	let line_h = f32::from(cx.look().tokens.type_.reading.line);
	let shown: AnyElement = if problem.piece.as_ref().and_then(|p| p.bytes.as_ref()).is_some() {
		problem_body(problem, paras, printed, column, part_h, cx)
	} else {
		let (at, para) = current_paragraph(problem, paras)?;
		v_flex().w_full().child(column.sensor()).child(measured(paragraph(problem, at, para, column, cx), part_h.clone())).into_any_element()
	};
	Some(clipping(v_flex(), "lesson:problem-excerpt").w_full().max_h(px(line_h * lines as f32)).child(shown).test_support().into_any_element())
}

/// One paragraph of a problem's statement, the part the learner is on marked at its left, its
/// math fitted to the text column `width`.
fn paragraph(problem: &OpenProblem, at: usize, para: &str, TextColumn { accent, width, .. }: TextColumn<'_>, cx: &App) -> AnyElement {
	let active_part = problem.part.as_deref().is_some_and(|part| matches_part_prefix(para, part));
	let room = if active_part { Arc::new(AtomicU32::new((f32::from_bits(width.load(Ordering::Relaxed)) - PART_INDENT).to_bits())) } else { width.clone() };
	let line = in_role(Role::Reading, cx.look().tokens.text.one, cx)
		.id(reg(&format!("lesson:problem-para-{at}")))
		.w_full()
		.child(
			math_line_within(("lesson-problem", at), SharedString::from(para.to_owned()), room)
				.style(prompt_code_style(cx))
				.code_block_actions(|_, _, _| div().into_any_element()),
		)
		.test_support();
	if active_part { div().w_full().pl(px(PART_INDENT - 2.)).border_l_2().border_color(accent).child(line).into_any_element() } else { line.into_any_element() }
}

fn problem_body(problem: &OpenProblem, paras: &[String], printed: bool, column: TextColumn<'_>, part_h: &Entity<Option<f32>>, cx: &mut App) -> AnyElement {
	// Set into the strip's or card's sheet, the page is inked on the well, as in the reading column.
	let well = cx.look().tokens.surface.well;
	if let Some(piece) = &problem.piece
		&& let Some(bytes) = &piece.bytes
		&& let Some(picture) = picture_on(bytes, printed, well, cx)
	{
		let tokens = &cx.look().tokens;
		// Size the box to the cropped piece's own pixels, not the whole page's aspect, so
		// `ObjectFit::Contain` does not center a wide strip below a narrow strip's viewport.
		let natural = picture.size(0);
		let aspect = if natural.width.0 > 0 && natural.height.0 > 0 {
			(natural.width.0 as f32 / natural.height.0 as f32).clamp(0.25, 16.0)
		} else {
			piece.aspect.clamp(0.4, 3.0)
		};
		return v_flex()
			.id(reg("lesson:problem-piece"))
			.w_full()
			.flex_none()
			.gap(px(8.))
			.child(div().id(reg("lesson:problem-piece-image")).w_full().flex_none().aspect_ratio(aspect).rounded(tokens.radius.row).overflow_hidden().child(img(ImageSource::Render(picture)).size_full()).test_support())
			.child(Words::new(piece.caption.clone(), Role::Ui, tokens.text.three).named("lesson", "problem-piece-caption"))
			.test_support()
			.into_any_element();
	}
	let current = current_paragraph(problem, paras).map(|(at, _)| at);
	let shown: Vec<AnyElement> = paras
		.iter()
		.enumerate()
		.map(|(at, para)| {
			let drawn = paragraph(problem, at, para, column, cx);
			if Some(at) == current { measured(drawn, part_h.clone()) } else { drawn }
		})
		.collect();
	v_flex().id(reg("lesson:problem-statement")).w_full().gap(px(10.)).child(column.sensor()).children(shown).test_support().into_any_element()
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
	// While a question waits the box answers it, so the problem's choices rest until it is answered.
	let resting = {
		let page = page.read(cx);
		!page.homework.has_pinned_problem(&page.waits)
	};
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
			.disabled(resting)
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
