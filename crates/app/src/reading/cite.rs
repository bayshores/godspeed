//! Source marks in the teacher's text. The teacher writes `[[<file id>/<place>/<file name>]]` or a
//! web address in double brackets after a sentence (gs-core reads the marks). File citations render
//! as clickable inline chips (`Slide 12`, `Chapter 4 notes, p. 12`) with `110 ms` hover lift/tint
//! and hover tether notifications; web citations stay compact superscript numbers.

use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::base::Interpolate as _;
use gpui_kit::component::text::{InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast};
use gpui_kit::prelude::*;
use gpui_kit::{App, ElementId, EntityId, Role as A11yRole, SharedString, TestSupportExt as _, Window, div, px, relative};
use gs_core::messages::citations::{CiteMark, replace_cite_marks};
use tokio::sync::mpsc::UnboundedSender;

use super::band::{Bands, on_band};
use super::spans::container_lead;
use crate::kit::glass::{self, pushed, scaled};
use crate::kit::press::{self, Hold};
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;
use crate::look::tint::mix;
use crate::motion::{self, Travel};

/// The inline HTML a mark becomes on its way into the Markdown view, which parses it as one node.
const TAG: &str = "<lh-cite n=\"";
/// The tag's end, with an empty comment after it: a tag alone on its line would start a block of
/// HTML, which draws no mark and shows the lines under it as raw text.
const TAG_END: &str = "\"/><!---->";
/// Relative font size of superscript web citation numbers (`0.7em`).
pub(crate) const CITE_FONT_SCALE: f32 = 0.7;
/// The white a web citation number takes under the pointer.
const HOVER_WASH: f32 = 0.10;
/// Maximum character length of a file's short name inside an inline citation chip.
const SHORT_NAME_MAX_CHARS: usize = 22;

/// A source a mark points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
	/// `quote` holds the words the mark quotes from that place.
	File { file_id: String, range: String, name: String, quote: Option<String> },
	Web { url: String },
}

impl Source {
	/// How the source reads in a line of text: "Week 6 slides.pdf, p. 12".
	pub(crate) fn label(&self) -> String {
		match self {
			Self::File { range, name, .. } => format!("{name}, {range}"),
			Self::Web { url } => url.clone(),
		}
	}

	/// The first page or slide the mark names; none for a web page, or for a place in a file that is
	/// not one of its pages, such as a range of lines.
	pub(crate) fn page(&self) -> Option<usize> {
		let Self::File { range, .. } = self else { return None };
		let (pages, _) = named_pages(range)?;
		let first: String = pages.chars().take_while(char::is_ascii_digit).collect();
		first.parse::<usize>().ok().filter(|&page| page > 0)
	}

	/// Two marks of one place in one file are one source, whatever name each gives the file and
	/// whatever words each quotes.
	fn same(&self, other: &Self) -> bool {
		match (self, other) {
			(Self::File { file_id, range, .. }, Self::File { file_id: their_id, range: their_range, .. }) => file_id == their_id && range == their_range,
			(Self::Web { url }, Self::Web { url: their_url }) => url == their_url,
			_ => false,
		}
	}
}

/// Whether a file's name says it holds slides: a deck by its extension, or "slide" or "deck" in it.
pub(crate) fn names_slides(name: &str) -> bool {
	let lower = name.to_ascii_lowercase();
	lower.contains("slide") || lower.contains("deck") || [".pptx", ".ppt", ".key"].iter().any(|ext| lower.ends_with(ext))
}

/// How a range names pages or slides, and whether the word is for several.
const PAGE_WORDS: [(&str, bool); 6] = [("pp.", true), ("p.", false), ("pages", true), ("page", false), ("slides", true), ("slide", false)];

/// The page or slide numbers a range names ("4-6" of "pp. 4-6"), and whether its word is for
/// several. None for a range that names something else, such as lines, a section or a time.
fn named_pages(range: &str) -> Option<(&str, bool)> {
	let range = range.trim();
	PAGE_WORDS
		.iter()
		.find_map(|(word, several)| {
			let (head, rest) = range.split_at_checked(word.len())?;
			head.eq_ignore_ascii_case(word).then(|| (rest.trim(), *several))
		})
		.filter(|(numbers, _)| numbers.starts_with(|first: char| first.is_ascii_digit()))
}

/// Formats a compact inline chip label for file sources (`Slide 12`, `Slides 12-14`, or
/// `<short name>, p. 12`), returning `None` for web citations which stay superscript numbers.
pub(crate) fn chip_label(source: &Source) -> Option<String> {
	let Source::File { name, range, .. } = source else {
		return None;
	};
	let clean_range = range.trim();
	if names_slides(name)
		&& let Some((numbers, several)) = named_pages(clean_range)
	{
		let numbers = numbers.replace('\u{2013}', "-");
		let plural = several || numbers.contains('-') || numbers.contains(',');
		return Some(if plural { format!("Slides {numbers}") } else { format!("Slide {numbers}") });
	}
	let short = short_file_name(name);
	if clean_range.is_empty() {
		Some(short)
	} else {
		Some(format!("{short}, {clean_range}"))
	}
}

fn short_file_name(name: &str) -> String {
	let base = name.rsplit('/').next().unwrap_or(name).trim();
	let stem = base
		.rsplit_once('.')
		.filter(|(head, ext)| !head.is_empty() && ["pdf", "pptx", "ppt", "key", "docx", "doc", "md", "txt"].iter().any(|known| ext.eq_ignore_ascii_case(known)))
		.map_or(base, |(head, _)| head)
		.trim();
	let chars: Vec<char> = stem.chars().collect();
	if chars.len() <= SHORT_NAME_MAX_CHARS {
		stem.to_owned()
	} else {
		let mut cut: String = chars[..SHORT_NAME_MAX_CHARS.saturating_sub(1)].iter().collect();
		cut.push('…');
		cut
	}
}

/// Whether `line`, the part of a line before a tag, holds words. The space after a list's, a
/// heading's or a check box's mark is part of that mark.
fn has_words(line: &str) -> bool {
	let body = &line[container_lead(line).0..];
	let body = ["[ ] ", "[x] ", "[X] "].iter().find_map(|mark| body.strip_prefix(mark)).unwrap_or(body);
	!body.trim_start_matches('#').trim().is_empty()
}

fn is_trailing_cite_punct(ch: char) -> bool {
	matches!(ch, '.' | ',' | ';' | ':' | '?' | '!')
}

/// Tightens a single space before a file citation tag (and any stray space right before trailing
/// punctuation) when the citation sits directly ahead of `.`, `,`, `;`, `:`, `?`, or `!`, so the
/// chip hugs its clause without an orphan floating period or line break.
fn tighten_file_cite_punctuation(shown: &str, sources: &[Source]) -> String {
	let mut out = String::with_capacity(shown.len());
	let mut cursor = 0;
	while let Some(rel) = shown[cursor..].find(TAG) {
		let start = cursor + rel;
		let after_tag = start + TAG.len();
		let Some(end_rel) = shown[after_tag..].find(TAG_END) else {
			break;
		};
		let num_str = &shown[after_tag..after_tag + end_rel];
		let tag_end = after_tag + end_rel + TAG_END.len();
		let is_file = num_str.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|i| sources.get(i)).is_some_and(|s| matches!(s, Source::File { .. }));
		let rest = &shown[tag_end..];
		let rest_after_space = rest.strip_prefix(' ').unwrap_or(rest);
		let followed_by_punct = rest_after_space.chars().next().is_some_and(is_trailing_cite_punct);
		let before = &shown[cursor..start];
		if is_file && followed_by_punct {
			let line = shown[..start].rfind('\n').map_or(0, |at| at + 1);
			let after_words = has_words(&shown[line..start]);
			let trimmed_before = before.strip_suffix(' ').filter(|head| !head.is_empty() && after_words).unwrap_or(before);
			out.push_str(trimmed_before);
			out.push_str(&shown[start..tag_end]);
			cursor = if rest.starts_with(' ') { tag_end + 1 } else { tag_end };
		} else {
			out.push_str(before);
			out.push_str(&shown[start..tag_end]);
			cursor = tag_end;
		}
	}
	out.push_str(&shown[cursor..]);
	out
}

/// The text with each mark swapped for a numbered tag, and the sources by number (tag n is
/// `sources[n - 1]`), with the first quote any mark of that place has. A passage id the server never
/// checked shows nothing.
pub(crate) fn number_marks(text: &str) -> (String, Vec<Source>) {
	let mut sources: Vec<Source> = Vec::new();
	let shown = replace_cite_marks(text, |mark| {
		let source = match mark {
			CiteMark::Passage { .. } => return String::new(),
			CiteMark::File { file_id, range, name, quote } => Source::File { file_id, range, name, quote },
			CiteMark::Web { url } => Source::Web { url },
		};
		let number = match sources.iter().position(|known| known.same(&source)) {
			Some(at) => {
				if let (Some(Source::File { quote: kept, .. }), Source::File { quote, .. }) = (sources.get_mut(at), source)
					&& kept.is_none()
				{
					*kept = quote;
				}
				at + 1
			}
			None => {
				sources.push(source);
				sources.len()
			}
		};
		format!("{TAG}{number}{TAG_END}")
	});
	let tightened = tighten_file_cite_punctuation(&shown, &sources);
	(tightened, sources)
}

/// The part of a streamed `text` whose marks are whole: all but a mark still being written at its
/// end (or a lone `[` that may begin one), which would otherwise flash as brackets.
pub(crate) fn whole_marks(text: &str) -> &str {
	let open = text.rfind("[[").filter(|&at| !text[at..].contains("]]") && !text[at..].contains('\n'));
	match open {
		Some(at) => &text[..at],
		None => text.strip_suffix('[').unwrap_or(text),
	}
}

/// The sources of a passage by number, shared with what parses and draws its marks. Filled before
/// the text that names them is parsed.
#[derive(Clone, Default)]
pub(crate) struct NumberedSources(Arc<Mutex<Vec<Source>>>);

impl NumberedSources {
	pub(crate) fn set(&self, sources: Vec<Source>) {
		*self.0.lock().unwrap_or_else(PoisonError::into_inner) = sources;
	}

	/// The source of mark `number`. The teacher's text can hold a tag written by hand, with any
	/// number in it.
	pub(crate) fn get(&self, number: usize) -> Option<Source> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner).get(number.checked_sub(1)?).cloned()
	}
}

/// Draws each numbered source tag on the band `bands` holds for it: file sources render as inline
/// clickable chips (`Slide 12`, `Notes, p. 4`) with hover tether notifications; web citations stay
/// compact superscript numbers.
pub(crate) struct SourceMarks {
	pub(crate) opened: UnboundedSender<usize>,
	pub(crate) hovered: UnboundedSender<MarkHover>,
	pub(crate) sources: NumberedSources,
	pub(crate) bands: Arc<Bands>,
}

/// Which mark the pointer entered, with its number, or left, with none. The id is the mark's own,
/// since two marks of one source share a number.
pub(crate) type MarkHover = (EntityId, Option<usize>);

/// Records whether mark `number` is under the pointer and tells the tether when that changes.
fn tell_hover(state: &gpui_kit::Entity<bool>, tether: &UnboundedSender<MarkHover>, number: usize, over: bool, cx: &mut App) {
	if *state.read(cx) != over {
		state.update(cx, |hovered, cx| {
			*hovered = over;
			cx.notify();
		});
		let _ = tether.send((state.entity_id(), over.then_some(number)));
	}
}

/// What holds a mark's press: its number and place in the text, since the same source marked twice
/// is two marks that are pressed one at a time.
fn press_id(node: &MarkdownNode, number: usize) -> ElementId {
	ElementId::Name(format!("source-mark-press:{number}:{}", node.source_range().map_or(0, |at| at.start)).into())
}

impl MarkdownPlugin for SourceMarks {
	fn name(&self) -> &str {
		"source-mark"
	}

	fn parse(&self, node: &markdown_ast::Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
		let markdown_ast::Node::Html(html) = node else { return None };
		let number: usize = html.value.strip_prefix(TAG)?.strip_suffix("\"/>")?.parse().ok()?;
		let shown = format!("[{number}]");
		// Copied words name a file as its chip does: a number leads nowhere outside the lesson.
		let copied = match self.sources.get(number).as_ref().and_then(chip_label) {
			Some(label) => {
				let before = &cx.source()[..node.position()?.start.offset];
				let gap = if before.ends_with(|ch: char| !ch.is_whitespace()) { " " } else { "" };
				format!("{gap}[{label}]")
			}
			None => shown.clone(),
		};
		Some(MarkdownNode::new("source-mark", number).text(copied).markdown(shown))
	}

	fn render_inline(&self, node: &MarkdownNode, context: &InlineRenderContext, window: &mut Window, cx: &mut App) -> Option<InlineElement> {
		let number = *node.data::<usize>()?;
		let hovered_state = window.use_keyed_state(("source-mark-hover", number), cx, |_, _| false);
		if let Some(chip_text) = self.sources.get(number).as_ref().and_then(chip_label) {
			return Some(self.render_chip(node, number, chip_text, hovered_state, context, window, cx));
		}
		Some(self.render_superscript(node, number, hovered_state, context, window, cx))
	}
}

impl SourceMarks {
	#[expect(clippy::too_many_arguments, reason = "internal helper split out of render_inline")]
	fn render_chip(
		&self,
		node: &MarkdownNode,
		number: usize,
		chip_text: String,
		hovered_state: gpui_kit::Entity<bool>,
		context: &InlineRenderContext,
		window: &mut Window,
		cx: &mut App,
	) -> InlineElement {
		let opened = self.opened.clone();
		let hovered_tx = self.hovered.clone();
		let hovered = *hovered_state.read(cx);
		let hover_write = hovered_state;
		let (ui_font, tile, push, rest_ink, hover_ink, hover_mv) = {
			let look = cx.look();
			let t = &look.tokens;
			(t.fonts.ui, Glass { radius: t.radius.mark_key, ..t.glass.tile }, t.glass.push, t.text.one, t.text.max, look.moves.hover)
		};
		let mv = if hovered { hover_mv.enter } else { hover_mv.leave };
		let (t_hover, lift) = window.with_element_namespace(("source-mark", number), |window| {
			let tone = motion::to("chip-tone", if hovered { 1. } else { 0. }, mv, Travel::Tone, window, cx).clamp(0., 1.);
			let lift = motion::to("chip-lift", if hovered { 1. } else { 0. }, mv, Travel::Place, window, cx).clamp(0., 1.);
			(tone, lift)
		});
		let hold = Hold::new(&press_id(node, number), window, cx);
		let held = hold.amount(window, cx);
		let chip_glass = pushed(tile, &push, t_hover + held);
		let ink = rest_ink.interpolate(&hover_ink, t_hover);
		let body_px = f32::from(context.font_size());
		let chip_font = px((body_px * 0.78).clamp(11.5, 16.));
		let chip_h = (body_px * 1.32).ceil().max(20.);
		let outer_h = chip_h + 1.;
		let baseline = (outer_h - 3.).max(12.);
		let label = div()
			.h(px(chip_h))
			.px(px(7.))
			.relative()
			.flex()
			.items_center()
			.font_family(ui_font)
			.text_color(ink)
			.text_size(chip_font)
			.line_height(px(chip_h))
			.whitespace_nowrap()
			.child(glass::backdrop(chip_glass))
			.child(chip_text.clone());
		let chip = div()
			.id(("source-mark", number))
			.role(A11yRole::Button)
			.aria_label(chip_text)
			.test_support()
			.cursor_pointer()
			.on_click(move |_, _, _| {
				if opened.send(number).is_err() {
					eprintln!("[reading] source mark {number} was clicked after its text closed");
				}
			})
			.child(scaled(label, press::scale(held, cx)));
		let chip = hold.wire_hover(chip, move |over, cx| tell_hover(&hover_write, &hovered_tx, number, over, cx));
		let outer = div().ml(px(2.)).mr(px(0.)).h(px(outer_h)).pt(px(1. - lift)).pb(px(lift)).flex().items_center().child(chip);
		on_band(outer, px(outer_h), px(baseline), self.bands.band(node), context, window, cx)
	}

	fn render_superscript(
		&self,
		node: &MarkdownNode,
		number: usize,
		hovered_state: gpui_kit::Entity<bool>,
		context: &InlineRenderContext,
		window: &mut Window,
		cx: &mut App,
	) -> InlineElement {
		let opened = self.opened.clone();
		let hovered_tx = self.hovered.clone();
		let hovered = *hovered_state.read(cx);
		let hover_write = hovered_state;
		let (ui_font, spot, fg, hover_mv) = {
			let look = cx.look();
			(look.tokens.fonts.ui, look.tokens.active_spot, look.tokens.text.one, look.moves.hover)
		};
		let mv = if hovered { hover_mv.enter } else { hover_mv.leave };
		let hold = Hold::new(&press_id(node, number), window, cx);
		let held = hold.amount(window, cx);
		let (bg, ink) = window.with_element_namespace(("source-mark", number), |window| {
			let bg = motion::to("cite-bg", if hovered { fg.opacity(HOVER_WASH) } else { fg.opacity(0.) }, mv, Travel::Tone, window, cx);
			let ink = motion::to("cite-ink", if hovered { fg } else { spot }, mv, Travel::Tone, window, cx);
			(bg, ink)
		});
		let bg = mix(bg, fg.opacity(HOVER_WASH + press::white_over_hover(1., cx)), held);
		let super_size = context.font_size() * CITE_FONT_SCALE;
		// Keep the baseline strictly below the integer outer height so layout rounding never drops
		// the inline object, lifting the mark cleanly above the text baseline as a superscript.
		let outer_h = (f32::from(context.font_size()) * 1.15).ceil().max(16.);
		let label = div()
			.px(px(2.))
			.bg(bg)
			.font_family(ui_font)
			.text_color(ink)
			.text_size(super_size)
			.line_height(relative(1.1))
			.child(number.to_string());
		let mark = div()
			.id(("source-mark", number))
			.role(A11yRole::Button)
			.aria_label(format!("Source {number}"))
			.test_support()
			.cursor_pointer()
			.on_click(move |_, _, _| {
				if opened.send(number).is_err() {
					eprintln!("[reading] source mark {number} was clicked after its text closed");
				}
			})
			.child(scaled(label, press::scale(held, cx)));
		let mark = hold.wire_hover(mark, move |over, cx| tell_hover(&hover_write, &hovered_tx, number, over, cx));
		let outer = div().ml(px(1.)).h(px(outer_h)).flex().items_start().child(mark);
		on_band(outer, px(outer_h), px(outer_h - 1.), self.bands.band(node), context, window, cx)
	}
}

/// The file and place `mark` points at, as a line of text; none for a web page or no mark at all.
pub(crate) fn file_label(mark: &str) -> Option<SharedString> {
	let (_, sources) = number_marks(mark);
	sources.iter().find(|source| matches!(source, Source::File { .. })).map(|source| source.label().into())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_mark_reads_as_its_file_and_place() {
		assert_eq!(file_label("[[f_0123456789ab/p. 2/a.pdf]]").as_deref(), Some("a.pdf, p. 2"));
		assert_eq!(file_label("[[https://example.com/x]]"), None);
		assert_eq!(file_label(""), None);
	}

	#[test]
	fn marks_of_one_place_share_a_number_and_unchecked_passages_show_nothing() {
		let text = "One [[f_0123456789ab/p. 2/a.pdf]]. Two [[https://example.com/x]]. Again [[f_0123456789ab/p. 2/a copy.pdf]] . Raw [[f_0123456789ab:7]].";
		let (shown, sources) = number_marks(text);
		assert_eq!(shown, format!("One{TAG}1{TAG_END}. Two {TAG}2{TAG_END}. Again{TAG}1{TAG_END}. Raw ."));
		assert_eq!(sources.iter().map(Source::label).collect::<Vec<_>>(), ["a.pdf, p. 2", "https://example.com/x"]);
	}

	/// The space that belongs to a list's, a heading's or a check box's mark stays, or the line is
	/// no list any more. The space after words goes.
	#[test]
	fn a_line_that_opens_with_a_file_mark_keeps_its_list() {
		let mark = "[[f_0123456789ab/p. 2/a.pdf]]";
		let tag = format!("{TAG}1{TAG_END}");
		for lead in ["- ", "1. ", "## ", "- [ ] ", "- [x] ", "> - ", "- One.\n- ", "1. Step\n\n   "] {
			assert_eq!(number_marks(&format!("{lead}{mark}: the rule.")).0, format!("{lead}{tag}: the rule."), "{lead:?}");
		}
		for words in ["- One", "## Rule", "- [ ] Read", "C#"] {
			assert_eq!(number_marks(&format!("{words} {mark}.")).0, format!("{words}{tag}."), "{words:?}");
		}
	}

	#[test]
	fn a_source_keeps_the_first_quote_any_of_its_marks_has() {
		let text = "One [[f_0123456789ab/p. 2/a.pdf]]. Two [[f_0123456789ab/p. 2/a.pdf|force equals mass]]. Three [[f_0123456789ab/p. 2/a.pdf|times acceleration]]. Four [[f_0123456789ab/p. 3/a.pdf]].";
		let (_, sources) = number_marks(text);
		let quotes: Vec<_> = sources.iter().map(|source| (source.page(), if let Source::File { quote, .. } = source { quote.as_deref() } else { None })).collect();
		assert_eq!(quotes, [(Some(2), Some("force equals mass")), (Some(3), None)]);
	}

	#[test]
	fn short_file_name_handles_multibyte_utf8_without_panicking() {
		assert_eq!(short_file_name("café-b.md"), "café-b");
		assert_eq!(short_file_name("ノート.docx"), "ノート");
		assert_eq!(short_file_name("αβγ"), "αβγ");
		assert_eq!(short_file_name("ノート"), "ノート");
		assert_eq!(short_file_name("folder/講義ノート.PDF"), "講義ノート");
	}

	#[test]
	fn chip_label_formats_slides_and_files_and_skips_web_urls() {
		let slide = Source::File { file_id: "f1".into(), range: "p. 12".into(), name: "Week 6 slides.pdf".into(), quote: None };
		assert_eq!(chip_label(&slide).as_deref(), Some("Slide 12"));

		let slide_range = Source::File { file_id: "f1".into(), range: "pp. 12-14".into(), name: "Lecture deck.pptx".into(), quote: None };
		assert_eq!(chip_label(&slide_range).as_deref(), Some("Slides 12-14"));

		let notes = Source::File { file_id: "f2".into(), range: "p. 5".into(), name: "Chapter 4 notes.pdf".into(), quote: None };
		assert_eq!(chip_label(&notes).as_deref(), Some("Chapter 4 notes, p. 5"));

		let web = Source::Web { url: "https://example.com".into() };
		assert_eq!(chip_label(&web), None);
	}

	#[test]
	fn only_a_range_of_pages_or_slides_is_called_slides_and_names_a_page() {
		let read = |range: &str, name: &str| {
			let source = Source::File { file_id: "f1".into(), range: range.into(), name: name.into(), quote: None };
			(chip_label(&source).unwrap(), source.page())
		};
		assert_eq!(read("lines 1\u{2013}22", "Week 3 slides.md"), ("Week 3 slides, lines 1\u{2013}22".to_owned(), None));
		assert_eq!(read("12:30\u{2013}13:40", "Lecture slides.srt"), ("Lecture slides.srt, 12:30\u{2013}13:40".to_owned(), None));
		assert_eq!(read("section 2", "Slide design.epub"), ("Slide design.epub, section 2".to_owned(), None));
		assert_eq!(read("pages 3-5", "Week 3 slides.pdf"), ("Slides 3-5".to_owned(), Some(3)));
		assert_eq!(read("slide 7", "Lecture deck.pptx"), ("Slide 7".to_owned(), Some(7)));
		assert_eq!(read("pp. 4-6", "Notes.pdf"), ("Notes, pp. 4-6".to_owned(), Some(4)));
		assert_eq!(read("p. 0", "Notes.pdf").1, None);
		assert_eq!(Source::Web { url: "https://example.com/p. 4".into() }.page(), None);
	}

	#[test]
	fn a_mark_being_written_waits_and_other_brackets_do_not() {
		assert_eq!(whole_marks("See [[f_0123456789ab/p. 2"), "See ");
		assert_eq!(whole_marks("See ["), "See ");
		assert_eq!(whole_marks("See [[a]] and [[b]]"), "See [[a]] and [[b]]");
		assert_eq!(whole_marks("A list [[x\nnext line"), "A list [[x\nnext line");
	}

	#[test]
	fn a_mark_inside_code_or_math_stays_as_written() {
		let text = "`[[f_0123456789ab/p. 2/a.pdf]]` and $[[f_0123456789ab/p. 2/a.pdf]]$";
		assert_eq!(number_marks(text), (text.to_owned(), Vec::new()));
	}
}
