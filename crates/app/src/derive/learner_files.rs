//! The learner's own files on a sent message, as the reading column shows them under the words
//! (`MessageAttachments` in message-attachments.tsx): pictures, and PDFs saved to the godspeed
//! folder, which the message keeps as a note for the teacher. Pure.

use std::sync::Arc;

use gpui_kit::SharedString;
use gs_base::base64;
use gs_core::messages::attachments::{ChatAttachment, is_pdf_type, pdf_note_of};
use gs_core::messages::native_messages::user_facing_text_of;
use gs_json::Json;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LearnerFile {
	/// A picture's bytes, as sent.
	Picture(Arc<[u8]>),
	/// A saved PDF; its path is empty while the send is on its way.
	Pdf { name: SharedString, path: SharedString },
}

/// A learner message's words, one per text part, and its files in order. A PDF's note is a file,
/// never words.
pub(crate) fn learner_said(content: &Json) -> (Vec<String>, Vec<LearnerFile>) {
	let words = user_facing_text_of(content, None).into_iter().filter(|text| pdf_note_of(text).is_none()).collect();
	let files = content
		.items()
		.iter()
		.filter_map(|block| match block["type"].as_str()? {
			"image" => picture(block["data"].as_str()?),
			"text" => pdf_note_of(block["text"].as_str()?).map(|(name, path)| LearnerFile::Pdf { name: name.into(), path: path.into() }),
			_ => None,
		})
		.collect();
	(words, files)
}

/// The files of a send before the server has saved them: each picture as sent, each PDF by name.
pub(crate) fn draft_files(attachments: &[ChatAttachment]) -> Vec<LearnerFile> {
	attachments
		.iter()
		.filter_map(|file| if is_pdf_type(&file.mime_type) { Some(LearnerFile::Pdf { name: file.name.clone().into(), path: SharedString::default() }) } else { picture(&file.data) })
		.collect()
}

fn picture(data: &str) -> Option<LearnerFile> {
	let bytes = base64::decode(data);
	(!bytes.is_empty()).then(|| LearnerFile::Picture(bytes.into()))
}

#[cfg(test)]
mod tests {
	use gs_core::messages::attachments::{PdfReader, pdf_note};
	use gs_json::json;

	use super::*;

	#[test]
	fn a_message_shows_its_words_its_pictures_and_its_saved_pdfs_but_never_a_pdf_note_as_words() {
		let note = pdf_note("Week 3 notes.pdf", "/g/files/abc-Week 3 notes.pdf", PdfReader::PdfTool);
		let content = json!([{ "type": "text", "text": "Is this right?" }, { "type": "image", "data": "AQID", "mimeType": "image/png" }, note]);
		let (words, files) = learner_said(&content);
		assert_eq!(words, ["Is this right?"]);
		assert_eq!(files, [LearnerFile::Picture(Arc::from(&[1u8, 2, 3][..])), LearnerFile::Pdf { name: "Week 3 notes.pdf".into(), path: "/g/files/abc-Week 3 notes.pdf".into() }]);
	}

	#[test]
	fn a_draft_pdf_has_no_path_yet() {
		let pdf = ChatAttachment { name: "a.pdf".into(), mime_type: "application/pdf".into(), data: String::new() };
		let png = ChatAttachment { name: "b.png".into(), mime_type: "image/png".into(), data: "AQID".into() };
		assert_eq!(draft_files(&[pdf, png]), [LearnerFile::Pdf { name: "a.pdf".into(), path: "".into() }, LearnerFile::Picture(Arc::from(&[1u8, 2, 3][..]))]);
	}
}
