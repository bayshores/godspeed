//! Shared folder-tree browsing, inline edit, and confirm-dialog state used by both `FilesPage`
//! and the global `FileTreeDrawerPage` so there is one owner for tree selection and confirm flow.

use std::collections::HashSet;

use gpui_kit::{AnyWindowHandle, App, ClipboardItem, Entity, SharedString, WeakEntity, Window};

use crate::later::update_later;
use crate::frame::{Frame, keep_later};
use crate::view_state::{kept_names, names_kept, tree_open_key};
use crate::kit::dialog;
use crate::kit::files_tab::model::FileConfirm;
use crate::kit::files_tab::tree_model::{all_dir_paths, find_dir_node, find_file_node, mention_text_for, moved_into};
use crate::kit::notice::NoticeSpec;
use crate::records::files::{SpaceTreeData, TreeNode};
use crate::records::files_ops::reveal_or_open_path;

/// What node is currently selected inside a folder tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SelectedNode {
	Dir(SharedString),
	File { rel_path: SharedString, copied_id: Option<SharedString> },
}

/// Active confirmation modal state shared by `FilesPage` and `FileTreeDrawerPage`.
pub(crate) struct ConfirmModal {
	pub(crate) change: FileConfirm,
	pub(crate) open: dialog::Open,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
}

/// Shared tree expansion, selection, inline edit, and confirmation modal state.
#[derive(Default)]
pub(crate) struct TreeBrowseState {
	pub(crate) selected: Option<SelectedNode>,
	pub(crate) expanded: HashSet<SharedString>,
	pub(crate) creating_in: Option<SharedString>,
	pub(crate) renaming: Option<SharedString>,
	pub(crate) confirm: Option<ConfirmModal>,
	/// Set for a new space until its kept open folders are read.
	unread: bool,
}

impl TreeBrowseState {
	pub(crate) fn reset_for_space(&mut self) {
		self.selected = None;
		self.expanded.clear();
		self.unread = true;
		self.creating_in = None;
		self.renaming = None;
		self.confirm = None;
	}

	pub(crate) fn selected_node(&self, tree: Option<&SpaceTreeData>) -> Option<TreeNode> {
		let tree = tree?;
		match self.selected.as_ref()? {
			SelectedNode::Dir(rel) => find_dir_node(&tree.tree, rel).cloned().map(TreeNode::Dir),
			SelectedNode::File { copied_id: Some(id), .. } => tree
				.copied_files
				.iter()
				.find(|n| matches!(n, TreeNode::File(f) if f.file_id.as_ref() == Some(id)))
				.cloned(),
			SelectedNode::File { rel_path, .. } => find_file_node(&tree.tree, rel_path).cloned().map(TreeNode::File),
		}
	}

	/// Opens the folders kept for `space`, once per new space. Run it when the tree loads, which
	/// runs outside the frame, so the frame can be read.
	pub(crate) fn read_kept(&mut self, frame: &WeakEntity<Frame>, space: &str, cx: &App) {
		if std::mem::take(&mut self.unread)
			&& let Some(frame) = frame.upgrade()
		{
			self.expanded = kept_names(frame.read(cx).view_state(), &tree_open_key(space)).into_iter().collect();
		}
	}

	/// Keeps the open folders of `space`, which the Files page and the drawer share.
	pub(crate) fn keep_open(&self, frame: &WeakEntity<Frame>, space: Option<&SharedString>, cx: &mut App) {
		if let Some(space) = space {
			keep_later(frame, tree_open_key(space), names_kept(&self.expanded), cx);
		}
	}

	/// Where a row dragged onto folder `into` moves to, opening that folder; none while an edit is
	/// out (`busy`) or when the move would go nowhere.
	pub(crate) fn begin_move(&mut self, (from_rel, into): (&str, SharedString), busy: bool, (frame, space): (&WeakEntity<Frame>, Option<&SharedString>), cx: &mut App) -> Option<String> {
		let dest = moved_into(from_rel, &into).filter(|_| !busy)?;
		if !into.is_empty() {
			self.expanded.insert(into);
			self.keep_open(frame, space, cx);
		}
		Some(dest)
	}

	pub(crate) fn toggle_dir(&mut self, rel_path: SharedString) {
		if !self.expanded.remove(&rel_path) {
			self.expanded.insert(rel_path);
		}
	}

	pub(crate) fn toggle_all_dirs(&mut self, tree: Option<&SpaceTreeData>) {
		let Some(tree) = tree else { return };
		let all = all_dir_paths(&tree.tree);
		if all.iter().any(|p| self.expanded.contains(p)) {
			self.expanded.clear();
		} else {
			self.expanded = all.into_iter().collect();
		}
	}

	pub(crate) fn cancel_edit(&mut self) {
		self.creating_in = None;
		self.renaming = None;
	}

	pub(crate) fn ask_confirm(&mut self, change: FileConfirm, window: &mut Window, cx: &mut App) {
		let back = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		self.confirm = Some(ConfirmModal { change, open: dialog::Open::new(back, window, cx), busy: false, error: None });
	}

	pub(crate) fn close_confirm(&mut self, window: &mut Window, cx: &mut App) {
		if let Some(modal) = &mut self.confirm
			&& !modal.busy
		{
			modal.open.close(window, cx);
		}
	}
}

/// Closes an entity's confirmation dialog on `window` via a deferred update so focus returns cleanly.
pub(crate) fn defer_close_confirm<T: 'static>(window: AnyWindowHandle, entity: Entity<T>, browse: fn(&mut T) -> &mut TreeBrowseState, cx: &mut App) {
	update_later(window, entity, cx, move |host, window, cx| {
		browse(host).close_confirm(window, cx);
		cx.notify();
	});
}

/// Copies `text` to the clipboard and posts a brief quiet notice on the frame.
pub(crate) fn copy_with_notice(frame: &WeakEntity<Frame>, text: String, label: &str, cx: &mut App) {
	cx.write_to_clipboard(ClipboardItem::new_string(text));
	let _ = frame.update(cx, |frame, cx| frame.notify_notice(NoticeSpec { space_color: None, words: label.to_owned().into(), error: false, undo: None }, cx));
}

/// Copies an `@rel_path` mention to the clipboard and posts a notice telling the learner.
pub(crate) fn mention_in_chat(frame: &WeakEntity<Frame>, rel_path: &str, cx: &mut App) {
	let mention = mention_text_for(rel_path);
	cx.write_to_clipboard(ClipboardItem::new_string(mention.clone()));
	let _ = frame.update(cx, |frame, cx| frame.notify_notice(NoticeSpec { space_color: None, words: format!("Copied {mention} to mention in chat").into(), error: false, undo: None }, cx));
}

/// Opens or reveals a path on disk, recording any error message in `error`.
pub(crate) fn launch_or_report(path: &str, reveal: bool, error: &mut Option<SharedString>) -> bool {
	if let Err(err) = reveal_or_open_path(path, reveal) {
		*error = Some(err.into());
		true
	} else {
		false
	}
}

/// Deterministic preview payload seeded by Mac headless layout checks.
#[cfg(all(test, target_os = "macos"))]
pub(crate) struct PreviewFixture {
	pub(crate) selected: SelectedNode,
	pub(crate) target: crate::records::files::PreviewTarget,
	pub(crate) data: crate::records::files::FilePreviewData,
	pub(crate) pdf_pages: std::collections::HashMap<(crate::records::files::PreviewTarget, usize), std::sync::Arc<[u8]>>,
}
