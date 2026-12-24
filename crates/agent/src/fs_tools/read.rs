//! The read tool: a text file by lines (2000 lines, the central character ceiling or the byte
//! ceiling at most per call, with a notice saying where to continue) or an image as an attachment
//! the model sees.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use gs_base::encoding::decode_text;
use gs_base::fsx;
use gs_engine::turn::tool::Tool;
use gs_engine::turn::tool_execute::{Image, ImageFileResult, TextSize};
use gs_json::Json;
use gs_media::attach::normalize_image;

use super::fs_shared::{
	FS_BODY, SpaceFileLookup, format_size, is_binary_file, limit_passed, lines_with_ends, off_thread, output_limit, read_error, resolve_source_path, space_pdf_redirect, text_byte_limit, without_end,
};
use super::protected::Protected;
use crate::tools::fn_tool::FnTool;
use gs_core::session::schema::{self, integer, string_min};

const MAX_LINES: usize = 2000;

/// Pictures the model can look at, by extension. Learner files are study material, so the
/// extension is enough.
fn is_image(ext: &str) -> bool {
	matches!(ext, ".jpg" | ".jpeg" | ".png" | ".gif" | ".webp" | ".bmp")
}

pub fn read_tool(lookup: Option<SpaceFileLookup>, protected: Arc<Protected>) -> Arc<dyn Tool> {
	let parameters = schema::object(
		&["path"],
		vec![
			("path", string_min(1, "Path to the file to read (relative or absolute)")),
			("offset", integer(1, "Line number to start reading from (1-indexed)")),
			("limit", integer(1, "Maximum number of lines to read")),
		],
	);
	FnTool::server(
		"read",
		format!("Read the contents of a file. Supports text files and images (jpg, png, gif, webp, bmp). Images are sent as attachments. For text files, output is truncated to {MAX_LINES} lines or {} (whichever is hit first). Use offset/limit for large files. When you need the full file, continue with offset until complete.", output_limit()),
		parameters,
		move |args, _ctx| {
			let (lookup, protected) = (lookup.clone(), protected.clone());
			async move {
				let given = args["path"].str_or_empty().to_owned();
				let file = resolve_source_path(protected.home(), args["path"].as_str());
				let (offset, limit) = (args["offset"].as_i64(), args["limit"].as_i64());
				off_thread(move || {
					protected.refuse(&given, &file)?;
					read(&file, offset, limit, lookup.as_ref())
				}).await
			}
		},
	).into_arc()
}

fn read(file: &Path, offset: Option<i64>, limit: Option<i64>, lookup: Option<&SpaceFileLookup>) -> Result<Json, String> {
	let name = file.file_name().unwrap_or_default().to_string_lossy();
	let ext = file.extension().map_or_else(String::new, |ext| format!(".{}", ext.to_string_lossy().to_ascii_lowercase()));
	if ext == ".pdf" {
		let size = std::fs::metadata(file).map_err(|e| fsx::node_error_message(&e, "stat", file))?.len();
		// Redirect already-indexed space PDFs before the dataless check so cloud-evicted space
		// PDFs still route cleanly to `read_passage` instead of asking the learner to re-download.
		if let Some(found) = lookup.and_then(|find| find(file)) {
			return Ok(Json::Str(space_pdf_redirect(&found, false)));
		}
		if fsx::is_dataless_file(file) {
			return Err(fsx::DATALESS_FILE_ERROR.to_owned());
		}
		return Ok(Json::Str(format!("{name} is a binary file ({}), not readable as text. For a PDF, dispatch a pdf job if you have that tool.", format_size(size))));
	}
	if fsx::is_dataless_file(file) {
		return Err(fsx::DATALESS_FILE_ERROR.to_owned());
	}
	let image = is_image(&ext);
	// The 8 KB sniff keeps a video from ever being loaded.
	if !image && is_binary_file(file)? {
		let size = std::fs::metadata(file).map_err(|e| fsx::node_error_message(&e, "stat", file))?.len();
		return Ok(Json::Str(format!("{name} is a binary file ({}), not readable as text.", format_size(size))));
	}
	let bytes = read_all(file)?;
	if image {
		// The same shrinking and re-encoding a learner's attached picture gets.
		let picture = normalize_image(&name, &bytes)?;
		let text = format!("Read image file [{}] \u{2014} {name} ({}), attached as an image.", picture.mime_type, format_size(picture.bytes.len() as u64));
		return Ok(ImageFileResult { text, images: vec![Image { data: gs_base::base64::encode(&picture.bytes), mime_type: picture.mime_type.to_owned() }], details: None }.into());
	}
	read_text_slice(&decode_text(&bytes), offset, limit).map(Json::Str)
}

/// `fs.readFile`: Err is Node's message (a read of a folder has no path in it).
fn read_all(file: &Path) -> Result<Vec<u8>, String> {
	let mut open = std::fs::File::open(file).map_err(|e| fsx::node_error_message(&e, "open", file))?;
	let mut bytes = Vec::new();
	open.read_to_end(&mut bytes).map_err(|e| read_error(&e, file))?;
	Ok(bytes)
}

/// The lines asked for, cut at the 2000-line, central character and byte ceilings with a notice
/// that says where to continue.
fn read_text_slice(content: &str, offset: Option<i64>, limit: Option<i64>) -> Result<String, String> {
	let all = lines_with_ends(content);
	let total = all.len();
	let start = offset.map_or(0, |o| (o - 1).max(0) as usize);
	if start >= total {
		return Err(format!("Offset {} is beyond end of file ({total} lines total)", offset.unwrap_or(0)));
	}
	// An explicit limit first (never beyond the end), then the line ceiling.
	let end = limit.map_or(total, |l| total.min(start.saturating_add(l.max(0) as usize)));
	let mut selected = &all[start..end];
	let mut truncated_by = None;
	if selected.len() > MAX_LINES {
		selected = &selected[..MAX_LINES];
		truncated_by = Some(format!("{MAX_LINES} line"));
	}
	// Single forward pass for both size ceilings so huge files stay O(the ceilings) instead of O(N^2).
	let (mut keep, mut size) = (0, TextSize::default());
	for line in selected {
		// The last line shown loses its line end.
		let with_it = size + TextSize::of(without_end(line));
		if !with_it.fits(FS_BODY) {
			truncated_by = Some(limit_passed(with_it));
			break;
		}
		size = size + TextSize::of(line);
		keep += 1;
	}
	selected = &selected[..keep];
	let Some((last, before)) = selected.split_last() else {
		// One line is over a cap by itself: show its head on a UTF-8 char boundary and point
		// past it, so the next read never repeats.
		let line = without_end(all[start]);
		let char_cut = line.char_indices().nth(FS_BODY.chars).map_or(line.len(), |(i, _)| i);
		let cut = char_cut.min(line.floor_char_boundary(FS_BODY.bytes));
		let limit_text = if cut < char_cut { text_byte_limit() } else { output_limit() };
		let next = if start + 1 < total { format!(" Use offset={} to continue.]", start + 2) } else { "]".to_owned() };
		return Ok(format!(
			"{}\n\n[Line {} is {}, over the {limit_text} limit; showing its first {limit_text}.{next}",
			&line[..cut],
			start + 1,
			format_size(line.len() as u64)
		));
	};
	let body = before.concat() + without_end(last);
	let shown_to = start + selected.len();
	Ok(match truncated_by {
		None if total > shown_to => format!("{body}\n\n[{} more lines in file. Use offset={} to continue.]", total - shown_to, shown_to + 1),
		None => body,
		Some(limit) => format!("{body}\n\n[Showing lines {}-{shown_to} of {total} ({limit} limit). Use offset={} to continue.]", start + 1, shown_to + 1),
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_short_file_comes_back_whole() {
		assert_eq!(read_text_slice("a\nb\nc", None, None).unwrap(), "a\nb\nc");
	}

	#[test]
	fn offset_and_limit_say_where_to_continue() {
		assert_eq!(read_text_slice("a\nb\nc\nd", Some(2), Some(2)).unwrap(), "b\nc\n\n[1 more lines in file. Use offset=4 to continue.]");
		assert_eq!(read_text_slice("a\nb", Some(3), None).unwrap_err(), "Offset 3 is beyond end of file (2 lines total)");
	}

	#[test]
	fn a_trailing_newline_counts_an_empty_last_line() {
		assert_eq!(read_text_slice("a\n", None, None).unwrap(), "a\n");
		assert_eq!(read_text_slice("a\n", Some(2), None).unwrap(), "");
	}

	#[test]
	fn an_old_mac_file_is_read_by_the_lines_a_search_counts() {
		let content = (1..=2000).map(|n| format!("{n} {}", "x".repeat(40))).collect::<Vec<_>>().join("\r");
		assert!(read_text_slice(&content, Some(900), Some(1)).unwrap().starts_with("900 xxx"));
		assert!(read_text_slice(&content, None, None).unwrap().ends_with("Use offset=664 to continue.]"));
		assert_eq!(read_text_slice("a\r\nb\rc\nd", None, Some(3)).unwrap(), "a\r\nb\rc\n\n[1 more lines in file. Use offset=4 to continue.]", "each line keeps its own end");
	}

	#[test]
	fn two_thousand_lines_is_the_ceiling() {
		let content = (1..=2500).map(|n| n.to_string()).collect::<Vec<_>>().join("\n");
		let out = read_text_slice(&content, None, None).unwrap();
		assert!(out.ends_with("2000\n\n[Showing lines 1-2000 of 2500 (2000 line limit). Use offset=2001 to continue.]"));
	}

	#[test]
	fn central_character_limit_is_the_other_ceiling() {
		let content = vec!["x".repeat(999); 100].join("\n");
		let out = read_text_slice(&content, None, None).unwrap();
		assert!(out.ends_with("\n\n[Showing lines 1-29 of 100 (30,000 characters limit). Use offset=30 to continue.]"), "{out}");
		assert!(out.chars().count() <= gs_engine::turn::tool_execute::TOOL_RESULT_MAX_CHARS);

		// 2,000 wide lines must complete linearly without stalling.
		let huge = vec!["é".repeat(5_000); 2_000].join("\n");
		let capped = read_text_slice(&huge, None, None).unwrap();
		assert!(capped.ends_with("\n\n[Showing lines 1-3 of 2000 (38,000 bytes limit). Use offset=4 to continue.]"), "{capped}");
	}

	#[test]
	fn a_file_in_japanese_is_read_in_pages_codex_keeps_whole() {
		let lines: Vec<String> = (1..=400).map(|n| format!("{n} {}", "\u{5B66}".repeat(100))).collect();
		let content = lines.join("\n");
		let (mut seen, mut offset) = (Vec::new(), 1);
		for _ in 0..8 {
			let page = read_text_slice(&content, Some(offset), None).unwrap();
			assert!(page.len() < 40_000, "{} bytes", page.len());
			let (body, notice) = page.split_once("\n\n[").unwrap_or((page.as_str(), ""));
			seen.extend(body.split('\n').map(str::to_owned));
			let Some((_, next)) = notice.split_once("(38,000 bytes limit). Use offset=") else { break };
			offset = next.trim_end_matches(" to continue.]").parse().unwrap();
		}
		assert_eq!(seen, lines, "every line comes once, and none is skipped");
	}

	#[test]
	fn a_long_japanese_line_is_cut_between_two_characters() {
		let content = format!("a{}\nnext", "\u{5B66}".repeat(20_000));
		let out = read_text_slice(&content, None, None).unwrap();
		let (head, notice) = out.split_once("\n\n[").unwrap();
		assert_eq!(head, format!("a{}", "\u{5B66}".repeat(12_666)));
		assert_eq!(notice, "Line 1 is 58.6KB, over the 38,000 bytes limit; showing its first 38,000 bytes. Use offset=2 to continue.]");
	}

	#[test]
	fn one_huge_line_shows_its_head_and_points_past_it() {
		let content = format!("{}\nnext", "x".repeat(80_000));
		let out = read_text_slice(&content, None, None).unwrap();
		let (head, notice) = out.split_once("\n\n[").unwrap();
		assert_eq!(head.chars().count(), FS_BODY.chars);
		assert_eq!(notice, "Line 1 is 78.1KB, over the 30,000 characters limit; showing its first 30,000 characters. Use offset=2 to continue.]");
		let last = read_text_slice(&"y".repeat(60_000), None, None).unwrap();
		assert!(last.ends_with("showing its first 30,000 characters.]"));
	}
}
