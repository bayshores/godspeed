//! The grep tool: a pattern searched in one file or under a folder, as `path:LINE: text` lines
//! with optional `path-LINE- text` context.

use std::path::Path;
use std::sync::Arc;

use gs_base::encoding::decode_text;
use gs_base::re::{self, Re};
use gs_base::regexp::new_regexp;
use gs_base::{clock, fsx};
use gs_engine::turn::abort::Abort;
use gs_engine::turn::tool::Tool;
use gs_json::Json;

use super::fs_shared::{
	GREP_MAX_LINE_LENGTH, SpaceFileLookup, WALK_TIMEOUT_MS, format_size, fs_body_limit, is_binary_file, join_with_notices, off_thread, output_limit, resolve_source_path, space_pdf_redirect,
	truncate_grep_line,
};
use super::glob::GlobMatcher;
use super::protected::Protected;
use crate::tools::fn_tool::FnTool;
use gs_core::session::schema::{self, boolean, integer, string, string_min};
use super::walk::{LIBRARY_SKIPPED, timeout_notice, walk_files};

const DEFAULT_LIMIT: usize = 100;
/// Bigger files are skipped in a walk, and named by a message when asked for directly.
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

pub fn grep_tool(lookup: Option<SpaceFileLookup>, protected: Arc<Protected>) -> Arc<dyn Tool> {
	let parameters = schema::object(
		&["pattern"],
		vec![
			("pattern", string_min(1, "Search pattern (regex or literal string)")),
			("path", string("Directory or file to search (default: the learner's home directory)")),
			("glob", string("Filter files by glob pattern, e.g. '*.ts' or '**/*.spec.ts'")),
			("ignoreCase", boolean("Case-insensitive search (default: false)")),
			("literal", boolean("Treat pattern as literal string instead of regex (default: false)")),
			("context", integer(0, "Number of lines to show before and after each match (default: 0)")),
			("limit", integer(1, "Maximum number of matches to return (default: 100)")),
		],
	);
	FnTool::server(
		"grep",
		format!(
			"Search file contents for a pattern. Returns matching lines with file paths and line numbers. Ignores node_modules, .git, and the home folder's Library and AppData directories unless named explicitly. Output is truncated to {DEFAULT_LIMIT} matches or {} (whichever is hit first). Long lines are truncated to {GREP_MAX_LINE_LENGTH} chars.",
			output_limit()
		),
		parameters,
		move |args, ctx| {
			let (lookup, protected) = (lookup.clone(), protected.clone());
			async move {
				if ctx.abort.is_aborted() {
					return Ok(Json::Str("Operation aborted".to_owned()));
				}
				let request = Request {
					given: args["path"].str_or_empty().to_owned(),
					path: resolve_source_path(protected.home(), args["path"].as_str()),
					pattern: args["pattern"].str_or_empty().to_owned(),
					glob: args["glob"].as_str().filter(|g| !g.is_empty()).map(str::to_owned),
					ignore_case: args["ignoreCase"].truthy(),
					literal: args["literal"].truthy(),
					context: args["context"].as_i64().map_or(0, |c| c.max(0) as usize),
					limit: args["limit"].as_i64().map_or(DEFAULT_LIMIT, |l| l.max(1) as usize),
				};
				off_thread(move || grep(&request, lookup.as_ref(), &protected, &ctx.abort)).await
			}
		},
	).into_arc()
}

struct Request {
	/// The path as the caller wrote it.
	given: String,
	path: std::path::PathBuf,
	pattern: String,
	glob: Option<String>,
	ignore_case: bool,
	literal: bool,
	context: usize,
	limit: usize,
}

/// A file to scan: where it is, and how its matches are named.
struct Target {
	full: String,
	name: String,
}

fn grep(req: &Request, lookup: Option<&SpaceFileLookup>, guard: &Protected, abort: &Abort) -> Result<Json, String> {
	guard.refuse(&req.given, &req.path)?;
	let shown = req.path.display();
	let meta = std::fs::metadata(&req.path).map_err(|_| format!("Path not found: {shown}"))?;
	let is_directory = meta.is_dir();

	// Accept a leading `(?i)` modifier on non-empty regex patterns as case-insensitive matching.
	let (raw_pattern, inline_ci) = match req.pattern.strip_prefix("(?i)") {
		Some(rest) if !req.literal && !rest.is_empty() => (rest, true),
		_ => (req.pattern.as_str(), false),
	};
	let source = if req.literal { re::escape(raw_pattern) } else { raw_pattern.to_owned() };
	let regex = new_regexp(&source, if req.ignore_case || inline_ci { "i" } else { "" })?;

	let mut targets: Vec<Target> = Vec::new();
	let (mut timed_out, mut aborted, mut skipped_library) = (false, false, false);
	let mut unreached_dirs: Vec<String> = Vec::new();
	if is_directory {
		let glob = req.glob.as_deref().map(GlobMatcher::new);
		let walked = walk_files(&req.path, abort, guard, |full, relative| {
			if glob.as_ref().is_none_or(|g| g.matches(relative)) {
				targets.push(Target { full: full.to_owned(), name: relative.to_owned() });
			}
			false
		});
		if let Some(error) = walked.root_error {
			return Err(error);
		}
		(timed_out, aborted, unreached_dirs, skipped_library) = (walked.timed_out, walked.aborted, walked.unreached_dirs, walked.skipped_library);
	} else {
		let ext = req.path.extension().map_or_else(String::new, |ext| format!(".{}", ext.to_string_lossy().to_ascii_lowercase()));
		if ext == ".pdf"
			&& let Some(found) = lookup.and_then(|find| find(&req.path))
		{
			return Ok(Json::Str(space_pdf_redirect(&found, true)));
		}
		// A file the model named gets a reason, not a false "No matches found" (the silent
		// skips below are for walks).
		if fsx::is_dataless_file(&req.path) {
			return Err(fsx::DATALESS_FILE_ERROR.to_owned());
		}
		if meta.len() > MAX_FILE_BYTES {
			return Ok(Json::Str(format!("File is {}, over the {} grep limit. Use read with offset/limit instead.", format_size(meta.len()), format_size(MAX_FILE_BYTES))));
		}
		if is_binary_file(&req.path)? {
			return Ok(Json::Str("Binary file, not searched. For a PDF, dispatch a pdf job if you have that tool.".to_owned()));
		}
		let name = req.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
		targets.push(Target { name, full: req.path.to_string_lossy().into_owned() });
	}

	let mut scan = Scan { req, regex: &regex, out: Vec::new(), out_chars: 0, output_capped: false, match_count: 0, limit_reached: false, lines_truncated: false, skipped_dataless: 0, skipped_library };
	// The walk's deadline only bounds collecting; reading every collected file could run for
	// minutes, so the scan has the same budget, checked per file.
	let scan_deadline = clock::now_ms() + WALK_TIMEOUT_MS;
	let mut scan_timed_out = false;
	for target in &targets {
		if abort.is_aborted() {
			aborted = true;
			break;
		}
		if clock::now_ms() > scan_deadline {
			scan_timed_out = true;
			break;
		}
		if scan.match_count >= req.limit {
			scan.limit_reached = true;
			break;
		}
		scan.file(target);
		if scan.limit_reached || scan.output_capped {
			break;
		}
	}
	Ok(Json::Str(scan.finish(aborted, timed_out || scan_timed_out, &unreached_dirs)))
}

/// The matches found so far, capped while collecting so wide context never piles up past the limit.
struct Scan<'a> {
	req: &'a Request,
	regex: &'a Re,
	out: Vec<String>,
	out_chars: usize,
	output_capped: bool,
	match_count: usize,
	limit_reached: bool,
	lines_truncated: bool,
	skipped_dataless: usize,
	/// The walk passed over the home folder's `Library`.
	skipped_library: bool,
}

impl Scan<'_> {
	fn file(&mut self, target: &Target) {
		let path = Path::new(&target.full);
		if fsx::is_dataless_file(path) {
			self.skipped_dataless += 1;
			return;
		}
		let Some(content) = read_searchable(path) else { return };
		let limit = fs_body_limit();
		let lines: Vec<&str> = content.split('\n').collect();
		for (i, line) in lines.iter().enumerate() {
			if self.output_capped {
				break;
			}
			if !self.regex.test(line) {
				continue;
			}
			if self.match_count >= self.req.limit {
				self.limit_reached = true;
				break;
			}
			self.match_count += 1;
			let number = i + 1;
			let (start, end) = if self.req.context > 0 { (number.saturating_sub(self.req.context).max(1), (number + self.req.context).min(lines.len())) } else { (number, number) };
			for current in start..=end {
				let (shown, was_truncated) = truncate_grep_line(lines.get(current - 1).copied().unwrap_or(""));
				self.lines_truncated |= was_truncated;
				// `:` marks the match, `-` its context.
				let out_line = if current == number { format!("{}:{current}: {shown}", target.name) } else { format!("{}-{current}- {shown}", target.name) };
				let add = out_line.chars().count() + usize::from(!self.out.is_empty());
				if self.out_chars + add > limit {
					self.output_capped = true;
					break;
				}
				self.out_chars += add;
				self.out.push(out_line);
			}
		}
	}

	fn finish(self, aborted: bool, timed_out: bool, unreached_dirs: &[String]) -> String {
		if aborted {
			return if self.out.is_empty() { "Search aborted before any results.".to_owned() } else { format!("{}\n\n[search aborted \u{2014} partial results]", self.out.join("\n")) };
		}
		if self.out.is_empty() {
			if timed_out {
				let notice = timeout_notice(&self.req.path, unreached_dirs, false);
				return if self.skipped_dataless > 0 {
					format!("{notice} ({}.)", dataless_note(self.skipped_dataless))
				} else {
					notice
				};
			}
			let mut skipped = Vec::new();
			if self.skipped_dataless > 0 {
				skipped.push(dataless_note(self.skipped_dataless));
			}
			if self.skipped_library {
				skipped.push(LIBRARY_SKIPPED.to_owned());
			}
			return if skipped.is_empty() { "No matches found".to_owned() } else { format!("No matches found ({}).", skipped.join("; ")) };
		}
		let limit_notice = format!("{} limit reached", output_limit());
		let mut notices = Vec::new();
		if self.limit_reached || self.match_count >= self.req.limit {
			notices.push(format!("{} matches limit reached", self.req.limit));
		}
		if self.lines_truncated {
			notices.push(format!("Some lines truncated to {GREP_MAX_LINE_LENGTH} chars. Use read tool to see full lines"));
		}
		if self.output_capped {
			notices.push(limit_notice.clone());
		}
		if timed_out {
			notices.push(timeout_notice(&self.req.path, unreached_dirs, true));
		}
		if self.skipped_dataless > 0 {
			notices.push(dataless_note(self.skipped_dataless));
		}
		join_with_notices(self.out, notices, &limit_notice)
	}
}

fn dataless_note(count: usize) -> String {
	if count == 1 {
		"1 online-only file skipped because it is not downloaded on this Mac yet".to_owned()
	} else {
		format!("{count} online-only files skipped because they are not downloaded on this Mac yet")
	}
}

/// The file's lines joined by `\n` (any line ending), or None when it is gone, over the size
/// cap, binary or unreadable: a walk skips those without a word.
fn read_searchable(file: &Path) -> Option<String> {
	let size = std::fs::metadata(file).ok()?.len();
	if size > MAX_FILE_BYTES || is_binary_file(file).unwrap_or(true) {
		return None;
	}
	let content = decode_text(&std::fs::read(file).ok()?);
	Some(content.replace("\r\n", "\n").replace('\r', "\n"))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn skipped_online_only_files_are_reported_in_grep_notices() {
		let req = Request { given: String::new(), path: std::path::PathBuf::from("/tmp/notes"), pattern: "x".to_owned(), glob: None, ignore_case: false, literal: true, context: 0, limit: DEFAULT_LIMIT };
		let regex = Re::new("x", "");
		let make = |out: Vec<String>, skipped_dataless: usize| Scan {
			req: &req,
			regex: &regex,
			match_count: out.len(),
			out,
			out_chars: 0,
			output_capped: false,
			limit_reached: false,
			lines_truncated: false,
			skipped_dataless,
			skipped_library: false,
		};
		assert_eq!(make(Vec::new(), 1).finish(false, false, &[]), "No matches found (1 online-only file skipped because it is not downloaded on this Mac yet).");
		let timed_out = make(Vec::new(), 1).finish(false, true, &[]);
		assert!(timed_out.contains("Search timed out after 10s"), "{timed_out}");
		assert!(timed_out.ends_with("(1 online-only file skipped because it is not downloaded on this Mac yet.)"), "{timed_out}");
		assert_eq!(make(Vec::new(), 2).finish(false, false, &[]), "No matches found (2 online-only files skipped because they are not downloaded on this Mac yet).");
		assert_eq!(
			make(vec!["a.txt:1: x".to_owned()], 2).finish(false, false, &[]),
			"a.txt:1: x\n\n[2 online-only files skipped because they are not downloaded on this Mac yet]"
		);
	}
}
