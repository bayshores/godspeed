//! Shared plumbing for the learner-filesystem tools (ls, find, grep, read). Read-only by
//! construction: relative paths and default roots resolve against the learner's home, and
//! walks never enter the noise folders.

use std::fs::FileType;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::config::{is_absolute, resolve};
use gs_base::encoding::looks_binary;
use gs_base::{fsx, num, posix, text};
use gs_engine::turn::tool_execute::{TOOL_RESULT_MAX_BYTES, TOOL_RESULT_MAX_CHARS, TextSize};
use gs_json::Json;

/// Initial reserve inside `TOOL_RESULT_MAX_CHARS` for short file-tool pagination notices; tools
/// with variable-length notices (`find` and `grep`) also call `join_with_notices` to fit the
/// exact formatted notice inside the answer.
const FS_NOTICE_RESERVE: usize = 250;
/// The most UTF-8 bytes of a document's text in one answer. The rest is room for the notice.
pub(crate) const TEXT_MAX_BYTES: usize = TOOL_RESULT_MAX_BYTES - 1_500;
pub(crate) const GREP_MAX_LINE_LENGTH: usize = 500;
/// Wall-clock budget for tree walks (find and grep over a whole home folder).
pub(crate) const WALK_TIMEOUT_MS: i64 = 10_000;

/// A space file that a path on disk resolves to, used to steer space PDFs to `read_passage`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceFileMatch {
	pub id: String,
	pub name: String,
}

/// Looks up whether a path on disk belongs to a file in the current lesson's space.
pub type SpaceFileLookup = Arc<dyn Fn(&Path) -> Option<SpaceFileMatch> + Send + Sync>;

/// The answer `read` and `grep` give when asked to open a PDF that belongs to the lesson's space.
pub(crate) fn space_pdf_redirect(file: &SpaceFileMatch, for_grep: bool) -> String {
	if for_grep {
		format!(
			"This is space file {} (file_id \"{}\"). Use search_space_files to search its text, or read_passage(file_id: \"{}\", range: \"p. 1\") to read pages directly instead of starting a pdf job.",
			file.name, file.id, file.id
		)
	} else {
		format!(
			"This is space file {} (file_id \"{}\"). Read its pages directly with read_passage(file_id: \"{}\", range: \"p. 1\") instead of starting a pdf job.",
			file.name, file.id, file.id
		)
	}
}

/// The room for file-tool body lines so the body plus its notice stays inside one answer.
pub(crate) const FS_BODY: TextSize = TextSize { chars: TOOL_RESULT_MAX_CHARS - FS_NOTICE_RESERVE, bytes: TEXT_MAX_BYTES };

/// The ceiling that a body of `size`, which does not fit in `FS_BODY`, is over, as the tools print it.
pub(crate) fn limit_passed(size: TextSize) -> String {
	if size.chars > FS_BODY.chars { output_limit() } else { text_byte_limit() }
}

/// What `line` adds to a list of lines, its line break included for all but the `first`.
pub(crate) fn line_size(line: &str, first: bool) -> TextSize {
	TextSize::of(line) + if first { TextSize::default() } else { TextSize::of("\n") }
}

/// A path argument: absolute stays, a leading `~` means `home`, relative or absent means `home`.
pub fn resolve_source_path(home: &Path, p: Option<&str>) -> PathBuf {
	let Some(p) = p.filter(|p| !p.is_empty()) else { return home.to_path_buf() };
	if p == "~" || p.starts_with("~/") || p.starts_with("~\\") {
		return home_join(home, &p[1..]);
	}
	if is_absolute(p) { PathBuf::from(p) } else { home_join(home, p) }
}

/// `path.join(home, rest)`: `..` and `.` settled, with this OS's separators.
fn home_join(home: &Path, rest: &str) -> PathBuf {
	if cfg!(windows) {
		resolve(&home.join(rest.trim_start_matches(['/', '\\'])))
	} else {
		PathBuf::from(posix::join(&[&home.to_string_lossy(), rest]))
	}
}

/// Runs blocking file work on its own thread, so a long walk never holds the server's workers.
pub(crate) async fn off_thread(work: impl FnOnce() -> Result<Json, String> + Send + 'static) -> Result<Json, String> {
	gs_base::tasks::spawn_blocking("fs", work).await.map_err(|e| e.to_string())?
}

/// 50 KB prints as "50.0KB".
pub(crate) fn format_size(bytes: u64) -> String {
	if bytes >= 1024 { format!("{}KB", num::to_fixed(bytes as f64 / 1024.0, 1)) } else { format!("{bytes}B") }
}

/// The character ceiling as the tools print it.
pub(crate) fn output_limit() -> String {
	format!("{} characters", format_count(TOOL_RESULT_MAX_CHARS))
}

/// The byte ceiling as the tools print it.
pub(crate) fn text_byte_limit() -> String {
	format!("{} bytes", format_count(TEXT_MAX_BYTES))
}

/// Formats a positive integer with thousands separators, such as `30,000`.
fn format_count(n: usize) -> String {
	let digits = n.to_string();
	let mut out = String::with_capacity(digits.len() + digits.len() / 3);
	for (i, ch) in digits.chars().rev().enumerate() {
		if i > 0 && i % 3 == 0 {
			out.push(',');
		}
		out.push(ch);
	}
	out.chars().rev().collect()
}

/// Refuses a path that is not a directory, in the words ls and find share.
pub(crate) fn existing_dir(dir: &Path) -> Result<(), String> {
	let shown = dir.display();
	let meta = std::fs::metadata(dir).map_err(|_| format!("Path not found: {shown}"))?;
	if meta.is_dir() { Ok(()) } else { Err(format!("Not a directory: {shown}")) }
}

/// Keeps the leading whole lines that fit inside `FS_BODY`, and names the ceiling that cut the rest.
pub(crate) fn cap_lines(lines: &[String]) -> (&[String], Option<String>) {
	let mut size = TextSize::default();
	for (at, line) in lines.iter().enumerate() {
		size = size + line_size(line, at == 0);
		if !size.fits(FS_BODY) {
			return (&lines[..at], Some(limit_passed(size)));
		}
	}
	(lines, None)
}

/// Joins `lines` with any `[...]` notices so the combined answer always stays within the two
/// ceilings and long notices (such as unreached folders on timeout) are never clipped off by the
/// central cap.
pub(crate) fn join_with_notices(mut lines: Vec<String>, mut notices: Vec<String>, limit_notice: &str) -> String {
	if notices.is_empty() {
		return lines.join("\n");
	}
	let format_suffix = |notes: &[String]| format!("\n\n[{}]", notes.join(". "));
	let mut suffix = format_suffix(&notices);
	let mut body = lines.iter().enumerate().fold(TextSize::default(), |sum, (at, line)| sum + line_size(line, at == 0));
	if !(body + TextSize::of(&suffix)).fits(TextSize::ANSWER) {
		if !notices.iter().any(|n| n == limit_notice) {
			notices.insert(0, limit_notice.to_owned());
			suffix = format_suffix(&notices);
		}
		let room = TextSize::ANSWER.less(TextSize::of(&suffix));
		while let Some(last) = lines.pop() {
			body = body.less(line_size(&last, lines.is_empty()));
			if body.fits(room) {
				break;
			}
		}
	}
	if lines.is_empty() { suffix.trim_start().to_owned() } else { format!("{}{suffix}", lines.join("\n")) }
}

/// Whether the first 8 KB look like a binary file. Err is Node's message.
pub(crate) fn is_binary_file(file: &Path) -> Result<bool, String> {
	let open = std::fs::File::open(file).map_err(|e| fsx::node_error_message(&e, "open", file))?;
	let mut head = Vec::new();
	open.take(8192).read_to_end(&mut head).map_err(|e| read_error(&e, file))?;
	Ok(looks_binary(&head))
}

/// A failed read of an open file: Node words it without the path.
pub(crate) fn read_error(err: &io::Error, file: &Path) -> String {
	let full = fsx::node_error_message(err, "read", file);
	match full.strip_suffix(&format!(" '{}'", file.display())) {
		Some(without_path) => without_path.to_owned(),
		None => full,
	}
}

/// A text's lines, each with its own line end: `\r\n`, `\n`, or the lone `\r` of an old Mac file. A
/// text that ends in a line end has an empty last line.
pub(crate) fn lines_with_ends(text: &str) -> Vec<&str> {
	let mut lines = Vec::new();
	let mut rest = text;
	while let Some(at) = rest.find(['\n', '\r']) {
		let end = at + if rest[at..].starts_with("\r\n") { 2 } else { 1 };
		let (line, after) = rest.split_at(end);
		lines.push(line);
		rest = after;
	}
	lines.push(rest);
	lines
}

/// A line of `lines_with_ends` without its line end.
pub(crate) fn without_end(line: &str) -> &str {
	line.trim_end_matches(['\r', '\n'])
}

/// A line cut to `GREP_MAX_LINE_LENGTH` UTF-16 units.
pub(crate) fn truncate_grep_line(line: &str) -> (String, bool) {
	if line.len() <= GREP_MAX_LINE_LENGTH || text::len16(line) <= GREP_MAX_LINE_LENGTH {
		return (line.to_owned(), false);
	}
	(format!("{}\u{2026} [truncated]", text::slice16(line, 0, Some(GREP_MAX_LINE_LENGTH as i64))), true)
}

/// One entry of a folder.
pub(super) struct DirItem {
	pub name: String,
	pub file_type: Option<FileType>,
}

/// A folder's entries in byte order of their names, the order libuv's scandir gives. Err is the
/// message ls, find and grep give for a folder that cannot be read.
pub(super) fn read_dir_items(dir: &Path) -> Result<Vec<DirItem>, String> {
	let failed = |e: io::Error| format!("Cannot read directory: {}", fsx::node_error_message(&e, "scandir", dir));
	let mut items = Vec::new();
	for entry in std::fs::read_dir(dir).map_err(failed)? {
		let entry = entry.map_err(failed)?;
		items.push(DirItem { name: entry.file_name().to_string_lossy().into_owned(), file_type: entry.file_type().ok() });
	}
	items.sort_by(|a, b| a.name.cmp(&b.name));
	Ok(items)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn sizes_print_like_the_tools() {
		assert_eq!(format_size(0), "0B");
		assert_eq!(format_size(1023), "1023B");
		assert_eq!(format_size(1024), "1.0KB");
		assert_eq!(format_size(2_160_000), "2109.4KB");
		assert_eq!(output_limit(), "30,000 characters");
	}

	#[test]
	#[cfg(unix)]
	fn paths_resolve_against_home() {
		let home = Path::new("/custom/learner");
		assert_eq!(resolve_source_path(home, None), PathBuf::from("/custom/learner"));
		assert_eq!(resolve_source_path(home, Some("")), PathBuf::from("/custom/learner"));
		assert_eq!(resolve_source_path(home, Some("/a/../b/")), PathBuf::from("/a/../b/"));
		assert_eq!(resolve_source_path(home, Some("x/./y")), PathBuf::from("/custom/learner/x/y"));
		assert_eq!(resolve_source_path(home, Some("~")), PathBuf::from("/custom/learner"));
		assert_eq!(resolve_source_path(home, Some("~/x/../y")), PathBuf::from("/custom/learner/y"));
		assert_eq!(resolve_source_path(home, Some("~x")), PathBuf::from("/custom/learner/~x"));
	}

	#[test]
	#[cfg(windows)]
	fn windows_paths_use_their_own_separators() {
		let home = Path::new(r"C:\Users\learner");
		assert_eq!(resolve_source_path(home, None), home);
		assert_eq!(resolve_source_path(home, Some(r"~\x\..\y")), home.join("y"));
		assert_eq!(resolve_source_path(home, Some("~/x/y")), home.join("x").join("y"));
		assert_eq!(resolve_source_path(home, Some("x/./y")), home.join("x").join("y"));
		assert_eq!(resolve_source_path(home, Some(r"C:\a\..\b")), PathBuf::from(r"C:\a\..\b"));
	}

	#[test]
	fn output_is_cut_on_whole_lines() {
		let lines: Vec<String> = (0..3).map(|_| "x".repeat(FS_BODY.chars / 2 - 1)).collect();
		assert_eq!(cap_lines(&lines), (&lines[..2], Some("30,000 characters".to_owned())));
		assert_eq!(cap_lines(&lines[..1]), (&lines[..1], None));
		let japanese: Vec<String> = (0..3).map(|_| "\u{5B66}".repeat(FS_BODY.bytes / 6 - 1)).collect();
		assert_eq!(cap_lines(&japanese), (&japanese[..2], Some("38,000 bytes".to_owned())));

		// A long timeout notice (>250 chars) trims trailing body lines so the notice stays intact
		// inside the answer without double truncation.
		let long_notice = format!(
			"search timed out after 10s in /Users/learner. Top folders not reached: {}. The home folder's Library (Google Drive, iCloud) is skipped unless named explicitly; narrow the directory",
			(0..20).map(|i| format!("LongFolderNameNumber{i:02}")).collect::<Vec<_>>().join(", ")
		);
		assert!(long_notice.chars().count() > FS_NOTICE_RESERVE);
		for name in ["a".repeat(80), "\u{5B66}".repeat(80)] {
			let many: Vec<String> = (0..400).map(|i| format!("folder_{i:03}/{name}")).collect();
			let (kept, cut_by) = cap_lines(&many);
			let limit_notice = format!("{} limit reached", cut_by.expect("400 lines pass a ceiling"));
			// Lines as long as the answer's reserve for notices leaves nothing for a long notice.
			let joined = join_with_notices(kept.to_vec(), vec![limit_notice.clone(), format!("{long_notice}{}", " folder".repeat(200))], &limit_notice);
			assert!(TextSize::of(&joined).fits(TextSize::ANSWER), "{:?}", TextSize::of(&joined));
			assert!(joined.ends_with(" folder folder]"), "the notice was clipped");
		}
	}

	#[test]
	fn long_lines_are_cut_in_utf16_units() {
		assert_eq!(truncate_grep_line("short"), ("short".to_owned(), false));
		let (cut, was) = truncate_grep_line(&"y".repeat(501));
		assert!(was);
		assert_eq!(cut, format!("{}\u{2026} [truncated]", "y".repeat(500)));
		// 250 emoji are 500 units: whole. One more is cut inside a pair.
		assert!(!truncate_grep_line(&"\u{1f600}".repeat(250)).1);
		assert!(truncate_grep_line(&"\u{1f600}".repeat(251)).1);
	}
}
