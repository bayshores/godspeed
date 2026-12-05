//! Safe auto-approval for a cheat sheet's background agent.
//!
//! Only read-only lookup commands, safe LaTeX/PDF build commands, and file reads or edits strictly
//! inside the cheat sheet's working folder are auto-allowed. Anything with shell metacharacters,
//! unapproved flags, path traversal, symlinks escaping the folder, or commands outside the exact
//! allowlist falls through to the learner's normal approval card.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use gs_engine::turn::job_session::Approve;
use gs_runtime::{Ask, Verdict};

use super::cheat_sheet_pdf::real_path;
use crate::App;
use crate::jobs::asks::{AskedOn, approve_on};

/// Wraps the sheet's normal approval prompt, auto-allowing safe LaTeX/PDF commands and file
/// operations strictly inside `folder`.
pub(super) fn approve_sheet(app: &Arc<App>, deadline_id: String, folder: PathBuf) -> Approve {
	let fallback = approve_on(app, AskedOn::Sheet(deadline_id));
	Arc::new(move |ask: Ask| {
		if should_auto_allow(&ask, &folder) {
			return Box::pin(std::future::ready(Verdict { allow: true, message: None }));
		}
		fallback(ask)
	})
}

/// True only when `ask` is a vetted, safe command or file tool strictly inside `folder`.
fn should_auto_allow(ask: &Ask, folder: &Path) -> bool {
	match ask {
		Ask::Tool { name, input } => match name.as_str() {
			"Bash" => {
				if input["run_in_background"].truthy() {
					return false;
				}
				input["command"].as_str().is_some_and(|cmd| is_safe_sheet_command(cmd, folder))
			}
			"Write" | "Edit" | "MultiEdit" => input["file_path"].as_str().is_some_and(|path| !is_blocked_write_file(path) && is_path_inside_folder(path, folder, false)),
			"Read" => input["file_path"].as_str().is_some_and(|path| is_path_inside_folder(path, folder, false)),
			_ => false,
		},
		Ask::Command { command, cwd, .. } => {
			let (Some(root), Some(real_cwd)) = (real_path(folder), real_path(Path::new(cwd))) else {
				return false;
			};
			real_cwd == root && is_safe_sheet_command(command, folder)
		}
		_ => false,
	}
}

/// Config files that TeX/latexmk can evaluate as code or policy overrides must never be
/// auto-written without learner approval.
fn is_blocked_write_file(raw: &str) -> bool {
	let Some(name) = Path::new(raw).file_name().and_then(|n| n.to_str()) else {
		return false;
	};
	matches!(name.to_ascii_lowercase().as_str(), ".latexmkrc" | "latexmkrc" | "texmf.cnf")
}

/// True if `folder` holds a local latexmk rc file (or cannot be read, failing closed).
fn has_latexmk_rc(folder: &Path) -> bool {
	let Some(root) = real_path(folder) else {
		return true;
	};
	let Ok(entries) = std::fs::read_dir(&root) else {
		return true;
	};
	for entry in entries {
		let Ok(entry) = entry else { return true };
		let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
		if matches!(name.as_str(), ".latexmkrc" | "latexmkrc") {
			return true;
		}
	}
	false
}

/// Rejects any shell metacharacter, control character, redirection, chaining, substitution, glob,
/// backslash escape, or tilde expansion before tokenization.
fn has_forbidden_shell_char(command: &str) -> bool {
	command.chars().any(|c| {
		c.is_control()
			|| matches!(c, ';' | '&' | '|' | '`' | '$' | '>' | '<' | '(' | ')' | '{' | '}' | '\\' | '!' | '#' | '*' | '?' | '[' | ']' | '~')
	})
}

/// Splits a metacharacter-free command line on ASCII spaces, respecting single and double quotes.
/// Returns None on unclosed quotes or an empty command.
fn split_words(command: &str) -> Option<Vec<String>> {
	let mut words = Vec::new();
	let mut current = String::new();
	let mut in_word = false;
	let mut quote: Option<char> = None;

	for ch in command.chars() {
		match quote {
			Some(q) if ch == q => quote = None,
			Some(_) => current.push(ch),
			None => match ch {
				'\'' | '"' => {
					quote = Some(ch);
					in_word = true;
				}
				' ' => {
					if in_word {
						words.push(std::mem::take(&mut current));
						in_word = false;
					}
				}
				_ => {
					current.push(ch);
					in_word = true;
				}
			},
		}
	}
	if quote.is_some() {
		return None;
	}
	if in_word {
		words.push(current);
	}
	(!words.is_empty()).then_some(words)
}

/// True when `raw` resolves strictly inside `folder` (or to `folder` itself when `allow_root` is
/// true). Rejects `..`, tilde paths, dangling symlinks, and symlinks pointing outside `folder`.
fn is_path_inside_folder(raw: &str, folder: &Path, allow_root: bool) -> bool {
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

/// True when `command` is a single allowlisted LaTeX/PDF/lookup command with only vetted flags
/// and paths strictly inside `folder`.
fn is_safe_sheet_command(command: &str, folder: &Path) -> bool {
	if command.trim().is_empty() || has_forbidden_shell_char(command) {
		return false;
	}
	let Some(tokens) = split_words(command) else {
		return false;
	};
	match tokens[0].as_str() {
		"pdflatex" | "xelatex" | "lualatex" => check_tex_engine(&tokens[1..], folder),
		"latexmk" => check_latexmk(&tokens[1..], folder),
		"tectonic" => check_tectonic(&tokens[1..], folder),
		"kpsewhich" => check_kpsewhich(&tokens[1..]),
		"which" => check_which(&tokens[1..]),
		"pdfinfo" => check_pdfinfo(&tokens[1..], folder),
		"pdftoppm" => check_pdftoppm(&tokens[1..], folder),
		_ => false,
	}
}

fn split_flag(token: &str) -> (&str, Option<&str>) {
	match token.split_once('=') {
		Some((flag, value)) => (flag, Some(value)),
		None => (token, None),
	}
}

fn take_val<'a>(inline: Option<&'a str>, iter: &mut std::slice::Iter<'a, String>) -> Option<&'a str> {
	inline.or_else(|| iter.next().map(String::as_str))
}

fn is_interaction_mode(v: &str) -> bool {
	matches!(v, "nonstopmode" | "batchmode" | "scrollmode" | "errorstopmode")
}

fn is_synctex_val(v: &str) -> bool {
	matches!(v, "0" | "1" | "-1")
}

fn is_uint(v: &str) -> bool {
	!v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) && v.parse::<u32>().is_ok()
}

fn is_safe_jobname(v: &str) -> bool {
	!v.is_empty() && !v.starts_with('.') && !v.starts_with('-') && !v.contains("..") && v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn is_safe_lookup_name(v: &str) -> bool {
	!v.is_empty() && !v.starts_with('.') && !v.starts_with('-') && !v.contains("..") && v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+'))
}

fn check_tex_engine(args: &[String], folder: &Path) -> bool {
	let mut iter = args.iter();
	let mut end_opts = false;
	let mut files = 0usize;
	let mut version_only = false;

	while let Some(arg) = iter.next() {
		if !end_opts && arg == "--" {
			end_opts = true;
			continue;
		}
		if !end_opts && arg.starts_with('-') {
			let (flag, inline) = split_flag(arg);
			match flag {
				"-halt-on-error" | "--halt-on-error" | "-file-line-error" | "--file-line-error" | "-no-file-line-error" | "--no-file-line-error" | "-no-shell-escape" | "--no-shell-escape" | "-draftmode" | "--draftmode" | "-recorder" | "--recorder" if inline.is_none() => {}
				"-version" | "--version" if inline.is_none() => version_only = true,
				"-interaction" | "--interaction" => {
					if !take_val(inline, &mut iter).is_some_and(is_interaction_mode) {
						return false;
					}
				}
				"-synctex" | "--synctex" => {
					if !take_val(inline, &mut iter).is_some_and(is_synctex_val) {
						return false;
					}
				}
				"-output-format" | "--output-format" => {
					if take_val(inline, &mut iter) != Some("pdf") {
						return false;
					}
				}
				"-output-directory" | "--output-directory" | "-aux-directory" | "--aux-directory" => {
					if !take_val(inline, &mut iter).is_some_and(|dir| is_path_inside_folder(dir, folder, true)) {
						return false;
					}
				}
				"-jobname" | "--jobname" => {
					if !take_val(inline, &mut iter).is_some_and(is_safe_jobname) {
						return false;
					}
				}
				_ => return false,
			}
		} else {
			if arg.starts_with('-') || !is_path_inside_folder(arg, folder, false) {
				return false;
			}
			files += 1;
		}
	}
	files >= 1 || version_only
}

fn check_latexmk(args: &[String], folder: &Path) -> bool {
	let mut iter = args.iter();
	let mut end_opts = false;
	let mut files = 0usize;
	let mut version_only = false;
	let mut clean_only = false;
	let mut norc = false;

	while let Some(arg) = iter.next() {
		if !end_opts && arg == "--" {
			end_opts = true;
			continue;
		}
		if !end_opts && arg.starts_with('-') {
			let (flag, inline) = split_flag(arg);
			match flag {
				"-pdf" | "-xelatex" | "-lualatex" | "-pdfxe" | "-pdflua" | "-quiet" | "-silent" | "-g" | "-gg" | "-f" | "-halt-on-error" | "-file-line-error" | "-no-shell-escape" if inline.is_none() => {}
				"-norc" if inline.is_none() => norc = true,
				"-c" | "-C" if inline.is_none() => clean_only = true,
				"-version" | "--version" | "-v" if inline.is_none() => version_only = true,
				"-interaction" | "--interaction" => {
					if !take_val(inline, &mut iter).is_some_and(is_interaction_mode) {
						return false;
					}
				}
				"-synctex" | "--synctex" => {
					if !take_val(inline, &mut iter).is_some_and(is_synctex_val) {
						return false;
					}
				}
				"-outdir" | "-output-directory" | "--output-directory" | "-auxdir" | "-aux-directory" | "--aux-directory" => {
					if !take_val(inline, &mut iter).is_some_and(|dir| is_path_inside_folder(dir, folder, true)) {
						return false;
					}
				}
				"-jobname" | "--jobname" => {
					if !take_val(inline, &mut iter).is_some_and(is_safe_jobname) {
						return false;
					}
				}
				_ => return false,
			}
		} else {
			if arg.starts_with('-') || !is_path_inside_folder(arg, folder, false) {
				return false;
			}
			files += 1;
		}
	}
	if !norc && has_latexmk_rc(folder) {
		return false;
	}
	files >= 1 || version_only || clean_only
}

fn check_tectonic(args: &[String], folder: &Path) -> bool {
	let mut iter = args.iter();
	let mut end_opts = false;
	let mut files = 0usize;
	let mut version_only = false;

	while let Some(arg) = iter.next() {
		if !end_opts && arg == "--" {
			end_opts = true;
			continue;
		}
		if !end_opts && arg.starts_with('-') {
			let (flag, inline) = split_flag(arg);
			match flag {
				"-k" | "--keep-logs" | "--keep-intermediates" | "--synctex" | "-p" | "--print" | "-C" | "--only-cached" if inline.is_none() => {}
				"-V" | "--version" if inline.is_none() => version_only = true,
				"-o" | "--outdir" => {
					if !take_val(inline, &mut iter).is_some_and(|dir| is_path_inside_folder(dir, folder, true)) {
						return false;
					}
				}
				"-r" | "--reruns" => {
					if !take_val(inline, &mut iter).is_some_and(|n| n.parse::<u32>().is_ok_and(|k| k <= 20)) {
						return false;
					}
				}
				"--chatter" => {
					if !take_val(inline, &mut iter).is_some_and(|v| matches!(v, "default" | "minimal")) {
						return false;
					}
				}
				"--outfmt" => {
					if take_val(inline, &mut iter) != Some("pdf") {
						return false;
					}
				}
				_ => return false,
			}
		} else {
			if arg.starts_with('-') || !is_path_inside_folder(arg, folder, false) {
				return false;
			}
			files += 1;
		}
	}
	files >= 1 || version_only
}

fn check_kpsewhich(args: &[String]) -> bool {
	let mut iter = args.iter();
	let mut names = 0usize;
	let mut version_only = false;

	while let Some(arg) = iter.next() {
		if arg.starts_with('-') {
			let (flag, inline) = split_flag(arg);
			match flag {
				"-all" if inline.is_none() => {}
				"-version" | "--version" if inline.is_none() => version_only = true,
				"-format" => {
					let ok = take_val(inline, &mut iter).is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-' | b'_')));
					if !ok {
						return false;
					}
				}
				_ => return false,
			}
		} else {
			if !is_safe_lookup_name(arg) {
				return false;
			}
			names += 1;
		}
	}
	names >= 1 || version_only
}

fn check_which(args: &[String]) -> bool {
	let mut names = 0usize;
	for arg in args {
		if arg.starts_with('-') {
			if !matches!(arg.as_str(), "-a" | "-s") {
				return false;
			}
		} else {
			if !is_safe_lookup_name(arg) {
				return false;
			}
			names += 1;
		}
	}
	names >= 1
}

fn check_pdfinfo(args: &[String], folder: &Path) -> bool {
	let mut iter = args.iter();
	let mut files = 0usize;
	let mut version_only = false;

	while let Some(arg) = iter.next() {
		if arg.starts_with('-') {
			match arg.as_str() {
				"-box" | "-meta" | "-rawdates" | "-isodates" => {}
				"-v" | "-version" | "--version" => version_only = true,
				"-f" | "-l" => {
					if !iter.next().is_some_and(|v| is_uint(v)) {
						return false;
					}
				}
				_ => return false,
			}
		} else {
			if !is_path_inside_folder(arg, folder, false) {
				return false;
			}
			files += 1;
		}
	}
	(files == 1 && !version_only) || (version_only && files == 0)
}

fn check_pdftoppm(args: &[String], folder: &Path) -> bool {
	let mut iter = args.iter();
	let mut files = 0usize;
	let mut version_only = false;

	while let Some(arg) = iter.next() {
		if arg.starts_with('-') {
			match arg.as_str() {
				"-png" | "-jpeg" | "-tiff" | "-gray" | "-mono" | "-singlefile" | "-cropbox" | "-hide-annotations" => {}
				"-v" | "--version" => version_only = true,
				"-r" | "-rx" | "-ry" | "-f" | "-l" | "-scale-to" | "-scale-to-x" | "-scale-to-y" | "-x" | "-y" | "-W" | "-H" => {
					if !iter.next().is_some_and(|v| is_uint(v)) {
						return false;
					}
				}
				"-aa" | "-aaVector" => {
					if !iter.next().is_some_and(|v| matches!(v.as_str(), "yes" | "no")) {
						return false;
					}
				}
				_ => return false,
			}
		} else {
			if !is_path_inside_folder(arg, folder, false) {
				return false;
			}
			files += 1;
		}
	}
	((1..=2).contains(&files) && !version_only) || (version_only && files == 0)
}

#[cfg(test)]
#[path = "approve_tests.rs"]
mod tests;
