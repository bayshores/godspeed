//! What was written on a PDF page after it was made: the answers typed or picked in its form, the
//! text boxes, notes and comments added to it, and what was drawn on it, such as handwriting.
//! pdfium keeps them apart from the page's own text.

use pdfium_render::prelude::{PdfFormField, PdfFormFieldCommon, PdfFormFieldOptions, PdfPage, PdfPageAnnotation, PdfPageAnnotationCommon, PdfPageAnnotationType};

pub(crate) struct Written {
	/// The words of each answer and note, in the PDF's order.
	pub(crate) texts: Vec<String>,
	/// The drawings that hold no words.
	pub(crate) drawings: usize,
}

/// The answers, notes and drawings on the page. Hidden and empty ones are left out, and so are
/// links and a note's pop-up window, which repeats its note. An answer typed into a list that also
/// takes typed words is missed: pdfium gives only the list's own choices.
pub(crate) fn written_on(page: &PdfPage) -> Written {
	let mut written = Written { texts: Vec::new(), drawings: 0 };
	for mark in page.annotations().iter().filter(|mark| !mark.is_hidden()) {
		match written_in(&mark).and_then(|text| tidy(&text)) {
			Some(text) => written.texts.push(text),
			None => written.drawings += usize::from(is_drawing(&mark)),
		}
	}
	written
}

/// Whether the mark is a drawing. A highlight or an underline is not: it is often only a sign of
/// reading, and its page would be looked at for nothing.
fn is_drawing(mark: &PdfPageAnnotation) -> bool {
	use PdfPageAnnotationType::{Circle, Ink, Line, Polygon, Polyline, Square, Stamp};
	matches!(mark.annotation_type(), Ink | Stamp | Square | Circle | Line | Polyline | Polygon)
}

fn written_in(mark: &PdfPageAnnotation) -> Option<String> {
	match mark {
		PdfPageAnnotation::FreeText(_)
		| PdfPageAnnotation::Text(_)
		| PdfPageAnnotation::Highlight(_)
		| PdfPageAnnotation::Underline(_)
		| PdfPageAnnotation::Squiggly(_)
		| PdfPageAnnotation::Strikeout(_)
		| PdfPageAnnotation::Square(_)
		| PdfPageAnnotation::Circle(_)
		| PdfPageAnnotation::Stamp(_)
		| PdfPageAnnotation::Ink(_) => mark.contents(),
		_ => answer_in(mark.as_form_field()?),
	}
}

fn answer_in(field: &PdfFormField) -> Option<String> {
	match field {
		PdfFormField::Text(text) => text.value(),
		PdfFormField::ComboBox(list) => Some(picked(list.options())),
		PdfFormField::ListBox(list) => Some(picked(list.options())),
		PdfFormField::Checkbox(_) | PdfFormField::RadioButton(_) => ticked(field.name(), &field.appearance_stream()?),
		_ => None,
	}
}

fn picked(options: &PdfFormFieldOptions) -> String {
	options.iter().filter(|option| option.is_set()).filter_map(|option| option.label().cloned()).collect::<Vec<_>>().join(", ")
}

/// A ticked box, named as its PDF names it. `shown` is which of its pictures the box shows: "Off"
/// when it is empty, and any other name the PDF chose when it is ticked.
fn ticked(name: Option<String>, shown: &str) -> Option<String> {
	let shown = shown.trim_start_matches('/');
	(!shown.is_empty() && shown != "Off").then(|| match name {
		Some(name) => format!("Ticked: {name} ({shown})"),
		None => format!("Ticked: {shown}"),
	})
}

fn tidy(text: &str) -> Option<String> {
	let lines: Vec<&str> = text.split(['\r', '\n']).map(str::trim).filter(|line| !line.is_empty()).collect();
	(!lines.is_empty()).then(|| lines.join("\n"))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn only_a_box_that_shows_its_tick_is_ticked() {
		assert_eq!(ticked(Some("Q1".to_owned()), "/B").as_deref(), Some("Ticked: Q1 (B)"));
		assert_eq!(ticked(None, "On").as_deref(), Some("Ticked: On"));
		assert_eq!([ticked(Some("Q1".to_owned()), "Off"), ticked(None, "")], [None, None]);
	}

	#[test]
	fn a_text_keeps_its_lines_and_an_empty_one_goes() {
		assert_eq!(tidy(" one\r\rtwo \r\n").as_deref(), Some("one\ntwo"));
		assert_eq!(tidy(" \r\n"), None);
	}
}
