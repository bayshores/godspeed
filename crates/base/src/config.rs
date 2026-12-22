//! Where things live, read from the environment once at start-up:
//!
//! - `LH_DATA_DIR`: every mutable record; unset, `data/` in the working directory.
//! - `HOME` (Windows: `USERPROFILE`): `os.homedir()`; `TMPDIR` (Windows: `TEMP`, then `TMP`):
//!   `os.tmpdir()`.
//! - `CLAUDE_CONFIG_DIR`, `CODEX_HOME`: Claude Code's and Codex's own folders; unset, `~/.claude`
//!   and `~/.codex`.
//! - The working directory holds what ships beside the server: `ui/`, `models/`, `pdfjs-dist/`.
//!
//! Stores and services take a `Paths` instead of reading globals, so tests give each one its own
//! folders.

use std::path::{Path, PathBuf};

/// The app version, read from package.json at build time.
pub const VERSION: &str = env!("GODSPEED_VERSION");

#[derive(Clone, Debug)]
pub struct Paths {
	pub data: PathBuf,
	/// One `<id>.json` per lesson, with `<id>/` beside it for files the learner sent.
	pub chats: PathBuf,
	/// The "No space" graph family.
	pub graph: PathBuf,
	/// One folder per space: `space.json`, `files/`, `graph/`, and an older godspeed's `cheat-sheets/`.
	pub spaces: PathBuf,
	pub settings_file: PathBuf,
	/// The learner's prompt overrides, mirroring the source layout.
	pub prompts_dir: PathBuf,
	pub home: PathBuf,
	/// Claude Code's own folder: its plugins, and its sessions under `projects/`.
	pub claude_folder: PathBuf,
	/// Codex's own folder, with its `config.toml`.
	pub codex_folder: PathBuf,
	/// The godspeed folder until the learner picks another: `~/godspeed`, or inside the data in a
	/// development build.
	pub default_agent_folder: PathBuf,
	pub tmp: PathBuf,
	/// The folder with `ui/`, `models/` and `pdfjs-dist/` (the working directory).
	pub resources: PathBuf,
}

/// Every file of one graph family (the "No space" graph or a space's `graph/`).
#[derive(Clone, Debug, PartialEq)]
pub struct GraphFiles {
	pub nodes: PathBuf,
	pub chains: PathBuf,
	pub sessions: PathBuf,
	pub coverage: PathBuf,
	pub sources: PathBuf,
	pub format: PathBuf,
	pub topics: PathBuf,
	pub layout: PathBuf,
}

impl GraphFiles {
	pub fn new(dir: &Path) -> GraphFiles {
		GraphFiles {
			nodes: dir.join("nodes.jsonl"),
			chains: dir.join("chains.jsonl"),
			sessions: dir.join("sessions.jsonl"),
			coverage: dir.join("coverage.jsonl"),
			sources: dir.join("sources.json"),
			format: dir.join("format.json"),
			topics: dir.join("topics.jsonl"),
			layout: dir.join("layout.json"),
		}
	}
}

/// `path.resolve(p)`: absolute and without `.` or `..` parts, symlinks left alone.
pub fn resolve(p: &Path) -> PathBuf {
	let base = if p.is_absolute() { PathBuf::new() } else { std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")) };
	let mut out = PathBuf::new();
	for part in base.join(p).components() {
		match part {
			std::path::Component::ParentDir => {
				out.pop();
			}
			std::path::Component::CurDir => {}
			other => out.push(other),
		}
	}
	out
}

/// `path.isAbsolute`: rooted, so `\x` counts on Windows and a drive letter alone does not.
pub fn is_absolute(path: &str) -> bool {
	Path::new(path).has_root()
}

/// An environment variable holding a path; unset or empty is `None`.
pub fn env_path(key: &str) -> Option<PathBuf> {
	std::env::var_os(key).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// `os.homedir()`: `HOME`, or `USERPROFILE` on Windows.
pub fn home_dir() -> PathBuf {
	env_path(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_else(|| PathBuf::from("/"))
}

/// `os.tmpdir()`: `TMPDIR` without a trailing slash, or `/tmp`; on Windows see `windows_tmp_dir`.
fn tmp_dir() -> PathBuf {
	if cfg!(windows) {
		return PathBuf::from(windows_tmp_dir(|key| env_path(key).map(|p| p.to_string_lossy().into_owned())));
	}
	env_path("TMPDIR").map_or_else(|| PathBuf::from("/tmp"), |p| PathBuf::from(p.to_string_lossy().trim_end_matches('/')))
}

/// Node's `os.tmpdir()` on Windows: `TEMP`, then `TMP`, then `%SystemRoot%\temp` (or `%windir%`),
/// with one trailing backslash dropped unless it follows a drive letter.
fn windows_tmp_dir(env: impl Fn(&str) -> Option<String>) -> String {
	let path = env("TEMP").or_else(|| env("TMP")).unwrap_or_else(|| format!(r"{}\temp", env("SystemRoot").or_else(|| env("windir")).unwrap_or_default()));
	match path.strip_suffix('\\') {
		Some(trimmed) if !path.ends_with(r":\") && path.len() > 1 => trimmed.to_owned(),
		_ => path,
	}
}

impl Paths {
	/// The server's paths from its environment.
	pub fn from_env() -> Paths {
		let resources = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
		let data = env_path("LH_DATA_DIR").map_or_else(|| resources.join("data"), |p| resolve(&p));
		let mut paths = Paths::new(data, home_dir(), tmp_dir(), resources);
		if let Some(folder) = env_path("CLAUDE_CONFIG_DIR") {
			paths.claude_folder = folder;
		}
		if let Some(folder) = env_path("CODEX_HOME") {
			paths.codex_folder = folder;
		}
		// A development build keeps its folder inside its own data, so its space list never syncs
		// over the installed app's ~/godspeed.
		if cfg!(debug_assertions) {
			paths.default_agent_folder = paths.data.join("godspeed-folder");
		}
		paths
	}

	pub fn new(data: PathBuf, home: PathBuf, tmp: PathBuf, resources: PathBuf) -> Paths {
		Paths {
			chats: data.join("chats"),
			graph: data.join("graph"),
			spaces: data.join("spaces"),
			settings_file: data.join("settings.json"),
			prompts_dir: data.join("prompts"),
			claude_folder: home.join(".claude"),
			codex_folder: home.join(".codex"),
			default_agent_folder: home.join("godspeed"),
			data,
			home,
			tmp,
			resources,
		}
	}

	/// The override file for a prompt segment path (validate the path first).
	pub fn prompt_override_file(&self, segment: &str) -> PathBuf {
		segment.split('/').fold(self.prompts_dir.clone(), |p, part| p.join(part))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn layout_matches_config_ts() {
		let p = Paths::new("/d".into(), "/h".into(), "/t".into(), "/r".into());
		assert_eq!(p.chats, Path::new("/d/chats"));
		assert_eq!(p.settings_file, Path::new("/d/settings.json"));
		assert_eq!(p.prompt_override_file("shared/10-voice.md"), Path::new("/d/prompts/shared/10-voice.md"));
		assert_eq!(GraphFiles::new(&p.graph).topics, Path::new("/d/graph/topics.jsonl"));
		let (messy, clean) = if cfg!(windows) { (r"C:\a\.\b\..\c", r"C:\a\c") } else { ("/a/./b/../c", "/a/c") };
		assert_eq!(resolve(Path::new(messy)), Path::new(clean));
		assert!(!VERSION.is_empty());
		assert_eq!(p.default_agent_folder, Path::new("/h/godspeed"));
	}

	#[test]
	#[cfg(windows)]
	fn a_rooted_path_without_a_drive_takes_the_current_drive() {
		let cwd = std::env::current_dir().unwrap();
		let drive = cwd.components().next().unwrap();
		let got = resolve(Path::new(r"\a\.\b\..\c"));
		assert_eq!(got.components().next().unwrap(), drive);
		assert!(got.ends_with(r"a\c"));
	}

	#[test]
	fn the_windows_temp_folder_is_read_like_node() {
		let tmp = |vars: &[(&str, &str)]| windows_tmp_dir(|key| vars.iter().find(|(k, _)| *k == key).map(|(_, v)| (*v).to_owned()));
		assert_eq!(tmp(&[("TMP", r"D:\tmp"), ("TEMP", r"C:\Temp\")]), r"C:\Temp");
		assert_eq!(tmp(&[("TMP", r"D:\tmp\\")]), r"D:\tmp\");
		assert_eq!(tmp(&[("TEMP", r"C:\")]), r"C:\");
		assert_eq!(tmp(&[("SystemRoot", r"C:\Windows"), ("windir", r"D:\Windows")]), r"C:\Windows\temp");
		assert_eq!(tmp(&[("windir", r"D:\Windows")]), r"D:\Windows\temp");
	}

	#[test]
	#[cfg(debug_assertions)]
	fn a_development_server_keeps_its_godspeed_folder_in_its_data() {
		let p = Paths::from_env();
		assert_eq!(p.default_agent_folder, p.data.join("godspeed-folder"));
	}
}
