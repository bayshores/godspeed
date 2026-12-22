//! What was written on a PDF page after it was made: the answers typed or picked in its form, and
//! the text boxes, notes and comments added to it. pdfium keeps them apart from the page's own text.

use pdfium_render::prelude::{PdfFormField, PdfFormFieldCommon, PdfFormFieldOptions, PdfPage, PdfPageAnnotation, PdfPageAnnotationCommon};

/// Each answer and note on the page, in the PDF's order. Hidden and empty ones are left out, and so
/// are links and a note's pop-up window, which repeats its note. An answer typed into a list that
/// also takes typed words is missed: pdfium gives only the list's own choices.
pub(crate) fn written_on(page: &PdfPage) -> Vec<String> {
	page.annotations().iter().filter(|mark| !mark.is_hidden()).filter_map(|mark| written_in(&mark)).filter_map(|text| tidy(&text)).collect()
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
