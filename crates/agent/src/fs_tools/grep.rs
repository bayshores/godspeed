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
use gs_engine::turn::tool_execute::TextSize;
use gs_json::Json;

use super::fs_shared::{
	FS_BODY, GREP_MAX_LINE_LENGTH, SpaceFileLookup, WALK_TIMEOUT_MS, format_size, is_binary_file, join_with_notices, limit_passed, line_size, lines_with_ends, off_thread, output_limit, resolve_source_path, space_pdf_redirect,
	truncate_grep_line, without_end,
};
use super::glob::GlobMatcher;
use super::protected::Protected;
use crate::tools::fn_tool::FnTool;
use gs_core::session::schema::{self, boolean, integer, string, string_min};
use super::walk::{LIBRARY_SKIPPED, timeout_notice, walk_files};

const DEFAULT_LIMIT: usize = 100;
/// Bigger files are skipped in a walk, and named by a message when asked for directly.
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// A longer line (a picture saved as text, a script on one line) is searched in pieces: a pattern
/// that repeats something can take the square of what it searches.
const LONG_LINE: usize = 20_000;
/// How many letters each piece of 4,000 shares with the one before it, so a match no longer than
/// this is never cut.
const PIECE_OVERLAP: usize = 1_000;
const LONG_MATCH_MISSED: &str = "a match longer than 1,000 characters may be missed in a line over 20,000";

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
	let flags = if req.ignore_case || inline_ci { "i" } else { "" };
	let mut regex = new_regexp(&source, flags)?;
	let mut in_pieces = fits_pieces(&source);
	// Anything may stand before a match, so this finds the same lines, at once.
	if let Some(rest) = source.strip_prefix(".*").map(|rest| rest.strip_prefix('?').unwrap_or(rest)).filter(|rest| !rest.is_empty()) {
		regex = new_regexp(rest, flags)?;
		in_pieces = fits_pieces(rest);
	}

	let mut targets: Vec<Target> = Vec::new();
	let (mut timed_out, mut aborted, mut skipped_library) = (false, false, false);
	let mut unreached_dirs: Vec<String> = Vec::new();
	if is_directory {
		let glob = req.glob.as_deref().map(|glob| GlobMatcher::in_folder(glob, "glob", &req.path, guard.home())).transpose()?;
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

	// The walk's deadline only bounds collecting; reading every collected file could run for
	// minutes, so the scan has the same budget.
	let mut scan = Scan { req, regex: &regex, in_pieces, missed_in_pieces: false, abort, deadline: clock::now_ms() + WALK_TIMEOUT_MS, aborted, timed_out: false, out: Vec::new(), size: TextSize::default(), capped_by: None, match_count: 0, limit_reached: false, lines_truncated: false, skipped_dataless: 0, skipped_library };
	for target in &targets {
		if scan.is_over() {
			break;
		}
		if scan.match_count >= req.limit {
			scan.limit_reached = true;
			break;
		}
		scan.file(target);
		if scan.limit_reached || scan.capped_by.is_some() {
			break;
		}
	}
	timed_out |= scan.timed_out;
	Ok(Json::Str(scan.finish(timed_out, &unreached_dirs)))
}

/// Whether a very long line is searched in pieces for `pattern`: only one that repeats something is
/// slow on the whole line. One that looks at the line's ends, or at the letters beside a match, gets
/// the whole line all the same, since a piece ends where the line does not.
fn fits_pieces(pattern: &str) -> bool {
	let mut signs = String::new();
	let mut letters = pattern.chars();
	while let Some(letter) = letters.next() {
		if letter != '\\' {
			signs.push(letter);
		} else if matches!(letters.next(), Some('b' | 'B')) {
			return false;
		}
	}
	let signs = signs.replace("[^", "[");
	signs.contains(['*', '+', '{']) && !signs.contains(['^', '$']) && !["(?=", "(?!", "(?<=", "(?<!"].iter().any(|look| signs.contains(look))
}

/// The matches found so far, capped while collecting so wide context never piles up past the limit.
struct Scan<'a> {
	req: &'a Request,
	regex: &'a Re,
	/// Whether a very long line is searched in pieces, and whether one had no match that way.
	in_pieces: bool,
	missed_in_pieces: bool,
	abort: &'a Abort,
	deadline: i64,
	aborted: bool,
	timed_out: bool,
	out: Vec<String>,
	size: TextSize,
	/// The ceiling that the next match would have passed.
	capped_by: Option<String>,
	match_count: usize,
	limit_reached: bool,
	lines_truncated: bool,
	skipped_dataless: usize,
	/// The walk passed over the home folder's `Library`.
	skipped_library: bool,
}

impl Scan<'_> {
	/// Whether the search was stopped or ran out of time.
	fn is_over(&mut self) -> bool {
		self.aborted |= self.abort.is_aborted();
		self.timed_out |= clock::now_ms() > self.deadline;
		self.aborted || self.timed_out
	}

	/// Whether the pattern is in `line`; not found when the search is over first.
	fn is_in(&mut self, line: &str) -> bool {
		if !self.in_pieces || line.len() <= LONG_LINE {
			return self.regex.test(line);
		}
		let marks: Vec<usize> = line.char_indices().step_by(PIECE_OVERLAP).map(|(at, _)| at).collect();
		let found = (0..marks.len()).step_by(3).any(|at| {
			let end = marks.get(at + 4).copied().unwrap_or(line.len());
			!self.is_over() && self.regex.test(&line[marks[at]..end])
		});
		self.missed_in_pieces |= !found;
		found
	}

	fn file(&mut self, target: &Target) {
		let path = Path::new(&target.full);
		if fsx::is_dataless_file(path) {
			self.skipped_dataless += 1;
			return;
		}
		let Some(content) = read_searchable(path) else { return };
		let lines: Vec<&str> = lines_with_ends(&content).into_iter().map(without_end).collect();
		for (i, line) in lines.iter().enumerate() {
			if self.capped_by.is_some() || self.is_over() {
				break;
			}
			if !self.is_in(line) {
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
				let with_it = self.size + line_size(&out_line, self.out.is_empty());
				if !with_it.fits(FS_BODY) {
					self.capped_by = Some(limit_passed(with_it));
					break;
				}
				self.size = with_it;
				self.out.push(out_line);
			}
		}
	}

	fn finish(self, timed_out: bool, unreached_dirs: &[String]) -> String {
		if self.aborted {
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
			if self.missed_in_pieces {
				skipped.push(LONG_MATCH_MISSED.to_owned());
			}
			return if skipped.is_empty() { "No matches found".to_owned() } else { format!("No matches found ({}).", skipped.join("; ")) };
		}
		let capped = self.capped_by.is_some();
		let limit_notice = format!("{} limit reached", self.capped_by.unwrap_or_else(output_limit));
		let mut notices = Vec::new();
		if self.limit_reached || self.match_count >= self.req.limit {
			notices.push(format!("{} matches limit reached", self.req.limit));
		}
		if self.lines_truncated {
			notices.push(format!("Some lines truncated to {GREP_MAX_LINE_LENGTH} chars. Use read tool to see full lines"));
		}
		if capped {
			notices.push(limit_notice.clone());
		}
		if timed_out {
			notices.push(timeout_notice(&self.req.path, unreached_dirs, true));
		}
		if self.skipped_dataless > 0 {
			notices.push(dataless_note(self.skipped_dataless));
		}
		if self.missed_in_pieces {
			notices.push(LONG_MATCH_MISSED.to_owned());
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

/// The file's text, or None when it is gone, over the size
/// cap, binary or unreadable: a walk skips those without a word.
fn read_searchable(file: &Path) -> Option<String> {
	let size = std::fs::metadata(file).ok()?.len();
	if size > MAX_FILE_BYTES || is_binary_file(file).unwrap_or(true) {
		return None;
	}
	Some(decode_text(&std::fs::read(file).ok()?))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn only_a_pattern_that_repeats_and_looks_at_nothing_beside_a_match_is_searched_in_pieces() {
		for pattern in ["[^\"]*needle", r#"[^"]*\$5"#, r"\^a+", "a{3,}", r"\\b*"] {
			assert!(fits_pieces(pattern), "{pattern}");
		}
		for pattern in ["needle", r"2\*x\+1", "^.*needle", "[^a]+$", r"\w+\b", r"\Ba+", "a+(?!b)", "a+(?=b)", "(?<!a)b+", "(?<=a)b+"] {
			assert!(!fits_pieces(pattern), "{pattern}");
		}
	}

	#[test]
	fn a_glob_with_a_full_path_is_refused_with_the_call_to_make() {
		let home = crate::fs_tools::tests::TempDir::new("grep-full-path");
		home.put("Documents/CSE21/notes.md", "needle");
		let guard = Protected::new(home.path(), &home.path().join("data"));
		let search = |glob: &str| {
			let req = Request { given: String::new(), path: home.path().to_path_buf(), pattern: "needle".to_owned(), glob: Some(glob.to_owned()), ignore_case: false, literal: true, context: 0, limit: DEFAULT_LIMIT };
			grep(&req, None, &guard, &Abort::new())
		};
		let call = |path: &str| format!("The glob is matched from the search folder, so it cannot start with a full path. Make the same call with path \"{path}/Documents/CSE21\" and glob \"*.md\".");
		assert_eq!(search("~/Documents/CSE21/*.md").unwrap_err(), call("~"));
		let top = home.path().display().to_string().replace('\\', "/");
		assert_eq!(search(&format!("{top}/Documents/CSE21/*.md")).unwrap_err(), call(&top));
		assert_eq!(search("./Documents/CSE21/*.md").unwrap().as_str(), Some("Documents/CSE21/notes.md:1: needle"));
	}

	#[test]
	fn skipped_online_only_files_are_reported_in_grep_notices() {
		let req = Request { given: String::new(), path: std::path::PathBuf::from("/tmp/notes"), pattern: "x".to_owned(), glob: None, ignore_case: false, literal: true, context: 0, limit: DEFAULT_LIMIT };
		let (regex, abort) = (Re::new("x", ""), Abort::new());
		let make = |out: Vec<String>, skipped_dataless: usize| Scan {
			req: &req,
			regex: &regex,
			in_pieces: true,
			missed_in_pieces: false,
			abort: &abort,
			deadline: i64::MAX,
			aborted: false,
			timed_out: false,
			match_count: out.len(),
			out,
			size: TextSize::default(),
			capped_by: None,
			limit_reached: false,
			lines_truncated: false,
			skipped_dataless,
			skipped_library: false,
		};
		assert_eq!(make(Vec::new(), 1).finish(false, &[]), "No matches found (1 online-only file skipped because it is not downloaded on this Mac yet).");
		let timed_out = make(Vec::new(), 1).finish(true, &[]);
		assert!(timed_out.contains("Search timed out after 10s"), "{timed_out}");
		assert!(timed_out.ends_with("(1 online-only file skipped because it is not downloaded on this Mac yet.)"), "{timed_out}");
		assert_eq!(make(Vec::new(), 2).finish(false, &[]), "No matches found (2 online-only files skipped because they are not downloaded on this Mac yet).");
		assert_eq!(
			make(vec!["a.txt:1: x".to_owned()], 2).finish(false, &[]),
			"a.txt:1: x\n\n[2 online-only files skipped because they are not downloaded on this Mac yet]"
		);
	}
}
