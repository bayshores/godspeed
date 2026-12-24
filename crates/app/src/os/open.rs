//! Safe OS openers for the learner: revealing a path in the system file browser, opening a
//! folder or PDF in its default app, opening a note in Obsidian, and opening `http:`/`https:`
//! links in the default browser. Nothing here can launch an executable or macOS package bundle,
//! apart from `open_bundle`, which is for godspeed's own app.

use std::path::{Path, PathBuf};
use std::process::Command;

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

/// True when `ext` (lowercased) is a macOS package extension whose folder launches or installs
/// when opened directly instead of revealing in Finder.
fn is_package_extension(ext: &str) -> bool {
	matches!(
		ext,
		"app" | "appex" | "bundle" | "framework" | "kext" | "mdimporter" | "mpkg" | "pkg" | "plugin" | "prefpane" | "qlgenerator" | "saver" | "workflow" | "xpc"
	)
}

/// True when `folder` looks like a macOS package bundle by its final path component's extension.
pub(crate) fn is_bundle_folder(folder: &Path) -> bool {
	folder
		.extension()
		.and_then(|ext| ext.to_str())
		.is_some_and(|ext| is_package_extension(&ext.to_ascii_lowercase()))
}

/// Builds the `obsidian://open?path=...` URI with strict `%XX` encoding (`/` -> `%2F`, space -> `%20`).
pub(crate) fn obsidian_open_uri(path: &str) -> String {
	let mut uri = String::with_capacity(21 + path.len() * 2);
	uri.push_str("obsidian://open?path=");
	for b in path.bytes() {
		if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
			uri.push(char::from(b));
		} else {
			use std::fmt::Write as _;
			let _ = write!(uri, "%{b:02X}");
		}
	}
	uri
}

/// True when `url` starts with an `http://` or `https://` scheme (case-insensitive).
pub(crate) fn is_http_url(url: &str) -> bool {
	let trimmed = url.trim();
	trimmed
		.split_once("://")
		.is_some_and(|(scheme, rest)| !rest.is_empty() && (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")))
}

/// Shows an absolute, existing path selected in the system file browser; relative or missing
/// paths are a quiet no-op.
pub(crate) fn show_in_folder(target: &str) -> Result<(), String> {
	let path = Path::new(target);
	if !path.is_absolute() || std::fs::metadata(path).is_err() {
		return Ok(());
	}
	reveal_existing(path)
}

/// Opens a folder or `.pdf` file in its default viewer. Resolves symlinks first; macOS package
/// bundles are revealed instead of launched; all other file types are a quiet no-op.
pub(crate) fn open_path(target: &str) -> Result<(), String> {
	if !Path::new(target).is_absolute() {
		return Ok(());
	}
	let Some(real) = gs_base::fsx::real_path(Path::new(target)) else {
		return Ok(());
	};
	if real.is_dir() && is_bundle_folder(&real) {
		reveal_existing(&real)
	} else if real.is_dir() || (real.is_file() && real.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))) {
		launch_target(&real)
	} else {
		Ok(())
	}
}

/// Opens an absolute, existing note path in Obsidian via `obsidian://open?path=...`.
pub(crate) fn open_in_obsidian(target: &str) -> Result<(), String> {
	let path = Path::new(target);
	if !path.is_absolute() || std::fs::metadata(path).is_err() {
		return Ok(());
	}
	launch_url(&obsidian_open_uri(target))
}

/// Opens an `http:` or `https:` URL in the system browser, refusing every other scheme.
pub(crate) fn open_external_url(url: &str) -> Result<(), String> {
	let trimmed = url.trim();
	if !is_http_url(trimmed) {
		return Err("Only http and https links can be opened.".to_owned());
	}
	// All in plain ASCII: `rundll32` loses the letters the system's own code page lacks.
	let address = reqwest::Url::parse(trimmed).map_err(|err| format!("This link can't be opened: {err}."))?;
	launch_url(address.as_str())
}

/// `path` in double quotes, as a raw argument for Explorer, which splits an unquoted path at a
/// comma. Rejects embedded double quotes.
#[cfg(any(test, target_os = "windows"))]
fn explorer_path_arg(path: &Path) -> Result<String, String> {
	let raw = path.to_string_lossy();
	if raw.contains('"') {
		return Err("File Explorer can't open a path with a double quote in it.".to_owned());
	}
	Ok(format!("\"{raw}\""))
}

/// Formats Explorer's `/select,"<path>"` raw argument so paths containing spaces are quoted after
/// the `/select,` switch rather than around it.
#[cfg(any(test, target_os = "windows"))]
fn explorer_select_arg(path: &Path) -> Result<String, String> {
	Ok(format!("/select,{}", explorer_path_arg(path)?))
}

fn reveal_existing(path: &Path) -> Result<(), String> {
	// Put together again from its parts, as Explorer selects no path with a forward slash in it.
	let clean: PathBuf = gs_base::fsx::without_long_prefix(path.to_path_buf()).components().collect();
	#[cfg(target_os = "macos")]
	let spawned = start(Command::new("open").arg("-R").arg(&clean));
	#[cfg(target_os = "windows")]
	let spawned = {
		use std::os::windows::process::CommandExt as _;
		let arg = explorer_select_arg(&clean)?;
		start(Command::new("explorer").raw_arg(arg))
	};
	#[cfg(all(unix, not(target_os = "macos")))]
	let spawned = start(Command::new("xdg-open").arg(clean.parent().unwrap_or(&clean)));
	spawned.map_err(|err| format!("Couldn't reveal file: {err}"))
}

fn launch_target(path: &Path) -> Result<(), String> {
	#[cfg(target_os = "macos")]
	let spawned = start(Command::new("open").arg(path));
	#[cfg(target_os = "windows")]
	let spawned = {
		use std::os::windows::process::CommandExt as _;
		// Not `rundll32` as for a link: it loses the letters the system's own code page lacks.
		start(Command::new("explorer").raw_arg(explorer_path_arg(path)?))
	};
	#[cfg(all(unix, not(target_os = "macos")))]
	let spawned = start(Command::new("xdg-open").arg(path));
	spawned.map_err(|err| format!("Couldn't open path: {err}"))
}

fn launch_url(url: &str) -> Result<(), String> {
	#[cfg(target_os = "macos")]
	let spawned = start(Command::new("open").arg(url));
	#[cfg(target_os = "windows")]
	let spawned = start(Command::new("rundll32").arg("url.dll,FileProtocolHandler").arg(url));
	#[cfg(all(unix, not(target_os = "macos")))]
	let spawned = start(Command::new("xdg-open").arg(url));
	spawned.map_err(|err| format!("Couldn't open link: {err}"))
}

/// Opens godspeed's own app in `bundle`, `how` as `open`'s own flags say, and tells whether the Mac
/// could. Only a start of the program reaches it, so no test does.
#[cfg(target_os = "macos")]
pub(crate) fn open_bundle(bundle: &Path, how: &[&str]) -> bool {
	use std::process::Stdio;
	let mut open = Command::new("/usr/bin/open");
	open.args(how).arg(bundle).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
	open.status().is_ok_and(|status| status.success())
}

/// Hands `command` to the system. On Linux the browser or file manager it opens must not load the
/// libraries an AppImage brought for the app.
fn start(command: &mut Command) -> std::io::Result<()> {
	#[cfg(target_os = "linux")]
	command.env_clear().envs(gs_base::child_env::program_vars(std::env::vars_os(), std::env::consts::OS));
	spawn(command)
}

/// Under tests nothing starts, so no browser tab, Finder window or file opens on the machine
/// running them: the command is kept for the checks to read instead.
#[cfg(not(test))]
fn spawn(command: &mut Command) -> std::io::Result<()> {
	command.spawn().map(|_| ())
}

#[cfg(test)]
fn spawn(command: &mut Command) -> std::io::Result<()> {
	STARTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(format!("{command:?}"));
	Ok(())
}

#[cfg(test)]
static STARTED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// What the tests so far asked the system to start, each as its command line.
#[cfg(test)]
pub(crate) fn started() -> Vec<String> {
	STARTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn detects_all_fourteen_macos_package_extensions_and_ignores_plain_folders() {
		for ext in ["app", "appex", "bundle", "framework", "kext", "mdimporter", "mpkg", "pkg", "plugin", "prefpane", "qlgenerator", "saver", "workflow", "xpc"] {
			let lower = format!("/tmp/Thing.{ext}");
			let upper = format!("/tmp/Thing.{}", ext.to_ascii_uppercase());
			assert!(is_bundle_folder(Path::new(&lower)), "{lower}");
			assert!(is_bundle_folder(Path::new(&upper)), "{upper}");
		}
		for plain in ["/Users/me/CSE 21", "/Users/me/notes.app.d", "/Users/me/app", "/Users/me/Foo.app/Contents"] {
			assert!(!is_bundle_folder(Path::new(plain)), "{plain}");
		}
	}

	#[test]
	fn encodes_obsidian_uris_with_strict_percent_escapes() {
		assert_eq!(
			obsidian_open_uri("/Users/me/My Vault/CSE 21/Big-O.md"),
			"obsidian://open?path=%2FUsers%2Fme%2FMy%20Vault%2FCSE%2021%2FBig-O.md"
		);
		assert_eq!(
			obsidian_open_uri("/v/Fourier & Laplace é.md"),
			"obsidian://open?path=%2Fv%2FFourier%20%26%20Laplace%20%C3%A9.md"
		);
	}

	#[test]
	fn a_link_opened_under_tests_is_kept_not_started() {
		open_external_url("https://learnatgodspeed.com/kept").unwrap();
		assert!(started().iter().any(|line| line.contains("https://learnatgodspeed.com/kept")), "{:?}", started());
	}

	#[test]
	fn an_address_in_other_letters_is_opened_in_plain_ones() {
		open_external_url("https://ja.wikipedia.org/wiki/光合成").unwrap();
		assert!(started().iter().any(|line| line.contains("https://ja.wikipedia.org/wiki/%E5%85%89%E5%90%88%E6%88%90")), "{:?}", started());
	}

	#[cfg(target_os = "linux")]
	#[test]
	fn what_opens_a_link_gets_only_the_environment_chosen_for_it() {
		open_external_url("https://learnatgodspeed.com/environment").unwrap();
		let opened = started().into_iter().find(|line| line.contains("https://learnatgodspeed.com/environment")).unwrap();
		assert!(opened.starts_with("env -i "), "the app's whole environment was passed on");
	}

	#[test]
	fn external_url_allowlists_http_and_https_only() {
		assert!(is_http_url("https://github.com/bayshores/godspeed/issues/new"));
		assert!(is_http_url("http://example.com/a"));
		assert!(is_http_url("HTTPS://learnatgodspeed.com"));
		for blocked in ["file:///etc/passwd", "javascript:alert(1)", "obsidian://open?path=/x", "mailto:a@b.com", "https://", ""] {
			assert!(!is_http_url(blocked), "{blocked}");
			assert!(open_external_url(blocked).is_err(), "{blocked}");
		}
	}

	#[test]
	fn missing_relative_and_non_pdf_paths_do_nothing() {
		assert_eq!(open_path("relative/dir"), Ok(()));
		assert_eq!(open_path("/gs-app-open-nowhere-missing"), Ok(()));
		assert_eq!(show_in_folder("relative/file"), Ok(()));
		assert_eq!(show_in_folder("/gs-app-open-nowhere-missing/gone.pdf"), Ok(()));
		assert_eq!(open_in_obsidian("relative/note.md"), Ok(()));
		assert_eq!(open_in_obsidian("/gs-app-open-nowhere-missing/note.md"), Ok(()));

		let dir = std::env::temp_dir().join(format!("gs-app-open-test-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&dir);
		std::fs::create_dir_all(&dir).unwrap();
		let note = dir.join("script.sh");
		gs_base::fsx::write_text_atomic(&note, "echo hi").unwrap();
		assert_eq!(open_path(note.to_str().unwrap()), Ok(()));
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[cfg(target_os = "windows")]
	#[test]
	fn a_folder_named_in_any_letters_is_opened_by_explorer() {
		let dir = std::env::temp_dir().join(format!("gs-app-open-\u{7dda}\u{5f62}, {}", std::process::id()));
		std::fs::create_dir_all(&dir).unwrap();
		let real = gs_base::fsx::real_path(&dir).unwrap();
		let opened = open_path(dir.to_str().unwrap());
		let _ = std::fs::remove_dir_all(&dir);
		assert_eq!(opened, Ok(()));
		let line = format!("\"explorer\" \"{}\"", real.display());
		assert!(started().contains(&line), "{line} is not in {:?}", started());
	}

	#[cfg(target_os = "windows")]
	#[test]
	fn a_note_in_a_folder_is_selected_whichever_slash_its_path_has() {
		let dir = std::env::temp_dir().join(format!("gs-app-reveal-{}", std::process::id()));
		std::fs::create_dir_all(&dir).unwrap();
		gs_base::fsx::write_text_atomic(&dir.join("Note.md"), "a").unwrap();
		let shown = show_in_folder(&format!("{}/Note.md", dir.display()));
		let _ = std::fs::remove_dir_all(&dir);
		assert_eq!(shown, Ok(()));
		let line = format!("\"explorer\" /select,\"{}\"", dir.join("Note.md").display());
		assert!(started().contains(&line), "{line} is not in {:?}", started());
	}

	#[test]
	fn explorer_path_arg_keeps_every_letter_and_quotes_commas_and_spaces() {
		assert_eq!(explorer_path_arg(Path::new("C:\\\u{7dda}\u{5f62}\\week 1, 2.pdf")).unwrap(), "\"C:\\\u{7dda}\u{5f62}\\week 1, 2.pdf\"");
		assert!(explorer_path_arg(Path::new(r#"C:\bad"file.pdf"#)).is_err());
	}

	#[test]
	fn explorer_select_arg_quotes_spaces_and_rejects_embedded_quotes() {
		assert_eq!(
			explorer_select_arg(Path::new(r"C:\Users\me\My File.pdf")).unwrap(),
			r#"/select,"C:\Users\me\My File.pdf""#
		);
		assert!(explorer_select_arg(Path::new(r#"C:\Users\me\bad"file.pdf"#)).is_err());
	}
}
