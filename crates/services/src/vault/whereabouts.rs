//! Where a topic's note is now, and why it is not where the record says. The writer, the minute
//! check and the notes block all ask here, so they never disagree on whether a note is gone.

use std::io::ErrorKind;
use std::path::Path;

use super::index::VaultReader;
use super::unwritten::read_failure;

/// What the reader knows of a topic's note, taken before the record is locked.
#[derive(Default)]
pub(super) struct Sight {
	/// The note whose `godspeed` key names the topic, wherever it is now.
	pub found: Option<String>,
	/// The recorded path, when the note there has another topic's key: the learner gave that note
	/// the name this one had.
	anothers: Option<String>,
	/// The vault has more notes than were read, so a note that was not found may still be there.
	pub capped: bool,
}

/// Why a topic's note is not at its recorded path.
pub(super) enum Missing {
	/// iCloud has not brought its file yet.
	Coming,
	/// The disk does not say whether its file is still there, for this reason.
	Unreadable(String),
	/// The vault has more notes than were read, and it may be one of the others.
	OutOfSight,
	/// The folder it was in is gone too.
	FolderGone,
	/// Its folder is still there without it: the learner deleted it.
	Deleted,
}

impl Sight {
	pub fn of(reader: &VaultReader, topic_id: &str, recorded: Option<&str>) -> Sight {
		let found = reader.path_of_topic(topic_id, recorded);
		let anothers = recorded.filter(|path| found != Some(*path) && reader.is_anothers(path, topic_id));
		Sight { found: found.map(str::to_owned), anothers: anothers.map(str::to_owned), capped: reader.capped }
	}

	/// The topic's note is at `path`, its recorded one. A note that cannot be read, or that lost its
	/// key, still counts as the topic's.
	pub fn is_at(&self, vault: &Path, path: &str) -> bool {
		self.anothers.as_deref() != Some(path) && vault.join(path).is_file()
	}

	/// Where the topic's note is now, when it has one.
	pub fn path_now(&self, vault: &Path, recorded: Option<&str>) -> Option<String> {
		self.found.clone().or_else(|| recorded.filter(|path| self.is_at(vault, path)).map(str::to_owned))
	}

	/// Why the note is not at `path`, its recorded one, once `path_now` found it nowhere.
	pub fn missing(&self, vault: &Path, path: &str) -> Missing {
		if is_icloud_placeholder(vault, path) {
			return Missing::Coming;
		}
		if let Err(why) = is_gone(vault, path) {
			return Missing::Unreadable(why);
		}
		if self.capped {
			Missing::OutOfSight
		} else if vault.join(path).parent().is_some_and(Path::is_dir) {
			Missing::Deleted
		} else {
			Missing::FolderGone
		}
	}
}

/// Whether nothing is at `rel` in the vault. An error when the disk does not say.
pub(super) fn is_gone(vault: &Path, rel: &str) -> Result<bool, String> {
	match std::fs::metadata(vault.join(rel)) {
		Ok(_) => Ok(false),
		Err(err) if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(true),
		Err(err) => Err(read_failure(rel, &err)),
	}
}

/// Whether another note may link to the one recorded at `rel`: only a note known to be gone is no
/// place to link to.
pub(super) fn may_link_to(vault: &Path, rel: &str) -> bool {
	!is_gone(vault, rel).unwrap_or(false) || is_icloud_placeholder(vault, rel)
}

pub(super) fn is_icloud_placeholder(vault: &Path, rel: &str) -> bool {
	let file = vault.join(rel);
	match (file.parent(), file.file_name()) {
		(Some(dir), Some(name)) => dir.join(format!(".{}.icloud", name.to_string_lossy())).exists(),
		_ => false,
	}
}
