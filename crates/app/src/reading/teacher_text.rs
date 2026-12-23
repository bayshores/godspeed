//! The teacher's text: GPUI Kit's Markdown view with the math drawn, chrome-melt flat code/table
//! surfaces, numbered superscript source marks, a reply's letters shown one after another behind
//! a caret while it streams, one selection across it, and find.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;
use std::time::Duration;

use gpui_kit::base::Easing;
use gpui_kit::component::text::{MarkdownExtensions, RangeHighlight, RenderedText, TextView, TextViewMotion, TextViewState, TextViewStyle};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, Bounds, Context, Entity, EntityId, EventEmitter, Hsla, Pixels, ScrollHandle, SharedString, StyleRefinement, Subscription, Task, Window, div, px};
#[cfg(all(test, target_os = "macos"))]
use gpui_kit::TestSupportExt as _;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use super::band::{Bands, find_tone, marked_objects};
use super::cite::{MarkHover, Source, SourceMarks, number_marks, whole_marks};
use super::code_copy;
use super::code_lines;
use super::diagram::MermaidDiagram;
use super::find::places;
use super::math_nodes::{MathTally, sideways_table, width_sensor, with_math};
use super::repair::{normalize_callouts, transform_math_delimiters};
use super::tags::show_tags;
use crate::look::{ActiveLook as _, Look};
use crate::motion::redraw_next_frame;
use crate::motion::scroll::Glide;

/// A streamed reply's letters show one after another at this pace, each fading in over
/// `LETTER_FADE`, as the owner picked in the test window.
pub(crate) const LETTERS_A_SECOND: f64 = 180.;
pub(crate) const LETTER_FADE: Duration = Duration::from_millis(120);
/// The most a reply's letters may trail its words: past it the newest show faster.
const MOST_BEHIND: Duration = Duration::from_secs(3);
/// Once something comes below a passage, its letters still waiting start within this, so all show
/// in about 0.3 s, as the owner picked.
const HURRY: Duration = Duration::from_millis(200);

/// Glides the column the text sits in until a found place shows (`motion::scroll`).
#[derive(Clone)]
pub(crate) struct Reveal {
	column: ScrollHandle,
	glide: Glide,
	seek: Rc<Cell<Seek>>,
}

/// How far Find's glide to a place has come.
#[derive(Clone, Copy, Default)]
enum Seek {
	/// No place is asked for here.
	#[default]
	Rest,
	/// A place is asked for, and the glide is not sent yet.
	Asked,
	/// The glide is sent to the place.
	Sent,
}

/// Glides `column` on `glide` until a line shows, with a line's room beside it.
pub(crate) fn reveal_in(column: ScrollHandle, glide: Glide) -> Reveal {
	Reveal { column, glide, seek: Rc::default() }
}

impl Reveal {
	/// Find asks for a new place here.
	pub(crate) fn seek(&self) {
		self.seek.set(Seek::Asked);
	}

	/// Find asks for no place here.
	pub(crate) fn rest(&self) {
		self.seek.set(Seek::Rest);
	}

	/// Sends the column to show `line`, laid out in the window but not in sight. It is asked again
	/// each frame the line is still out of sight: the first ask sends the glide, and later ones turn
	/// it, as the blocks it passes are built and their heights measured. A scroll by the learner
	/// since the glide last moved the view keeps the learner's place (`Glide::turn`).
	pub(crate) fn show(&self, line: Bounds<Pixels>, window: &Window) {
		let first = match self.seek.get() {
			Seek::Rest => return,
			Seek::Asked => true,
			Seek::Sent => false,
		};
		self.seek.set(Seek::Sent);
		let view = self.column.bounds();
		let room = line.size.height;
		let down = if line.top() < view.top() {
			line.top() - view.top() - room
		} else if line.bottom() > view.bottom() {
			line.bottom() - view.bottom() + room
		} else {
			return;
		};
		let to = (-self.column.offset().y + down).clamp(Pixels::ZERO, self.column.max_offset().y);
		// A line the view cannot bring nearer, at the chat's end or top, asks for nothing more.
		if (to + self.column.offset().y).abs() < px(0.5) {
			return;
		}
		let sent = if first {
			self.glide.to(to);
			true
		} else {
			self.glide.turn(&self.column, to)
		};
		if sent {
			redraw_next_frame(window);
		}
	}
}

/// A source mark was clicked.
pub(crate) struct SourceOpened(pub(crate) Source);

/// A source citation chip was hovered or unhovered: its source, or `None` when the pointer left.
pub(crate) struct SourceHovered(pub(crate) Option<Source>);

/// The text grew while Find looked for a word, and its places were found again.
pub(crate) struct FoundAgain;

/// The learner clicked a Mermaid diagram or its Enlarge button to open the focus modal.
pub(crate) struct DiagramOpened {
	pub(crate) source: SharedString,
	pub(crate) window: AnyWindowHandle,
}

pub(crate) struct TeacherText {
	pub(super) state: Entity<TextViewState>,
	/// The text as the teacher wrote it, so far.
	written: String,
	/// The text as handed to the view, with the source marks numbered.
	shown: String,
	/// True for loaded/persisted passages and after `finish()`; false while actively streaming.
	finished: bool,
	/// Whether a code block in it shows line numbers, so its blocks keep their room.
	numbered: bool,
	math: Arc<MathTally>,
	/// Last measured column width in logical pixels (f32 bits) for fitting wide inline math.
	width: Arc<AtomicU32>,
	sources: Arc<Vec<Source>>,
	/// Where a clicked source mark sends its number.
	marks: UnboundedSender<usize>,
	/// Where a source mark says that the pointer entered or left it.
	hover_marks: UnboundedSender<MarkHover>,
	/// The mark the pointer entered last, until it leaves that mark.
	lit_mark: Option<EntityId>,
	/// Last emitted hovered source, to suppress duplicate hover events.
	hovered_source: Option<Source>,
	/// What Find looks for, empty while it is closed; the places it shows in the rendered text,
	/// found in the text this long; and the one marked strongly.
	word: String,
	found: Vec<Range<usize>>,
	searched: usize,
	at: Option<usize>,
	/// What lies behind the formulas and source marks in Find's places.
	bands: Arc<Bands>,
	/// What the highlights were last made from: the parse, Find's color and Find's place. Setting
	/// them tells the view, which tells this text again, so the same ones are set once.
	highlight_sig: Option<(RenderedText, Hsla, Option<usize>)>,
	reveal: Option<Reveal>,
	_opening: Task<()>,
	_hovering: Task<()>,
	_changes: Subscription,
	_look: Subscription,
}

impl EventEmitter<SourceOpened> for TeacherText {}
impl EventEmitter<SourceHovered> for TeacherText {}
impl EventEmitter<FoundAgain> for TeacherText {}
impl EventEmitter<DiagramOpened> for TeacherText {}

impl TeacherText {
	pub(crate) fn new(text: &str, reveal: Option<Reveal>, cx: &mut Context<Self>) -> Self {
		Self::create(text, reveal, true, cx)
	}

	/// Creates a passage that is still actively streaming (incomplete fences hold a placeholder,
	/// and a caret follows its letters until `finish()` runs).
	pub(crate) fn streaming(text: &str, reveal: Option<Reveal>, cx: &mut Context<Self>) -> Self {
		Self::create(text, reveal, false, cx)
	}

	fn create(text: &str, reveal: Option<Reveal>, finished: bool, cx: &mut Context<Self>) -> Self {
		let (marked, sources) = number_marks(text);
		let shown = normalize_callouts(&show_tags(&transform_math_delimiters(&marked)));
		let state = cx.new(|cx| {
			let motion = TextViewMotion::default().with_stream_fade(LETTER_FADE).with_stream_fade_easing(Easing::Linear).with_letter_pace(LETTERS_A_SECOND, MOST_BEHIND);
			let mut state = TextViewState::markdown(&shown, cx).motion(motion);
			state.set_writing(!finished, cx);
			state
		});
		let (opened, mut clicks) = unbounded_channel();
		let _opening = cx.spawn(async move |this, cx| {
			while let Some(number) = clicks.recv().await {
				if this.update(cx, |this, cx| this.open(number, cx)).is_err() {
					break;
				}
			}
		});
		let (hover_marks, mut hovers) = unbounded_channel();
		let _hovering = cx.spawn(async move |this, cx| {
			while let Some(told) = hovers.recv().await {
				if this.update(cx, |this, cx| this.hover(told, cx)).is_err() {
					break;
				}
			}
		});
		// A parse that lands changes what the counts and find see.
		let _changes = cx.observe(&state, |text, _, cx| {
			text.find_again(cx);
			text.highlight(cx);
			cx.notify();
		});
		let _look = cx.observe_global::<Look>(|text, cx| text.highlight(cx));
		let mut this = Self {
			state,
			written: text.to_owned(),
			numbered: code_lines::wants_room(&shown),
			shown,
			finished,
			math: Arc::default(),
			width: Arc::new(AtomicU32::new(0)),
			sources: Arc::new(sources),
			marks: opened,
			hover_marks,
			lit_mark: None,
			hovered_source: None,
			word: String::new(),
			found: Vec::new(),
			searched: 0,
			at: None,
			bands: Arc::default(),
			highlight_sig: None,
			reveal,
			_opening,
			_hovering,
			_changes,
			_look,
		};
		// A short text is parsed as its view is made, before anything observes it.
		this.highlight(cx);
		this
	}

	/// Requests that the owning page open the click-to-enlarge Mermaid diagram modal for `source`.
	pub(super) fn open_diagram(&mut self, source: SharedString, window: AnyWindowHandle, cx: &mut Context<Self>) {
		cx.emit(DiagramOpened { source, window });
	}

	fn open(&mut self, number: usize, cx: &mut Context<Self>) {
		// The teacher's text can hold a tag written by hand, with any number in it.
		if let Some(source) = number.checked_sub(1).and_then(|at| self.sources.get(at)) {
			cx.emit(SourceOpened(source.clone()));
		}
	}

	fn hover(&mut self, (mark, number): MarkHover, cx: &mut Context<Self>) {
		// One move from a mark to the next enters the second before it leaves the first, so a leave
		// counts only for the mark that is lit.
		if number.is_none() && self.lit_mark != Some(mark) {
			return;
		}
		self.lit_mark = number.map(|_| mark);
		let next = number.and_then(|n| n.checked_sub(1)).and_then(|at| self.sources.get(at)).cloned();
		if self.hovered_source != next {
			self.hovered_source = next.clone();
			cx.emit(SourceHovered(next));
		}
	}

	/// A streamed piece of a reply, at the text's end. The marks are numbered over the whole text
	/// each time, and a mark still being written waits until it is whole.
	pub(crate) fn push(&mut self, piece: &str, cx: &mut Context<Self>) {
		self.set_finished(false, cx);
		self.written.push_str(piece);
		let whole = whole_marks(&self.written).to_owned();
		self.show_marked(&whole, cx);
	}

	/// The text as the teacher wrote it so far, for plugin `get_context`.
	pub(crate) fn written(&self) -> &str {
		&self.written
	}

	/// Whether this passage is still actively streaming (not yet finished).
	/// The foot of the caret's line in the window, as painted since the last call: where the letters
	/// shown end while they trail the words laid out.
	pub(crate) fn take_caret_foot(&self, cx: &App) -> Option<Pixels> {
		self.state.read(cx).take_caret_foot()
	}

	pub(crate) fn is_streaming(&self) -> bool {
		!self.finished
	}

	/// The reply has ended or was stopped: what waited for a mark to close shows as written.
	pub(crate) fn finish(&mut self, cx: &mut Context<Self>) {
		self.set_finished(true, cx);
		let written = self.written.clone();
		self.show_marked(&written, cx);
		cx.notify();
	}

	/// Something came below the passage: its letters still waiting show quickly, in order. Gives,
	/// if any waited, how long until all have begun to show.
	pub(crate) fn hurry(&mut self, cx: &mut Context<Self>) -> Option<Duration> {
		let begun = self.state.update(cx, |state, cx| state.hurry(HURRY, cx))?;
		Some(begun.saturating_duration_since(cx.background_executor().now()))
	}

	/// While a passage streams, the view holds back its last word and draws its caret.
	fn set_finished(&mut self, finished: bool, cx: &mut Context<Self>) {
		self.finished = finished;
		self.state.update(cx, |state, cx| state.set_writing(!finished, cx));
	}

	/// Hands `text` to the view with its marks numbered.
	fn show_marked(&mut self, text: &str, cx: &mut Context<Self>) {
		let (marked, sources) = number_marks(text);
		let shown = normalize_callouts(&show_tags(&transform_math_delimiters(&marked)));
		self.state.update(cx, |state, cx| state.set_text(&shown, cx));
		self.numbered = code_lines::wants_room(&shown);
		(self.shown, self.sources) = (shown, Arc::new(sources));
	}

	/// Whether the view shows the whole text: a long one is parsed in the background, and shows
	/// nothing until then. The page is told when that lands.
	pub(crate) fn is_parsed(&self, cx: &App) -> bool {
		self.state.read(cx).rendered_text().source().len() == self.shown.len()
	}

	/// Once the whole text is parsed with its math: how many formulas it holds, or how many of them
	/// could not be laid out.
	pub(crate) fn readout(&self, cx: &App) -> Option<Result<usize, String>> {
		let (formulas, failed) = self.math.counts();
		if !self.is_parsed(cx) || formulas == 0 {
			return None;
		}
		Some(if failed == 0 { Ok(formulas) } else { Err(format!("{failed} of {formulas} formulas could not be laid out")) })
	}

	/// Marks every place `word` shows, faintly. The same word again changes nothing: its places are
	/// kept counted as the text grows (`find_again`), and the place shown stays shown.
	pub(crate) fn mark(&mut self, word: &str, cx: &mut Context<Self>) {
		if word == self.word {
			return;
		}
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
		if let Some(reveal) = &self.reveal {
			reveal.rest();
		}
		if let Some(range) = at.and_then(|at| self.found.get(at)).cloned() {
			if let Some(reveal) = &self.reveal {
				reveal.seek();
			}
			if let Err(err) = self.state.update(cx, |state, cx| state.reveal_range(range, cx)) {
				eprintln!("[reading] find could not show its place: {err:?}");
			}
		}
		cx.notify();
	}

	/// Marks the place `at` of those found strongly where it is, without scrolling: Find counted
	/// again and stays on its place.
	pub(crate) fn light(&mut self, at: Option<usize>, cx: &mut Context<Self>) {
		if self.at == at {
			return;
		}
		self.at = at;
		self.highlight(cx);
		cx.notify();
	}

	fn highlight(&mut self, cx: &mut Context<Self>) {
		let rendered = self.state.read(cx).rendered_text();
		let find_ink = cx.look().tokens.status.soon;
		let sig = (rendered.clone(), find_ink, self.at);
		if self.highlight_sig.as_ref() == Some(&sig) {
			return;
		}
		self.highlight_sig = Some(sig);
		let at = self.at;
		let highlights: Vec<RangeHighlight> = self.found.iter().cloned().enumerate().map(|(place, range)| RangeHighlight::new(range, find_tone(Some(place) == at, cx))).collect();
		// Skip parsing source spans when Find is closed; when open, light inline math and source
		// marks whose rendered text overlaps a match.
		let found_objects = if self.found.is_empty() {
			Vec::new()
		} else {
			marked_objects(rendered.source())
				.into_iter()
				.filter_map(|object| {
					let shown = rendered.range_for_source(object.clone())?;
					let mut places = self.found.iter().enumerate().filter(|(_, place)| place.start < shown.end && shown.start < place.end).map(|(place, _)| Some(place) == at).peekable();
					places.peek()?;
					Some((object, places.any(|is_shown| is_shown)))
				})
				.collect()
		};
		self.bands.set(found_objects);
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

/// Chrome-melt `TextViewStyle`: borderless `--lh-well` code blocks, with room for line numbers
/// when `numbered`, and borderless tables with a `2px` header rule, scrolled sideways when too wide.
fn prose_view_style(numbered: bool, cx: &App) -> TextViewStyle {
	let tokens = &cx.look().tokens;
	let code_block = code_lines::block_style(StyleRefinement::default().border_0().bg(tokens.surface.well).rounded(tokens.radius.block), numbered, cx);
	let table = sideways_table().border_0();
	let table_head = StyleRefinement::default().border_b_2().border_color(tokens.surface.edge);
	TextViewStyle::default().code_block(code_block).table(table).table_head(table_head)
}

fn important_extensions() -> MarkdownExtensions {
	MarkdownExtensions::default().block_surface("important", |_, cx| {
		let max = cx.look().tokens.text.max;
		crate::kit::sheet::inset(cx).flex().flex_col().w_full().px(px(16.)).py(px(12.)).text_color(max)
	})
}

impl Render for TeacherText {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let (owner, numbered) = (cx.entity_id().as_u64(), self.numbered);
		// The size of the text this passage lies in, which inline code and the cursor are sized from.
		let body = window.text_style().font_size.to_pixels(window.rem_size());
		self.bands.select(self.state.read(cx).selected_source_range());
		let view = with_math(
			TextView::new(&self.state)
				.markdown_extensions(important_extensions())
				.style(prose_view_style(self.numbered, cx))
				.selectable(true)
				// Inline code lies on the tone, as `[data-streamdown="inline-code"]` does.
				.inline_code_style(code_lines::inline_style(cx.look().tokens.surface.hover, body))
				.code_block_actions(move |block, window, cx| div().relative().child(code_copy::actions(owner, block, window, cx)).children(numbered.then(|| code_lines::numbers(block, window, cx)).flatten())),
			&self.math,
			&self.bands,
			Some(self.width.clone()),
			owner,
		);
		let view = view
			.plugin(SourceMarks { opened: self.marks.clone(), hovered: self.hover_marks.clone(), sources: self.sources.clone(), bands: self.bands.clone() })
			.plugin(MermaidDiagram::new(owner, cx.weak_entity(), self.width.clone(), self.finished));
		// The column's owner drives the glide (`book::place_column`), so the view moves once a draw.
		let view = match self.reveal.clone() {
			Some(reveal) => view.on_reveal(move |bounds, window, _| reveal.show(bounds, window)),
			None => view,
		};
		let prose = div().w_full().min_w_0().child(width_sensor(self.width.clone(), cx.weak_entity())).child(view);
		// The layout gate reads a passage as words by this id; a release build draws it with none.
		#[cfg(all(test, target_os = "macos"))]
		let prose = prose.id(gpui_kit::ElementId::Name("txt:reading:prose".into())).test_support();
		prose
	}
}
