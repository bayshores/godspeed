//! Whether a path an agent names lands inside a folder, with links followed: the one rule behind
//! every file an agent reads or changes without asking.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use gs_base::fsx;

/// `fs.realpathSync`: links resolved, without Windows' long-path prefix.
pub(crate) fn real_path(path: &Path) -> Option<PathBuf> {
	std::fs::canonicalize(path).ok().map(fsx::without_long_prefix)
}

/// True when `raw` resolves strictly inside `folder` (or to `folder` itself when `allow_root` is
/// true). Rejects `..`, tilde paths, dangling symlinks, and symlinks pointing outside `folder`.
pub(crate) fn is_path_inside_folder(raw: &str, folder: &Path, allow_root: bool) -> bool {
	if raw.is_empty() || raw.contains('\0') || raw.starts_with('~') {
		return false;
	}
	if raw.split(['/', '\\']).any(|seg| seg == "..") {
		return false;
	}
	let Some(root) = real_path(folder) else {
		return false;
	};
	let path = Path::new(raw);
	let mut candidate = if path.is_absolute() { PathBuf::new() } else { root.clone() };
	for component in path.components() {
		match component {
			Component::ParentDir => return false,
			Component::CurDir => {}
			Component::Prefix(p) => {
				if !path.is_absolute() {
					return false;
				}
				candidate.push(p.as_os_str());
			}
			Component::RootDir => candidate.push(component.as_os_str()),
			Component::Normal(part) => candidate.push(part),
		}
	}

	let mut cur = candidate;
	let mut tail: Vec<OsString> = Vec::new();
	let real_ancestor = loop {
		match std::fs::symlink_metadata(&cur) {
			Ok(meta) => {
				let Some(real) = real_path(&cur) else {
					// Dangling symlink or unreadable path: never auto-allow.
					return false;
				};
				if meta.file_type().is_symlink() && real != root && !real.starts_with(&root) {
					return false;
				}
				break real;
			}
			Err(err) if err.kind() == ErrorKind::NotFound => {
				let Some(name) = cur.file_name() else { return false };
				tail.push(name.to_os_string());
				let Some(parent) = cur.parent() else { return false };
				cur = parent.to_path_buf();
			}
			Err(_) => return false,
		}
	};

	if real_ancestor != root && !real_ancestor.starts_with(&root) {
		return false;
	}
	if !allow_root && real_ancestor == root && tail.is_empty() {
		return false;
	}
	true
}
