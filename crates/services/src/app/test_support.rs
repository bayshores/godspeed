//! A scratch folder and a small `App` on it, for this module's unit tests.

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::config::Paths;
use gs_base::ids;
use gs_json::json;
use gs_shell_rpc::{ShellLink, ToShell};
use gs_store::graph::Ledger;
use tokio::sync::mpsc;

use crate::App;
use crate::spaces::source_id_for;

/// A new folder under the system temp folder, removed when dropped.
pub struct Scratch(PathBuf);

impl Deref for Scratch {
	type Target = Path;
	fn deref(&self) -> &Path {
		&self.0
	}
}

impl Drop for Scratch {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.0);
	}
}

pub fn scratch_dir(label: &str) -> Scratch {
	let dir = std::env::temp_dir().join(format!("gs-app-{label}-{}", ids::uuid()));
	std::fs::create_dir_all(&dir).expect("the temp folder is writable");
	Scratch(dir)
}

/// Makes a folder read-only, so nothing can be saved in it, or writable again.
#[cfg(unix)]
pub fn set_writable(dir: &Path, writable: bool) {
	use std::os::unix::fs::PermissionsExt;
	std::fs::set_permissions(dir, std::fs::Permissions::from_mode(if writable { 0o755 } else { 0o555 })).expect("the scratch folder's mode can change");
}

/// Gives the space's file one fact in the space's graph. Returns the graph's folder.
pub fn give_fact(app: &App, space_id: &str, file_id: &str) -> PathBuf {
	let fact = json!({ "id": format!("n_{file_id}"), "name": "Set", "statement": "A set holds members.", "aliases": [], "createdAt": "2030-01-01T00:00:00.000Z", "provenance": [{ "chatId": source_id_for(space_id, file_id), "messageId": "" }] });
	app.stores.graphs.append(Some(space_id), Ledger::Nodes, &fact).expect("the scratch folder is writable");
	app.paths.spaces.join(space_id).join("graph")
}

/// An `App` whose data, home, tmp and resources folders are `root`'s `data`, `home`, `tmp` and
/// `res`.
pub fn test_app(root: &Path) -> Arc<App> {
	app_on(root, None)
}

/// A `test_app` with a desktop shell: the receiver gets each typed message the services send it.
pub fn test_app_with_shell(root: &Path) -> (Arc<App>, mpsc::UnboundedReceiver<ToShell>) {
	let (link, rx) = ShellLink::channel();
	(app_on(root, Some(link)), rx)
}

/// A `test_app` that opens real PDFs. None on a machine without the pdfium library.
pub fn pdfium_app(root: &Path) -> Option<Arc<App>> {
	Some(app_with(root, gs_pdf::test_support::pdfium_dir()?, None))
}

fn app_on(root: &Path, shell: Option<ShellLink>) -> Arc<App> {
	app_with(root, root.join("res"), shell)
}

fn app_with(root: &Path, res: PathBuf, shell: Option<ShellLink>) -> Arc<App> {
	for name in ["data", "home", "tmp", "res"] {
		std::fs::create_dir_all(root.join(name)).expect("the scratch folder is writable");
	}
	App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), res), shell)
}

/// The folder the search model loads from: the repo root (which holds `models/`), or on Linux a
/// scratch folder symlinking `models/` and `.stage/libonnxruntime.so`.
#[cfg(not(target_os = "linux"))]
pub fn search_resources(_root: &Path, repo: &Path) -> PathBuf {
	repo.to_owned()
}

/// The folder the search model loads from: on Linux, links `models/` and `.stage/libonnxruntime.so`.
#[cfg(target_os = "linux")]
pub fn search_resources(root: &Path, repo: &Path) -> PathBuf {
	use std::os::unix::fs::symlink;
	std::fs::create_dir_all(root.join("res")).expect("the scratch res folder is writable");
	symlink(repo.join("models"), root.join("res/models")).expect("models symlink succeeds");
	symlink(repo.join(".stage/libonnxruntime.so"), root.join("res/libonnxruntime.so")).expect("onnx symlink succeeds");
	root.join("res")
}
