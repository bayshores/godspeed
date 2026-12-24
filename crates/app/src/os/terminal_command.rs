//! The terminal command: a link named `godspeed` on the learner's command path that runs this
//! app, so `godspeed chat` works in any terminal. A Linux package already puts the app itself
//! there. Elsewhere Settings' Install makes the link in `~/.local/bin`, which takes no password.

use std::path::{Path, PathBuf};

use gs_base::child_env::own_appimage_path;
use gs_core::spaces::agent_folder::short_folder;

use crate::updater::install::must_move;
use crate::updater::verify::installed_from_deb;

/// What the learner types to chat in a terminal that finds the command.
const CHAT_COMMAND: &str = "godspeed chat";
/// The file name of the link, which is the command's first word.
const LINK_NAME: &str = "godspeed";

/// Where the terminal command is, as Settings shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CommandState {
	/// Not offered: on Windows, and in a build run from the repo, whose link would point into a
	/// build folder.
	Unavailable,
	Missing,
	/// Installed, with what to type to chat: `godspeed chat`, or the command with its folder
	/// (`~/.local/bin/godspeed chat`) for a terminal that does not search that folder.
	Ready(String),
}

/// The state of the command for the learner whose home is `home`. `searched` is the folders
/// their terminal searches for a command, `:` between them, when that is known.
pub(crate) fn state(home: &Path, searched: Option<&str>) -> CommandState {
	match program() {
		Some(program) if cfg!(unix) => state_of(&program, home, installed_from_deb(&program), searched),
		_ => CommandState::Unavailable,
	}
}

/// Makes the command a link to this app in `~/.local/bin`, replacing a link left by an app that
/// has moved. Returns the state it is in then (`state`).
pub(crate) fn install(home: &Path, searched: Option<&str>) -> Result<CommandState, String> {
	let program = program().ok_or("This build of godspeed has no terminal command.")?;
	install_link(&program, home, searched)
}

/// The program the command runs: the AppImage when the app runs from one (its own program sits in
/// a mount that goes away), else this program. None in a build run from the repo.
fn program() -> Option<PathBuf> {
	crate::start::packaged_resources()?;
	let exe = std::env::current_exe().ok()?;
	gs_base::fsx::real_path(&own_appimage_path("APPIMAGE", &exe).unwrap_or(exe))
}

fn link_dir(home: &Path) -> PathBuf {
	home.join(".local").join("bin")
}

/// `from_package`: the Linux package installed this app, which put it where every terminal
/// searches.
fn state_of(program: &Path, home: &Path, from_package: bool, searched: Option<&str>) -> CommandState {
	if from_package {
		return CommandState::Ready(CHAT_COMMAND.to_owned());
	}
	let dir = link_dir(home);
	if !gs_base::fsx::real_path(&dir.join(LINK_NAME)).is_some_and(|runs| runs == program) {
		return CommandState::Missing;
	}
	// Only a terminal known to search the folder finds the bare command.
	let found = searched.is_some_and(|folders| folders.split(':').any(|folder| Path::new(folder) == dir));
	CommandState::Ready(match found {
		true => CHAT_COMMAND.to_owned(),
		false => format!("{}/{CHAT_COMMAND}", short_folder(&dir.to_string_lossy(), &home.to_string_lossy())),
	})
}

/// True for a link this command's Install may replace: one that runs a godspeed app, or ran one
/// that has since moved. Any other link is a program of the learner's own, working or not.
fn is_older_install(link: &Path) -> bool {
	// A link that leads nowhere is judged by the place it names.
	let runs = gs_base::fsx::real_path(link).or_else(|| std::fs::read_link(link).ok());
	runs.is_some_and(|runs| runs.file_name().is_some_and(|name| name.to_string_lossy().to_ascii_lowercase().starts_with(LINK_NAME)))
}

fn install_link(program: &Path, home: &Path, searched: Option<&str>) -> Result<CommandState, String> {
	// Such a copy of the app goes away, and the link with it.
	if must_move(program) {
		return Err("Move godspeed to your Applications folder to install the command.".to_owned());
	}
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
	Ok(state_of(program, home, false, searched))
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
		assert_eq!(state_of(&program, &home, false, None), CommandState::Missing);
		// Nothing says the terminal searches the folder, so the command comes with its folder.
		let (bin, installed) = (home.join(".local/bin"), CommandState::Ready("~/.local/bin/godspeed chat".to_owned()));
		assert_eq!(install_link(&program, &home, None), Ok(installed.clone()));
		assert_eq!(state_of(&program, &home, false, None), installed);
		assert_eq!(state_of(&program, &home, false, Some("/usr/bin:/bin")), installed);
		assert_eq!(std::fs::read_link(bin.join("godspeed")).unwrap(), program);
		// A terminal that searches the folder takes the bare command.
		let searched = format!("/usr/bin:{}/:/bin", bin.display());
		assert_eq!(state_of(&program, &home, false, Some(&searched)), CommandState::Ready("godspeed chat".to_owned()));

		// A newer app elsewhere: the old link no longer counts, and installing again points it there.
		let newer = scratch.0.join("app/godspeed-2.AppImage");
		write_text_atomic(&newer, "").unwrap();
		assert_eq!(state_of(&newer, &home, false, None), CommandState::Missing);
		assert_eq!(install_link(&newer, &home, None), Ok(installed.clone()));
		assert_eq!(std::fs::read_link(bin.join("godspeed")).unwrap(), newer);

		// The app is gone: its link leads nowhere, and installing replaces it.
		std::fs::remove_file(&newer).unwrap();
		assert_eq!(install_link(&program, &home, None), Ok(installed));
		assert_eq!(std::fs::read_link(bin.join("godspeed")).unwrap(), program);
	}

	#[test]
	#[cfg(target_os = "macos")]
	fn an_app_never_moved_to_applications_installs_no_command() {
		let (_scratch, program, home) = Scratch::new();
		install_link(&program, &home, None).unwrap();
		let translocated = Path::new("/private/var/folders/x/AppTranslocation/ID/d/godspeed.app/Contents/MacOS/godspeed");
		assert_eq!(install_link(translocated, &home, None).unwrap_err(), "Move godspeed to your Applications folder to install the command.");
		assert_eq!(std::fs::read_link(home.join(".local/bin/godspeed")).unwrap(), program, "the command that works is gone");
	}

	#[test]
	fn another_program_by_the_same_name_is_left_alone() {
		let (_scratch, program, home) = Scratch::new();
		let bin = home.join(".local/bin");
		std::fs::create_dir_all(&bin).unwrap();
		write_text_atomic(&bin.join("godspeed"), "#!/bin/sh\n").unwrap();
		let refused = install_link(&program, &home, None).unwrap_err();
		assert!(refused.ends_with("is another program, so the command was not installed."), "{refused}");
		assert_eq!(std::fs::read_to_string(bin.join("godspeed")).unwrap(), "#!/bin/sh\n");
		assert_eq!(state_of(&program, &home, false, None), CommandState::Missing);

		// A link to another program by that name stays too.
		let other = home.join("other-tool");
		write_text_atomic(&other, "").unwrap();
		std::fs::remove_file(bin.join("godspeed")).unwrap();
		std::os::unix::fs::symlink(&other, bin.join("godspeed")).unwrap();
		assert!(install_link(&program, &home, None).is_err());
		assert_eq!(std::fs::read_link(bin.join("godspeed")).unwrap(), other);
		// Even once that program is gone.
		std::fs::remove_file(&other).unwrap();
		assert!(install_link(&program, &home, None).is_err());
		assert_eq!(std::fs::read_link(bin.join("godspeed")).unwrap(), other);
	}

	#[test]
	fn a_package_that_put_the_app_on_the_command_path_needs_no_link() {
		let (_scratch, program, home) = Scratch::new();
		assert_eq!(state_of(&program, &home, true, None), CommandState::Ready("godspeed chat".to_owned()));
		assert_eq!(state_of(&program, &home, false, None), CommandState::Missing);
	}
}
