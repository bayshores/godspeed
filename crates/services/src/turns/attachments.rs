//! A message's files as the parts the agent reads (attachments.ts): each picture upright, resized
//! and re-encoded inline (gs_media), each PDF saved by `save_pdf` (beside the lesson) with a note
//! naming its path. A file that is not what it claims is a 400.

use std::path::Path;

use gs_base::base64;
use gs_base::config::resolve;
use gs_base::hash::sha256_hex;
use gs_core::messages::attachments::{ChatAttachment, PdfReader, is_pdf_type, pdf_file_name, pdf_note, pdf_note_of};
use gs_core::messages::input_events::{ChatInput, ChatInputError, TurnInput};
use gs_json::{Json, json};
pub use gs_media::attach::square_picture;

use crate::App;

/// Why the files could not be stored.
#[derive(Debug, PartialEq)]
pub enum AttachmentError {
	/// A file that is not what it claims: the honest 400.
	Input(ChatInputError),
	/// `save_pdf` failed (a throw: the route's 500).
	Save(String),
}

/// `save_pdf(file_name, bytes)`: saves a PDF and returns its path.
type SavePdf<'a> = dyn FnMut(&str, &[u8]) -> Result<String, String> + 'a;

/// Stores the files in order, each PDF's note worded for `reader`. A PDF listed before a bad file
/// is already saved when the error comes back, as in the TS.
pub fn store_attachments(attachments: &[ChatAttachment], reader: PdfReader, save_pdf: &mut SavePdf) -> Result<Vec<Json>, AttachmentError> {
	let mut parts = Vec::with_capacity(attachments.len());
	for attachment in attachments {
		let bytes = base64::decode(&attachment.data);
		let part = if is_pdf_type(&attachment.mime_type) { pdf_part(&attachment.name, &bytes, reader, save_pdf)? } else { image_part(&attachment.name, &bytes)? };
		parts.push(part);
	}
	Ok(parts)
}

/// The files the learner sent with `input`.
pub(super) fn input_files(input: &TurnInput) -> Option<&[ChatAttachment]> {
	match input {
		TurnInput::Chat(ChatInput::Text { attachments, .. } | ChatInput::Side { attachments, .. }) => attachments.as_deref(),
		_ => None,
	}
}

/// Where a PDF's header may start: the PDF reader opens a file with other bytes before its header,
/// such as an empty line a website's download left there, up to this many.
const PDF_HEADER_WITHIN: usize = 1024;

fn has_pdf_header(bytes: &[u8]) -> bool {
	const HEADER: &[u8] = b"%PDF-";
	bytes.windows(HEADER.len()).take(PDF_HEADER_WITHIN + 1).any(|at| at == HEADER)
}

fn pdf_part(name: &str, bytes: &[u8], reader: PdfReader, save_pdf: &mut SavePdf) -> Result<Json, AttachmentError> {
	if !has_pdf_header(bytes) {
		return Err(AttachmentError::Input(ChatInputError(format!("{name} is not a PDF."))));
	}
	let path = save_pdf(&pdf_file_name(name, &sha256_hex(bytes)), bytes).map_err(AttachmentError::Save)?;
	Ok(pdf_note(name, &path, reader))
}

/// The learner's own name for a PDF they attached in a chat, from the note beside it in that
/// chat's record: the saved file's name starts with its content's hash. None for any other path.
pub(crate) fn attached_pdf_name(app: &App, path: &str) -> Option<String> {
	let at = resolve(Path::new(path));
	let chat_dir = at.parent().filter(|dir| dir.parent() == Some(resolve(&app.paths.chats).as_path()))?;
	let record = app.stores.chats.get_chat(chat_dir.file_name()?.to_str()?)?;
	let notes = record["messages"].items().iter().flat_map(|m| m["content"].items()).filter_map(|part| pdf_note_of(part["text"].as_str()?));
	notes.into_iter().find(|(_, saved)| resolve(Path::new(saved)) == at).map(|(name, _)| name)
}

fn image_part(name: &str, bytes: &[u8]) -> Result<Json, AttachmentError> {
	let image = gs_media::attach::normalize_image(name, bytes).map_err(|message| AttachmentError::Input(ChatInputError(message)))?;
	Ok(json!({ "type": "image", "data": base64::encode(&image.bytes), "mimeType": image.mime_type }))
}

#[cfg(test)]
mod tests {
	use super::*;

	fn file(name: &str, mime_type: &str, data: &str) -> ChatAttachment {
		ChatAttachment { name: name.to_owned(), mime_type: mime_type.to_owned(), data: data.to_owned() }
	}

	#[test]
	fn pdfs_are_saved_by_content_and_bad_files_refused_in_order() {
		let mut saved: Vec<String> = Vec::new();
		let mut save = |name: &str, bytes: &[u8]| {
			assert!(bytes.starts_with(b"%PDF-"));
			saved.push(name.to_owned());
			Ok(format!("/lessons/{name}"))
		};
		let pdf = base64::encode(b"%PDF-1.4 tiny");
		let parts = store_attachments(&[file("Notes.pdf", "application/pdf", &pdf)], PdfReader::PdfTool, &mut save).unwrap();
		let hash = sha256_hex(b"%PDF-1.4 tiny");
		assert_eq!(parts[0]["text"].as_str().unwrap(), format!("[Attached PDF] Notes.pdf\nPath: /lessons/{}-Notes.pdf\nRead it with the pdf tool when you need its content.", &hash[..12]));
		let panel = store_attachments(&[file("Notes.pdf", "application/pdf", &pdf)], PdfReader::OwnTools, &mut save).unwrap();
		assert_eq!(panel[0]["text"].as_str().unwrap(), format!("[Attached PDF] Notes.pdf\nPath: /lessons/{}-Notes.pdf\nRead it when you need its content.", &hash[..12]));
		let fake = base64::encode(b"not a pdf");
		let err = store_attachments(&[file("a.pdf", "application/pdf", &pdf), file("b.pdf", "application/pdf", &fake)], PdfReader::PdfTool, &mut save).unwrap_err();
		assert_eq!(err, AttachmentError::Input(ChatInputError("b.pdf is not a PDF.".to_owned())));
		let err = store_attachments(&[file("c.png", "image/png", &fake)], PdfReader::PdfTool, &mut save).unwrap_err();
		assert_eq!(err, AttachmentError::Input(ChatInputError("Can't read c.png.".to_owned())));
		assert_eq!(saved.len(), 3);
	}

	#[test]
	fn a_pdf_with_bytes_before_its_header_is_kept_as_it_came() {
		let mut saved: Vec<Vec<u8>> = Vec::new();
		let mut attach = |bytes: &[u8]| {
			let mut save = |name: &str, bytes: &[u8]| {
				saved.push(bytes.to_vec());
				Ok(name.to_owned())
			};
			store_attachments(&[file("a.pdf", "application/pdf", &base64::encode(bytes))], PdfReader::PdfTool, &mut save).is_ok()
		};
		let (after_a_line, after_a_mark) = (b"\r\n%PDF-1.4 tiny".as_slice(), b"\xef\xbb\xbf%PDF-1.4 tiny".as_slice());
		assert!(attach(after_a_line) && attach(after_a_mark));
		let too_far = [vec![b' '; PDF_HEADER_WITHIN + 1], b"%PDF-1.4".to_vec()].concat();
		assert!(!attach(&too_far) && !attach(b"%PDF") && !attach(b""));
		assert_eq!(saved, [after_a_line, after_a_mark]);
	}

	#[test]
	fn a_failed_save_is_not_a_bad_input() {
		let mut save = |_: &str, _: &[u8]| Err("EACCES".to_owned());
		let pdf = base64::encode(b"%PDF-x");
		assert_eq!(store_attachments(&[file("a.pdf", "application/pdf", &pdf)], PdfReader::PdfTool, &mut save).unwrap_err(), AttachmentError::Save("EACCES".to_owned()));
	}
}
