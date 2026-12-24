//! Depth-first walk under a folder for find and grep.

use std::path::{MAIN_SEPARATOR, Path, PathBuf};

use gs_base::clock;
use gs_base::config::resolve;
use gs_engine::turn::abort::Abort;

use super::fs_shared::{DirItem, WALK_TIMEOUT_MS, read_dir_items};
use super::protected::{Protected, real_path};

/// Folders never entered, wherever they are: dependencies, repository data and trash. Only walks
/// skip them; naming one as the path is allowed. Protected places are skipped too, and refused
/// when named.
const EXCLUDED_DIR_NAMES: [&str; 3] = ["node_modules", ".git", ".Trash"];
/// The trash of a Windows drive, skipped the same way. Windows writes its name in either case.
const RECYCLE_BIN: &str = "$RECYCLE.BIN";
/// Folders skipped the same way only directly in the home folder, where they hold the files of
/// other programs. Any other folder with one of these names is the learner's own.
const HOME_EXCLUDED_DIR_NAMES: [&str; 2] = ["Library", "AppData"];
/// What an answer with no match says when the home folder's `Library` was skipped.
pub(super) const LIBRARY_SKIPPED: &str = "Library, including Google Drive and iCloud, is skipped unless named explicitly";
const MAX_LISTED_UNREACHED: usize = 20;

/// Why a walk ended early, which top-level folders under the search root were never entered
/// when it timed out, whether the home folder's `Library` was skipped during the walk, and
/// why the search root itself could not be read.
pub(super) struct Walked {
	pub timed_out: bool,
	pub aborted: bool,
	pub unreached_dirs: Vec<String>,
	pub skipped_library: bool,
	pub root_error: Option<String>,
}

struct Walk<'a, F> {
	abort: &'a Abort,
	guard: &'a Protected,
	/// The real form of the root, which every entry below it is a path under.
	real_root: PathBuf,
	/// The real form of the home folder.
	real_home: PathBuf,
	deadline: i64,
	visit: F,
	out: Walked,
}

/// Visits every regular file (including a symlink whose target is a regular file; symlinks to
/// folders are never entered) under `root` with its full path (this OS's separators) and its path
/// from `root` (`/` separators). `visit` returns true to stop. The walk stops by itself after
/// `WALK_TIMEOUT_MS` or when the abort fires, keeping what it found.
pub(crate) fn walk_files(root: &Path, abort: &Abort, guard: &Protected, visit: impl FnMut(&str, &str) -> bool) -> Walked {
	walk_files_within(root, abort, guard, WALK_TIMEOUT_MS, visit)
}

/// Same as `walk_files`, with an explicit wall-clock budget in milliseconds.
pub(super) fn walk_files_within(root: &Path, abort: &Abort, guard: &Protected, timeout_ms: i64, visit: impl FnMut(&str, &str) -> bool) -> Walked {
	let mut walk = Walk {
		abort,
		guard,
		real_root: real_path(root),
		real_home: real_path(guard.home()),
		deadline: clock::now_ms() + timeout_ms,
		visit,
		out: Walked { timed_out: false, aborted: false, unreached_dirs: Vec::new(), skipped_library: false, root_error: None },
	};
	if abort.is_aborted() {
		walk.out.aborted = true;
		return walk.out;
	}
	// Paths below the root are joined the way path.join does, which settles `..` in the root.
	let base = resolve(root).to_string_lossy().into_owned();
	walk.dir(root, base.trim_end_matches(MAIN_SEPARATOR), "");
	walk.out
}

/// Formats a timeout message that names the searched folder, any top-level folders not reached,
/// and the rule that the home folder's `Library` is skipped unless named explicitly.
pub(super) fn timeout_notice(dir: &Path, unreached: &[String], partial: bool) -> String {
	let skipped = if unreached.is_empty() {
		String::new()
	} else if unreached.len() <= MAX_LISTED_UNREACHED {
		format!(" Top folders not reached: {}.", unreached.join(", "))
	} else {
		format!(" Top folders not reached: {}, and {} more.", unreached[..MAX_LISTED_UNREACHED].join(", "), unreached.len() - MAX_LISTED_UNREACHED)
	};
	let shown = resolve(dir);
	if partial {
		format!("search timed out after 10s in {} (partial results).{skipped} The home folder's Library (Google Drive, iCloud) is skipped unless named explicitly; narrow the directory", shown.display())
	} else {
		format!("Search timed out after 10s in {} with no matches yet.{skipped} The home folder's Library (Google Drive, iCloud) is skipped unless named explicitly. Narrow the search to a subdirectory.", shown.display())
	}
}

impl<F: FnMut(&str, &str) -> bool> Walk<'_, F> {
	/// True when the walk must stop.
	fn stop(&mut self) -> bool {
		if clock::now_ms() > self.deadline {
			self.out.timed_out = true;
			return true;
		}
		if self.abort.is_aborted() {
			self.out.aborted = true;
			return true;
		}
		false
	}

	/// True when the walk never enters the folder `name`, which is at `below` under the root.
	fn leaves_out(&self, name: &str, below: &str) -> bool {
		EXCLUDED_DIR_NAMES.contains(&name) || name.eq_ignore_ascii_case(RECYCLE_BIN) || (HOME_EXCLUDED_DIR_NAMES.contains(&name) && self.real_root.join(below) == self.real_home.join(name))
	}

	fn record_unreached(&mut self, remaining: &[DirItem]) {
		for item in remaining {
			let Some(kind) = item.file_type else { continue };
			if !kind.is_dir() || self.leaves_out(&item.name, &item.name) {
				continue;
			}
			if self.guard.hides(&self.real_root.join(&item.name)) {
				continue;
			}
			self.out.unreached_dirs.push(item.name.clone());
		}
	}

	/// `read_from` is the folder as the OS opens it, `dir` as its files are named.
	fn dir(&mut self, read_from: &Path, dir: &str, relative: &str) -> bool {
		let is_root = relative.is_empty();
		if !is_root && self.stop() {
			return true;
		}
		let items = match read_dir_items(read_from) {
			Ok(items) => items,
			// An unreadable folder below the root is skipped. The root was named by the caller, who
			// must not take it for an empty folder.
			Err(error) => {
				if is_root {
					self.out.root_error = Some(error);
				}
				return false;
			}
		};
		for (idx, item) in items.iter().enumerate() {
			if self.stop() {
				if is_root && self.out.timed_out {
					self.record_unreached(&items[idx..]);
				}
				return true;
			}
			let full = format!("{dir}{MAIN_SEPARATOR}{}", item.name);
			let below = if is_root { item.name.clone() } else { format!("{relative}/{}", item.name) };
			let Some(kind) = item.file_type else { continue };
			if self.guard.hides(&self.real_root.join(&below)) {
				continue;
			}
			if kind.is_dir() {
				if self.leaves_out(&item.name, &below) {
					if item.name == "Library" {
						self.out.skipped_library = true;
					}
					continue;
				}
				if self.dir(Path::new(&full), &full, &below) {
					if is_root && self.out.timed_out {
						self.record_unreached(&items[idx + 1..]);
					}
					return true;
				}
			} else if kind.is_file() {
				if (self.visit)(&full, &below) {
					return true;
				}
			} else if kind.is_symlink() {
				// A shortcut to a regular file counts as a file; a shortcut to a folder is still
				// never entered, preventing symlink loops and walks into Google Drive.
				let target = Path::new(&full);
				if std::fs::metadata(target).is_ok_and(|meta| meta.is_file()) && !self.guard.hides(&real_path(target)) && (self.visit)(&full, &below) {
					return true;
				}
			}
		}
		false
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::fs_tools::tests::TempDir;

	/// Protects what a home folder at `root` would, and `root/data`'s secrets.
	fn guard(root: &Path) -> Protected {
		Protected::new(root, &root.join("data"))
	}

	fn collect(root: &Path, abort: &Abort) -> (Vec<String>, Walked) {
		let mut seen = Vec::new();
		let out = walk_files(root, abort, &guard(root), |_, rel| {
			seen.push(rel.to_owned());
			false
		});
		(seen, out)
	}

	#[test]
	fn walks_in_name_order_includes_file_symlinks_and_skips_dir_symlinks_and_noise() {
		let dir = TempDir::new("walk");
		dir.put("b.txt", "");
		dir.put("a/z.txt", "");
		dir.put("HW 7 [final] (1).pdf", "");
		dir.put("a/node_modules/skip.txt", "");
		dir.put(".git/config", "");
		dir.put("Library/skip.txt", "");
		dir.put(".Trash/skip.txt", "");
		dir.put("AppData/skip.txt", "");
		dir.put("$RECYCLE.BIN/skip.txt", "");
		dir.put("a/$Recycle.Bin/skip.txt", "");
		dir.put(".ssh/id_rsa", "secret");
		#[cfg(unix)]
		{
			dir.link("b.txt", "link.txt");
			dir.link("HW 7 [final] (1).pdf", "HW 7 [link] (1).pdf");
			dir.link("a", "linked-dir");
			dir.link("..", "a/loop-parent");
			dir.link(".", "self-loop");
			dir.link("nowhere", "broken.txt");
			dir.link(".ssh/id_rsa", "secret-link.txt");
		}
		let (seen, out) = collect(dir.path(), &Abort::new());
		#[cfg(unix)]
		assert_eq!(seen, ["HW 7 [final] (1).pdf", "HW 7 [link] (1).pdf", "a/z.txt", "b.txt", "link.txt"]);
		#[cfg(not(unix))]
		assert_eq!(seen, ["HW 7 [final] (1).pdf", "a/z.txt", "b.txt"]);
		assert!(!out.timed_out && !out.aborted && out.unreached_dirs.is_empty() && out.skipped_library);
	}

	#[test]
	fn timeout_records_unreached_top_folders_and_mentions_library() {
		let dir = TempDir::new("walk-timeout");
		dir.put("Code/x.txt", "");
		dir.put("Documents/hw.pdf", "");
		dir.put("Downloads/notes.md", "");
		dir.put("Library/skip.txt", "");
		dir.put(".ssh/id_rsa", "");
		let walked = walk_files_within(dir.path(), &Abort::new(), &guard(dir.path()), -1, |_, _| false);
		assert!(walked.timed_out);
		assert_eq!(walked.unreached_dirs, ["Code", "Documents", "Downloads"]);
		let notice = timeout_notice(dir.path(), &walked.unreached_dirs, false);
		assert!(notice.contains("Code, Documents, Downloads"), "{notice}");
		// The learner's own folder named Library is one the walk would have entered.
		dir.put("Documents/Library/week3.md", "");
		let below_home = walk_files_within(&dir.path().join("Documents"), &Abort::new(), &guard(dir.path()), -1, |_, _| false);
		assert_eq!(below_home.unreached_dirs, ["Library"]);
		assert!(notice.contains("Library (Google Drive, iCloud) is skipped unless named explicitly"), "{notice}");
	}

	#[test]
	fn protected_folders_and_env_files_are_skipped() {
		let dir = TempDir::new("walk-protected");
		dir.put("notes/a.txt", "");
		dir.put(".ssh/id_rsa", "");
		dir.put(".config/gcloud/credentials.db", "");
		dir.put(".config/other/ok.txt", "");
		dir.put("notes/.env", "");
		dir.put("notes/.env.local", "");
		dir.put(".claude/projects/x.jsonl", "");
		dir.put("data/search-key", "");
		dir.put("data/chats/c.json", "");
		let (seen, _) = collect(dir.path(), &Abort::new());
		assert_eq!(seen, [".config/other/ok.txt", "data/chats/c.json", "notes/a.txt"]);
		// A walk that starts inside a protected folder is the caller's refusal to make; a walk
		// below an ordinary folder still skips what is protected.
		assert_eq!(collect(&dir.path().join("notes"), &Abort::new()).0, ["a.txt"]);
	}

	#[test]
	#[cfg(unix)]
	fn a_walk_through_a_link_to_home_skips_what_home_protects() {
		let dir = TempDir::new("walk-home-link");
		dir.put("home/.ssh/id_rsa", "");
		dir.put("home/notes/a.txt", "");
		dir.link("home", "alias");
		let guard = Protected::new(&dir.path().join("home"), &dir.path().join("data"));
		let mut seen = Vec::new();
		walk_files(&dir.path().join("alias"), &Abort::new(), &guard, |_, rel| {
			seen.push(rel.to_owned());
			false
		});
		assert_eq!(seen, ["notes/a.txt"]);
	}

	#[test]
	fn full_paths_use_this_os_separator() {
		let dir = TempDir::new("walk-full");
		dir.put("a/z.txt", "");
		let mut seen = Vec::new();
		walk_files(dir.path(), &Abort::new(), &guard(dir.path()), |full, rel| {
			seen.push((full.to_owned(), rel.to_owned()));
			false
		});
		assert_eq!(seen, [(dir.path().join("a").join("z.txt").to_string_lossy().into_owned(), "a/z.txt".to_owned())]);
	}

	#[test]
	fn the_root_may_be_a_noise_folder_and_a_link() {
		let dir = TempDir::new("walk-root");
		dir.put("node_modules/skip.txt", "");
		assert_eq!(collect(&dir.path().join("node_modules"), &Abort::new()).0, ["skip.txt"]);
		dir.put("AppData/skip.txt", "");
		assert_eq!(collect(&dir.path().join("AppData"), &Abort::new()).0, ["skip.txt"]);
		#[cfg(unix)]
		{
			dir.link("node_modules", "to-modules");
			assert_eq!(collect(&dir.path().join("to-modules"), &Abort::new()).0, ["skip.txt"]);
		}
	}

	#[test]
	fn a_visit_can_stop_the_walk() {
		let dir = TempDir::new("walk-stop");
		dir.put("a.txt", "");
		dir.put("b.txt", "");
		let mut count = 0;
		walk_files(dir.path(), &Abort::new(), &guard(dir.path()), |_, _| {
			count += 1;
			true
		});
		assert_eq!(count, 1);
	}

	#[test]
	fn an_abort_ends_the_walk_with_what_it_has() {
		let dir = TempDir::new("walk-abort");
		dir.put("a.txt", "");
		let abort = Abort::new();
		abort.abort();
		let (seen, out) = collect(dir.path(), &abort);
		assert!(seen.is_empty() && out.aborted);
	}

	#[test]
	fn unicode_names_and_unreadable_folders() {
		let dir = TempDir::new("walk-unicode");
		dir.put("日本語/ファイル.txt", "");
		dir.put("emoji \u{1f393}.txt", "");
		let (seen, _) = collect(dir.path(), &Abort::new());
		assert_eq!(seen, ["emoji \u{1f393}.txt", "日本語/ファイル.txt"]);
		assert!(collect(&dir.path().join("missing"), &Abort::new()).0.is_empty());
	}
}
