//! The footnotes, endnotes and comments of a Word document. Each kind has a part of its own, and the
//! text holds only a reference where a note belongs.

use std::collections::HashMap;
use std::sync::LazyLock;

use gs_base::html_attr::attr;
use gs_base::re::Re;

static REFERENCE: LazyLock<Re> = LazyLock::new(|| Re::new(r"<w:(footnote|endnote|comment)Reference\b[^>]*>", "g"));
static NOTE: LazyLock<Re> = LazyLock::new(|| Re::new(r"<w:(?:footnote|endnote|comment)\b[^>]*[^\/>]>([\s\S]*?)<\/w:(?:footnote|endnote|comment)>", "g"));

/// A note the text refers to.
pub(crate) struct Note {
	/// "footnote", "endnote" or "comment", as the file calls it.
	pub(crate) kind: String,
	pub(crate) id: String,
	/// What stands for it in the text, such as "(note 1)". It has no square brackets, because a
	/// quote with those is refused.
	pub(crate) mark: String,
}

/// A note as its part holds it.
pub(crate) struct HeldNote {
	/// Who wrote it, which only a comment says.
	pub(crate) author: Option<String>,
	pub(crate) xml: String,
}

/// The document with a mark at each place that refers to a note, and the notes in that order. The
/// marks count each kind on its own: the ids in the file start anywhere and have gaps.
pub(crate) fn with_marks(document: &str) -> (String, Vec<Note>) {
	let mut notes: Vec<Note> = Vec::new();
	let marked = REFERENCE.replace_with(document, |m| {
		let (Some(kind), Some(id)) = (m.get(1), attr(&m.as_string(), "w:id")) else { return String::new() };
		let known = notes.iter().position(|note| note.kind == kind && note.id == id);
		let at = known.unwrap_or_else(|| {
			let number = notes.iter().filter(|note| note.kind == kind).count() + 1;
			let word = if kind == "footnote" { "note" } else { kind.as_str() };
			notes.push(Note { mark: format!("({word} {number})"), kind, id });
			notes.len() - 1
		});
		// A run of its own, so the mark never stands raised like the number it replaces.
		format!("<w:r><w:t> {}</w:t></w:r>", notes[at].mark)
	});
	(marked, notes)
}

/// Each note in a part of notes, by its id. The lines Word draws above the notes are
/// kept there as notes too, but no text refers to them.
pub(crate) fn notes_by_id(part: &str) -> HashMap<String, HeldNote> {
	NOTE.captures_iter(part)
		.iter()
		.filter_map(|m| {
			let whole = m.as_string();
			let tag = whole.split('>').next()?;
			let author = attr(tag, "w:author").filter(|name| !name.trim().is_empty());
			Some((attr(tag, "w:id")?, HeldNote { author, xml: m.get(1)? }))
		})
		.collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn each_kind_of_note_has_its_own_numbers() {
		let refer = |kind: &str, id: u32| format!(r#"<w:{kind}Reference w:id="{id}"/>"#);
		let text = [refer("footnote", 7), refer("endnote", 7), refer("footnote", 3), refer("footnote", 7)].concat();
		let (marked, notes) = with_marks(&text);
		assert_eq!(notes.iter().map(|note| note.mark.as_str()).collect::<Vec<_>>(), ["(note 1)", "(endnote 1)", "(note 2)"]);
		assert_eq!(marked.replace("<w:r><w:t>", "").replace("</w:t></w:r>", ""), " (note 1) (endnote 1) (note 2) (note 1)");
	}
}
