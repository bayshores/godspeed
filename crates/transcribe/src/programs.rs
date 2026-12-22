//! Finding ffmpeg and whisper-cli (WhisperMissingError in transcribe.ts).

use std::fmt;
use std::path::{Path, PathBuf};

use gs_base::child_env::find_in;
use gs_core::contracts::space::SPEECH_TOOL_INSTALL;

/// Shown on a file's badge when the programs are missing.
#[derive(Debug, PartialEq)]
pub struct WhisperMissingError {
	pub missing: Vec<&'static str>,
}

impl fmt::Display for WhisperMissingError {
	fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
		write!(f, "Recordings need whisper.cpp and ffmpeg. {}, then retry the file.", how_to_install(std::env::consts::OS))
	}
}

/// How to get both programs on the system named `os`. Only a Mac is told to use Homebrew. Elsewhere
/// they come from many places, and godspeed finds them on the PATH it started with.
fn how_to_install(os: &str) -> String {
	if os == "macos" { format!("Run `{SPEECH_TOOL_INSTALL}`") } else { "Install both so that `whisper-cli` and `ffmpeg` are on your PATH, restart godspeed".to_owned() }
}

impl std::error::Error for WhisperMissingError {}

/// The two programs a transcription runs.
#[derive(Debug, PartialEq)]
pub(crate) struct Tools {
	pub whisper: PathBuf,
	pub ffmpeg: PathBuf,
}

/// Both programs, or a WhisperMissingError naming what's missing.
pub(crate) fn locate_tools(path_env: Option<&str>, extra: &[&str]) -> Result<Tools, WhisperMissingError> {
	let any = |_: &Path| true;
	let whisper = find_in("whisper-cli", path_env, extra, &any).or_else(|| find_in("whisper-cpp", path_env, extra, &any));
	let ffmpeg = find_in("ffmpeg", path_env, extra, &any);
	match (whisper, ffmpeg) {
		(Some(whisper), Some(ffmpeg)) => Ok(Tools { whisper, ffmpeg }),
		(whisper, ffmpeg) => Err(WhisperMissingError {
			missing: [whisper.is_none().then_some("whisper-cpp"), ffmpeg.is_none().then_some("ffmpeg")].into_iter().flatten().collect(),
		}),
	}
}

#[cfg(all(test, unix))]
mod tests {
	use std::os::unix::fs::PermissionsExt;

	use super::*;
	use crate::test_support::Scratch;

	fn dir(scratch: &Scratch, tag: &str) -> PathBuf {
		let dir = scratch.0.join(tag);
		std::fs::create_dir_all(&dir).unwrap();
		dir
	}

	fn script(dir: &Path, name: &str, mode: u32) -> PathBuf {
		let file = dir.join(name);
		gs_base::fsx::write_text_atomic(&file, "#!/bin/sh\n").unwrap();
		std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
		file
	}

	fn as_path(dir: &Path) -> String {
		dir.to_str().unwrap().to_owned()
	}

	#[test]
	fn missing_programs_are_named_in_order() {
		let scratch = Scratch::new("programs");
		let (both, only_ffmpeg, only_cpp, empty) = (dir(&scratch, "both"), dir(&scratch, "ffmpeg"), dir(&scratch, "cpp"), dir(&scratch, "empty"));
		script(&both, "whisper-cli", 0o755);
		script(&both, "ffmpeg", 0o755);
		script(&only_ffmpeg, "ffmpeg", 0o755);
		script(&only_cpp, "whisper-cpp", 0o755);
		let missing = |d: &Path| locate_tools(Some(&as_path(d)), &[]).unwrap_err().missing;
		assert_eq!(missing(&empty), ["whisper-cpp", "ffmpeg"]);
		assert_eq!(missing(&only_ffmpeg), ["whisper-cpp"]);
		assert_eq!(missing(&only_cpp), ["ffmpeg"]);
		let found = locate_tools(Some(&as_path(&both)), &[]).unwrap();
		assert_eq!(found, Tools { whisper: both.join("whisper-cli"), ffmpeg: both.join("ffmpeg") });
		let cpp_path = format!("{}:{}", as_path(&only_cpp), as_path(&only_ffmpeg));
		assert_eq!(locate_tools(Some(&cpp_path), &[]).unwrap().whisper, only_cpp.join("whisper-cpp"));
	}

	#[test]
	fn the_missing_error_carries_the_install_hint_of_its_system() {
		assert_eq!(how_to_install("macos"), "Run `brew install whisper-cpp ffmpeg`");
		for os in ["windows", "linux"] {
			assert!(!how_to_install(os).contains("brew"), "{os} has no brew");
		}
		let err = WhisperMissingError { missing: vec!["ffmpeg"] };
		assert_eq!(err.to_string(), format!("Recordings need whisper.cpp and ffmpeg. {}, then retry the file.", how_to_install(std::env::consts::OS)));
	}
}
