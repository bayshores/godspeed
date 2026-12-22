//! Why a note was not written: refused for good, or not possible now, with the line the learner
//! reads while it waits.

use std::io;

use gs_base::fsx;

const DISK_FULL: &str = "The disk is full, so the note was not written.";
const READ_ONLY: &str = "The vault or the note cannot be written to: it is read-only or godspeed has no permission for it.";
const NOT_READ: &str = "The note could not be read";

pub(super) enum Unwritten {
	/// The request can never be written as it was sent.
	Refused(String),
	/// The same request may be written later. `line` is what the learner reads until then.
	NotNow { why: String, line: &'static str },
}

impl Unwritten {
	pub fn message(self) -> String {
		match self {
			Unwritten::Refused(why) | Unwritten::NotNow { why, .. } => why,
		}
	}
}

/// A failure nobody called a refusal may pass, so the learner's words are not dropped for it.
impl From<String> for Unwritten {
	fn from(why: String) -> Unwritten {
		let known = [(DISK_FULL, "The disk is full."), (READ_ONLY, "The folder or the note is read-only."), (NOT_READ, "The note could not be read.")];
		let line = known.into_iter().find(|(prefix, _)| why.starts_with(prefix)).map_or("The note could not be written.", |(_, line)| line);
		Unwritten::NotNow { why, line }
	}
}

/// Why the disk did not take a note's file.
pub(super) fn io_failure(err: &io::Error) -> String {
	match fsx::error_code(err) {
		Some("ENOSPC") => DISK_FULL.to_owned(),
		Some("EROFS" | "EACCES" | "EPERM") => READ_ONLY.to_owned(),
		_ => format!("The note could not be written: {err}"),
	}
}

/// Why the note at `rel` could not be read before a change.
pub(super) fn read_failure(rel: &str, err: &io::Error) -> String {
	format!("{NOT_READ}: {rel}: {err}")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_full_disk_or_a_read_only_vault_is_said_in_plain_words() {
		assert_eq!(io_failure(&io::Error::from_raw_os_error(28)), "The disk is full, so the note was not written.");
		assert!(io_failure(&io::Error::from_raw_os_error(30)).contains("read-only"));
		assert!(io_failure(&io::Error::from(io::ErrorKind::InvalidData)).starts_with("The note could not be written"));
	}
}
