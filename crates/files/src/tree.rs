//! The directory tree of a linked space folder: every real folder (empty ones included) and every
//! visible file, sorted deterministically with folders first, skipping hidden/temp/noise entries.

use std::collections::HashSet;
use std::fs::DirEntry;
use std::io;
use std::path::{Path, PathBuf};

use gs_base::locale;

use crate::walk::{SKIPPED_DIRS, is_ignored_name};

/// Maximum entries (dirs + files) returned so a huge folder never stalls the server.
pub const MAX_TREE_ENTRIES: usize = 2_000;

/// One node of a folder tree on disk.
#[derive(Debug, Clone, PartialEq)]
pub enum DiskNode {
	Dir {
		name: String,
		rel_path: String,
		children: Vec<DiskNode>,
	},
	File {
		name: String,
		rel_path: String,
		size: u64,
	},
}

/// The walked folder tree and whether it hit `max_entries`.
#[derive(Debug, PartialEq)]
pub struct DiskTree {
	pub children: Vec<DiskNode>,
	pub truncated: bool,
}

/// Walks `root` recursively up to `max_entries`, guarding against symlink cycles.
pub fn walk_tree(root: &Path, max_entries: usize) -> io::Result<DiskTree> {
	let mut state = WalkState {
		count: 0,
		max: max_entries,
		truncated: false,
		visited: HashSet::new(),
	};
	if let Ok(canon) = std::fs::canonicalize(root) {
		state.visited.insert(canon);
	}
	let children = visit_dir(root, "", &mut state)?;
	Ok(DiskTree { children, truncated: state.truncated })
}

struct WalkState {
	count: usize,
	max: usize,
	truncated: bool,
	visited: HashSet<PathBuf>,
}

fn visit_dir(dir: &Path, rel: &str, state: &mut WalkState) -> io::Result<Vec<DiskNode>> {
	let entries = match std::fs::read_dir(dir).and_then(|it| it.collect::<io::Result<Vec<DirEntry>>>()) {
		Ok(entries) => entries,
		Err(err) if rel.is_empty() => return Err(err),
		Err(_) => return Ok(Vec::new()),
	};

	let mut dirs: Vec<(String, DirEntry)> = Vec::new();
	let mut files: Vec<(String, DirEntry)> = Vec::new();
	for entry in entries {
		let name = entry.file_name().to_string_lossy().into_owned();
		if is_ignored_name(&name) {
			continue;
		}
		let Ok(kind) = entry.file_type() else { continue };
		if kind.is_dir() {
			if !SKIPPED_DIRS.contains(&name.as_str()) {
				dirs.push((name, entry));
			}
		} else if kind.is_file() {
			files.push((name, entry));
		}
	}

	dirs.sort_by(|a, b| locale::compare(&a.0, &b.0));
	files.sort_by(|a, b| locale::compare(&a.0, &b.0));

	let mut out = Vec::with_capacity(dirs.len() + files.len());
	for (name, entry) in dirs {
		if state.count >= state.max {
			state.truncated = true;
			return Ok(out);
		}
		let child_path = entry.path();
		if let Ok(canon) = std::fs::canonicalize(&child_path)
			&& !state.visited.insert(canon)
		{
			continue;
		}
		state.count += 1;
		let rel_path = join_rel(rel, &name);
		let children = visit_dir(&child_path, &rel_path, state)?;
		out.push(DiskNode::Dir { name, rel_path, children });
	}
	for (name, entry) in files {
		if state.count >= state.max {
			state.truncated = true;
			return Ok(out);
		}
		state.count += 1;
		let rel_path = join_rel(rel, &name);
		let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
		out.push(DiskNode::File { name, rel_path, size });
	}
	Ok(out)
}

fn join_rel(parent: &str, name: &str) -> String {
	if parent.is_empty() { name.to_owned() } else { format!("{parent}/{name}") }
}

#[cfg(test)]
mod tests {
	use gs_base::fsx;

	use super::*;

	fn temp_dir(label: &str) -> PathBuf {
		let dir = std::env::temp_dir().join(format!("gs-tree-test-{label}-{}", gs_base::ids::uuid()));
		std::fs::create_dir_all(&dir).unwrap();
		dir
	}

	#[test]
	fn walks_dirs_first_keeps_empty_dirs_and_skips_hidden_or_noise() {
		let root = temp_dir("basic");
		std::fs::create_dir_all(root.join("Weeks/Week 1")).unwrap();
		std::fs::create_dir_all(root.join("Empty Folder")).unwrap();
		std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
		std::fs::create_dir_all(root.join(".git")).unwrap();
		fsx::write_atomic(&root.join("syllabus.pdf"), b"%PDF", None).unwrap();
		fsx::write_atomic(&root.join("diagram.png"), b"png", None).unwrap();
		fsx::write_atomic(&root.join(".DS_Store"), b"x", None).unwrap();
		fsx::write_atomic(&root.join("~$lock.docx"), b"x", None).unwrap();
		fsx::write_atomic(&root.join("notes.md~"), b"x", None).unwrap();
		fsx::write_atomic(&root.join("Weeks/Week 1/notes.md"), b"# Hi", None).unwrap();

		let tree = walk_tree(&root, MAX_TREE_ENTRIES).unwrap();
		assert!(!tree.truncated);
		let names: Vec<&str> = tree
			.children
			.iter()
			.map(|n| match n {
				DiskNode::Dir { name, .. } | DiskNode::File { name, .. } => name.as_str(),
			})
			.collect();
		assert_eq!(names, vec!["Empty Folder", "Weeks", "diagram.png", "syllabus.pdf"]);

		let DiskNode::Dir { children, .. } = &tree.children[1] else { panic!("expected Weeks dir") };
		let DiskNode::Dir { rel_path, children: week_children, .. } = &children[0] else { panic!("expected Week 1") };
		assert_eq!(rel_path, "Weeks/Week 1");
		assert_eq!(week_children.len(), 1);
		let _ = std::fs::remove_dir_all(&root);
	}

	#[test]
	fn caps_entries_and_sets_truncated() {
		let root = temp_dir("cap");
		for i in 0..5 {
			fsx::write_atomic(&root.join(format!("file-{i}.txt")), b"a", None).unwrap();
		}
		let tree = walk_tree(&root, 3).unwrap();
		assert!(tree.truncated);
		assert_eq!(tree.children.len(), 3);
		let _ = std::fs::remove_dir_all(&root);
	}
}
