//! The look trial: `godspeed-app --trial <root>`. `<root>` holds the three samples and the
//! `home` and `tmp` folders they share. The trial refuses a root that is, holds or lies inside the
//! owner's own data, under `$HOME` or under the account's own home folder, so a made-up `HOME`
//! cannot hide the real folders.

pub(crate) mod bar;
pub(crate) mod recorded;
pub(crate) mod samples;
pub(crate) mod teacher;

use std::path::{Path, PathBuf};

use gs_base::{clock, tasks};

use self::samples::{Sample, SampleKind};

pub(crate) const USAGE: &str = "usage: godspeed-app --trial <folder> [--self-test | --measure]";

/// The folders a trial root holds besides the samples.
const SHARED: [&str; 2] = ["home", "tmp"];

/// How the trial runs: in a window the owner sees, or hidden for the self-test or the measure run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
	Shown,
	SelfTest,
	Measure,
}

/// What the command line asks for: the trial root and how to run.
pub(crate) fn args(mut args: impl Iterator<Item = String>) -> Result<(PathBuf, Mode), String> {
	let (mut root, mut mode) = (None, Mode::Shown);
	while let Some(arg) = args.next() {
		match (arg.as_str(), mode) {
			("--trial", _) => root = args.next().map(PathBuf::from),
			("--self-test", Mode::Shown) => mode = Mode::SelfTest,
			("--measure", Mode::Shown) => mode = Mode::Measure,
			_ => return Err(USAGE.to_owned()),
		}
	}
	root.map(|root| (root, mode)).ok_or_else(|| USAGE.to_owned())
}

/// The services' start for each sample of `root`, once the guard has let it through.
pub(crate) async fn start(root: &Path) -> Result<[Sample; 3], String> {
	tasks::set_runtime();
	clock::init_from_env()?;
	let mut homes: Vec<PathBuf> = std::env::var_os("HOME").map(PathBuf::from).into_iter().collect();
	homes.extend(account_home()?);
	let root = guard(root, &homes)?;
	samples::open_all(&root).await
}

/// The home folder the account itself names, whatever `HOME` says.
#[cfg(unix)]
fn account_home() -> Result<Option<PathBuf>, String> {
	let user = nix::unistd::User::from_uid(nix::unistd::getuid()).map_err(|err| format!("cannot read this account's home folder: {err}"))?;
	user.map(|user| Some(user.dir)).ok_or_else(|| "this account has no home folder".to_owned())
}

/// Only `HOME` is guarded where no account names its home folder this way.
#[cfg(not(unix))]
fn account_home() -> Result<Option<PathBuf>, String> {
	Ok(None)
}

/// The trial root, made whole, when it and each of its folders exist and none is, holds or lies
/// inside `<home>/Library/Application Support/godspeed` or `<home>/godspeed` of any of `homes`.
/// Paths are compared part by part after following links, so a name that only begins with the
/// same letters passes.
fn guard(root: &Path, homes: &[PathBuf]) -> Result<PathBuf, String> {
	if homes.is_empty() {
		return Err("there is no home folder to guard: HOME is not set".to_owned());
	}
	let whole = |path: &Path| std::fs::canonicalize(path).map_err(|err| format!("the trial needs {}: {err}", path.display()));
	let root = whole(root)?;
	let folders = SampleKind::ALL.iter().map(|kind| kind.folder()).chain(SHARED);
	let checked = std::iter::once(Ok(root.clone())).chain(folders.map(|folder| whole(&root.join(folder)))).collect::<Result<Vec<_>, _>>()?;
	for real in homes.iter().flat_map(|home| [home.join("Library/Application Support/godspeed"), home.join("godspeed")]) {
		let real = whole_where_it_exists(&real);
		if let Some(clash) = checked.iter().find(|path| path.starts_with(&real) || real.starts_with(path)) {
			return Err(format!("the trial will not use {}: it is or holds the owner's {}", clash.display(), real.display()));
		}
	}
	Ok(root)
}

/// `path` with its links followed as far as it exists, and the rest as written: a real folder that
/// is not there yet is still compared by where it would be.
fn whole_where_it_exists(path: &Path) -> PathBuf {
	let mut missing = Vec::new();
	let mut at = path;
	loop {
		if let Ok(whole) = std::fs::canonicalize(at) {
			return missing.iter().rev().fold(whole, |whole, part| whole.join(part));
		}
		let (Some(parent), Some(name)) = (at.parent(), at.file_name()) else { return path.to_path_buf() };
		missing.push(name);
		at = parent;
	}
}

#[cfg(test)]
mod tests {
	use std::fs;

	use gs_base::ids;

	use super::*;

	/// A made-up home folder under the temp folder, removed when the test ends.
	struct FakeHome(PathBuf);

	impl Drop for FakeHome {
		fn drop(&mut self) {
			let _ = fs::remove_dir_all(&self.0);
		}
	}

	fn fake_home() -> FakeHome {
		let home = FakeHome(std::env::temp_dir().join(format!("gs-trial-{}", ids::uuid())));
		fs::create_dir_all(home.0.join("Library/Application Support/godspeed")).unwrap();
		fs::create_dir_all(home.0.join("godspeed")).unwrap();
		home
	}

	/// A whole trial root at `at`.
	fn root_at(at: &Path) -> PathBuf {
		for folder in SampleKind::ALL.iter().map(|kind| kind.folder()).chain(SHARED) {
			fs::create_dir_all(at.join(folder)).unwrap();
		}
		at.to_path_buf()
	}

	#[test]
	fn a_root_beside_the_real_folder_with_the_same_first_letters_is_let_through() {
		let home = fake_home();
		let root = root_at(&home.0.join("Library/Application Support/godspeed-gpui-trial"));
		assert_eq!(guard(&root, std::slice::from_ref(&home.0)), Ok(fs::canonicalize(&root).unwrap()));
	}

	#[test]
	fn the_real_folders_and_a_folder_inside_or_around_them_are_refused() {
		let home = fake_home();
		let refused = |root: &Path| guard(root, std::slice::from_ref(&home.0)).is_err();
		assert!(refused(&root_at(&home.0.join("Library/Application Support/godspeed"))), "the data folder itself");
		assert!(refused(&root_at(&home.0.join("godspeed/trial"))), "a folder inside ~/godspeed");
		let around = home.0.join("Library");
		root_at(&around);
		assert!(refused(&around), "a folder that holds the data folder");
	}

	#[cfg(unix)]
	#[test]
	fn a_link_into_a_real_folder_is_refused() {
		let home = fake_home();
		let link = home.0.join("link");
		std::os::unix::fs::symlink(home.0.join("godspeed"), &link).unwrap();
		root_at(&link);
		assert!(guard(&link, std::slice::from_ref(&home.0)).is_err());
	}

	#[cfg(unix)]
	#[test]
	fn a_real_folder_that_is_not_there_yet_is_found_through_a_link_in_the_home_path() {
		let home = fake_home();
		fs::remove_dir_all(home.0.join("Library/Application Support/godspeed")).unwrap();
		let linked = FakeHome(std::env::temp_dir().join(format!("gs-trial-link-{}", ids::uuid())));
		std::os::unix::fs::symlink(&home.0, &linked.0).unwrap();
		let around = root_at(&home.0.join("Library"));
		assert!(guard(&around, std::slice::from_ref(&linked.0)).is_err(), "a root that holds where the data folder would be");
	}

	#[test]
	fn a_missing_folder_is_refused_and_named() {
		let home = fake_home();
		let root = root_at(&home.0.join("trial"));
		fs::remove_dir(root.join("no-deadlines")).unwrap();
		assert!(guard(&root, std::slice::from_ref(&home.0)).is_err_and(|why| why.contains("no-deadlines")));
		assert!(guard(&home.0.join("nowhere"), std::slice::from_ref(&home.0)).is_err());
	}

	#[test]
	fn a_made_up_home_does_not_hide_the_real_folders_of_the_other() {
		let (made_up, real) = (fake_home(), fake_home());
		let root = root_at(&real.0.join("godspeed/trial"));
		assert!(guard(&root, std::slice::from_ref(&made_up.0)).is_ok(), "the made-up home alone lets it through");
		assert!(guard(&root, &[made_up.0.clone(), real.0.clone()]).is_err(), "the account's home refuses it");
		assert!(guard(&root, &[]).is_err(), "no home at all is refused");
	}

	#[cfg(unix)]
	#[test]
	fn the_account_names_a_home_folder() {
		assert!(account_home().is_ok_and(|home| home.is_some_and(|home| home.is_absolute())));
	}

	#[test]
	fn the_command_line_needs_a_root_and_may_ask_for_the_self_test_or_the_measure_run() {
		let parse = |line: &[&str]| args(line.iter().map(|arg| (*arg).to_owned()));
		assert_eq!(parse(&["--trial", "/t", "--self-test"]), Ok((PathBuf::from("/t"), Mode::SelfTest)));
		assert_eq!(parse(&["--measure", "--trial", "/t"]), Ok((PathBuf::from("/t"), Mode::Measure)));
		assert_eq!(parse(&["--trial", "/t"]), Ok((PathBuf::from("/t"), Mode::Shown)));
		for refused in [&["--self-test"][..], &["--measure"], &["--trial", "/t", "--self-test", "--measure"], &["--other"]] {
			assert_eq!(parse(refused), Err(USAGE.to_owned()), "{refused:?}");
		}
	}
}
