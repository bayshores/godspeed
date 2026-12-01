//! Pure folder-tree helpers shared by the Files tab split view and Quick File Tree drawer:
//! flattening, filtering, path joining, breadcrumbs, file size formatting, and chat mentions.

use std::collections::HashSet;

use gpui_kit::SharedString;

use crate::records::files::{TreeDirNode, TreeFileNode, TreeNode};

/// One visible row in a flattened folder tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FlatTreeRow {
	pub(crate) key: SharedString,
	pub(crate) node: TreeNode,
	pub(crate) depth: usize,
	pub(crate) expanded: bool,
}

/// Stable key for a tree node: copied files key by `fileId`, linked entries by `relPath`.
pub(crate) fn tree_node_key(node: &TreeNode) -> SharedString {
	match node {
		TreeNode::File(f) if f.copied => {
			if let Some(id) = &f.file_id {
				return format!("copied:{id}").into();
			}
			format!("linked:{}", f.rel_path).into()
		}
		other => format!("linked:{}", other.rel_path()).into(),
	}
}

/// Collects every directory's `rel_path` in `nodes`.
pub(crate) fn all_dir_paths(nodes: &[TreeNode]) -> Vec<SharedString> {
	fn walk(nodes: &[TreeNode], out: &mut Vec<SharedString>) {
		for node in nodes {
			if let TreeNode::Dir(dir) = node {
				out.push(dir.rel_path.clone());
				walk(&dir.children, out);
			}
		}
	}
	let mut out = Vec::new();
	walk(nodes, &mut out);
	out
}

/// Flattens `nodes` into visible rows according to `expanded`, auto-expanding matching branches when filtering.
pub(crate) fn flatten_visible_tree(nodes: &[TreeNode], expanded: &HashSet<SharedString>, query: &str) -> Vec<FlatTreeRow> {
	let q = query.trim().to_lowercase();
	let filtered = if q.is_empty() { nodes.to_vec() } else { filter_tree(nodes, &q) };
	let mut rows = Vec::new();
	visit_tree(&filtered, 0, expanded, !q.is_empty(), &mut rows);
	rows
}

fn filter_tree(nodes: &[TreeNode], query: &str) -> Vec<TreeNode> {
	let mut out = Vec::new();
	for node in nodes {
		let self_match = node.name().to_lowercase().contains(query) || node.rel_path().to_lowercase().contains(query);
		match node {
			TreeNode::File(_) if self_match => out.push(node.clone()),
			TreeNode::File(_) => {}
			TreeNode::Dir(dir) if self_match => out.push(node.clone()),
			TreeNode::Dir(dir) => {
				let children = filter_tree(&dir.children, query);
				if !children.is_empty() {
					out.push(TreeNode::Dir(TreeDirNode { name: dir.name.clone(), rel_path: dir.rel_path.clone(), children }));
				}
			}
		}
	}
	out
}

fn visit_tree(nodes: &[TreeNode], depth: usize, expanded: &HashSet<SharedString>, auto_expand: bool, out: &mut Vec<FlatTreeRow>) {
	for node in nodes {
		let is_expanded = match node {
			TreeNode::Dir(dir) => auto_expand || expanded.contains(&dir.rel_path),
			TreeNode::File(_) => false,
		};
		out.push(FlatTreeRow { key: tree_node_key(node), node: node.clone(), depth, expanded: is_expanded });
		if let TreeNode::Dir(dir) = node
			&& is_expanded
		{
			visit_tree(&dir.children, depth + 1, expanded, auto_expand, out);
		}
	}
}

pub(crate) fn find_dir_node<'a>(nodes: &'a [TreeNode], rel_path: &str) -> Option<&'a TreeDirNode> {
	for node in nodes {
		if let TreeNode::Dir(dir) = node {
			if dir.rel_path.as_ref() == rel_path {
				return Some(dir);
			}
			if let Some(found) = find_dir_node(&dir.children, rel_path) {
				return Some(found);
			}
		}
	}
	None
}

pub(crate) fn find_file_node<'a>(nodes: &'a [TreeNode], rel_path: &str) -> Option<&'a TreeFileNode> {
	for node in nodes {
		match node {
			TreeNode::File(file) if file.rel_path.as_ref() == rel_path => return Some(file),
			TreeNode::Dir(dir) => {
				if let Some(found) = find_file_node(&dir.children, rel_path) {
					return Some(found);
				}
			}
			TreeNode::File(_) => {}
		}
	}
	None
}

pub(crate) fn full_path_for(linked_root: Option<&str>, rel_path: &str) -> String {
	let Some(root) = linked_root else { return rel_path.to_owned() };
	let sep = if root.contains('\\') && !root.contains('/') { '\\' } else { '/' };
	let root = root.trim_end_matches(['/', '\\']);
	let clean = rel_path.trim_matches('/');
	if clean.is_empty() {
		return root.to_owned();
	}
	let joined = if sep == '\\' { clean.replace('/', "\\") } else { clean.to_owned() };
	format!("{root}{sep}{joined}")
}

pub(crate) fn join_tree_path(parent: &str, name: &str) -> String {
	let clean_parent = parent.trim_matches('/');
	let clean_name = name.trim_matches('/');
	if clean_parent.is_empty() { clean_name.to_owned() } else { format!("{clean_parent}/{clean_name}") }
}

pub(crate) fn parent_of_path(rel_path: &str) -> String {
	let clean = rel_path.trim_matches('/');
	match clean.rfind('/') {
		Some(idx) => clean[..idx].to_owned(),
		None => String::new(),
	}
}

pub(crate) fn path_breadcrumbs(rel_path: &str) -> Vec<(String, String)> {
	let parts: Vec<&str> = rel_path.trim_matches('/').split('/').filter(|p| !p.is_empty()).collect();
	parts.iter().enumerate().map(|(i, label)| ((*label).to_owned(), parts[..=i].join("/"))).collect()
}

pub(crate) fn format_file_size(bytes: u64) -> String {
	if bytes < 1024 {
		return format!("{bytes} B");
	}
	let kb = bytes as f64 / 1024.0;
	if kb < 1024.0 {
		return if kb < 10.0 { format!("{kb:.1} KB") } else { format!("{} KB", kb.round() as u64) };
	}
	let mb = kb / 1024.0;
	if mb < 10.0 { format!("{mb:.1} MB") } else { format!("{} MB", mb.round() as u64) }
}

pub(crate) fn mention_text_for(rel_path: &str) -> String {
	format!("`{}`", rel_path.replace('`', ""))
}

/// Where `from_rel` lands when moved into folder `into` ("" for the linked folder), or None when it
/// would not move: into its own folder, onto itself or into a folder inside it.
pub(crate) fn moved_into(from_rel: &str, into: &str) -> Option<String> {
	let inside = into == from_rel || into.strip_prefix(from_rel).is_some_and(|rest| rest.starts_with('/'));
	let name = from_rel.rsplit('/').next().unwrap_or(from_rel);
	(!inside && parent_of_path(from_rel) != into).then(|| join_tree_path(into, name))
}

/// What a key does in the tree, as `onTreeKeyDown` in file-tree.tsx, as an index into the rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TreeKey {
	Select(usize),
	Toggle(usize),
	Rename(usize),
	CopyPath(usize),
}

/// The arrows walk the shown rows, right opens a folder or enters it, left closes it or goes to
/// its folder, Enter opens a folder or a file, F2 renames in a linked folder and ⌘C copies the
/// full path.
pub(crate) fn tree_key(rows: &[FlatTreeRow], selected: Option<&str>, key: &str, cmd: bool, renames: bool) -> Option<TreeKey> {
	let last = rows.len().checked_sub(1)?;
	let at = selected.and_then(|key| rows.iter().position(|row| row.key.as_ref() == key));
	let folder_of = |row: &FlatTreeRow| {
		let (parent, _) = row.node.rel_path().rsplit_once('/')?;
		rows.iter().position(|other| other.node.is_dir() && other.node.rel_path() == parent)
	};
	let copied = |row: &FlatTreeRow| matches!(&row.node, TreeNode::File(file) if file.copied);
	match (key, at) {
		("down", _) => Some(TreeKey::Select(at.map_or(0, |i| (i + 1).min(last)))),
		("up", _) => Some(TreeKey::Select(at.map_or(0, |i| i.saturating_sub(1)))),
		("right", Some(i)) if rows[i].node.is_dir() => match rows[i].expanded {
			false => Some(TreeKey::Toggle(i)),
			true => rows.get(i + 1).filter(|next| folder_of(next) == Some(i)).map(|_| TreeKey::Select(i + 1)),
		},
		("left", Some(i)) if rows[i].node.is_dir() && rows[i].expanded => Some(TreeKey::Toggle(i)),
		("left", Some(i)) => folder_of(&rows[i]).map(TreeKey::Select),
		("enter", Some(i)) => Some(if rows[i].node.is_dir() { TreeKey::Toggle(i) } else { TreeKey::Select(i) }),
		("f2", Some(i)) if renames && !copied(&rows[i]) => Some(TreeKey::Rename(i)),
		("c", Some(i)) if cmd => Some(TreeKey::CopyPath(i)),
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use gs_core::spaces::file_state::{FileKind, FileStatus};

	use super::*;

	#[test]
	fn tree_flattening_and_filtering_auto_expands_matching_branches() {
		let tree = vec![TreeNode::Dir(TreeDirNode {
			name: "Week 1".into(),
			rel_path: "Week 1".into(),
			children: vec![TreeNode::File(TreeFileNode {
				name: "bayes.md".into(),
				rel_path: "Week 1/bayes.md".into(),
				full_path: None,
				size: 2048,
				supported: true,
				copied: false,
				file_id: Some("f_1".into()),
				space_kind: Some(FileKind::Study),
				status: Some(FileStatus::Ready),
			})],
		})];
		assert_eq!(flatten_visible_tree(&tree, &HashSet::new(), "").len(), 1);
		assert_eq!(flatten_visible_tree(&tree, &HashSet::new(), "bayes").len(), 2);
		assert_eq!(format_file_size(1536), "1.5 KB");
		assert_eq!(mention_text_for("Week 1/bayes.md"), "`Week 1/bayes.md`");
	}

	#[test]
	fn the_keys_walk_open_and_leave_folders_rename_and_copy() {
		let file = |rel: &str, copied: bool| TreeNode::File(TreeFileNode { name: rel.into(), rel_path: rel.into(), full_path: None, size: 1, supported: true, copied, file_id: None, space_kind: None, status: None });
		let tree = vec![TreeNode::Dir(TreeDirNode { name: "Week 1".into(), rel_path: "Week 1".into(), children: vec![file("Week 1/bayes.md", false)] }), file("notes.md", false)];
		let open: HashSet<SharedString> = ["Week 1".into()].into();
		let shut = flatten_visible_tree(&tree, &HashSet::new(), "");
		let shown = flatten_visible_tree(&tree, &open, "");
		let key = |rows: &[FlatTreeRow], at: Option<usize>, key: &str| tree_key(rows, at.map(|i| rows[i].key.as_ref()), key, false, true);
		assert_eq!(key(&shut, None, "down"), Some(TreeKey::Select(0)), "down with nothing picked picks the first row");
		assert_eq!(key(&shut, Some(0), "right"), Some(TreeKey::Toggle(0)), "right opens a shut folder");
		assert_eq!(key(&shown, Some(0), "right"), Some(TreeKey::Select(1)), "right enters an open folder");
		assert_eq!(key(&shown, Some(1), "left"), Some(TreeKey::Select(0)), "left goes to the file's folder");
		assert_eq!(key(&shown, Some(0), "left"), Some(TreeKey::Toggle(0)), "left shuts an open folder");
		assert_eq!(key(&shown, Some(2), "down"), Some(TreeKey::Select(2)), "down stops at the last row");
		assert_eq!(key(&shown, Some(1), "enter"), Some(TreeKey::Select(1)));
		assert_eq!(key(&shown, Some(1), "f2"), Some(TreeKey::Rename(1)));
		assert_eq!(tree_key(&shown, Some(shown[1].key.as_ref()), "c", true, true), Some(TreeKey::CopyPath(1)));
		assert_eq!(tree_key(&shown, Some(shown[1].key.as_ref()), "f2", false, false), None, "no rename without a linked folder");
		let copied = flatten_visible_tree(&[file("slides.pdf", true)], &HashSet::new(), "");
		assert_eq!(key(&copied, Some(0), "f2"), None, "a file added to the space has no name to change");
	}

	#[test]
	fn a_row_moves_into_another_folder_but_not_into_itself_or_where_it_is() {
		assert_eq!(moved_into("Week 1/bayes.md", "Week 2").as_deref(), Some("Week 2/bayes.md"));
		assert_eq!(moved_into("Week 1/bayes.md", "").as_deref(), Some("bayes.md"), "onto the linked folder itself");
		assert_eq!(moved_into("Week 1/bayes.md", "Week 1"), None, "its own folder");
		assert_eq!(moved_into("Week 1", "Week 1/old"), None, "a folder inside itself");
		assert_eq!(moved_into("Week 1", "Week 10").as_deref(), Some("Week 10/Week 1"), "a folder whose name only starts the same");
	}
}
