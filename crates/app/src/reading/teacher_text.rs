//! The teacher's text: GPUI Kit's Markdown view with the math drawn, fenced code in color,
//! numbered source marks that open their source, one selection across all of it, and find.

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::component::text::{RangeHighlight, TextView, TextViewState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Subscription, Task, Window, div, yellow};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use super::cite::{Source, SourceMarks, number_marks};
use super::find::places;
use super::math_nodes::{MathTally, with_math};

pub(crate) struct TeacherText {
	state: Entity<TextViewState>,
	/// The text as handed to the view, with the source marks numbered.
	shown: String,
	math: Arc<MathTally>,
	sources: Vec<Source>,
	/// Where a clicked source mark sends its number.
	marks: UnboundedSender<usize>,
	opened: Option<usize>,
	found: Vec<Range<usize>>,
	/// Which of `found` the view was last scrolled to.
	current: usize,
	_opening: Task<()>,
	_changes: Subscription,
}

impl TeacherText {
	pub(crate) fn new(text: &str, cx: &mut Context<Self>) -> Self {
		let (shown, sources) = number_marks(text);
		let state = cx.new(|cx| TextViewState::markdown(&shown, cx));
		let (opened, mut clicks) = unbounded_channel();
		let _opening = cx.spawn(async move |this, cx| {
			while let Some(number) = clicks.recv().await {
				if this.update(cx, |this, cx| this.open(number, cx)).is_err() {
					break;
				}
			}
		});
		// A parse that lands changes what the counts and find see.
		let _changes = cx.observe(&state, |_, _, cx| cx.notify());
		Self {
			state,
			shown,
			math: Arc::default(),
			sources,
			marks: opened,
			opened: None,
			found: Vec::new(),
			current: 0,
			_opening,
			_changes,
		}
	}

	fn open(&mut self, number: usize, cx: &mut Context<Self>) {
		self.opened = Some(number);
		cx.notify();
	}

	/// The source whose mark was clicked last, with its number.
	pub(crate) fn opened_source(&self) -> Option<(usize, &Source)> {
		let number = self.opened?;
		// The teacher's text can hold a tag written by hand, with any number in it.
		Some((number, self.sources.get(number.checked_sub(1)?)?))
	}

	/// Once the whole text is parsed with its math: how many formulas it holds, or how many of them
	/// could not be laid out.
	pub(crate) fn readout(&self, cx: &App) -> Option<Result<usize, String>> {
		let parsed = self.state.read(cx).rendered_text().source().len() == self.shown.len();
		let (formulas, failed) = self.math.counts();
		// The first parse runs before the view hands the math to the parser, and counts nothing.
		if !parsed || formulas == 0 {
			return None;
		}
		Some(if failed == 0 { Ok(formulas) } else { Err(format!("{failed} of {formulas} formulas could not be laid out")) })
	}

	/// Marks every place `word` shows and scrolls to the first.
	pub(crate) fn find(&mut self, word: &str, cx: &mut Context<Self>) {
		let text = self.state.read(cx).rendered_text();
		self.found = places(text.as_str(), word);
		self.current = 0;
		self.show_found(cx);
	}

	/// Scrolls to the next place found, after the last one back to the first.
	pub(crate) fn find_next(&mut self, cx: &mut Context<Self>) {
		if !self.found.is_empty() {
			self.current = (self.current + 1) % self.found.len();
			self.show_found(cx);
		}
	}

	/// Which place found the view shows, counting from 1, and how many there are.
	pub(crate) fn found(&self) -> (usize, usize) {
		(if self.found.is_empty() { 0 } else { self.current + 1 }, self.found.len())
	}

	fn show_found(&mut self, cx: &mut Context<Self>) {
		let (found, current) = (self.found.clone(), self.current);
		let shown = self.state.update(cx, |state, cx| {
			let highlights = found.iter().enumerate().map(|(at, range)| {
				let strength = if at == current { 0.7 } else { 0.3 };
				RangeHighlight::new(range.clone(), yellow().opacity(strength))
			});
			state.set_range_highlights(highlights, cx)?;
			match found.get(current) {
				Some(range) => state.reveal_range(range.clone(), cx),
				None => Ok(()),
			}
		});
		if let Err(err) = shown {
			eprintln!("[reading] find could not mark its places: {err:?}");
		}
		cx.notify();
	}
}

impl Render for TeacherText {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		let view = with_math(TextView::new(&self.state).selectable(true).scrollable(true), &self.math);
		// A view that scrolls itself needs a box of fixed height to scroll in.
		div().size_full().child(view.plugin(SourceMarks(self.marks.clone())))
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use std::time::{Duration, Instant};

	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{AnyWindowHandle, HeadlessAppContext, point, px, size};

	use super::*;
	use crate::headless;

	fn open(cx: &mut HeadlessAppContext, text: &str, height: f32) -> (AnyWindowHandle, Entity<TeacherText>) {
		let text = text.to_owned();
		let (window, teacher) = headless::open(cx, size(px(720.), px(height)), move |_, cx| cx.new(|cx| TeacherText::new(&text, cx)));
		settle(cx, window);
		(window, teacher)
	}

	/// Runs the parses and draws, twice: the first frame is where the view hands the math to the
	/// parser, which then parses again.
	fn settle(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
		for _ in 0..2 {
			cx.run_until_parked();
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		}
	}

	/// About 4,000 words: fifty paragraphs with a formula each, and a code block after every tenth.
	fn long_reply() -> String {
		let mut reply = String::new();
		for paragraph in 0..50 {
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
	fn a_long_reply_streamed_in_chunks_keeps_what_it_showed_and_each_frame_stays_short() {
		let mut cx = headless::context();
		let (window, teacher) = open(&mut cx, "", 900.);
		let reply = long_reply();
		let words = reply.split_whitespace().count();
		let chunks: Vec<&str> = reply.as_bytes().chunks(reply.len().div_ceil(250)).map(|bytes| std::str::from_utf8(bytes).unwrap()).collect();
		let state = cx.update(|cx| teacher.read(cx).state.clone());
		let (mut parses, mut frames) = (Vec::new(), Vec::new());
		let mut shown = String::new();
		for chunk in &chunks {
			let start = Instant::now();
			cx.update(|cx| state.update(cx, |state, cx| state.push_str(chunk, cx)));
			cx.run_until_parked();
			parses.push(start.elapsed());
			let start = Instant::now();
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
			frames.push(start.elapsed());
			// Everything above the line being written stays as it was. Only that line can change, as
			// when the backticks it shows become a code fence.
			let now = cx.update(|cx| state.read(cx).rendered_text().as_str().to_owned());
			let settled = &shown[..shown.trim_end_matches('\n').rfind('\n').unwrap_or(0)];
			assert!(now.starts_with(settled), "the text above the last line changed after {} bytes", settled.len());
			shown = now;
		}
		let near = |at: usize| (median(&mut frames[at - 5..at + 5].to_vec()), median(&mut parses[at - 5..at + 5].to_vec()));
		for at in [10, 50, 100, 200, 240] {
			let (frame, parse) = near(at);
			eprintln!("chunk {at} of {}: frame {frame:?}, parse {parse:?} ({words} words)", chunks.len());
		}
		let (frame, _) = near(200);
		assert!(frame < Duration::from_millis(16), "a frame at the 200th chunk took {frame:?}");
	}

	#[test]
	fn one_selection_runs_across_paragraphs_math_and_code_and_copies_the_math_as_latex() {
		let mut cx = headless::context();
		let text = "First paragraph with $x^2$ in it.\n\n$$\\frac{a}{b}$$\n\nSecond paragraph.\n\n```python\ndef f():\n    return 1\n```\n\nLast line.";
		let (window, teacher) = open(&mut cx, text, 600.);
		cx.update_window(window, |_, window, cx| {
			window.drag(point(px(1.), px(6.)), point(px(400.), px(560.)), cx);
			window.render_frame(cx);
		})
		.unwrap();
		let selected = cx.update(|cx| teacher.read(cx).state.read(cx).selected_text());
		eprintln!("selected text: {selected:?}");
		for part in ["paragraph with", "$x^2$", "Second paragraph", "def f():"] {
			assert!(selected.contains(part), "{part:?} is not in {selected:?}");
		}
		cx.update_window(window, |_, window, cx| window.press("cmd-c", cx)).unwrap();
		let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
		// Copying leaves off the selection's last line break.
		assert_eq!(copied.as_deref(), Some(selected.trim_end_matches('\n')));
		assert_eq!(cx.update(|cx| teacher.read(cx).readout(cx)), Some(Ok(2)));
	}

	#[test]
	fn find_marks_every_place_and_scrolls_to_one_below_the_fold() {
		let mut cx = headless::context();
		let (window, teacher) = open(&mut cx, &long_reply(), 400.);
		let top = |cx: &mut HeadlessAppContext| cx.update(|cx| teacher.read(cx).state.read(cx).list_state().logical_scroll_top().item_ix);
		assert_eq!(top(&mut cx), 0);
		cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.find("paragraph 49", cx)));
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| teacher.read(cx).found()), (1, 7));
		assert!(top(&mut cx) > 40, "the view stayed near the top, at block {}", top(&mut cx));
		cx.update(|cx| teacher.update(cx, TeacherText::find_next));
		assert_eq!(cx.update(|cx| teacher.read(cx).found()), (2, 7));
		headless::picture(&mut cx, window, "find");
	}

	#[test]
	fn a_clicked_source_mark_opens_its_source() {
		let mut cx = headless::context();
		let (window, teacher) = open(&mut cx, "Bayes' rule [[f_0123456789ab/p. 12/Week 6 slides.pdf]].", 200.);
		cx.update_window(window, |_, window, cx| window.click(("source-mark", 1_usize), cx)).unwrap();
		cx.run_until_parked();
		let opened = cx.update(|cx| teacher.read(cx).opened_source().map(|(number, source)| (number, source.label())));
		assert_eq!(opened, Some((1, "Week 6 slides.pdf, p. 12".to_owned())));
	}
}
