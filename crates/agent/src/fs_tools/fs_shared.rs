//! Shared plumbing for the learner-filesystem tools (ls, find, grep, read). Read-only by
//! construction: relative paths and default roots resolve against the learner's home, and
//! walks never enter the noise folders.

use std::fs::FileType;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::config::{home_dir, is_absolute, resolve};
use gs_base::{fsx, num, posix, text};
use gs_engine::turn::tool_execute::TOOL_RESULT_MAX_CHARS;
use gs_json::Json;

/// Space kept inside `TOOL_RESULT_MAX_CHARS` for a file tool's own pagination notice so its whole
/// answer fits within the single central limit without being truncated a second time.
const FS_NOTICE_RESERVE: usize = 250;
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
pub(crate) fn space_pdf_redirect(file: &SpaceFileMatch) -> String {
	format!(
		"This is space file {} (file_id \"{}\"). Read its pages directly with read_passage(file_id: \"{}\", range: \"p. 1\") instead of starting a pdf job.",
		file.name, file.id, file.id
	)
}

/// The character budget for file-tool body lines so the body plus its notice stays inside
/// `TOOL_RESULT_MAX_CHARS`.
pub(crate) fn fs_body_limit() -> usize {
	TOOL_RESULT_MAX_CHARS - FS_NOTICE_RESERVE
}

/// A path argument: absolute stays, a leading `~` means home, relative or absent means home.
pub fn resolve_source_path(p: Option<&str>) -> PathBuf {
	let home = home_dir();
	let Some(p) = p.filter(|p| !p.is_empty()) else { return home };
	if p == "~" || p.starts_with("~/") || p.starts_with("~\\") {
		return home_join(&home, &p[1..]);
	}
	if is_absolute(p) { PathBuf::from(p) } else { home_join(&home, p) }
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

/// The output ceiling as the tools print it, matching the single central limit.
pub(crate) fn output_limit() -> String {
	format!("{} characters", format_count(TOOL_RESULT_MAX_CHARS))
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

/// Caps output to the single central limit on whole lines.
pub(crate) fn cap_output(lines: &[String]) -> (String, bool) {
	let limit = fs_body_limit();
	let mut out: Vec<&str> = Vec::new();
	let mut chars = 0;
	for line in lines {
		let add = line.chars().count() + usize::from(!out.is_empty());
		if chars + add > limit {
			return (out.join("\n"), true);
		}
		chars += add;
		out.push(line);
	}
	(out.join("\n"), false)
}

/// True if the first 8 KB hold a NUL byte (a binary file). Err is Node's message.
pub(crate) fn is_binary_file(file: &Path) -> Result<bool, String> {
	let open = std::fs::File::open(file).map_err(|e| fsx::node_error_message(&e, "open", file))?;
	let mut head = Vec::new();
	open.take(8192).read_to_end(&mut head).map_err(|e| read_error(&e, file))?;
	Ok(head.contains(&0))
}

/// A failed read of an open file: Node words it without the path.
pub(crate) fn read_error(err: &io::Error, file: &Path) -> String {
	let full = fsx::node_error_message(err, "read", file);
	match full.strip_suffix(&format!(" '{}'", file.display())) {
		Some(without_path) => without_path.to_owned(),
		None => full,
	}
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

/// A folder's entries in byte order of their names, the order libuv's scandir gives.
pub(super) fn read_dir_items(dir: &Path) -> io::Result<Vec<DirItem>> {
	let mut items = Vec::new();
	for entry in std::fs::read_dir(dir)? {
		let entry = entry?;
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
		let home = std::env::var("HOME").unwrap();
		assert_eq!(resolve_source_path(None), PathBuf::from(&home));
		assert_eq!(resolve_source_path(Some("")), PathBuf::from(&home));
		assert_eq!(resolve_source_path(Some("/a/../b/")), PathBuf::from("/a/../b/"));
		assert_eq!(resolve_source_path(Some("x/./y")), PathBuf::from(format!("{home}/x/y")));
		assert_eq!(resolve_source_path(Some("~")), PathBuf::from(&home));
		assert_eq!(resolve_source_path(Some("~/x/../y")), PathBuf::from(format!("{home}/y")));
		assert_eq!(resolve_source_path(Some("~x")), PathBuf::from(format!("{home}/~x")));
	}

	#[test]
	#[cfg(windows)]
	fn windows_paths_use_their_own_separators() {
		let home = home_dir();
		assert_eq!(resolve_source_path(None), home);
		assert_eq!(resolve_source_path(Some(r"~\x\..\y")), home.join("y"));
		assert_eq!(resolve_source_path(Some("~/x/y")), home.join("x").join("y"));
		assert_eq!(resolve_source_path(Some("x/./y")), home.join("x").join("y"));
		assert_eq!(resolve_source_path(Some(r"C:\a\..\b")), PathBuf::from(r"C:\a\..\b"));
	}

	#[test]
	fn output_is_cut_on_whole_lines() {
		let lines: Vec<String> = (0..3).map(|_| "x".repeat(fs_body_limit() / 2 - 1)).collect();
		let (content, truncated) = cap_output(&lines);
		assert!(truncated);
		assert_eq!(content.lines().count(), 2);
		let (all, truncated) = cap_output(&lines[..1]);
		assert!(!truncated);
		assert_eq!(all, lines[0]);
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
