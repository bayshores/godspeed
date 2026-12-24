//! The open homework or practice problem, whole from its first line: a head with its name, the
//! part the learner is on and a printed page's keys, then its text, test, figure and choices. It
//! is the first card of the right column's Plan tab, and with no right column it opens over the
//! chat from the plan bar.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Hsla, ImageSource, Pixels, SharedString, TestSupportExt as _, Toggled, Window, div, img, px};
use gs_core::session::question_core::choice_letter;

use super::choice_keys::{row_focuses, row_keys};
use super::figure::{problem_outline, visual_figure};
use super::figure_image::picture_on;
use super::focus::{Shows, focus_over};
use crate::derive::lesson::{WARM_UP, is_warm_up};
use crate::derive::test_runs::TestWords;
use crate::kit::figure_sheet::figure_key;
use crate::kit::focus;
use crate::kit::glass;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::lesson::choices::blended_glass;
use crate::kit::pixel;
use crate::kit::scroll_edges::with_edge_fades;
use crate::kit::sheet::sheet;
use crate::kit::tool_words::tool_words;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;
use crate::pages::lesson::{Enlarged, LessonPage};
use crate::reading::{column_width, math_line_within, paragraphs, width_sensor};
use crate::records::lesson_sheets::{OpenProblem, ProblemChoices, ProblemPiece, problem_title};

/// What the open problem is drawn from, read from its page in one go.
pub(crate) struct ProblemSeen {
	problem: OpenProblem,
	printed: bool,
	picked: Vec<usize>,
	walked: Option<usize>,
	/// While a question waits the box answers it, so the choices rest until it is answered; in a
	/// read-only chat they always rest.
	resting: bool,
	/// Not one of the lesson's listed problems, which its tag says (`WARM_UP`).
	warm_up: bool,
}

impl ProblemSeen {
	pub(crate) fn of(page: &LessonPage) -> Option<Self> {
		let problem = page.homework.open_problem.clone()?;
		let warm_up = is_warm_up(problem.number.as_deref(), page.has_problem_list());
		Some(Self {
			problem,
			printed: page.printed,
			picked: page.homework.problem_picked.clone(),
			walked: page.homework.problem_walked,
			resting: !page.homework.problem_takes_picks(&page.waits) || page.unsorted(),
			warm_up,
		})
	}

	/// The problem's name: its number's title, else "Problem".
	pub(crate) fn title(&self) -> SharedString {
		self.problem.number.as_deref().map_or_else(|| SharedString::from("Problem"), |number| problem_title(number).into())
	}
}

/// The open problem's card in the right column's Plan tab.
pub(crate) fn problem_card(page: &Entity<LessonPage>, accent: Hsla, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let seen = ProblemSeen::of(page.read(cx))?;
	let title = Words::new(seen.title(), Role::Section, cx.look().tokens.text.one).named("ow-right", "problem-head");
	let head = h_flex().w_full().flex_wrap().items_center().gap(px(8.)).child(title).children(part_tag(&seen, accent, cx)).child(div().flex_1()).children(printed_keys(page, &seen, accent, cx));
	let content = problem_content(page, &seen, accent, window, cx);
	Some(sheet(cx).id(reg("ow-right:problem")).w_full().p(px(16.)).gap(px(12.)).flex().flex_col().child(head).child(content).test_support().into_any_element())
}

/// The open problem over a chat `room_h` tall, while the plan bar opened it.
pub(crate) fn problem_over(page: &Entity<LessonPage>, accent: Hsla, room_h: Pixels, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let open = match &page.read(cx).enlarged {
		Some((Enlarged::Problem, open, _)) => open.clone(),
		_ => return None,
	};
	let seen = ProblemSeen::of(page.read(cx))?;
	let scroll = page.read(cx).homework.problem_scroll.clone();
	let shows = Shows { name: "problem-focus", title: seen.title() };
	let this = page.clone();
	let close = move |window: &mut Window, cx: &mut App| this.update(cx, |page, cx| page.close_enlarged(window, cx));
	let page = page.clone();
	let body = move |height: Pixels, window: &mut Window, cx: &mut App| {
		let keys = h_flex().w_full().flex_wrap().items_center().gap(px(8.)).children(part_tag(&seen, accent, cx)).child(div().flex_1()).children(printed_keys(&page, &seen, accent, cx));
		let content = v_flex().w_full().gap(px(12.)).child(keys).child(problem_content(&page, &seen, accent, window, cx));
		let scroller = div().id(reg("scroll:lesson:problem")).w_full().h(height).overflow_y_scroll().track_scroll(&scroll).child(content).test_support();
		with_edge_fades(scroller, &scroll, cx.look().tokens.glass.panel.fill).into_any_element()
	};
	Some(focus_over(&open, shows, room_h, body, close, window, cx))
}

/// The part the learner is on, or a warm-up's tag.
fn part_tag(seen: &ProblemSeen, accent: Hsla, cx: &App) -> Option<AnyElement> {
	let (words, name) = match (&seen.problem.part, seen.warm_up) {
		(Some(part), _) => (format!("Part {part}"), "problem-part"),
		(None, true) => (WARM_UP.to_owned(), "problem-warm-up"),
		(None, false) => return None,
	};
	let tokens = &cx.look().tokens;
	Some(div().relative().px(px(8.)).py(px(2.)).child(pixel::notched_backdrop(tokens.surface.well, None)).child(Words::new(words, Role::Count, accent).named("lesson", name)).into_any_element())
}

/// "As printed" and "Enlarge" for a problem shown as its printed page.
fn printed_keys(page: &Entity<LessonPage>, seen: &ProblemSeen, accent: Hsla, cx: &App) -> Vec<AnyElement> {
	let Some(piece) = &seen.problem.piece else { return Vec::new() };
	let Some(bytes) = piece.bytes.clone() else { return Vec::new() };
	let mark = piece.mark_on_picture().map(|at| (at, accent));
	let tone = cx.look().tokens.text.two;
	let (toggle_page, enlarge_page) = (page.clone(), page.clone());
	let as_printed = figure_key("lesson", "piece-printed", IconName::File, "As printed", tone).on(seen.printed).on_click(move |_, _, cx| toggle_page.update(cx, LessonPage::toggle_printed));
	let enlarge = figure_key("lesson", "piece-enlarge", IconName::Maximize, "Enlarge", tone).on_click(move |_, window, cx| enlarge_page.update(cx, |page, cx| page.enlarge(Enlarged::Page(bytes.clone(), mark.clone()), window, cx)));
	vec![as_printed.into_any_element(), enlarge.into_any_element()]
}

/// The current part's mark: its rule and the gap after it.
const PART_INDENT: f32 = 14.;

/// What a problem's text is drawn with: the current part's mark, and the width of its column,
/// measured into `width` (telling `page` when it changes) so its math fits.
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

/// The problem whole: its text from the first line, its test, figure and choices.
fn problem_content(page: &Entity<LessonPage>, seen: &ProblemSeen, accent: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let width = column_width("lesson:problem-text-w", window, cx);
	let problem = &seen.problem;
	let column = TextColumn { accent, width: &width, page };
	let body = problem_body(problem, seen.printed, column, window, cx);
	let test = problem.test.as_ref().map(|test| problem_test(test, cx));
	let figure = problem.figure.as_ref().map(|fig| visual_figure(page, fig, "problem-figure", accent, cx));
	let choices = problem.choices.as_ref().map(|choices| problem_choices(page, choices, seen, window, cx));
	v_flex().w_full().gap(px(14.)).child(body).children(test).children(figure).children(choices).into_any_element()
}

/// The paragraphs of a problem's `statement`, cut again only when the statement changes.
fn kept_paragraphs(statement: &SharedString, window: &mut Window, cx: &mut App) -> Rc<[SharedString]> {
	let kept = window.use_keyed_state("lesson:problem-paragraphs", cx, |_, _| (SharedString::default(), Rc::<[SharedString]>::default()));
	kept.update(cx, |(cut, pieces), _| {
		if cut != statement {
			*cut = statement.clone();
			*pieces = paragraphs(statement).into_iter().map(SharedString::from).collect();
		}
		pieces.clone()
	})
}

/// One paragraph of a problem's statement, the part the learner is on marked at its left, its
/// math fitted to the text column `width`.
fn paragraph(problem: &OpenProblem, at: usize, para: &SharedString, TextColumn { accent, width, .. }: TextColumn<'_>, cx: &App) -> AnyElement {
	let active_part = problem.part.as_deref().is_some_and(|part| matches_part_prefix(para, part));
	let room = if active_part { Arc::new(AtomicU32::new((f32::from_bits(width.load(Ordering::Relaxed)) - PART_INDENT).to_bits())) } else { width.clone() };
	let line = in_role(Role::Reading, cx.look().tokens.text.one, cx)
		.id(ElementId::Name(format!("txt:lesson:problem-paragraph-{at}").into()))
		.w_full()
		.child(math_line_within(("lesson-problem", at), para.clone(), room))
		.test_support();
	if active_part { div().w_full().pl(px(PART_INDENT - 2.)).border_l_2().border_color(accent).child(line).into_any_element() } else { line.into_any_element() }
}

fn problem_body(problem: &OpenProblem, printed: bool, column: TextColumn<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	if let Some(piece) = &problem.piece
		&& let Some(bytes) = &piece.bytes
		&& let Some(picture) = problem_picture(piece, bytes, "problem-piece", (printed, column.accent), cx)
	{
		return picture;
	}
	let shown: Vec<AnyElement> = kept_paragraphs(&problem.statement, window, cx).iter().enumerate().map(|(at, para)| paragraph(problem, at, para, column, cx)).collect();
	v_flex().id(reg("lesson:problem-statement")).w_full().gap(px(10.)).child(column.sensor()).children(shown).test_support().into_any_element()
}

/// The page a problem is printed on, `printed` or in the look's ink, its place marked in `accent`,
/// with the page's number under it. None when `bytes` cannot be read as a picture.
pub(super) fn problem_picture(piece: &ProblemPiece, bytes: &Arc<[u8]>, name: &str, (printed, accent): (bool, Hsla), cx: &mut App) -> Option<AnyElement> {
	let picture = picture_on(bytes, printed, cx)?;
	let tokens = &cx.look().tokens;
	// Size the box to the cropped piece's own pixels, not the whole page's aspect, so
	// `ObjectFit::Contain` does not center a wide strip below a narrow strip's viewport.
	let natural = picture.size(0);
	// A problem on four pages is about five times as tall as it is wide.
	let aspect = (natural.width.0 as f32 / natural.height.0.max(1) as f32).clamp(0.05, 16.0);
	let outline = piece.mark_on_picture().map(|at| problem_outline(&at, accent, cx));
	let image = div()
		.id(reg(&format!("lesson:{name}-image")))
		.relative()
		.w_full()
		.flex_none()
		.aspect_ratio(aspect)
		.rounded(tokens.radius.row)
		.overflow_hidden()
		.child(img(ImageSource::Render(picture)).size_full())
		.children(outline)
		.test_support();
	let caption = Words::new(piece.caption.clone(), Role::Ui, tokens.text.three).named("lesson", &format!("{name}-caption"));
	Some(v_flex().id(reg(&format!("lesson:{name}"))).w_full().flex_none().gap(px(8.)).child(image).child(caption).test_support().into_any_element())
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
	// The label may be bold.
	let lower = paragraph.trim_start_matches(['*', '_']).to_ascii_lowercase();
	let target = part.trim().trim_matches(|c| c == '(' || c == ')' || c == '.').to_ascii_lowercase();
	if target.is_empty() {
		return false;
	}
	// "Part ii", "Part 10" and "Part 1.2" also start with "Part i" and "Part 1", so the part's name must end there.
	let named = lower.strip_prefix(&format!("part {target}")).is_some_and(|rest| !rest.starts_with(char::is_alphanumeric) && !rest.strip_prefix('.').is_some_and(|more| more.starts_with(|c: char| c.is_ascii_digit())));
	let after = lower.strip_prefix(&target).unwrap_or_default();
	// "2.5 mol" is not part 2, nor is "i.e." part i. Chinese puts no space after "2.", so only plain letters count.
	let dotted = after.strip_prefix('.').is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit() || (c.is_ascii_alphabetic() && !target.ends_with(|end: char| end.is_ascii_digit()))));
	// "2.1 Find y" is part 2.1, where "2 blocks" is not part 2.
	let spaced = target.contains('.') && after.starts_with([' ', '*', '_']);
	named || dotted || spaced || after.starts_with(')') || lower.starts_with(&format!("({target})"))
}

fn problem_choices(page: &Entity<LessonPage>, choices: &ProblemChoices, seen: &ProblemSeen, window: &mut Window, cx: &mut App) -> AnyElement {
	let (picked, walked, resting) = (seen.picked.as_slice(), seen.walked, seen.resting);
	let ink = cx.look().tokens.text.one;
	let labels: Vec<AnyElement> = choices.labels.iter().enumerate().map(|(at, label)| tool_words("lesson", &format!("problem-choice-{at}"), label, (Role::Talk, ink), window, cx)).collect();
	let plates: Vec<Glass> = (0..choices.labels.len()).map(|at| blended_glass(&ctl("lesson", &format!("problem-choice-{at}")), picked.contains(&at), window, cx)).collect();
	let focuses = row_focuses("problem-choice", choices.labels.len(), window, cx);
	let tokens = &cx.look().tokens;
	let hint = choices.multi_select.then(|| Words::new("Select all that apply", Role::Ui, tokens.text.two).named("lesson", "problem-multi-hint"));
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
			.with_focus(focuses[at].clone())
			.child(mark)
			.child(div().flex_1().min_w_0().child(label))
			.on_click(move |_, _, cx| page.update(cx, |page, cx| page.pick_problem_choice(at, cx)));
		// Picked, it glides to the lit glass as a check's choice does, though the one lit key is still Send.
		let ring = (walked == Some(at) && !selected && !focus::within(&focuses[at], window, cx)).then(|| div().absolute().inset_0().rounded(tokens.radius.block).border_2().border_color(tokens.text.three));
		div().relative().w_full().child(glass::backdrop(plates[at])).children(ring).child(key)
	});
	v_flex()
		.id(reg("lesson:problem-choices"))
		.w_full()
		.gap(px(8.))
		.children(hint)
		.children(rows)
		.capture_key_down(row_keys(page.clone(), focuses))
		.test_support()
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_paragraph_is_the_part_only_when_the_whole_name_matches() {
		for (paragraph, part) in [("Part i. Show it", "i"), ("Part 1: find x", "(1)"), ("Part a: find x", "a"), ("Part a", "a"), ("(b) Find y", "b"), ("2. Find z", "2"), ("2.Find z", "2"), ("2.", "2"), ("2.\u{6c42}\u{538b}\u{5f3a}", "2"), ("Part 2.\u{6c42}\u{538b}\u{5f3a}", "2"), ("**(b)** Find y", "b"), ("**Part b.** Find y", "b"), ("**b.** Find y", "b"), ("2.1 Find y", "2.1")] {
			assert!(matches_part_prefix(paragraph, part), "{paragraph:?} is part {part:?}");
		}
		for (paragraph, part) in [("Part ii. Show it", "i"), ("Part 10: find x", "1"), ("Part and parcel", "a"), ("Part a: find x", ""), ("2.5 mol of an ideal gas", "2"), ("1.0 kg block", "1"), ("i.e. it holds", "i"), ("A.C. voltage", "a"), ("2 blocks slide", "2"), ("2.10 Find y", "2.1"), ("Part 2.1: find y", "2"), ("* (b) is a row", "b")] {
			assert!(!matches_part_prefix(paragraph, part), "{paragraph:?} is not part {part:?}");
		}
	}

	#[test]
	fn a_line_of_code_that_looks_like_a_part_takes_no_mark() {
		let statement = "(a) Read this.\n\n```c\nint a;\n\n(b);\n```\n\n(b) Fix it.";
		let marked: Vec<String> = paragraphs(statement).into_iter().filter(|piece| matches_part_prefix(piece, "b")).collect();
		assert_eq!(marked, ["(b) Fix it."]);
	}
}
