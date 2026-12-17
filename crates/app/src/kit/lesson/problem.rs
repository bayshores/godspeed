//! The open homework or practice problem pinned as a strip over the single-column reading sheet.
//! Folded it is a still excerpt, whole lines of the part the learner is on, with no scroll;
//! "Whole problem" glides it open to its text, up to its cap, scrolling there, and then reads "Less".
//! A printed problem page carries "As printed" and "Enlarge" in the strip's head row.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, ImageSource, KeyDownEvent, ScrollHandle, SharedString, TestSupportExt as _, Toggled, Window, div, img, px};
use gs_core::session::question_core::choice_letter;

use super::figure::visual_figure;
use super::figure_image::picture_on;
use crate::derive::lesson::WARM_UP;
use crate::derive::lesson_layout::problem_message;
use crate::derive::test_runs::TestWords;
use crate::kit::figure_sheet::figure_key;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::measured::measured;
use crate::kit::lesson::choices::parse_choice_key;
use crate::kit::pixel;
use crate::kit::scroll_edges::{SCROLL_GUTTER, with_edge_fades};
use crate::kit::sheet::sheet;
use crate::kit::tool_words::tool_words;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{clipping, ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::pages::lesson::{Enlarged, LessonPage};
use crate::reading::{column_width, math_line_within, width_sensor};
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
	/// How the pinned strip folds above the lesson's reading column.
	pub(crate) strip: StripFold,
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

/// The paragraphs of a problem's statement.
fn paragraphs(problem: &OpenProblem) -> impl Iterator<Item = &str> {
	problem.statement.split("\n\n").map(str::trim).filter(|p| !p.is_empty())
}

/// The paragraph the folded strip shows: the part the learner is on, else the statement's first.
fn current_paragraph(problem: &OpenProblem) -> Option<(usize, &str)> {
	let on_part = |(_, para): &(usize, &str)| problem.part.as_deref().is_some_and(|part| matches_part_prefix(para, part));
	paragraphs(problem).enumerate().find(on_part).or_else(|| paragraphs(problem).enumerate().next())
}

/// The words the folded strip shows: the current paragraph, with a formula that stands alone right
/// after it set in its line, so "Find the transform of" never loses what it is about. A formula of
/// several rows stays under "Whole problem".
fn excerpt_words(problem: &OpenProblem) -> Option<(usize, String)> {
	let (at, para) = current_paragraph(problem)?;
	let formula = paragraphs(problem).nth(at + 1).filter(|next| next.starts_with("$$") && !next.contains("\\\\") && !next.contains("\\begin"));
	Some((at, formula.map_or_else(|| para.to_owned(), |formula| format!("{para} {}", formula.replace("$$", "$")))))
}

/// Whether the folded excerpt of `lines` lines, `line_h` tall each, leaves part of the problem
/// unseen, so "Whole problem" shows: other paragraphs, a printed page or a figure, or the current part
/// drawn taller than the excerpt on the last frame (`part_h`, none before it is first drawn). A
/// problem's choices are never in the excerpt.
pub(crate) fn excerpt_hides(problem: &OpenProblem, lines: usize, line_h: f32, part_h: Option<f32>) -> bool {
	if paragraphs(problem).count() > 1 || problem.choices.is_some() || problem.figure.is_some() || problem.test.is_some() || problem.piece.as_ref().and_then(|p| p.bytes.as_ref()).is_some() {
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

/// The open problem's sheet: the card in a wide room, the strip in one column.
pub(crate) fn open_problem_pane(pane: &ProblemPane<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let part_h = part_height(window, cx);
	let width = column_width("lesson:problem-text-w", window, cx);
	let drawn = *part_h.read(cx);
	let tokens = &cx.look().tokens;
	let line_h = f32::from(tokens.type_.reading.line);
	let problem = pane.problem;
	let spot = tokens.spot(pane.space_color);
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
	let printed_bytes = problem.piece.as_ref().and_then(|p| p.bytes.clone());
	let printed_keys = printed_bytes.map(|bytes| {
		let tone = tokens.text.two;
		let (toggle_page, enlarge_page) = (pane.page.clone(), pane.page.clone());
		let as_printed = figure_key("lesson", "piece-printed", IconName::File, "As printed", tone).on(pane.printed).on_click(move |_, _, cx| toggle_page.update(cx, LessonPage::toggle_printed));
		let enlarge = figure_key("lesson", "piece-enlarge", IconName::Maximize, "Enlarge", tone).on_click(move |_, window, cx| enlarge_page.update(cx, |page, cx| page.enlarge(Enlarged::Page(bytes.clone()), window, cx)));
		[as_printed, enlarge]
	});
	let fold = pane.strip;
	let fold_key = excerpt_hides(problem, fold.lines, line_h, drawn).then(|| {
		let page = pane.page.clone();
		let label = if fold.folded { "Whole problem" } else { "Less" };
		Key::new(ctl("lesson", "turn-whole"), KeyKind::Tile)
			.h(tokens.size.key)
			.px(px(10.))
			.child(Words::new(label, Role::Key, tokens.text.one).named("lesson", "turn-whole"))
			.on_click(move |_, _, cx| page.update(cx, LessonPage::toggle_problem_whole))
	});
	let head = (part_tag.is_some() || printed_keys.is_some() || fold_key.is_some()).then(|| {
		h_flex()
			.w_full()
			.flex_none()
			.gap(px(8.))
			.items_center()
			.children(part_tag)
			.child(div().flex_1())
			.children(printed_keys.into_iter().flatten())
			.children(fold_key)
	});

	let column = TextColumn { accent: spot, width: &width, page: pane.page };
	let body = problem_body(problem, pane.printed, column, &part_h, cx);
	// The folded strip shows text only, so its figure is not drawn.
	let figure = problem.figure.as_ref().filter(|_| !fold.folded).map(|fig| visual_figure(pane.page, fig, "problem-figure", spot, cx));
	let choices = problem.choices.as_ref().map(|choices| problem_choices(pane.page, choices, pane.picked, window, cx));
	let test = problem.test.as_ref().map(|test| problem_test(test, cx));
	let inner = v_flex().w_full().gap(px(14.)).child(body).children(test).children(figure).children(choices);
	let sheet_bg = cx.look().tokens.surface.sheet;
	let quiet = cx.look().tokens.text.two;

	let shown: Vec<AnyElement> = if fold.folded {
		// One quiet line of the test's latest run: the command, the file and a failure's lines are
		// under "Whole problem".
		let run = problem.test.as_ref().and_then(|test| test.said.clone()).map(|said| Words::new(said, Role::Ui, quiet).named("lesson", "problem-test-latest").cut().into_any_element());
		// Send sends the picks too, so a strip folded over them says which they are.
		let picks = Some(problem_message(pane.picked.0, "")).filter(|words| !words.is_empty()).map(|words| Words::new(words, Role::Ui, quiet).named("lesson", "problem-picks").cut().into_any_element());
		excerpt(problem, pane.printed, column, (fold.lines, &part_h), cx).into_iter().chain(run).chain(picks).collect()
	} else {
		let scroller = div().id(reg("scroll:lesson:problem")).w_full().max_h(px(fold.open_cap)).overflow_y_scroll().track_scroll(pane.scroll).child(inner).test_support();
		vec![with_edge_fades(scroller, pane.scroll, sheet_bg).into_any_element()]
	};
	let body = v_flex().mr(px(-SCROLL_GUTTER)).pr(px(if fold.folded { SCROLL_GUTTER } else { 0. })).gap(px(6.)).children(shown);
	sheet(cx)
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
		.into_any_element()
}

/// The folded strip's still excerpt: `lines` whole lines of the current part (or the top of a
/// printed page), cut at a line's foot with no fade. None for a problem with no text.
fn excerpt(problem: &OpenProblem, printed: bool, column: TextColumn<'_>, (lines, part_h): (usize, &Entity<Option<f32>>), cx: &mut App) -> Option<AnyElement> {
	let line_h = f32::from(cx.look().tokens.type_.reading.line);
	let shown: AnyElement = if problem.piece.as_ref().and_then(|p| p.bytes.as_ref()).is_some() {
		problem_body(problem, printed, column, part_h, cx)
	} else {
		let (at, words) = excerpt_words(problem)?;
		v_flex().w_full().child(column.sensor()).child(measured(paragraph(problem, at, &words, column, cx), part_h.clone())).into_any_element()
	};
	Some(clipping(v_flex(), "lesson:problem-excerpt").w_full().max_h(px(line_h * lines as f32)).child(shown).test_support().into_any_element())
}

/// One paragraph of a problem's statement, the part the learner is on marked at its left, its
/// math fitted to the text column `width`.
fn paragraph(problem: &OpenProblem, at: usize, para: &str, TextColumn { accent, width, .. }: TextColumn<'_>, cx: &App) -> AnyElement {
	let active_part = problem.part.as_deref().is_some_and(|part| matches_part_prefix(para, part));
	let room = if active_part { Arc::new(AtomicU32::new((f32::from_bits(width.load(Ordering::Relaxed)) - PART_INDENT).to_bits())) } else { width.clone() };
	let line = in_role(Role::Reading, cx.look().tokens.text.one, cx).w_full().child(math_line_within(("lesson-problem", at), SharedString::from(para.to_owned()), room));
	if active_part { div().w_full().pl(px(PART_INDENT - 2.)).border_l_2().border_color(accent).child(line).into_any_element() } else { line.into_any_element() }
}

fn problem_body(problem: &OpenProblem, printed: bool, column: TextColumn<'_>, part_h: &Entity<Option<f32>>, cx: &mut App) -> AnyElement {
	if let Some(piece) = &problem.piece
		&& let Some(bytes) = &piece.bytes
		&& let Some(picture) = picture_on(bytes, printed, cx)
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
	let current = current_paragraph(problem).map(|(at, _)| at);
	let shown: Vec<AnyElement> = paragraphs(problem)
		.enumerate()
		.map(|(at, para)| {
			let drawn = paragraph(problem, at, para, column, cx);
			if Some(at) == current { measured(drawn, part_h.clone()) } else { drawn }
		})
		.collect();
	v_flex().id(reg("lesson:problem-statement")).w_full().gap(px(10.)).child(column.sensor()).children(shown).test_support().into_any_element()
}

/// A folder chat's coding problem: the command that tests it and the learner's file, then the
/// latest run in the words the terminal prints, a failure with the last lines it printed.
fn problem_test(test: &TestWords, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let row = |label: &'static str, name: &str, value: &str| {
		h_flex()
			.w_full()
			.items_start()
			.gap(px(8.))
			.child(Words::new(label, Role::Ui, tokens.text.two).named("lesson", &format!("{name}-label")))
			.child(div().flex_1().min_w_0().child(Words::new(value.to_owned(), Role::Code, tokens.text.one).named("lesson", name).wraps()))
	};
	v_flex()
		.id(reg("lesson:problem-test"))
		.w_full()
		.gap(px(6.))
		.child(row("Test", "problem-test-command", &test.command))
		.child(row("File", "problem-test-file", &test.file))
		.children(test.said.clone().map(|said| Words::new(said, Role::Ui, tokens.text.one).named("lesson", "problem-test-run").wraps()))
		.children(test.printed.clone().map(|printed| Words::new(printed, Role::Code, tokens.text.two).named("lesson", "problem-test-printed").wraps()))
		.test_support()
		.into_any_element()
}

fn matches_part_prefix(paragraph: &str, part: &str) -> bool {
	let lower = paragraph.to_ascii_lowercase();
	let target = part.trim().trim_matches(|c| c == '(' || c == ')' || c == '.').to_ascii_lowercase();
	if target.is_empty() {
		return false;
	}
	lower.starts_with(&format!("({target})")) || lower.starts_with(&format!("{target})")) || lower.starts_with(&format!("{target}.")) || lower.starts_with(&format!("part {target}"))
}

fn problem_choices(page: &Entity<LessonPage>, choices: &ProblemChoices, (picked, walked): (&[usize], Option<usize>), window: &mut Window, cx: &mut App) -> AnyElement {
	let ink = cx.look().tokens.text.one;
	let labels: Vec<AnyElement> = choices.labels.iter().enumerate().map(|(at, label)| tool_words("lesson", &format!("problem-choice-{at}"), label, (Role::Talk, ink), window, cx)).collect();
	let tokens = &cx.look().tokens;
	let hint = choices.multi_select.then(|| Words::new("Select all that apply", Role::Ui, tokens.text.two).named("lesson", "problem-multi-hint"));
	// While a question waits the box answers it, so the problem's choices rest until it is answered;
	// in a read-only chat they always rest.
	let resting = {
		let page = page.read(cx);
		!page.homework.has_pinned_problem(&page.waits) || page.unsorted()
	};
	let rows = labels.into_iter().enumerate().map(|(at, label)| {
		let selected = picked.contains(&at);
		let letter = choice_letter(at).to_string();
		let page = page.clone();
		let mark = div()
			.w(px(20.))
			.flex_none()
			.child(Words::new(letter, Role::Count, tokens.text.two).named("lesson", &format!("problem-choice-letter-{at}")));
		let key = Key::new(ctl("lesson", &format!("problem-choice-{at}")), KeyKind::Row)
			.w_full()
			.min_h(px(56.))
			.px(px(16.))
			.py(px(14.))
			.gap(px(12.))
			.corner(tokens.radius.block)
			.aria_toggled(if selected { Toggled::True } else { Toggled::False })
			.disabled(resting)
			.child(mark)
			.child(div().flex_1().min_w_0().child(label))
			.on_click(move |_, _, cx| page.update(cx, |page, cx| page.pick_problem_choice(at, cx)));
		// Its backdrop takes the lit tone, as a question's picked choice does: the one lit key is Send.
		let fill = if selected { tokens.glass.lit.fill } else { tokens.surface.well };
		let ring = (walked == Some(at) && !selected).then_some(tokens.text.three);
		div().relative().w_full().child(pixel::notched_backdrop(fill, ring)).child(key)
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

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_folded_strip_keeps_a_formula_with_the_words_that_lead_into_it() {
		let excerpt = |statement: &str, part: Option<&'static str>| {
			let problem = OpenProblem { tool_call_id: "p".into(), number: None, statement: statement.to_owned().into(), part: part.map(SharedString::from), piece: None, choices: None, figure: None, sent_after_open: true, test: None };
			excerpt_words(&problem).map(|(_, words)| words)
		};
		assert_eq!(excerpt("Find the transform of\n\n$$F(s)=\\frac{1}{s}.$$\n\nShow your work.", None).as_deref(), Some("Find the transform of $F(s)=\\frac{1}{s}.$"));
		assert_eq!(excerpt("One.\n\n(a) Solve\n\n$$x=1$$", Some("a")).as_deref(), Some("(a) Solve $x=1$"));
		assert_eq!(excerpt("First.\n\nSecond.", None).as_deref(), Some("First."));
		assert_eq!(excerpt("Solve\n\n$$a=1 \\\\ b=2$$", None).as_deref(), Some("Solve"), "rows do not fit a line");
		assert_eq!(excerpt("", None), None);
	}
}
