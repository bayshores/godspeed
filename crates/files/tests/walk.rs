//! Folder walk and text-check details the golden cases don't reach.

mod support;

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use gs_files::text::TextChecks;
use gs_files::walk::{Skip, is_ignored_path, walk_linked_folder, walk_markdown};
use support::{TempDir, write};

fn set_modified(file: &Path, time: SystemTime) {
	fs::File::options().write(true).open(file).unwrap().set_modified(time).unwrap();
}

#[test]
fn a_text_check_is_kept_while_size_and_time_stay_the_same() {
	let dir = TempDir::new();
	let file = dir.path().join("README");
	write(&file, "hello");
	let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
	set_modified(&file, time);
	let checks = TextChecks::default();
	assert_eq!(checks.file_looks_like_text(&file), Some(true));

	write(&file, [0u8; 5]);
	set_modified(&file, time);
	assert_eq!(checks.file_looks_like_text(&file), Some(true), "same time and size: the old answer stands");

	set_modified(&file, time + Duration::from_secs(1));
	assert_eq!(checks.file_looks_like_text(&file), Some(false), "a new time means a new look");
}

#[test]
fn a_file_that_cannot_be_checked_says_nothing() {
	let dir = TempDir::new();
	assert_eq!(TextChecks::default().file_looks_like_text(&dir.path().join("gone")), None);
}

#[test]
fn a_walk_does_not_follow_links_and_lists_in_folder_order() {
	let dir = TempDir::new();
	fs::create_dir(dir.path().join("b")).unwrap();
	write(dir.path().join("b/two.txt"), "2");
	write(dir.path().join("a.txt"), "1");
	#[cfg(unix)]
	std::os::unix::fs::symlink("b", dir.path().join("link")).unwrap();
	let walk = walk_linked_folder(dir.path(), Path::new("/home"), &TextChecks::default(), &Skip::default()).unwrap();
	assert_eq!(walk.files, ["a.txt", "b/two.txt"]);
	assert!(!walk.capped);
}

#[test]
fn a_missing_root_is_an_error_not_an_empty_folder() {
	let dir = TempDir::new();
	let err = walk_linked_folder(&dir.path().join("gone"), Path::new("/home"), &TextChecks::default(), &Skip::default()).unwrap_err();
	assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
}

fn vault_tree() -> TempDir {
	let dir = TempDir::new();
	fs::create_dir_all(dir.path().join("CSE 21")).unwrap();
	fs::create_dir_all(dir.path().join("Other")).unwrap();
	write(dir.path().join("CSE 21/Sorting.md"), "godspeed's");
	write(dir.path().join("CSE 21/Mine.md"), "kept");
	write(dir.path().join("CSE 21/Extra.md"), "extra");
	write(dir.path().join("Other/Loose.md"), "loose");
	write(dir.path().join("Other/Written.md"), "written");
	write(dir.path().join("Top.md"), "top");
	dir
}

fn set(paths: &[&str]) -> std::collections::HashSet<String> {
	paths.iter().map(|p| (*p).to_owned()).collect()
}

#[test]
fn a_notes_folder_and_the_notes_godspeed_wrote_are_passed_over() {
	let dir = vault_tree();
	let skip = Skip { dirs: set(&["CSE 21"]), files: set(&["Other/Written.md"]), keep: set(&[]) };
	let walk = walk_linked_folder(dir.path(), Path::new("/home"), &TextChecks::default(), &skip).unwrap();
	assert_eq!(walk.files, ["Other/Loose.md", "Top.md"]);
}

#[test]
fn a_keep_note_is_read_even_inside_a_skipped_folder_or_on_the_skipped_list() {
	let dir = vault_tree();
	let skip = Skip { dirs: set(&["CSE 21"]), files: set(&["Other/Written.md", "Other/Loose.md"]), keep: set(&["CSE 21/Mine.md", "Other/Loose.md"]) };
	let walk = walk_linked_folder(dir.path(), Path::new("/home"), &TextChecks::default(), &skip).unwrap();
	assert_eq!(walk.files, ["CSE 21/Mine.md", "Other/Loose.md", "Top.md"]);
	let all = ["CSE 21/Extra.md", "CSE 21/Mine.md", "CSE 21/Sorting.md", "Other/Loose.md", "Other/Written.md", "Top.md"];
	assert_eq!(all.into_iter().filter(|rel| !skip.leaves_out(rel)).collect::<Vec<_>>(), walk.files, "a file is left out by its path as a walk leaves it out");
}

#[test]
fn a_markdown_walk_lists_only_md_files_up_to_the_cap_and_passes_over_hidden_folders() {
	let dir = vault_tree();
	fs::create_dir(dir.path().join(".obsidian")).unwrap();
	write(dir.path().join(".obsidian/Hidden.md"), "no");
	write(dir.path().join("Other/data.txt"), "no");
	let all = walk_markdown(dir.path(), Path::new("/home"), 100).unwrap();
	assert_eq!(all.files, ["CSE 21/Extra.md", "CSE 21/Mine.md", "CSE 21/Sorting.md", "Other/Loose.md", "Other/Written.md", "Top.md"]);
	assert!(!all.capped);
	let some = walk_markdown(dir.path(), Path::new("/home"), 4).unwrap();
	assert_eq!(some.files.len(), 4);
	assert!(some.capped);
}

#[test]
fn a_walk_reads_a_library_folder_except_the_home_folders_own() {
	let dir = TempDir::new();
	for folder in ["Library", "Notes/Library", "node_modules"] {
		fs::create_dir_all(dir.path().join(folder)).unwrap();
		write(dir.path().join(folder).join("a.md"), "a");
	}
	let files = |root: &Path, home: &Path| {
		let linked = walk_linked_folder(root, home, &TextChecks::default(), &Skip::default()).unwrap().files;
		assert_eq!(walk_markdown(root, home, 100).unwrap().files, linked);
		let all = ["Library/a.md", "Notes/Library/a.md", "node_modules/a.md"];
		assert_eq!(all.into_iter().filter(|rel| !is_ignored_path(root, Path::new(rel), home)).collect::<Vec<_>>(), linked, "a change is passed over as a walk passes it over");
		linked
	};
	assert_eq!(files(dir.path(), Path::new("/home")), ["Library/a.md", "Notes/Library/a.md"]);
	assert_eq!(files(dir.path(), dir.path()), ["Notes/Library/a.md"], "the learner picked the home folder");
	#[cfg(unix)]
	{
		let elsewhere = TempDir::new();
		let alias = elsewhere.path().join("alias");
		std::os::unix::fs::symlink(dir.path(), &alias).unwrap();
		assert_eq!(files(&alias, dir.path()), ["Notes/Library/a.md"], "the home folder picked through a link");
		assert_eq!(files(dir.path(), &alias), ["Notes/Library/a.md"], "a home folder that is a link");
	}
}
