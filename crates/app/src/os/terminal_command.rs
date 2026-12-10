//! The terminal command: a link named `godspeed` on the learner's command path that runs this
//! app, so `godspeed chat` works in any terminal. A Linux package already puts the app itself
//! there. Elsewhere Settings' Install makes the link in `~/.local/bin`, which takes no password.

use std::path::{Path, PathBuf};

use gs_base::config::env_path;
use gs_core::spaces::agent_folder::short_folder;

use crate::updater::verify::{DEB_BINARY, installed_from_deb};

/// What the learner types to chat in a terminal.
pub(crate) const CHAT_COMMAND: &str = "godspeed chat";
/// The file name of the link, which is the command's first word.
const LINK_NAME: &str = "godspeed";

/// Where the terminal command is, as Settings shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CommandState {
	/// Not offered: on Windows, and in a build run from the repo, whose link would point into a
	/// build folder.
	Unavailable,
	Missing,
	/// The folder that holds it, as the learner reads it (`~/.local/bin`).
	In(String),
}

/// The state of the command for the learner whose home is `home`.
pub(crate) fn state(home: &Path) -> CommandState {
	match program() {
		Some(program) if cfg!(unix) => state_of(&program, home, installed_from_deb()),
		_ => CommandState::Unavailable,
	}
}

/// Makes the command a link to this app in `~/.local/bin`, replacing a link left by an app that
/// has moved.
pub(crate) fn install(home: &Path) -> Result<CommandState, String> {
	let program = program().ok_or("This build of godspeed has no terminal command.")?;
	install_link(&program, home)
}

/// The program the command runs: the AppImage when the app runs from one (its own program sits in
/// a mount that goes away), else this program. None in a build run from the repo.
fn program() -> Option<PathBuf> {
	crate::start::packaged_resources()?;
	env_path("APPIMAGE").or_else(|| std::env::current_exe().ok()).and_then(|program| program.canonicalize().ok())
}

fn link_dir(home: &Path) -> PathBuf {
	home.join(".local").join("bin")
}

/// `from_package`: the Linux package installed this app, which put it on the command path.
fn state_of(program: &Path, home: &Path, from_package: bool) -> CommandState {
	let shown = |dir: &Path| CommandState::In(short_folder(&dir.to_string_lossy(), &home.to_string_lossy()));
	if from_package && let Some(dir) = Path::new(DEB_BINARY).parent() {
		return shown(dir);
	}
	let dir = link_dir(home);
	match dir.join(LINK_NAME).canonicalize() {
		Ok(runs) if runs == program => shown(&dir),
		_ => CommandState::Missing,
	}
}

/// True for a link this command's Install may replace: one that runs a godspeed app, or ran one
/// that has since moved. Any other link is a program of the learner's own, working or not.
fn is_older_install(link: &Path) -> bool {
	// A link that leads nowhere is judged by the place it names.
	let runs = link.canonicalize().or_else(|_| std::fs::read_link(link));
	runs.is_ok_and(|runs| runs.file_name().is_some_and(|name| name.to_string_lossy().to_ascii_lowercase().starts_with(LINK_NAME)))
}

fn install_link(program: &Path, home: &Path) -> Result<CommandState, String> {
	let dir = link_dir(home);
	let link = dir.join(LINK_NAME);
	let failed = |err: std::io::Error| format!("Couldn't install the command in {}: {err}", dir.display());
	std::fs::create_dir_all(&dir).map_err(failed)?;
	match std::fs::symlink_metadata(&link) {
		Ok(found) if found.file_type().is_symlink() && is_older_install(&link) => std::fs::remove_file(&link).map_err(failed)?,
		// Another program by the same name is the learner's own: it stays.
		Ok(_) => return Err(format!("{} is another program, so the command was not installed.", link.display())),
		Err(_) => {}
	}
	make_link(program, &link).map_err(failed)?;
	Ok(state_of(program, home, false))
}

#[cfg(unix)]
fn make_link(program: &Path, link: &Path) -> std::io::Result<()> {
	std::os::unix::fs::symlink(program, link)
}

/// Never reached: Windows has no terminal command, so `state` offers no install there.
#[cfg(not(unix))]
fn make_link(_program: &Path, _link: &Path) -> std::io::Result<()> {
	Err(std::io::Error::other("no terminal command on this system"))
}

#[cfg(all(test, unix))]
mod tests {
	use gs_base::fsx::write_text_atomic;

	use super::*;

	/// A home folder and an app's program under the temp folder, removed when the test ends.
	struct Scratch(PathBuf);

	impl Scratch {
		fn new() -> (Scratch, PathBuf, PathBuf) {
			let root = std::env::temp_dir().join(format!("gs-terminal-command-{}", gs_base::ids::uuid()));
			let home = root.join("home");
			std::fs::create_dir_all(root.join("app")).unwrap();
			std::fs::create_dir_all(&home).unwrap();
			write_text_atomic(&root.join("app/godspeed"), "").unwrap();
			let root = root.canonicalize().unwrap();
			(Scratch(root.clone()), root.join("app/godspeed"), root.join("home"))
		}
	}

	impl Drop for Scratch {
		fn drop(&mut self) {
			let _ = std::fs::remove_dir_all(&self.0);
		}
	}

	#[test]
	fn install_links_the_command_to_the_app_and_follows_an_app_that_moved() {
		let (scratch, program, home) = Scratch::new();
		assert_eq!(state_of(&program, &home, false), CommandState::Missing);
		let (bin, installed) = (home.join(".local/bin"), CommandState::In("~/.local/bin".to_owned()));
		assert_eq!(install_link(&program, &home), Ok(installed.clone()));
		assert_eq!(state_of(&program, &home, false), installed);
		assert_eq!(std::fs::read_link(bin.join("godspeed")).unwrap(), program);

		// A newer app elsewhere: the old link no longer counts, and installing again points it there.
		let newer = scratch.0.join("app/godspeed-2.AppImage");
		write_text_atomic(&newer, "").unwrap();
		assert_eq!(state_of(&newer, &home, false), CommandState::Missing);
		assert_eq!(install_link(&newer, &home), Ok(installed.clone()));
		assert_eq!(std::fs::read_link(bin.join("godspeed")).unwrap(), newer);

		// The app is gone: its link leads nowhere, and installing replaces it.
		std::fs::remove_file(&newer).unwrap();
		assert_eq!(install_link(&program, &home), Ok(installed));
		assert_eq!(std::fs::read_link(bin.join("godspeed")).unwrap(), program);
	}

	#[test]
	fn another_program_by_the_same_name_is_left_alone() {
		let (_scratch, program, home) = Scratch::new();
		let bin = home.join(".local/bin");
		std::fs::create_dir_all(&bin).unwrap();
		write_text_atomic(&bin.join("godspeed"), "#!/bin/sh\n").unwrap();
		let refused = install_link(&program, &home).unwrap_err();
		assert!(refused.ends_with("is another program, so the command was not installed."), "{refused}");
		assert_eq!(std::fs::read_to_string(bin.join("godspeed")).unwrap(), "#!/bin/sh\n");
		assert_eq!(state_of(&program, &home, false), CommandState::Missing);

		// A link to another program by that name stays too.
		let other = home.join("other-tool");
		write_text_atomic(&other, "").unwrap();
		std::fs::remove_file(bin.join("godspeed")).unwrap();
		std::os::unix::fs::symlink(&other, bin.join("godspeed")).unwrap();
		assert!(install_link(&program, &home).is_err());
		assert_eq!(std::fs::read_link(bin.join("godspeed")).unwrap(), other);
		// Even once that program is gone.
		std::fs::remove_file(&other).unwrap();
		assert!(install_link(&program, &home).is_err());
		assert_eq!(std::fs::read_link(bin.join("godspeed")).unwrap(), other);
	}

	#[test]
	fn a_package_that_put_the_app_on_the_command_path_needs_no_link() {
		let (_scratch, program, home) = Scratch::new();
		assert_eq!(state_of(&program, &home, true), CommandState::In("/usr/bin".to_owned()));
		assert_eq!(state_of(&program, &home, false), CommandState::Missing);
	}
}
