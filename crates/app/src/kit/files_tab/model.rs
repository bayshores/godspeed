//! Pure helpers shared by the Quick File Tree drawer (`⌘B`), Space Files column, and OS file reveal labels.

use std::collections::HashMap;

use gpui_kit::SharedString;
use gs_core::spaces::file_state::FileKind;
use gs_core::spaces::new_files::is_recent;

use crate::records::files::{FileCoverage, SpaceFile};

/// Saved Quick File Tree drawer width key in `view_state`.
pub(crate) const DRAWER_WIDTH_KEY: &str = "file-tree";

/// A file-tree change that asks the learner to confirm first.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FileConfirm {
	TrashTree { name: SharedString, rel_path: SharedString, is_dir: bool, supported: bool },
}

/// Words for a confirmation dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConfirmCopy {
	pub(crate) title: SharedString,
	pub(crate) body: SharedString,
	pub(crate) action: SharedString,
	pub(crate) danger: bool,
}

/// The computer's file browser by name, for "Show in ..." labels.
pub(crate) fn file_browser_name() -> &'static str {
	if cfg!(target_os = "macos") {
		"Finder"
	} else if cfg!(target_os = "windows") {
		"File Explorer"
	} else {
		"Files"
	}
}

pub(crate) fn kind_title(kind: FileKind) -> &'static str {
	match kind {
		FileKind::Study => "Study material",
		FileKind::Info => "Space info",
	}
}

/// Uppercase extension badge ("PDF", "MD"), or empty when there is no short extension.
pub(crate) fn file_type(name: &str) -> String {
	let Some(ext) = name.rsplit_once('.').map(|(_, ext)| ext) else { return String::new() };
	if (1..=4).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
		ext.to_ascii_uppercase()
	} else {
		String::new()
	}
}

/// Confirmation dialog copy for moving a file or folder to Trash from the Quick File Tree drawer.
pub(crate) fn confirm_copy(change: &FileConfirm, _space_name: &str, _files: &[SpaceFile], _coverage: &HashMap<SharedString, FileCoverage>) -> ConfirmCopy {
	match change {
		FileConfirm::TrashTree { name, is_dir, supported, .. } => {
			let body = if *is_dir {
				"This folder and everything inside it move to your Trash, and any tracked study files inside leave this space. You can restore them from Trash later.".to_owned()
			} else if *supported {
				"This file moves to your Trash and leaves this space along with its facts. You can restore it from Trash later.".to_owned()
			} else {
				"This file moves to your Trash. You can restore it from Trash later.".to_owned()
			};
			ConfirmCopy { title: format!("Move {name} to Trash?").into(), body: body.into(), action: "Move to Trash".into(), danger: true }
		}
	}
}

/// True when a file arrived via a later linked-folder scan in the last few days.
pub(crate) fn is_new_folder_file(file: &SpaceFile, now_ms: i64) -> bool {
	file.found_by_scan && is_recent(Some(&file.added_at), now_ms)
}
