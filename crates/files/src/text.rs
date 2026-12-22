//! A space file as text for the notes pipeline: plain reads, PDF text, Word, PowerPoint and EPUB text,
//! caption cleanup. No model here. Also which files count as readable at all.

use std::collections::HashMap;
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gs_base::encoding::decode_text;
use gs_base::re::strip_tags;
use gs_base::text::trim;
use gs_core::contracts::space::{extension_of, is_office_file, is_recording_file, is_supported_space_file, is_transcript_file, plain_text_extensions};
use gs_pdf::worker::Pdf;
use parking_lot::Mutex;

use crate::epub::epub_text;
use crate::ioerr::read_file;
use crate::office::office_text;

/// How much of a file with no extension is checked for being text.
const TEXT_SNIFF_BYTES: usize = 8192;

/// Why a file has no text. A recording is not a failure: the caller sends it to the transcriber.
#[derive(Debug, PartialEq)]
pub enum FileTextError {
	NeedsTranscript,
	Failed(String),
}

impl fmt::Display for FileTextError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			FileTextError::NeedsTranscript => f.write_str("Recordings are transcribed by the transcriber"),
			FileTextError::Failed(message) => f.write_str(message),
		}
	}
}

/// Strips a WebVTT / SRT transcript down to its spoken text: no header, no cue numbers, no
/// timestamps, no styling tags; consecutive duplicate lines (rolling captions) collapse.
pub fn transcript_to_text(raw: &str) -> String {
	let mut out: Vec<String> = Vec::new();
	// A cue runs from its timing line to the next empty line. Its lines are spoken, so there a
	// number or a line that starts with NOTE or STYLE stays. A line of only spaces does not end
	// it: YouTube's captions start a cue with one.
	let mut in_cue = false;
	let raw = raw.replace("\r\n", "\n").replace('\r', "\n");
	let mut lines = raw.split('\n').peekable();
	let is_header = |t: &str| t == "WEBVTT" || t.starts_with("WEBVTT ") || t.starts_with("WEBVTT\t");
	// WebVTT puts every spoken line in a cue. What stands outside is a cue's name or part of a
	// comment or style block.
	let is_webvtt = lines.peek().is_some_and(|first| is_header(trim(first)));
	while let Some(line) = lines.next() {
		let t = trim(line);
		if line.is_empty() {
			in_cue = false;
		} else if t.contains("-->") {
			in_cue = true;
		}
		if t.is_empty() || t.contains("-->") {
			continue;
		}
		if is_header(t) || (!in_cue && (is_webvtt || t.starts_with("NOTE") || t.starts_with("STYLE"))) {
			continue;
		}
		// Some files have no blank line between cues, so a number right before a timing line is
		// the next cue's number.
		if t.bytes().all(|b| b.is_ascii_digit()) && (!in_cue || lines.peek().is_some_and(|next| next.contains("-->"))) {
			continue;
		}
		let text = strip_tags(t);
		let text = trim(&text);
		if text.is_empty() || out.last().is_some_and(|last| last == text) {
			continue;
		}
		out.push(text.to_owned());
	}
	out.join("\n")
}

/// The file's text for the notes pipeline. Unreadable files fail with a message; recordings with
/// `NeedsTranscript`, for the caller to route through the transcriber first.
pub async fn file_to_text(pdf: &Pdf, file: &Path) -> Result<String, FileTextError> {
	let name = file.to_string_lossy().into_owned();
	let ext = extension_of(&name);
	// Page-headed ("--- Page N ---"): the headings keep the extractor oriented in long readings.
	if ext == ".pdf" {
		return pdf.text(file).await.map_err(FileTextError::Failed);
	}
	if is_recording_file(&name) {
		return Err(FileTextError::NeedsTranscript);
	}
	let path = file.to_owned();
	gs_base::tasks::spawn_blocking("files", move || non_pdf_text(&path, &name, &ext))
		.await
		.map_err(|err| FileTextError::Failed(err.to_string()))?
}

fn non_pdf_text(file: &Path, name: &str, ext: &str) -> Result<String, FileTextError> {
	let failed = FileTextError::Failed;
	// No extension: only ever added after looks_like_text said it is text.
	if ext.is_empty() || plain_text_extensions().any(|e| e == ext) {
		return read_file(file).map(|bytes| decode_text(&bytes)).map_err(failed);
	}
	if is_transcript_file(name) {
		return read_file(file).map(|bytes| transcript_to_text(&decode_text(&bytes))).map_err(failed);
	}
	if is_office_file(name) {
		return office_text(file).map_err(failed);
	}
	if ext == ".epub" {
		return epub_text(file).map_err(failed);
	}
	Err(failed(format!("Unsupported file type: {ext}")))
}

/// True when these bytes (a file's start) read as UTF-8 text: no NUL byte and nothing that isn't
/// UTF-8 (a character cut off at the end is fine). Empty is not text: an empty file has nothing
/// to learn from.
pub fn looks_like_text(bytes: &[u8]) -> bool {
	let head = &bytes[..bytes.len().min(TEXT_SNIFF_BYTES)];
	if head.is_empty() || head.contains(&0) {
		return false;
	}
	match std::str::from_utf8(head) {
		Ok(_) => true,
		// A character cut off at the end is fine; anything else that isn't UTF-8 is not.
		Err(e) => e.error_len().is_none(),
	}
}

/// `looks_like_text` per file on disk, kept while its size and time stay the same: the folder
/// scan runs every minute, and opening a synced Drive file can download it.
#[derive(Default)]
pub struct TextChecks {
	known: Mutex<HashMap<PathBuf, (SystemTime, u64, bool)>>,
}

impl TextChecks {
	/// None when the file couldn't be checked (a read error, Drive offline): that says nothing
	/// about it being text.
	pub fn file_looks_like_text(&self, file: &Path) -> Option<bool> {
		let meta = std::fs::metadata(file).ok()?;
		let stamp = (meta.modified().ok()?, meta.len());
		if let Some(&(time, size, text)) = self.known.lock().get(file)
			&& (time, size) == stamp
		{
			return Some(text);
		}
		let mut head = Vec::new();
		std::fs::File::open(file).ok()?.take(TEXT_SNIFF_BYTES as u64).read_to_end(&mut head).ok()?;
		let text = looks_like_text(&head);
		self.known.lock().insert(file.to_owned(), (stamp.0, stamp.1, text));
		Some(text)
	}
}

/// Can this file become space material? By its extension, or, with none, by its bytes being
/// text (`is_text`; None when they couldn't be read).
pub fn is_readable_space_file(name: &str, is_text: impl FnOnce() -> Option<bool>) -> Option<bool> {
	if is_supported_space_file(name) {
		return Some(true);
	}
	if extension_of(name).is_empty() { is_text() } else { Some(false) }
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn spoken_lines_that_look_like_caption_marks_stay() {
		let srt = "1\n00:00:01,000 --> 00:00:02,000\nNOTES ARE DUE FRIDAY\n\n2\n00:00:02,000 --> 00:00:03,000\n42\n\n3\n00:00:03,000 --> 00:00:04,000\nSTYLE MATTERS\n";
		assert_eq!(transcript_to_text(srt), "NOTES ARE DUE FRIDAY\n42\nSTYLE MATTERS");
	}

	#[test]
	fn comments_and_cue_numbers_are_left_out() {
		let vtt = "WEBVTT\n\nNOTE a comment\n\nSTYLE\n\n1\n00:01.000 --> 00:02.000\nOne\n2\n00:02.000 --> 00:03.000\nTwo\n";
		assert_eq!(transcript_to_text(vtt), "One\nTwo");
	}

	#[test]
	fn webvtt_lines_outside_cues_are_left_out() {
		let cues = "3f2a-0b1c/9-0\n00:01.000 --> 00:02.000\nCells divide.\n\n3f2a-0b1c/10-0\n00:02.000 --> 00:03.000\n42\n";
		for header in ["WEBVTT", "\u{feff}WEBVTT\tLecture 1"] {
			let vtt = format!("{header}\nKind: captions\n\nSTYLE\n::cue {{\n  color: red;\n}}\n\nNOTE\nmade by hand\n\n{cues}");
			assert_eq!(transcript_to_text(&vtt), "Cells divide.\n42", "{header:?}");
		}
	}

	#[test]
	fn a_line_of_spaces_does_not_end_a_cue() {
		assert_eq!(transcript_to_text("WEBVTT\n\n00:01.000 --> 00:02.000\n \nCells<00:01.500><c> divide</c>\n"), "Cells divide");
	}

	#[test]
	fn text_and_captions_saved_as_utf16_are_read() {
		let dir = std::env::temp_dir().join(format!("gs-files-utf16-{}", gs_base::ids::uuid()));
		std::fs::create_dir_all(&dir).unwrap();
		let read = |name: &str, ext: &str, words: &str| {
			let file = dir.join(name);
			let bytes: Vec<u8> = [0xff, 0xfe].into_iter().chain(words.encode_utf16().flat_map(u16::to_le_bytes)).collect();
			std::fs::write(&file, bytes).unwrap();
			non_pdf_text(&file, name, ext)
		};
		let notes = read("notes.txt", ".txt", "Caf\u{e9} notes");
		let captions = read("talk.srt", ".srt", "1\r\n00:00:01,000 --> 00:00:02,000\r\nCells divide.\r\n");
		std::fs::remove_dir_all(&dir).unwrap();
		assert_eq!((notes, captions), (Ok("Caf\u{e9} notes".to_owned()), Ok("Cells divide.".to_owned())));
	}
}
