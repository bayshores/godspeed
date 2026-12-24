//! Which supported files a linked space folder holds.

use std::collections::HashSet;
use std::fs::DirEntry;
use std::io;
use std::path::Path;

use gs_base::fsx::real_path;
use gs_base::locale;
use gs_core::contracts::space::{MAX_LINKED_FILES, extension_of};

use crate::text::{TextChecks, is_readable_space_file};

/// Google Docs, Sheets, Slides and the like on a synced Drive: small link files whose contents
/// live online.
const GOOGLE_STUB_EXTENSIONS: [&str; 8] = [".gdoc", ".gsheet", ".gslides", ".gdraw", ".gform", ".gsite", ".gmap", ".gjam"];

/// Names kept for files a folder holds that can't be read.
const SKIPPED_EXAMPLES: usize = 3;

/// Folders no walk reads, wherever they are.
const SKIPPED_DIRS: [&str; 3] = ["node_modules", ".git", ".Trash"];

/// Folders Windows keeps at the top of a drive: deleted files, and its own. It writes their names
/// in either case.
const WINDOWS_DIRS: [&str; 2] = ["$RECYCLE.BIN", "System Volume Information"];

/// Files Windows writes into a folder by itself, in either case: the folder's look, and small
/// pictures of what it holds.
const WINDOWS_FILES: [&str; 2] = ["desktop.ini", "Thumbs.db"];

/// The file that holds a folder's own icon on macOS. Google Drive writes one too.
const MAC_FOLDER_ICON: &str = "Icon\r";

/// Whether the folder `name` at `path` is noise. Only the `Library` of the `home` folder is, which
/// holds the files of other programs: any other one is the learner's. The two are compared by their
/// places on disk too, for a home folder reached through a link.
fn is_noise_dir(name: &str, path: &Path, home: &Path) -> bool {
	if name != "Library" {
		return SKIPPED_DIRS.contains(&name) || is_one_of(&WINDOWS_DIRS, name);
	}
	let homes_own = home.join(name);
	path == homes_own || real_path(path).is_some_and(|real| real_path(&homes_own) == Some(real))
}

/// Whether `name` is one of `names` in any case.
fn is_one_of(names: &[&str], name: &str) -> bool {
	names.iter().any(|one| one.eq_ignore_ascii_case(name))
}

/// Hidden files (where Drive and editors keep temporary ones), Office lock files, editor backups and
/// the files a computer writes into a folder by itself.
pub fn is_ignored_name(name: &str) -> bool {
	name.starts_with('.') || name.starts_with("~$") || name.ends_with('~') || name == MAC_FOLDER_ICON || is_one_of(&WINDOWS_FILES, name)
}

/// True when any segment of `rel` (a path under the linked folder `root`) is ignored or a noise directory.
pub fn is_ignored_path(root: &Path, rel: &Path, home: &Path) -> bool {
	let mut path = root.to_owned();
	rel.components().any(|c| {
		path.push(c);
		let name = c.as_os_str().to_string_lossy();
		is_ignored_name(&name) || is_noise_dir(&name, &path, home)
	})
}

/// A linked folder's files that can't be read: how many, a few names, and how many are Google
/// Docs/Sheets/Slides links.
#[derive(Debug, Default, PartialEq)]
pub struct SkippedFiles {
	pub count: usize,
	pub examples: Vec<String>,
	pub google: usize,
}

/// What a walk leaves out on top of its own rules, as POSIX-style paths relative to the root:
/// the notes godspeed wrote, whose facts are already in the graph, and the folders that hold no
/// files of the learner's. A file in `keep` is read though it is in `files` too.
#[derive(Debug, Default)]
pub struct Skip {
	pub dirs: HashSet<String>,
	pub files: HashSet<String>,
	pub keep: HashSet<String>,
}

impl Skip {
	fn file_is_skipped(&self, rel: &str) -> bool {
		self.files.contains(rel) && !self.keep.contains(rel)
	}

	/// Whether a walk leaves out the file at `rel`, by its own path or by a folder it is in.
	pub fn leaves_out(&self, rel: &str) -> bool {
		self.file_is_skipped(rel) || rel.match_indices('/').any(|(end, _)| self.dirs.contains(&rel[..end]))
	}
}

#[derive(Debug, Default, PartialEq)]
pub struct Walk {
	/// Supported files as POSIX-style relative paths, folder by folder in name order.
	pub files: Vec<String>,
	/// The walk stopped at `MAX_LINKED_FILES` with more left.
	pub capped: bool,
	/// Subfolders (and files that couldn't be checked) that couldn't be read.
	pub unreadable: Vec<String>,
	pub skipped: SkippedFiles,
}

impl Walk {
	/// Whether the file at `rel` couldn't be checked, or is in a subfolder that couldn't be read.
	pub fn could_not_check(&self, rel: &str) -> bool {
		self.unreadable.iter().any(|path| rel.strip_prefix(path.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')))
	}
}

/// Every supported file under `root`. Files `is_ignored_name` names and noise folders (the `Library`
/// of the `home` folder among them) are passed over; other files that can't be read are counted in
/// `skipped`. An unreadable folder is not an empty one: the walk fails when the root can't be read
/// (the error is for the caller to word, as `scandir`), and lists unreadable subfolders in
/// `unreadable`.
pub fn walk_linked_folder(root: &Path, home: &Path, checks: &TextChecks, skip: &Skip) -> io::Result<Walk> {
	let mut walk = Walk::default();
	visit(root, "", home, &Mode::Linked { checks, skip }, &mut walk)?;
	Ok(walk)
}

/// Every Markdown file under `root`, at most `max`, by the same rules for hidden files and noise
/// folders. Used to read an Obsidian vault, which has no supported-file or text checks to make.
pub fn walk_markdown(root: &Path, home: &Path, max: usize) -> io::Result<Walk> {
	let mut walk = Walk::default();
	visit(root, "", home, &Mode::Markdown { max }, &mut walk)?;
	Ok(walk)
}

enum Mode<'a> {
	Linked { checks: &'a TextChecks, skip: &'a Skip },
	Markdown { max: usize },
}

fn visit(dir: &Path, rel: &str, home: &Path, mode: &Mode, walk: &mut Walk) -> io::Result<()> {
	let entries = match std::fs::read_dir(dir).and_then(|it| it.collect::<io::Result<Vec<DirEntry>>>()) {
		Ok(entries) => entries,
		Err(err) if rel.is_empty() => return Err(err),
		Err(_) => {
			walk.unreadable.push(rel.to_owned());
			return Ok(());
		}
	};
	let mut named: Vec<(String, DirEntry)> = entries.into_iter().map(|e| (e.file_name().to_string_lossy().into_owned(), e)).collect();
	named.sort_by(|a, b| locale::compare(&a.0, &b.0));
	for (name, entry) in named {
		if walk.capped {
			return Ok(());
		}
		if is_ignored_name(&name) {
			continue;
		}
		let child_rel = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
		let Ok(kind) = entry.file_type() else { continue };
		if kind.is_dir() {
			let skipped = matches!(mode, Mode::Linked { skip, .. } if skip.dirs.contains(&child_rel));
			if skipped || is_noise_dir(&name, &entry.path(), home) {
				continue;
			}
			visit(&entry.path(), &child_rel, home, mode, walk)?;
		} else if kind.is_file() {
			match mode {
				Mode::Markdown { max } => {
					if extension_of(&name) != ".md" {
						continue;
					}
					if walk.files.len() == *max {
						walk.capped = true;
					} else {
						walk.files.push(child_rel);
					}
				}
				Mode::Linked { checks, skip } => {
					if skip.file_is_skipped(&child_rel) {
						continue;
					}
					match is_readable_space_file(&name, || checks.file_looks_like_text(&entry.path())) {
						None => walk.unreadable.push(child_rel),
						Some(false) => skip_unreadable(&name, walk),
						Some(true) if walk.files.len() == MAX_LINKED_FILES => walk.capped = true,
						Some(true) => walk.files.push(child_rel),
					}
				}
			}
		}
	}
	Ok(())
}

fn skip_unreadable(name: &str, walk: &mut Walk) {
	// An Obsidian Base only lists notes in a table, and godspeed puts one in each notes folder.
	if extension_of(name) == ".base" {
		return;
	}
	let skipped = &mut walk.skipped;
	skipped.count += 1;
	if GOOGLE_STUB_EXTENSIONS.contains(&extension_of(name).as_str()) {
		skipped.google += 1;
	}
	if skipped.examples.len() < SKIPPED_EXAMPLES {
		skipped.examples.push(name.to_owned());
	}
}
