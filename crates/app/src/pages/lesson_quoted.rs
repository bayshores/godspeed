//! What a source mark lights in the file it cites: the page of the mark under the pointer, and the
//! words the mark opened last quotes, looked for on its page. The File tab draws both from here,
//! and the Document panel draws the words.

use gpui_kit::{Context, EntityId, SharedString, Task};

use super::lesson::LessonPage;
use super::lesson_state::HoveredCitation;
use crate::bridge;
use crate::derive::lesson_dock::{PageMarks, PageSpot, marked_span};
use crate::reading::cite::Source;
use crate::records::lesson_panels::fetch_quote_boxes;

/// The words the source mark opened last quotes, and where they stand on its page.
pub(crate) struct QuotedWords {
	file_id: SharedString,
	page: usize,
	words: String,
	/// Empty until the words are found, and when they are not on the page.
	pub(crate) boxes: Vec<PageSpot>,
	/// Dropped with the words, so no late answer marks another file.
	_read: Task<()>,
}

impl QuotedWords {
	/// The page and the places to mark on it, when `file_id` is the file the words are in.
	pub(crate) fn on_file(&self, file_id: &SharedString) -> Option<PageMarks> {
		(self.file_id == *file_id).then(|| (self.page, self.boxes.clone()))
	}
}

impl LessonPage {
	/// Lights the page `source`, the mark under the pointer in `passage`, cites in the File tab, or
	/// none once the pointer has left the passage's mark. A mark that names no page lights none.
	pub(crate) fn hover_source(&mut self, passage: EntityId, source: Option<&Source>, cx: &mut Context<Self>) {
		// The pointer may enter another passage's mark before this one hears that it left.
		if source.is_none() && self.hovered_citation.as_ref().is_some_and(|lit| lit.passage != passage) {
			return;
		}
		let next = source.filter(|source| source.page().is_some()).and_then(|source| self.resolve_citation(source, cx)).map(|(file_id, page)| HoveredCitation { passage, file_id, page });
		if self.hovered_citation != next {
			self.hovered_citation = next;
			self.refresh_frame(cx);
			cx.notify();
		}
	}

	/// Takes the words `source` quotes in place of the last mark's, and looks for them on `page_num`
	/// of `file_id`, where the mark opens. A mark that quotes nothing, or names no page, has none.
	pub(super) fn mark_quoted_words(&mut self, source: &Source, file_id: &SharedString, page_num: usize, cx: &mut Context<Self>) {
		let quote = match source {
			Source::File { quote, .. } if source.page().is_some() => quote.clone(),
			_ => None,
		};
		self.panels.words_to_aim = quote.is_some();
		self.panels.quoted = quote.map(|words| QuotedWords { file_id: file_id.clone(), page: page_num, words, boxes: Vec::new(), _read: Task::ready(()) });
		self.find_quoted_words(cx);
	}

	/// Looks for the quoted words on their page, as when the mark opens and when files change.
	pub(super) fn find_quoted_words(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(quoted)) = (self.app.clone(), &mut self.panels.quoted) else { return };
		let (file_id, page_num, words) = (quoted.file_id.clone(), quoted.page, quoted.words.clone());
		let id = file_id.to_string();
		quoted._read = bridge::run(cx, "lesson-quoted-words", async move { fetch_quote_boxes(&app, &id, page_num, &words).await }, move |page, result, cx| {
			let boxes = result.and_then(|read| read).unwrap_or_else(|why| {
				eprintln!("[lesson-panels] could not look for the quoted words on page {page_num} of {file_id}: {why}");
				Vec::new()
			});
			page.quoted_words_found(boxes, cx);
		});
	}

	/// Marks the quoted words at `boxes` on their page. The first time they are found, a Document
	/// panel that the learner has not moved goes on to them where they stand out of sight.
	pub(crate) fn quoted_words_found(&mut self, boxes: Vec<PageSpot>, cx: &mut Context<Self>) {
		let shown = self.panels.shown_doc().map(|doc| doc.id.clone());
		let Some(quoted) = &mut self.panels.quoted else { return };
		if self.panels.words_to_aim
			&& let Some(marked) = marked_span(boxes.iter().copied())
		{
			self.panels.words_to_aim = false;
			if shown.as_ref() == Some(&quoted.file_id) && self.panels.doc_page == quoted.page {
				self.panels.doc_marked.set(Some((quoted.page - 1, marked)));
			}
		}
		quoted.boxes = boxes;
		cx.notify();
	}

	/// The file shown beside the chat is `file_id` now, or none: words quoted from another file are
	/// no longer marked.
	pub(crate) fn file_shown(&mut self, file_id: Option<&SharedString>, cx: &mut Context<Self>) {
		if self.panels.quoted.take_if(|quoted| Some(&quoted.file_id) != file_id).is_some() {
			cx.notify();
		}
	}
}
