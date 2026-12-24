//! The find tool: files under a folder by glob, as paths from that folder.

use std::path::Path;
use std::sync::Arc;

use gs_base::config::resolve;
use gs_engine::turn::abort::Abort;
use gs_engine::turn::tool::Tool;
use gs_json::Json;

use super::fs_shared::{WALK_TIMEOUT_MS, cap_lines, existing_dir, join_with_notices, off_thread, output_limit, resolve_source_path};
use super::glob::GlobMatcher;
use super::protected::Protected;
use crate::tools::fn_tool::FnTool;
use gs_core::session::schema::{self, integer, string, string_min};
use super::walk::{LIBRARY_SKIPPED, timeout_notice, walk_files_within};

const DEFAULT_LIMIT: usize = 1000;

pub fn find_tool(protected: Arc<Protected>) -> Arc<dyn Tool> {
	let parameters = schema::object(
		&["pattern"],
		vec![
			("pattern", string_min(1, "Glob pattern to match files, e.g. '*.ts', '**/*.json', or 'src/**/*.spec.ts'")),
			("path", string("Directory to search in (default: the learner's home directory)")),
			("limit", integer(1, "Maximum number of results (default: 1000)")),
		],
	);
	FnTool::server(
		"find",
		format!(
			"Search for files by glob pattern (case is ignored; supports *, **, ?, [...], and {{a,b}}). Returns matching file paths relative to the search directory. Ignores node_modules, .git, and the home folder's Library and AppData directories unless named explicitly. Output is truncated to {DEFAULT_LIMIT} results or {} (whichever is hit first).",
			output_limit()
		),
		parameters,
		move |args, ctx| {
			let protected = protected.clone();
			async move {
				if ctx.abort.is_aborted() {
					return Ok(Json::Str("Operation aborted".to_owned()));
				}
				let given = args["path"].str_or_empty().to_owned();
				let dir = resolve_source_path(protected.home(), args["path"].as_str());
				let pattern = args["pattern"].str_or_empty().to_owned();
				let limit = args["limit"].as_i64().map_or(DEFAULT_LIMIT, |l| l.max(0) as usize);
				off_thread(move || {
					protected.refuse(&given, &dir)?;
					find_within(&dir, &pattern, limit, &protected, &ctx.abort, WALK_TIMEOUT_MS)
				}).await
			}
		},
	).into_arc()
}

fn find_within(dir: &Path, pattern: &str, limit: usize, guard: &Protected, abort: &Abort, timeout_ms: i64) -> Result<Json, String> {
	existing_dir(dir)?;
	let matcher = GlobMatcher::new(pattern);
	let mut matches: Vec<String> = Vec::new();
	let mut limit_reached = false;
	let walked = walk_files_within(dir, abort, guard, timeout_ms, |_, relative| {
		if !matcher.matches(relative) {
			return false;
		}
		if matches.len() >= limit {
			limit_reached = true;
			return true;
		}
		matches.push(relative.to_owned());
		false
	});
	if let Some(error) = walked.root_error {
		return Err(error);
	}

	if walked.aborted {
		return Ok(Json::Str(if matches.is_empty() {
			"Search aborted before any results.".to_owned()
		} else {
			format!("{}\n\n[search aborted \u{2014} partial results]", matches.join("\n"))
		}));
	}
	if matches.is_empty() && !limit_reached {
		return Ok(Json::Str(if walked.timed_out {
			timeout_notice(dir, &walked.unreached_dirs, false)
		} else if walked.skipped_library {
			format!("No files found matching pattern in {} ({LIBRARY_SKIPPED}.)", resolve(dir).display())
		} else {
			format!("No files found matching pattern in {}", resolve(dir).display())
		}));
	}
	let (kept, truncated) = cap_lines(&matches);
	let limit_notice = format!("{} limit reached", output_limit());
	let mut notices = Vec::new();
	if limit_reached || matches.len() >= limit {
		notices.push(format!("{limit} results limit reached"));
	}
	if truncated {
		notices.push(limit_notice.clone());
	}
	if walked.timed_out {
		notices.push(timeout_notice(dir, &walked.unreached_dirs, true));
	}
	Ok(Json::Str(join_with_notices(kept, notices, &limit_notice)))
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::fs_tools::tests::TempDir;

	#[test]
	fn a_name_that_stores_its_accent_apart_is_found_and_told_as_the_disk_has_it() {
		let dir = TempDir::new("find-accents");
		dir.put("U\u{308}bung 7.pdf", "");
		let guard = Protected::new(dir.path(), &dir.path().join("data"));
		let found = find_within(dir.path(), "*\u{dc}bung*", DEFAULT_LIMIT, &guard, &Abort::new(), WALK_TIMEOUT_MS).unwrap();
		assert!(found.as_str().unwrap().contains("U\u{308}bung 7.pdf"), "{found:?}");
	}

	#[test]
	fn find_timeout_and_empty_messages_name_the_folder_and_unreached_dirs() {
		let dir = TempDir::new("find-messages");
		dir.put("Alpha/a.txt", "");
		dir.put("Beta/b.txt", "");
		let guard = Protected::new(dir.path(), &dir.path().join("data"));
		let empty = find_within(dir.path(), "*.zzz", DEFAULT_LIMIT, &guard, &Abort::new(), WALK_TIMEOUT_MS).unwrap();
		assert_eq!(empty.as_str().unwrap(), format!("No files found matching pattern in {}", dir.path().display()));

		// When a skipped `Library` directory is present, empty searches warn about cloud drives too.
		dir.put("Library/CloudStorage/hw7.pdf", "");
		let empty_with_library = find_within(dir.path(), "*.zzz", DEFAULT_LIMIT, &guard, &Abort::new(), WALK_TIMEOUT_MS).unwrap();
		assert_eq!(
			empty_with_library.as_str().unwrap(),
			format!("No files found matching pattern in {} (Library, including Google Drive and iCloud, is skipped unless named explicitly.)", dir.path().display())
		);

		let timed = find_within(dir.path(), "*.txt", DEFAULT_LIMIT, &guard, &Abort::new(), -1).unwrap();
		let text = timed.as_str().unwrap();
		assert!(text.contains(&dir.path().display().to_string()), "{text}");
		assert!(text.contains("Top folders not reached: Alpha, Beta."), "{text}");
		assert!(text.contains("Library (Google Drive, iCloud) is skipped unless named explicitly."), "{text}");
	}
}
