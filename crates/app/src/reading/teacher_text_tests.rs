//! Headless Mac tests for `TeacherText`: streaming stability, Find across streamed text, one
//! selection across prose/math/code, superscript source marks, and blinking streaming cursor.

use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Context, Entity, HeadlessAppContext, ScrollHandle, Window, div, point, px, size};

use super::teacher_text::{STREAM_CURSOR_BLINK_MS, SourceOpened, TeacherText, FoundAgain, reveal_in, stream_cursor_visible};
use crate::headless;
use crate::kit::reg;
use crate::look::ActiveLook as _;

/// The text in a scrolling column, as the lesson draws a passage.
struct Column {
	scroll: ScrollHandle,
	text: Entity<TeacherText>,
}

impl Render for Column {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		div().id("column").size_full().overflow_y_scroll().track_scroll(&self.scroll).child(self.text.clone())
	}
}

fn open(cx: &mut HeadlessAppContext, text: &str, height: f32) -> (AnyWindowHandle, Entity<TeacherText>, ScrollHandle) {
	let text = text.to_owned();
	let scroll = ScrollHandle::new();
	let column = scroll.clone();
	let (window, view) = headless::open(cx, size(px(720.), px(height)), move |_, cx| {
		let text = cx.new(|cx| TeacherText::new(&text, Some(reveal_in(column.clone())), cx));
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

#[test]
fn find_marks_every_place_and_scrolls_the_column_to_one_below_the_fold() {
	let mut cx = headless::context();
	let (window, teacher, scroll) = open(&mut cx, &reply(50), 400.);
	assert_eq!(scroll.offset().y, px(0.));
	let count = cx.update(|cx| {
		teacher.update(cx, |teacher, cx| teacher.mark("paragraph 49", cx));
		teacher.read(cx).found()
	});
	assert_eq!(count, 7);
	cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.show(Some(3), cx)));
	settle(&mut cx, window);
	settle(&mut cx, window);
	assert!(scroll.offset().y < px(-4000.), "the column stayed near the top, at {:?}", scroll.offset().y);
	headless::save_picture(&mut cx, window, "find");
}

const MARKED: &str = "Bayes' rule [[f_0123456789ab/p. 12/Week 6 slides.pdf]]. Again [[f_0123456789ab/p. 12/Week 6 slides.pdf]].";

/// Clicks the first mark numbered 1 and says what it opened.
fn click_mark(cx: &mut HeadlessAppContext, window: AnyWindowHandle, teacher: &Entity<TeacherText>) -> Option<String> {
	let opened = std::rc::Rc::new(std::cell::RefCell::new(None));
	let seen = opened.clone();
	cx.update(|cx| cx.subscribe(teacher, move |_, SourceOpened(source), _| *seen.borrow_mut() = Some(source.clone())).detach());
	let at = cx.update_window(window, |_, window, _| window.find_all(("source-mark", 1_usize)).first().map(|mark| mark.bounds().center())).unwrap()?;
	cx.update_window(window, |_, window, cx| window.drag(at, at, cx)).unwrap();
	cx.run_until_parked();
	opened.borrow().clone()
}

#[test]
fn a_clicked_source_mark_opens_its_source() {
	let mut cx = headless::context();
	let (window, teacher, _) = open(&mut cx, MARKED, 200.);
	assert_eq!(click_mark(&mut cx, window, &teacher).as_deref(), Some("Week 6 slides.pdf, p. 12"));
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
	assert_eq!(click_mark(&mut cx, window, &teacher).as_deref(), Some("Week 6 slides.pdf, p. 12"));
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

#[test]
fn streaming_block_cursor_renders_while_streaming_and_disappears_on_finish() {
	assert!(stream_cursor_visible(0, false));
	assert!(stream_cursor_visible(529, false));
	assert!(!stream_cursor_visible(530, false));
	assert!(stream_cursor_visible(STREAM_CURSOR_BLINK_MS, false));
	assert!(stream_cursor_visible(600, true), "reduced motion keeps cursor steady");

	let mut cx = headless::context();
	let scroll = ScrollHandle::new();
	let column = scroll.clone();
	let (window, view) = headless::open(&mut cx, size(px(640.), px(200.)), move |_, cx| {
		let text = cx.new(|cx| TeacherText::streaming("Writing the proof", Some(reveal_in(column.clone())), cx));
		cx.new(|_| Column { scroll: column, text })
	});
	settle(&mut cx, window);
	let has_cursor = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find(reg("reading:stream-cursor")).is_some()).unwrap();
	assert!(has_cursor(&mut cx), "streaming TeacherText must render the blinking block cursor");
	let teacher = cx.update(|cx| view.read(cx).text.clone());
	cx.update(|cx| teacher.update(cx, TeacherText::finish));
	settle(&mut cx, window);
	assert!(!has_cursor(&mut cx), "finished TeacherText must remove the streaming block cursor");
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
fn the_band_behind_bold_words_runs_unbroken_through_a_formula_among_them() {
	let mut cx = headless::context();
	let (window, _, _) = open(&mut cx, "1. **Ask what has to change at $t = 2$.** Then $x$ stays.", 200.);
	let (bands, formulas) = cx
		.update_window(window, |_, window, _| {
			let bounds = |found: Vec<gpui_kit::test::ElementSnapshot>| found.iter().map(|one| one.bounds()).collect::<Vec<_>>();
			(bounds(window.find_all(reg("reading:band"))), bounds(window.find_all("txt:math")))
		})
		.unwrap();
	assert_eq!(formulas.len(), 2);
	assert_eq!(bands.len(), 1, "only the formula among the bold words lies on the band");
	let (band, formula) = (bands[0], formulas.iter().min_by(|a, b| f32::from(a.left()).total_cmp(&f32::from(b.left()))).unwrap());
	assert_eq!((band.left(), band.right()), (formula.left(), formula.right()), "the band is as wide as its formula");
	// The band is see-through: the test window under it is black.
	let tone = cx.update(|cx| gpui_kit::Rgba::from(crate::look::tint::seen(cx.look().tokens.surface.highlight, gpui_kit::black())));
	let picture = headless::picture(&mut cx, window, "bold-band");
	let under_formula = rows_in(&picture, band.left() + px(1.), tone).expect("no band behind the formula");
	assert_eq!(rows_in(&picture, band.left() - px(2.), tone), Some(under_formula), "the band behind the words before the formula ends at other rows");
	assert_eq!(rows_in(&picture, band.right() + px(1.), tone), Some(under_formula), "the band behind the full stop after the formula ends at other rows");
	// Selected, the formula's piece of the band takes the selection's tint as the words' band does.
	cx.update_window(window, |_, window, cx| {
		window.drag(point(px(40.), band.center().y), point(band.right() + px(40.), band.center().y), cx);
		window.render_frame(cx);
	})
	.unwrap();
	settle(&mut cx, window);
	let picture = headless::picture(&mut cx, window, "bold-band-selected");
	let pixel = |x: gpui_kit::Pixels| *picture.image.get_pixel((f32::from(x) * picture.scale).round() as u32, (f32::from(band.top() + px(1.)) * picture.scale).round() as u32);
	assert!(rows_in(&picture, band.left() - px(2.), tone).is_none(), "the drag selected nothing");
	assert_eq!(pixel(band.left() + px(1.)), pixel(band.left() - px(2.)), "the selected formula's band is not tinted as the words' band is");
}

#[test]
fn a_source_mark_among_bold_words_lies_on_the_band_and_one_after_them_does_not() {
	let mut cx = headless::context();
	let text = "**Bayes' rule [[f_0123456789ab/p. 12/Week 6 slides.pdf]] holds.** So does this [[https://example.com/x]].";
	let (window, _, _) = open(&mut cx, text, 200.);
	let (bands, first) = cx
		.update_window(window, |_, window, _| (window.find_all(reg("reading:band")), window.find_all(("source-mark", 1_usize))[0].bounds()))
		.unwrap();
	assert_eq!(bands.len(), 1);
	assert!(bands[0].bounds().left() <= first.left() && first.right() <= bands[0].bounds().right(), "the band is not behind the first mark");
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
	for (word, lit) in [("q^2", "txt:math".into()), ("[1]", gpui_kit::ElementId::from(("source-mark", 1_usize)))] {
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
