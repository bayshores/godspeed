//! The teacher's text: GPUI Kit's Markdown view with the math drawn, fenced code in color,
//! numbered source marks, one selection across it, and find. Each passage of a lesson is one,
//! drawn at its full height in the lesson's scrolling column, which find scrolls through the
//! reveal handler. A streamed reply grows by pieces, each fading in.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;
use std::time::Duration;

use gpui_kit::component::text::{RangeHighlight, TextView, TextViewMotion, TextViewState};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, Bounds, Context, Entity, EventEmitter, Hsla, Pixels, ScrollHandle, SharedString, Subscription, Task, Window, div};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use super::bold_mark::bold_ranges;
use super::cite::{Source, SourceMarks, number_marks, whole_marks};
use super::code_copy;
use super::diagram::MermaidDiagram;
use super::find::places;
use super::math_nodes::{MathTally, width_sensor, with_math};
use super::repair::transform_math_delimiters;
use crate::look::{ActiveLook as _, Look};

/// How long a streamed piece takes to reach its full color.
const STREAM_FADE: Duration = Duration::from_millis(140);

/// Scrolls the column the text sits in until a found place shows.
pub(crate) type Reveal = Rc<dyn Fn(Bounds<Pixels>, &mut Window, &mut App)>;

/// Scrolls `column` until a line shows, with a line's room beside it.
pub(crate) fn reveal_in(column: ScrollHandle) -> Reveal {
	Rc::new(move |line, window, _| {
		let (view, mut offset) = (column.bounds(), column.offset());
		let room = line.size.height;
		if line.top() < view.top() {
			offset.y += view.top() - line.top() + room;
		} else if line.bottom() > view.bottom() {
			offset.y -= line.bottom() - view.bottom() + room;
		}
		offset.y = offset.y.clamp(-column.max_offset().y, Pixels::ZERO);
		column.set_offset(offset);
		window.refresh();
	})
}

/// A source mark was clicked: its source as it reads in a line.
pub(crate) struct SourceOpened(pub(crate) String);

/// The text grew while Find looked for a word, and its places were found again.
pub(crate) struct FoundAgain;

/// The learner clicked a Mermaid diagram or its Enlarge button to open the focus modal.
pub(crate) struct DiagramOpened {
	pub(crate) source: SharedString,
	pub(crate) window: AnyWindowHandle,
}

pub(crate) struct TeacherText {
	state: Entity<TextViewState>,
	/// The text as the teacher wrote it, so far.
	written: String,
	/// The text as handed to the view, with the source marks numbered.
	shown: String,
	/// True for loaded/persisted passages and after `finish()`; false while actively streaming.
	finished: bool,
	math: Arc<MathTally>,
	/// Last measured column width in logical pixels (f32 bits) for fitting wide inline math.
	width: Arc<AtomicU32>,
	sources: Vec<Source>,
	/// Where a clicked source mark sends its number.
	marks: UnboundedSender<usize>,
	/// What Find looks for, empty while it is closed; the places it shows in the rendered text,
	/// found in the text this long; and the one marked strongly.
	word: String,
	found: Vec<Range<usize>>,
	searched: usize,
	at: Option<usize>,
	/// Memoized `(shown_len, rendered_len, mark_color, find_count, find_at)` to avoid highlight loops.
	highlight_sig: Option<(usize, usize, Hsla, usize, Option<usize>)>,
	reveal: Option<Reveal>,
	_opening: Task<()>,
	_changes: Subscription,
	_look: Subscription,
}

impl EventEmitter<SourceOpened> for TeacherText {}
impl EventEmitter<FoundAgain> for TeacherText {}
impl EventEmitter<DiagramOpened> for TeacherText {}

impl TeacherText {
	pub(crate) fn new(text: &str, reveal: Option<Reveal>, cx: &mut Context<Self>) -> Self {
		Self::create(text, reveal, true, cx)
	}

	/// Creates a passage that is still actively streaming (incomplete fences hold a placeholder
	/// until `finish()` runs).
	pub(crate) fn streaming(text: &str, reveal: Option<Reveal>, cx: &mut Context<Self>) -> Self {
		Self::create(text, reveal, false, cx)
	}

	fn create(text: &str, reveal: Option<Reveal>, finished: bool, cx: &mut Context<Self>) -> Self {
		let (marked, sources) = number_marks(text);
		let shown = transform_math_delimiters(&marked);
		let state = cx.new(|cx| TextViewState::markdown(&shown, cx));
		let (opened, mut clicks) = unbounded_channel();
		let _opening = cx.spawn(async move |this, cx| {
			while let Some(number) = clicks.recv().await {
				if this.update(cx, |this, cx| this.open(number, cx)).is_err() {
					break;
				}
			}
		});
		// A parse that lands changes what the counts, bold marks and find see.
		let _changes = cx.observe(&state, |text, _, cx| {
			text.find_again(cx);
			text.highlight(cx);
			cx.notify();
		});
		let _look = cx.observe_global::<Look>(|text, cx| {
			text.highlight_sig = None;
			text.highlight(cx);
		});
		Self {
			state,
			written: text.to_owned(),
			shown,
			finished,
			math: Arc::default(),
			width: Arc::new(AtomicU32::new(0)),
			sources,
			marks: opened,
			word: String::new(),
			found: Vec::new(),
			searched: 0,
			at: None,
			highlight_sig: None,
			reveal,
			_opening,
			_changes,
			_look,
		}
	}

	/// Requests that the owning page open the click-to-enlarge Mermaid diagram modal for `source`.
	pub(super) fn open_diagram(&mut self, source: SharedString, window: AnyWindowHandle, cx: &mut Context<Self>) {
		cx.emit(DiagramOpened { source, window });
	}

	fn open(&mut self, number: usize, cx: &mut Context<Self>) {
		// The teacher's text can hold a tag written by hand, with any number in it.
		if let Some(source) = number.checked_sub(1).and_then(|at| self.sources.get(at)) {
			cx.emit(SourceOpened(source.label()));
		}
	}

	/// A streamed piece of a reply, at the text's end. The marks are numbered over the whole text
	/// each time, and a mark still being written waits until it is whole.
	pub(crate) fn push(&mut self, piece: &str, cx: &mut Context<Self>) {
		self.finished = false;
		self.written.push_str(piece);
		let whole = whole_marks(&self.written).to_owned();
		self.show_marked(&whole, cx);
	}

	/// The text as the teacher wrote it so far, for plugin `get_context`.
	pub(crate) fn written(&self) -> &str {
		&self.written
	}

	/// The reply has ended or was stopped: what waited for a mark to close shows as written.
	pub(crate) fn finish(&mut self, cx: &mut Context<Self>) {
		self.finished = true;
		let written = self.written.clone();
		self.show_marked(&written, cx);
		cx.notify();
	}

	/// Hands `text` to the view with its marks numbered. Text that only adds to what was shown
	/// streams in; a change further back, as when a later backtick puts a mark inside code, is drawn
	/// anew.
	fn show_marked(&mut self, text: &str, cx: &mut Context<Self>) {
		let (marked, sources) = number_marks(text);
		let shown = transform_math_delimiters(&marked);
		self.highlight_sig = None;
		self.state.update(cx, |state, cx| state.set_text(&shown, cx));
		(self.shown, self.sources) = (shown, sources);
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

	/// Marks every place `word` shows, faintly.
	pub(crate) fn mark(&mut self, word: &str, cx: &mut Context<Self>) {
		let text = self.state.read(cx).rendered_text();
		(self.word, self.found, self.searched) = (word.to_owned(), places(text.as_str(), word), text.len());
		self.highlight_sig = None;
		self.show(None, cx);
	}

	/// How many places Find's word shows in.
	pub(crate) fn found(&self) -> usize {
		self.found.len()
	}

	/// Marks the place `at` of those found strongly and scrolls to it; none marks them all faintly.
	pub(crate) fn show(&mut self, at: Option<usize>, cx: &mut Context<Self>) {
		self.at = at;
		self.highlight(cx);
		if let Some(range) = at.and_then(|at| self.found.get(at)).cloned()
			&& let Err(err) = self.state.update(cx, |state, cx| state.reveal_range(range, cx))
		{
			eprintln!("[reading] find could not show its place: {err:?}");
		}
		cx.notify();
	}

	fn highlight(&mut self, cx: &mut Context<Self>) {
		let rendered = self.state.read(cx).rendered_text();
		let tokens = &cx.look().tokens;
		let (mark_bg, find_tone) = (tokens.surface.highlight, tokens.status.soon);
		let sig = (self.shown.len(), rendered.len(), mark_bg, self.found.len(), self.at);
		if self.highlight_sig == Some(sig) {
			return;
		}
		self.highlight_sig = Some(sig);
		let mut highlights: Vec<RangeHighlight> = bold_ranges(&self.shown, rendered.as_str()).into_iter().map(|range| RangeHighlight::new(range, mark_bg)).collect();
		let at = self.at;
		highlights.extend(
			self.found
				.iter()
				.cloned()
				.enumerate()
				.map(|(place, range)| RangeHighlight::new(range, find_tone.opacity(if Some(place) == at { 0.6 } else { 0.25 }))),
		);
		if let Err(err) = self.state.update(cx, |state, cx| state.set_range_highlights(highlights, cx)) {
			eprintln!("[reading] find could not mark its places: {err:?}");
		}
	}

	/// The text grew, or was parsed anew, while Find looks for a word: its places are found again,
	/// without scrolling, and the page is told so its count follows.
	fn find_again(&mut self, cx: &mut Context<Self>) {
		if self.word.is_empty() {
			return;
		}
		let text = self.state.read(cx).rendered_text();
		if text.len() == self.searched {
			return;
		}
		(self.found, self.searched) = (places(text.as_str(), &self.word), text.len());
		self.at = self.at.filter(|at| *at < self.found.len());
		self.highlight_sig = None;
		self.highlight(cx);
		cx.emit(FoundAgain);
	}
}

impl Render for TeacherText {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let owner = cx.entity_id().as_u64();
		let view = with_math(
			TextView::new(&self.state)
				.selectable(true)
				.motion(TextViewMotion::default().with_stream_fade(STREAM_FADE))
				.code_block_actions(move |block, window, cx| code_copy::actions(owner, block, window, cx)),
			&self.math,
			Some(self.width.clone()),
			owner,
		);
		let view = view
			.plugin(SourceMarks(self.marks.clone()))
			.plugin(MermaidDiagram::new(owner, cx.weak_entity(), self.width.clone(), self.finished));
		let view = match self.reveal.clone() {
			Some(reveal) => view.on_reveal(move |bounds, window, cx| reveal(bounds, window, cx)),
			None => view,
		};
		div().w_full().min_w_0().child(width_sensor(self.width.clone(), cx.weak_entity())).child(view)
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use std::time::{Duration, Instant};

	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{AnyWindowHandle, HeadlessAppContext, point, px, size};

	use super::*;
	use crate::headless;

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

	/// A reply as long as a long lesson step, about 900 words, streamed in the script's 40 pieces.
	/// How long its last frames take is printed, for a reader who wants it; a machine's load decides
	/// it as much as the code does.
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
			// Everything above the line being written stays as it was. Only that line can change, as
			// when the backticks it shows become a code fence.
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
		// Copying leaves off the selection's last line break.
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
		headless::picture(&mut cx, window, "find");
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
		// A mark the reply never closed shows as written once the reply ends.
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
}
