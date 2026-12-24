//! Headless Mac tests for `TeacherText`: streaming stability, Find across streamed text, one
//! selection across prose/math/code, superscript source marks, and the streamed letter reveal.

use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Context, Entity, HeadlessAppContext, MouseMoveEvent, Pixels, PlatformInput, Point, ScrollDelta, ScrollHandle, TestSupportExt as _, Window, div, point, px, size};

use super::cite::Source;
use super::teacher_text::{FoundAgain, LETTER_FADE, LETTERS_A_SECOND, SourceHovered, SourceOpened, TeacherText, reveal_in};
use crate::headless;
use crate::kit::reg;
use crate::look::ActiveLook as _;
use crate::motion::scroll::Glide;

/// The text in a scrolling column, as the lesson draws a passage.
struct Column {
	scroll: ScrollHandle,
	text: Entity<TeacherText>,
}

impl Render for Column {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		div().id("column").size_full().overflow_y_scroll().track_scroll(&self.scroll).child(self.text.clone()).test_support()
	}
}

fn open(cx: &mut HeadlessAppContext, text: &str, height: f32) -> (AnyWindowHandle, Entity<TeacherText>, ScrollHandle) {
	let text = text.to_owned();
	let scroll = ScrollHandle::new();
	let column = scroll.clone();
	let (window, view) = headless::open(cx, size(px(720.), px(height)), move |_, cx| {
		let text = cx.new(|cx| TeacherText::new(&text, None, cx));
		cx.new(|_| Column { scroll: column, text })
	});
	settle(cx, window);
	let text = cx.update(|cx| view.read(cx).text.clone());
	(window, text, scroll)
}

/// Runs the parses and draws, twice: the first frame is where the view hands the math to the
/// parser, which then parses again.
fn settle(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	for _ in 0..2 {
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	}
}

/// `paragraphs` paragraphs of seven sentences, a formula each, and a code block after every tenth.
fn reply(paragraphs: usize) -> String {
	let mut reply = String::new();
	for paragraph in 0..paragraphs {
		for sentence in 0..7 {
			reply.push_str(&format!("Sentence {sentence} of paragraph {paragraph} adds some more words about the sum. "));
		}
		reply.push_str(&format!("So $\\sum_{{i=1}}^{{{paragraph}}} i = \\frac{{n(n+1)}}{{2}}$ holds.\n\n"));
		if paragraph % 10 == 9 {
			reply.push_str("```python\nprint(sum(range(10)))\n```\n\n");
		}
	}
	reply
}

fn median(times: &mut [Duration]) -> Duration {
	times.sort();
	times[times.len() / 2]
}

#[test]
fn a_reply_streamed_in_pieces_keeps_what_it_showed() {
	let mut cx = headless::context();
	let (window, teacher, _) = open(&mut cx, "", 900.);
	let reply = reply(12);
	let pieces: Vec<&str> = reply.as_bytes().chunks(reply.len().div_ceil(40)).map(|bytes| std::str::from_utf8(bytes).unwrap()).collect();
	let state = cx.update(|cx| teacher.read(cx).state.clone());
	let mut frames = Vec::new();
	let mut shown = String::new();
	for piece in &pieces {
		cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.push(piece, cx)));
		cx.run_until_parked();
		let start = Instant::now();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		frames.push(start.elapsed());
		let now = cx.update(|cx| state.read(cx).rendered_text().as_str().to_owned());
		let settled = &shown[..shown.trim_end_matches('\n').rfind('\n').unwrap_or(0)];
		assert!(now.starts_with(settled), "the text above the last line changed after {} bytes", settled.len());
		shown = now;
	}
	let last = median(&mut frames[30..].to_vec());
	eprintln!("the last ten frames took {last:?} at the median ({} words)", reply.split_whitespace().count());
}

#[test]
fn find_counts_the_places_in_words_that_stream_in_after_the_word_was_typed() {
	let mut cx = headless::context();
	let (window, teacher, _) = open(&mut cx, "The sum of the first terms.", 400.);
	let told = std::rc::Rc::new(std::cell::Cell::new(0));
	let heard = told.clone();
	cx.update(|cx| cx.subscribe(&teacher, move |_, FoundAgain, _| heard.set(heard.get() + 1)).detach());
	let count = |cx: &mut HeadlessAppContext| cx.update(|cx| teacher.read(cx).found());
	cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.mark("sum", cx)));
	assert_eq!(count(&mut cx), 1);
	cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.push(" A sum again, and one more sum.", cx)));
	settle(&mut cx, window);
	assert_eq!(count(&mut cx), 3, "the places in the words streamed in are not counted");
	assert!(told.get() >= 1, "the page is not told the count changed");
	cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.mark("", cx)));
	cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.push(" Sum.", cx)));
	settle(&mut cx, window);
	assert_eq!(count(&mut cx), 0, "with Find closed nothing is found again");
}

#[test]
fn words_are_picked_in_a_column_a_table_is_scrolled_to() {
	let mut cx = headless::context();
	let row = |cell: &dyn Fn(usize) -> String| format!("| {} |\n", (10..26).map(cell).collect::<Vec<_>>().join(" | "));
	let table = format!("{}{}{}", row(&|ix| format!("c{ix}")), row(&|_| "---".into()), row(&|ix| ix.to_string()));
	let (window, teacher, _) = open(&mut cx, &table, 400.);
	cx.update_window(window, |_, window, cx| {
		window.scroll(reg("sideways:table-0"), ScrollDelta::Pixels(point(px(-4000.), px(0.))), cx);
		let cell = window.find(reg("table-cell-0-15")).bounds();
		assert!(cell.right() <= px(720.5), "the last column is not in the window: {cell:?}");
		window.drag(point(cell.left() + px(2.), cell.center().y), point(cell.right() - px(2.), cell.center().y), cx);
		window.render_frame(cx);
	})
	.unwrap();
	let selected = cx.update(|cx| teacher.read(cx).state.read(cx).selected_text());
	assert_eq!(selected.trim(), "c25", "the drag was over the last column");

	// Swiped back, the picked column is out of sight and another lies where the drag was.
	cx.update_window(window, |_, window, cx| {
		window.scroll(reg("sideways:table-0"), ScrollDelta::Pixels(point(px(4000.), px(0.))), cx);
		window.render_frame(cx);
	})
	.unwrap();
	assert_eq!(cx.update(|cx| teacher.read(cx).state.read(cx).selected_text()), selected, "the swipe picked other words");
	cx.update_window(window, |_, window, cx| window.press("cmd-c", cx)).unwrap();
	let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
	assert_eq!(copied.as_deref(), Some(selected.trim_end_matches('\n')));
}

#[test]
fn a_raised_number_and_a_word_in_angle_brackets_are_drawn_and_copied() {
	let mut cx = headless::context();
	let (window, teacher, _) = open(&mut cx, "About 10<sup>9</sup> of x<sub>i</sub>, a vector<int> and https://a.de/<id>.", 200.);
	cx.update_window(window, |_, window, cx| {
		window.drag(point(px(1.), px(6.)), point(px(700.), px(12.)), cx);
		window.render_frame(cx);
	})
	.unwrap();
	let selected = cx.update(|cx| teacher.read(cx).state.read(cx).selected_text());
	assert_eq!(selected.trim_end(), "About 10^(9) of x_(i), a vector<int> and https://a.de/<id>.");
}

#[test]
fn one_selection_runs_across_paragraphs_math_and_code_and_copies_the_math_as_latex() {
	let mut cx = headless::context();
	let text = "First paragraph with $x^2$ in it.\n\n$$\\frac{a}{b}$$\n\nSecond paragraph.\n\n```python\ndef f():\n    return 1\n```\n\nLast line.";
	let (window, teacher, _) = open(&mut cx, text, 600.);
	cx.update_window(window, |_, window, cx| {
		window.drag(point(px(1.), px(6.)), point(px(400.), px(560.)), cx);
		window.render_frame(cx);
	})
	.unwrap();
	let selected = cx.update(|cx| teacher.read(cx).state.read(cx).selected_text());
	for part in ["paragraph with", "$x^2$", "Second paragraph", "def f():"] {
		assert!(selected.contains(part), "{part:?} is not in {selected:?}");
	}
	cx.update_window(window, |_, window, cx| window.press("cmd-c", cx)).unwrap();
	let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
	assert_eq!(copied.as_deref(), Some(selected.trim_end_matches('\n')));
	assert_eq!(cx.update(|cx| teacher.read(cx).readout(cx)), Some(Ok(2)));
}

/// One drawn frame at 120 a second.
fn drawn_frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	next_frame(cx, window);
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
}

/// A passage never moves the column it lies in: Find's glide is driven by the column's owner, once
/// a draw (`book::place_column`), so in a column that drives no glide the view stays where it is.
/// Find's glides themselves are tested on the lesson's own column (`layout_check::chat_find`).
#[test]
fn a_passage_leaves_finds_glide_to_the_column_it_lies_in() {
	let mut cx = headless::context();
	let (text, column) = (reply(50), ScrollHandle::new());
	let scroll = column.clone();
	let (window, view) = headless::open(&mut cx, size(px(720.), px(400.)), move |_, cx| {
		let text = cx.new(|cx| TeacherText::new(&text, Some(reveal_in(column.clone(), Glide::default())), cx));
		cx.new(|_| Column { scroll: column, text })
	});
	settle(&mut cx, window);
	let teacher = cx.update(|cx| view.read(cx).text.clone());
	cx.update(|cx| {
		teacher.update(cx, |teacher, cx| {
			teacher.mark("paragraph 49", cx);
			teacher.show(Some(3), cx);
		});
	});
	for _ in 0..60 {
		drawn_frame(&mut cx, window);
	}
	assert_eq!(scroll.offset().y, px(0.), "the passage moved its column by itself");
}

const MARKED: &str = "Bayes' rule [[f_0123456789ab/p. 12/Week 6 slides.pdf]]. Again [[f_0123456789ab/p. 12/Week 6 slides.pdf]].";

/// Clicks the first mark numbered 1 and says what it opened.
fn click_mark(cx: &mut HeadlessAppContext, window: AnyWindowHandle, teacher: &Entity<TeacherText>) -> Option<Source> {
	let opened = std::rc::Rc::new(std::cell::RefCell::new(None));
	let seen = opened.clone();
	cx.update(|cx| cx.subscribe(teacher, move |_, SourceOpened(source), _| *seen.borrow_mut() = Some(source.clone())).detach());
	let at = cx.update_window(window, |_, window, _| window.find_all(("source-mark", 1_usize)).first().map(|mark| mark.bounds().center())).unwrap()?;
	cx.update_window(window, |_, window, cx| window.drag(at, at, cx)).unwrap();
	cx.run_until_parked();
	opened.borrow().clone()
}

/// The source `MARKED` cites, with the file's id, which tells it from another file of its name.
fn marked_source() -> Source {
	Source::File { file_id: "f_0123456789ab".into(), range: "p. 12".into(), name: "Week 6 slides.pdf".into(), quote: None }
}

#[test]
fn a_clicked_source_mark_opens_its_source() {
	let mut cx = headless::context();
	let (window, teacher, _) = open(&mut cx, MARKED, 200.);
	assert_eq!(click_mark(&mut cx, window, &teacher), Some(marked_source()));
}

/// Moves the pointer to `at` in one step.
fn point_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, ..Default::default() }), cx)).unwrap();
	settle(cx, window);
}

/// One step from a mark to the one beside it enters the second before it leaves the first. The
/// passage still names the page of the mark under the pointer, also when both marks cite one page.
#[test]
fn a_step_from_one_mark_to_the_next_names_the_page_of_the_second() {
	for second in [7, 3] {
		let mut cx = headless::context();
		let text = format!("Both [[f_0123456789ab/p. 3/Notes.pdf]] [[f_0123456789ab/p. {second}/Notes.pdf]] say so.");
		let (window, teacher, _) = open(&mut cx, &text, 200.);
		let pointed = std::rc::Rc::new(std::cell::Cell::new(None));
		let heard = pointed.clone();
		cx.update(|cx| cx.subscribe(&teacher, move |_, hovered: &SourceHovered, _| heard.set(hovered.0.as_ref().and_then(Source::page))).detach());
		let marks: Vec<Point<Pixels>> = cx
			.update_window(window, |_, window, _| [1_usize, 2].into_iter().flat_map(|number| window.find_all(("source-mark", number))).map(|mark| mark.bounds().center()).collect())
			.unwrap();
		assert_eq!(marks.len(), 2, "the passage does not draw its two marks");
		for (at, page) in [(marks[0], Some(3)), (marks[1], Some(second)), (marks[0], Some(3)), (point(px(700.), px(190.)), None)] {
			point_at(&mut cx, window, at);
			assert_eq!(pointed.get(), page, "with the pointer at {at:?} and marks at {marks:?}");
		}
	}
}

/// The words the view gives to Find and to a copy, with a file's mark as its name in brackets.
fn shown_words(cx: &mut HeadlessAppContext, teacher: &Entity<TeacherText>) -> String {
	cx.update(|cx| teacher.read(cx).state.read(cx).rendered_text().as_str().to_owned())
}

#[test]
fn a_mark_alone_on_its_line_is_drawn_and_the_line_under_it_keeps_its_bold() {
	let mark = "[[f_0123456789ab/p. 12/Week 6 slides.pdf]]";
	for text in [
		format!("$$\nx^2\n$$\n{mark}\nThe **bold** words."),
		format!("\\[x^2\\] {mark}"),
		format!("It holds.\n\n{mark}\nThe **bold** words."),
		format!("- {mark}"),
		format!("> {mark}"),
	] {
		let mut cx = headless::context();
		let (window, teacher, _) = open(&mut cx, &text, 300.);
		assert_eq!(click_mark(&mut cx, window, &teacher), Some(marked_source()), "the mark of {text:?} does not open its source");
		let shown = shown_words(&mut cx, &teacher);
		assert!(!shown.contains("**") && !shown.contains("<!"), "{text:?} shows its signs: {shown:?}");
	}
}

/// A number leads nowhere outside the lesson, so copied words name the file.
#[test]
fn copied_words_name_the_file_of_a_mark_and_number_a_page_on_the_web() {
	let mut cx = headless::context();
	let web = "[[https://a.example/bayes]]";
	let (_, teacher, _) = open(&mut cx, "Bayes' rule[[f_0123456789ab/p. 12/Week 6 slides.pdf]] holds.", 300.);
	assert_eq!(shown_words(&mut cx, &teacher).trim_end(), "Bayes' rule [Slide 12] holds.");
	let (_, teacher, _) = open(&mut cx, &format!("It holds {web}."), 300.);
	assert_eq!(shown_words(&mut cx, &teacher).trim_end(), "It holds [1].");
}

/// The quote marks that start the later rows of a formula in a quote are no part of it.
#[test]
fn a_formula_on_two_rows_in_a_quote_is_copied_without_quote_marks() {
	for (text, copied) in [
		("> So $a\n> + b$ holds.", "So $a + b$ holds."),
		("> $$\n> a \\\\\n> b\n> $$", "$$\na \\\\\nb\n$$"),
		("> $$\n> a\n> > b\n> $$", "$$\na\n> b\n$$"),
		("$$\na\n> b\n$$", "$$\na\n> b\n$$"),
	] {
		let mut cx = headless::context();
		let (_, teacher, _) = open(&mut cx, text, 300.);
		assert_eq!(shown_words(&mut cx, &teacher).trim(), copied, "{text:?}");
	}
}

/// Nor are they part of a diagram in a quote, whose rows keep their own indents.
#[test]
fn a_diagram_in_a_quote_is_copied_without_quote_marks() {
	let mut cx = headless::context();
	let (_, teacher, _) = open(&mut cx, "> ```mermaid\n> graph TD\n>   A-->B\n> ```", 300.);
	assert_eq!(shown_words(&mut cx, &teacher).trim(), "```mermaid\ngraph TD\n  A-->B\n```");
}

#[test]
fn a_streamed_mark_alone_on_its_line_stays_as_more_words_come() {
	let mut cx = headless::context();
	let (window, teacher, _) = open(&mut cx, "It holds.\n\n", 300.);
	for piece in ["[[f_0123456789ab/p. 12", "/Week 6 slides.pdf]]", "\n", "The **bold** ", "words.\n\n", "More."] {
		cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.push(piece, cx)));
		settle(&mut cx, window);
		let shown = shown_words(&mut cx, &teacher);
		assert_eq!(shown.contains("[Slide 12]"), !piece.starts_with("[["), "after {piece:?} the text shows {shown:?}");
	}
}

#[test]
fn a_streamed_mark_never_shows_its_brackets_and_is_numbered_once_whole() {
	let mut cx = headless::context();
	let (window, teacher, _) = open(&mut cx, "", 200.);
	for piece in MARKED.as_bytes().chunks(9).map(|bytes| std::str::from_utf8(bytes).unwrap()) {
		cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.push(piece, cx)));
		settle(&mut cx, window);
		let shown = cx.update(|cx| teacher.read(cx).state.read(cx).rendered_text().as_str().to_owned());
		assert!(!shown.contains("[[") && !shown.contains("f_0123"), "a piece showed a mark as written: {shown:?}");
	}
	assert_eq!(click_mark(&mut cx, window, &teacher), Some(marked_source()));
	cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.push(" Then [[f_0123", cx)));
	cx.update(|cx| teacher.update(cx, TeacherText::finish));
	settle(&mut cx, window);
	let shown = cx.update(|cx| teacher.read(cx).state.read(cx).rendered_text().as_str().to_owned());
	assert!(shown.trim_end().ends_with("Then [[f_0123"), "the unclosed mark was lost: {shown:?}");
}

#[test]
fn find_repaints_when_a_new_query_has_the_same_match_count() {
	let mut cx = headless::context();
	let (window, teacher, _) = open(&mut cx, "alpha first line\n\nomega second line", 200.);
	cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.mark("alpha", cx)));
	settle(&mut cx, window);
	let first = headless::picture(&mut cx, window, "find-alpha");
	cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.mark("omega", cx)));
	settle(&mut cx, window);
	let second = headless::picture(&mut cx, window, "find-omega");
	assert_ne!(first.image.as_raw(), second.image.as_raw(), "changing Find query with equal match count must repaint highlights");
}

/// How far right `picture` holds ink on the test window's black, in points.
fn ink_reaches(picture: &headless::Picture) -> f32 {
	let inked = picture.image.enumerate_pixels().filter(|(_, _, pixel)| pixel.0[..3].iter().any(|tone| *tone > 8));
	inked.map(|(x, _, _)| x + 1).max().map_or(0., |x| x as f32 / picture.scale)
}

/// The size of the box around the pixels where `a` and `b` differ, in points, or `None` when they match.
fn differ(a: &headless::Picture, b: &headless::Picture) -> Option<(f32, f32)> {
	let mut cols = (u32::MAX, 0);
	let mut rows = (u32::MAX, 0);
	for (x, y, pixel) in a.image.enumerate_pixels() {
		if pixel.0.iter().zip(b.image.get_pixel(x, y).0).any(|(one, two)| one.abs_diff(two) > 8) {
			(cols, rows) = ((cols.0.min(x), cols.1.max(x)), (rows.0.min(y), rows.1.max(y)));
		}
	}
	(cols.0 <= cols.1).then(|| ((cols.1 - cols.0 + 1) as f32 / a.scale, (rows.1 - rows.0 + 1) as f32 / a.scale))
}

/// One frame of a 120 Hz screen: the clock moves on, the frame's callbacks run, and the window
/// draws as the update ends.
fn next_frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.background_executor.advance_clock(Duration::from_micros(8_333));
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.simulate_next_frame(cx)).unwrap();
}

#[test]
fn a_streamed_reply_shows_its_letters_one_after_another_and_its_last_word_once_whole() {
	const WORDS: &str = "Writing the proof of the lemma";
	let mut cx = headless::context();
	let (window, _, _) = open(&mut cx, WORDS, 120.);
	let whole = headless::picture(&mut cx, window, "reveal-whole");
	// A reply starts as the lesson starts one: an empty passage its first words are pushed to.
	let column = ScrollHandle::new();
	let (window, view) = headless::open(&mut cx, size(px(720.), px(120.)), move |_, cx| {
		let text = cx.new(|cx| TeacherText::streaming("", None, cx));
		cx.new(|_| Column { scroll: column, text })
	});
	settle(&mut cx, window);
	let teacher = cx.update(|cx| view.read(cx).text.clone());
	cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.push(WORDS, cx)));
	cx.run_until_parked();

	// The ink's right edge moves steadily right, a letter or two a frame, as far as "lemma".
	let showing = Duration::from_secs_f64((WORDS.len() - "lemma".len()) as f64 / LETTERS_A_SECOND) + LETTER_FADE;
	let mut reaches = Vec::new();
	for frame in 0..showing.as_micros().div_ceil(8_333) {
		next_frame(&mut cx, window);
		reaches.push(ink_reaches(&headless::picture(&mut cx, window, &format!("reveal-{frame:02}"))));
	}
	let steps: Vec<f32> = reaches.windows(2).map(|pair| pair[1] - pair[0]).collect();
	assert!(steps.iter().all(|step| *step > -0.5), "the ink's edge moved left: {reaches:?}");
	assert!(steps.iter().all(|step| *step < 30.), "a frame showed several letters at once: {reaches:?}");
	assert!(steps.iter().filter(|step| **step > 0.5).count() >= 12, "the letters showed in few frames: {reaches:?}");

	// "lemma" may still grow, so it waits behind the caret: the text differs from the whole one only
	// by it, and no frame is asked for.
	for _ in 0..120 {
		next_frame(&mut cx, window);
	}
	let waiting = headless::picture(&mut cx, window, "reveal-waiting");
	assert_eq!(cx.update(|cx| headless::frame_flags(window, cx)).1, 0, "the window asks for frames while the last word waits");
	let (width, height) = differ(&waiting, &whole).expect("the last word showed before it was whole");
	assert!((20. ..60.).contains(&width) && height >= 10., "what is missing is not the last word: {width} by {height}");

	// Written, the word shows and the caret fades: the text is the whole one, and at rest.
	cx.update(|cx| teacher.update(cx, TeacherText::finish));
	for _ in 0..120 {
		next_frame(&mut cx, window);
	}
	let done = headless::picture(&mut cx, window, "reveal-done");
	assert_eq!(differ(&done, &whole), None, "the finished text is not the whole text");
	assert_eq!(cx.update(|cx| headless::frame_flags(window, cx)).1, 0, "the window asks for frames once every letter shows");
}

#[test]
fn a_streamed_paragraph_ending_in_whitespace_or_blank_line_releases_its_last_word() {
	const PARA: &str = "Finished paragraph.\n\n";
	let mut cx = headless::context();
	let (window, _, _) = open(&mut cx, PARA, 720.);
	let whole = headless::picture(&mut cx, window, "para-whole");
	cx.update_window(window, |_, window, _| window.remove_window()).unwrap();

	let column = ScrollHandle::new();
	let (window, view) = headless::open(&mut cx, size(px(720.), px(120.)), move |_, cx| {
		let text = cx.new(|cx| TeacherText::streaming("", None, cx));
		cx.new(|_| Column { scroll: column, text })
	});
	settle(&mut cx, window);
	let teacher = cx.update(|cx| view.read(cx).text.clone());
	cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.push(PARA, cx)));
	cx.run_until_parked();
	for _ in 0..120 {
		next_frame(&mut cx, window);
	}
	// Even while still streaming (`writing == true`), "paragraph." is NOT held back behind the caret
	// because CommonMark's trailing `\n\n` completed the word in source.
	let streaming = headless::picture(&mut cx, window, "para-streaming");
	cx.update(|cx| teacher.update(cx, TeacherText::finish));
	for _ in 0..120 {
		next_frame(&mut cx, window);
	}
	let finished = headless::picture(&mut cx, window, "para-finished");
	assert_eq!(differ(&finished, &whole), None, "finished paragraph matches whole");
	// The only difference between streaming and finished is at most the 2px caret, NOT the 60+ px word "paragraph.".
	if let Some((width, _)) = differ(&streaming, &finished) {
		assert!(width < 12., "last word 'paragraph.' was held back behind caret (diff width {width}px)");
	}
}

/// The first and last row of `picture` whose pixel in the column at `x` is `tone`.
fn rows_in(picture: &headless::Picture, x: gpui_kit::Pixels, tone: gpui_kit::Rgba) -> Option<(u32, u32)> {
	let column = (f32::from(x) * picture.scale).round() as u32;
	let is_tone = |row: &u32| {
		let pixel = picture.image.get_pixel(column, *row).0;
		[tone.r, tone.g, tone.b].iter().zip(pixel).all(|(want, got)| ((want * 255.).round() as i32 - i32::from(got)).abs() <= 2)
	};
	let mut rows = (0..picture.image.height()).filter(is_tone);
	let first = rows.next()?;
	Some((first, rows.next_back().unwrap_or(first)))
}

#[test]
fn bold_words_formulas_and_source_marks_have_no_yellow_highlight_band() {
	let mut cx = headless::context();
	let text = "1. **Ask what has to change at $t = 2$.** Then $x$ stays.\n\n**Bayes' rule [[f_0123456789ab/p. 12/Week 6 slides.pdf]] holds.**";
	let (window, teacher, _) = open(&mut cx, text, 260.);
	let (bands, formulas, marks) = cx
		.update_window(window, |_, window, _| {
			(
				window.find_all(reg("reading:band")),
				window.find_all("txt:math"),
				window.find_all(("source-mark", 1_usize)),
			)
		})
		.unwrap();
	assert_eq!(formulas.len(), 2);
	assert_eq!(marks.len(), 1);
	assert!(bands.is_empty(), "bold text must not create reading:band behind formulas or source marks");
	// Verify no yellow highlight tone is painted over the bold text line.
	let yellow = cx.update(|cx| gpui_kit::Rgba::from(crate::look::tint::seen(cx.look().tokens.surface.highlight, gpui_kit::black())));
	let picture = headless::picture(&mut cx, window, "bold-clean-white");
	let found_yellow = (0..picture.image.width()).step_by(4).any(|x| rows_in(&picture, px(x as f32 / picture.scale), yellow).is_some());
	assert!(!found_yellow, "bold text must not paint surface.highlight behind words");
	assert!(cx.update(|cx| teacher.read(cx).found()) == 0);
}

#[test]
fn important_callouts_render_without_raw_marker_and_prose_captures_cleanly() {
	let mut cx = headless::context();
	let text = "We compute **predicted price** using `price = 200 * size + 50000` right now.\n\n> [!IMPORTANT] Always check the units before adding two terms.\n\n> [!IMPORTANT]\n> Both slopes share the same base rate.";
	struct OnSheet {
		text: Entity<TeacherText>,
	}
	impl Render for OnSheet {
		fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			div()
				.size_full()
				.p(px(24.))
				.bg(gpui_kit::rgb(0x2a3b4f))
				.child(crate::kit::sheet::sheet(cx).w_full().p(px(24.)).child(self.text.clone()))
		}
	}
	let (window, view) = headless::open(&mut cx, size(px(720.), px(320.)), move |_, cx| {
		let text = cx.new(|cx| TeacherText::new(text, None, cx));
		cx.new(|_| OnSheet { text })
	});
	settle(&mut cx, window);
	let teacher = cx.update(|cx| view.read(cx).text.clone());
	let rendered = cx.update(|cx| teacher.read(cx).state.read(cx).rendered_text().as_str().to_owned());
	assert!(!rendered.contains("[!IMPORTANT]"), "raw [!IMPORTANT] marker leaked into rendered text: {rendered:?}");
	assert!(rendered.contains("Always check the units before adding two terms."), "single-line callout text missing: {rendered:?}");
	assert!(rendered.contains("Both slopes share the same base rate."), "multi-line callout text missing: {rendered:?}");
	headless::save_picture(&mut cx, window, "ui-polish-prose-rest");
}

#[test]
fn streamed_inline_code_and_callout_never_paint_boxes_ahead_of_revealed_letters() {
	const WORDS: &str = "Use `price = 200 * size + 50000` here and wait for it to finish.";
	let mut cx = headless::context();
	let column = ScrollHandle::new();
	let (window, view) = headless::open(&mut cx, size(px(720.), px(160.)), move |_, cx| {
		let text = cx.new(|cx| TeacherText::streaming("", None, cx));
		cx.new(|_| Column { scroll: column, text })
	});
	settle(&mut cx, window);
	let teacher = cx.update(|cx| view.read(cx).text.clone());
	cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.push(WORDS, cx)));
	cx.run_until_parked();
	// Advance a few frames so the reveal caret is strictly BEFORE the inline code span (`price = ...`).
	for _ in 0..3 {
		next_frame(&mut cx, window);
	}
	let early = headless::picture(&mut cx, window, "ui-polish-prose-streaming");
	// Check pixels well past "Use " (around x = 90..350pt): no unrevealed inline code background box should show.
	let right_half_lit = (90..350)
		.step_by(4)
		.any(|x| (0..early.image.height()).any(|y| early.image.get_pixel((x as f32 * early.scale) as u32, y).0[..3].iter().any(|c| *c > 6)));
	assert!(!right_half_lit, "inline code background painted ahead of revealed letters (reach={})", ink_reaches(&early));
	headless::save_picture(&mut cx, window, "ui-polish-prose-streaming");

	// Also verify a streaming `> [!IMPORTANT]` callout paints ZERO pixels while letters are still in "Intro.".
	let column2 = ScrollHandle::new();
	let (window2, view2) = headless::open(&mut cx, size(px(720.), px(200.)), move |_, cx| {
		let text = cx.new(|cx| TeacherText::streaming("", None, cx));
		cx.new(|_| Column { scroll: column2, text })
	});
	settle(&mut cx, window2);
	let teacher2 = cx.update(|cx| view2.read(cx).text.clone());
	cx.update(|cx| teacher2.update(cx, |teacher, cx| teacher.push("Intro.\n\n> [!IMPORTANT] Check the units carefully. ", cx)));
	cx.run_until_parked();
	for _ in 0..3 {
		next_frame(&mut cx, window2);
	}
	let callout_early = headless::picture(&mut cx, window2, "ui-polish-callout-streaming");
	let callout_box_lit = (45..160).any(|y| {
		let py = (y as f32 * callout_early.scale) as u32;
		py < callout_early.image.height()
			&& (0..callout_early.image.width()).any(|x| callout_early.image.get_pixel(x, py).0[..3].iter().any(|c| *c > 6))
	});
	assert!(!callout_box_lit, "callout box painted ahead of revealed letters (reach={})", ink_reaches(&callout_early));
	headless::save_picture(&mut cx, window2, "ui-polish-callout-streaming");
}

#[test]
fn a_streamed_replys_markers_and_emoji_wait_for_their_letters() {
	let mut cx = headless::context();
	for (name, below) in [("number", "1. One thing. "), ("bullet", "- One thing. "), ("task", "- [x] One thing. "), ("emoji", "\u{1F3AF} One thing. ")] {
		let column = ScrollHandle::new();
		let (window, view) = headless::open(&mut cx, size(px(720.), px(160.)), move |_, cx| {
			let text = cx.new(|cx| TeacherText::streaming("", None, cx));
			cx.new(|_| Column { scroll: column, text })
		});
		settle(&mut cx, window);
		let teacher = cx.update(|cx| view.read(cx).text.clone());
		cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.push(&format!("Intro.\n\n{below}"), cx)));
		cx.run_until_parked();
		let below_is_lit = |cx: &mut HeadlessAppContext, when: &str| {
			let picture = headless::picture(cx, window, &format!("streamed-{name}-{when}"));
			(0..picture.image.width()).any(|x| ((30. * picture.scale) as u32..picture.image.height()).any(|y| picture.image.get_pixel(x, y).0[..3].iter().any(|c| *c > 6)))
		};
		for _ in 0..3 {
			next_frame(&mut cx, window);
		}
		assert!(!below_is_lit(&mut cx, "early"), "{name}: something shows ahead of its letters");
		for _ in 0..120 {
			next_frame(&mut cx, window);
		}
		assert!(below_is_lit(&mut cx, "late"), "{name}: the letters never showed");
	}
}

#[test]
fn a_place_find_found_in_a_formula_lights_the_whole_formula_and_stronger_when_shown() {
	let mut cx = headless::context();
	let (window, teacher, _) = open(&mut cx, "Start at $t = 2$ and wait. Then $x$ stays.", 200.);
	let bands = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.find_all(reg("reading:band")).iter().map(|band| band.bounds()).collect::<Vec<_>>()).unwrap();
	assert!(bands(&mut cx).is_empty());
	let count = cx.update(|cx| {
		teacher.update(cx, |teacher, cx| teacher.mark("t = 2", cx));
		teacher.read(cx).found()
	});
	assert_eq!(count, 1);
	settle(&mut cx, window);
	let lit = bands(&mut cx);
	assert_eq!(lit.len(), 1, "only the formula Find found a place in is lit");
	let faint = headless::picture(&mut cx, window, "find-in-formula");
	cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.show(Some(0), cx)));
	settle(&mut cx, window);
	let strong = headless::picture(&mut cx, window, "find-in-formula-shown");
	let pixel = |picture: &headless::Picture| *picture.image.get_pixel((f32::from(lit[0].left() + px(1.)) * picture.scale).round() as u32, (f32::from(lit[0].top() + px(1.)) * picture.scale).round() as u32);
	assert_ne!(pixel(&faint), *faint.image.get_pixel(0, 0), "the formula is not lit");
	assert_ne!(pixel(&faint), pixel(&strong), "the place Find shows is lit no stronger");
	cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.mark("", cx)));
	settle(&mut cx, window);
	assert!(bands(&mut cx).is_empty(), "the formula stays lit with Find closed");
}

#[test]
fn a_place_find_found_in_a_formula_on_its_own_lines_or_in_a_source_mark_lights_it() {
	let mut cx = headless::context();
	let text = "Bayes' rule [[f_0123456789ab/p. 12/Week 6 slides.pdf]] holds.\n\n$$\nq^2 + 7\n$$\n\nDone.";
	let (window, teacher, _) = open(&mut cx, text, 300.);
	for (word, lit) in [("q^2", "txt:math".into()), ("Slide 12", gpui_kit::ElementId::from(("source-mark", 1_usize)))] {
		assert_eq!(cx.update(|cx| teacher.update(cx, |teacher, cx| {
			teacher.mark(word, cx);
			teacher.found()
		})), 1, "{word:?} is not found once");
		settle(&mut cx, window);
		let (bands, inside) = cx.update_window(window, |_, window, _| (window.find_all(reg("reading:band")), window.find_all(lit)[0].bounds())).unwrap();
		assert_eq!(bands.len(), 1, "{word:?} lights {} things", bands.len());
		let band = bands[0].bounds();
		assert!(band.left() <= inside.left() && inside.right() <= band.right() && band.top() <= inside.top() + px(1.), "the band for {word:?} at {band:?} is not behind {inside:?}");
	}
}
