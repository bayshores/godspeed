//! File helpers with Node's behavior: text read as UTF-8, writes by temp file + rename, broken
//! JSON set aside beside the original, and fs error texts matching Node's wording.

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use gs_json::{Json, parse, stringify_pretty};

use crate::{clock, ids, text};

/// `SF_DATALESS` from macOS `<sys/stat.h>`: the file is a cloud placeholder whose bytes are not on disk.
#[cfg(target_os = "macos")]
const SF_DATALESS: u32 = 0x4000_0000;

/// Plain error text shown when a cloud placeholder file has not been downloaded to this Mac yet.
pub const DATALESS_FILE_ERROR: &str = "This file is stored online-only (not downloaded on this Mac yet). Download it first, then try again.";

#[cfg(target_os = "macos")]
fn has_dataless_flag(flags: u32) -> bool {
	flags & SF_DATALESS != 0
}

/// True when `path` is a macOS cloud placeholder (`SF_DATALESS`) whose bytes are not on disk yet.
/// Uses metadata only so calling it never triggers a cloud download.
pub fn is_dataless_file(path: &Path) -> bool {
	#[cfg(target_os = "macos")]
	{
		use std::os::macos::fs::MetadataExt;
		let Ok(meta) = std::fs::symlink_metadata(path) else { return false };
		if has_dataless_flag(meta.st_flags()) {
			return true;
		}
		meta.file_type().is_symlink() && std::fs::metadata(path).is_ok_and(|target| has_dataless_flag(target.st_flags()))
	}
	#[cfg(not(target_os = "macos"))]
	{
		let _ = path;
		false
	}
}

/// `fs.readFileSync(file, "utf8")`: bad bytes become U+FFFD, a BOM stays.
pub fn read_text(file: &Path) -> io::Result<String> {
	Ok(text::from_utf8_lossy(&std::fs::read(file)?))
}

/// `fs.statSync(file).mtimeMs`: whole seconds and nanoseconds added as milliseconds, as Node
/// does (one fractional-seconds product rounds differently).
pub fn modified_ms(meta: &std::fs::Metadata) -> f64 {
	#[cfg(unix)]
	let (sec, nsec) = {
		use std::os::unix::fs::MetadataExt;
		(meta.mtime() as f64, meta.mtime_nsec() as f64)
	};
	#[cfg(not(unix))]
	let (sec, nsec) = {
		let since_epoch = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).unwrap_or_default();
		(since_epoch.as_secs() as f64, f64::from(since_epoch.subsec_nanos()))
	};
	sec * 1000.0 + nsec / 1e6
}

/// The path without Windows' `\\?\` long-path prefix, as Node's realpath and readlink give it, so
/// it still opens in tools that do not know the prefix and compares equal to the plain form.
pub fn without_long_prefix(path: PathBuf) -> PathBuf {
	let plain = path.to_string_lossy().strip_prefix(r"\\?\").and_then(|rest| {
		if rest.as_bytes().get(1) == Some(&b':') { Some(rest.to_owned()) } else { rest.strip_prefix("UNC\\").map(|share| format!(r"\\{share}")) }
	});
	plain.map_or(path, PathBuf::from)
}

/// `fs.realpathSync`: links resolved, without Windows' `\\?\` long-path prefix.
pub fn try_real_path(path: &Path) -> io::Result<PathBuf> {
	std::fs::canonicalize(path).map(without_long_prefix)
}

/// Links resolved, without Windows' `\\?\` long-path prefix; None when `path` cannot be resolved.
pub fn real_path(path: &Path) -> Option<PathBuf> {
	try_real_path(path).ok()
}

/// Async version of `real_path`, for callers that should not block a Tokio worker (such as a
/// paused cloud-synced folder).
pub async fn real_path_async(path: &Path) -> Option<PathBuf> {
	tokio::fs::canonicalize(path).await.ok().map(without_long_prefix)
}

/// True when `raw` resolves strictly inside `folder` (or to `folder` itself when `allow_root` is
/// true). Rejects `..`, tilde paths, dangling symlinks, and symlinks pointing outside `folder`.
pub fn is_path_inside_folder(raw: &str, folder: &Path, allow_root: bool) -> bool {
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
			Err(err) if err.kind() == io::ErrorKind::NotFound => {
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

/// `fs.mkdtempSync(path.join(tmp, prefix))`: a new folder `<prefix><6 random letters>`, owner only,
/// and Node's error text naming `<prefix>XXXXXX`.
pub fn make_temp_dir(tmp: &Path, prefix: &str) -> Result<PathBuf, String> {
	const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
	loop {
		let suffix: String = ids::random_bytes(6).iter().map(|b| CHARS[*b as usize % CHARS.len()] as char).collect();
		let dir = tmp.join(format!("{prefix}{suffix}"));
		#[cfg_attr(not(unix), expect(unused_mut, reason = "only Unix sets the folder's mode"))]
		let mut builder = std::fs::DirBuilder::new();
		#[cfg(unix)]
		std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
		match builder.create(&dir) {
			Ok(()) => return Ok(dir),
			Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
			Err(err) => return Err(node_error_message(&err, "mkdtemp", &tmp.join(format!("{prefix}XXXXXX")))),
		}
	}
}

/// A folder of `make_temp_dir` for one piece of work, removed with this value: when the work ends,
/// is stopped, or goes with the runtime at a quit. A Mac quit drops nothing, so there macOS clears
/// the folder with its other old temp files.
pub struct WorkFolder(PathBuf);

impl WorkFolder {
	pub fn create(tmp: &Path, prefix: &str) -> Result<WorkFolder, String> {
		make_temp_dir(tmp, prefix).map(WorkFolder)
	}

	pub fn path(&self) -> &Path {
		&self.0
	}
}

impl Drop for WorkFolder {
	fn drop(&mut self) {
		remove_leftover(&self.0);
	}
}

/// Writes through `<file>.tmp-<8 hex>` and a rename, so a crash leaves the old file whole. The
/// temp file reaches the disk before the rename, so a power cut cannot leave an empty file.
/// `mode` applies to a new file (Unix permissions, e.g. 0o600).
pub fn write_atomic(file: &Path, data: &[u8], mode: Option<u32>) -> io::Result<()> {
	let tmp = write_temp(file, mode, |out| out.write_all(data))?;
	rename_over(&tmp, file).inspect_err(|_| remove_leftover(&tmp))
}

/// Renames `from` over `to`, waiting as `while_held` does for a scanner that holds the target.
pub fn rename_over(from: &Path, to: &Path) -> io::Result<()> {
	while_held(|| std::fs::rename(from, to))
}

/// Runs `work` on a file. Windows refuses while an antivirus scanner or indexer holds the file, so
/// a refusal is retried for about 100 ms.
#[cfg(windows)]
fn while_held<T>(work: impl Fn() -> io::Result<T>) -> io::Result<T> {
	// ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION.
	const HELD: [i32; 3] = [5, 32, 33];
	let deadline = std::time::Instant::now() + std::time::Duration::from_millis(100);
	let mut wait = 5;
	loop {
		match work() {
			Err(err) if err.raw_os_error().is_some_and(|code| HELD.contains(&code)) && std::time::Instant::now() < deadline => {
				std::thread::sleep(std::time::Duration::from_millis(wait));
				wait = (wait * 2).min(40);
			}
			done => return done,
		}
	}
}

#[cfg(not(windows))]
fn while_held<T>(work: impl Fn() -> io::Result<T>) -> io::Result<T> {
	work()
}

/// Deletes the `<file>.tmp-<8 hex>` leftovers a crashed write can leave beside `file`. Call it
/// after deleting a record, so a leftover does not keep the record's newest bytes on disk.
pub fn remove_leftover_temps(file: &Path) {
	let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else { return };
	let prefix = format!("{}.tmp-", name.to_string_lossy());
	let Ok(entries) = std::fs::read_dir(dir) else { return };
	for entry in entries.flatten() {
		let is_temp = entry.file_name().to_string_lossy().strip_prefix(&prefix).is_some_and(|rest| rest.len() == 8 && rest.bytes().all(|b| b.is_ascii_hexdigit()));
		if is_temp {
			remove_leftover(&entry.path());
		}
	}
}

/// Renames every staged temp file over its target, cleaning up all remaining temp files on error.
fn commit_staged(staged: &[(&Path, PathBuf)]) -> io::Result<()> {
	for (i, (file, tmp)) in staged.iter().enumerate() {
		if let Err(err) = rename_over(tmp, file) {
			for (_, rest) in &staged[i..] {
				remove_leftover(rest);
			}
			return Err(err);
		}
	}
	Ok(())
}

/// `write_atomic` for two files that go together, each written piece by piece so a big file is
/// never built in memory first. Both temp files are written before either is renamed, so a failed
/// write leaves both old files in place.
pub fn write_atomic_pair(first: &Path, write_first: impl FnOnce(&mut dyn Write) -> io::Result<()>, second: &Path, write_second: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> io::Result<()> {
	let first_tmp = write_temp(first, None, write_first)?;
	let second_tmp = match write_temp(second, None, write_second) {
		Ok(tmp) => tmp,
		Err(err) => {
			remove_leftover(&first_tmp);
			return Err(err);
		}
	};
	commit_staged(&[(first, first_tmp), (second, second_tmp)])
}

/// `write_atomic` for any number of files that go together. Every temp file is written and synced
/// before any is renamed into place, so a write failure leaves every old file intact and cleans up
/// all staged temp files.
pub fn write_atomic_batch<'a>(items: impl IntoIterator<Item = (&'a Path, &'a [u8])>) -> io::Result<()> {
	let mut staged: Vec<(&'a Path, PathBuf)> = Vec::new();
	for (file, data) in items {
		match write_temp(file, None, |out| out.write_all(data)) {
			Ok(tmp) => staged.push((file, tmp)),
			Err(err) => {
				for (_, tmp) in &staged {
					remove_leftover(tmp);
				}
				return Err(err);
			}
		}
	}
	commit_staged(&staged)
}

/// `writeFileAtomic(file, text)`: the text as Node encodes it.
pub fn write_text_atomic(file: &Path, content: &str) -> io::Result<()> {
	write_atomic(file, &text::utf8_bytes(content), None)
}

/// New text for a file the learner owns, through a copy of the file and a rename, so it keeps what
/// belongs to it: its permissions, on a Mac and on Windows its creation date, and on a Mac its Finder
/// tags. A link stays a link, and the file it names gets the text. Err when the file is not there or is locked.
pub fn write_text_over(file: &Path, content: &str) -> io::Result<()> {
	let file = try_real_path(file)?;
	// A copy of a locked file is locked too and could not be removed again, so none is made.
	while_held(|| std::fs::OpenOptions::new().write(true).open(&file))?;
	let tmp = temp_beside(&file);
	write_copy(&file, &tmp, content).and_then(|()| rename_over(&tmp, &file)).inspect_err(|_| remove_leftover(&tmp))
}

/// `content` in a copy of `file` at `tmp`.
fn write_copy(file: &Path, tmp: &Path, content: &str) -> io::Result<()> {
	std::fs::copy(file, tmp)?;
	write_new(tmp, None, |out| out.write_all(&text::utf8_bytes(content)))?;
	// A copy made on Windows counts as created now.
	#[cfg(windows)]
	{
		use std::os::windows::fs::FileTimesExt;
		let created = std::fs::metadata(file)?.created()?;
		std::fs::OpenOptions::new().write(true).open(tmp)?.set_times(std::fs::FileTimes::new().set_created(created))?;
	}
	Ok(())
}

/// A data file's JSON saved as the app writes every data file: tab-indented, by temp file and
/// rename, with Node's error text on failure.
pub fn write_json_atomic(file: &Path, value: &Json) -> Result<(), String> {
	write_text_atomic(file, &stringify_pretty(value, "\t")).map_err(|err| node_error_message(&err, "open", file))
}

/// The name of a new temp file beside `file`: `<file>.tmp-<8 hex>`.
fn temp_beside(file: &Path) -> PathBuf {
	file.with_file_name(format!("{}.tmp-{}", file.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(), &ids::uuid()[..8]))
}

/// `file`'s new content in a temp file beside it, removed again if the write fails.
fn write_temp(file: &Path, mode: Option<u32>, write: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> io::Result<PathBuf> {
	if let Some(dir) = file.parent() {
		std::fs::create_dir_all(dir)?;
	}
	let tmp = temp_beside(file);
	match write_new(&tmp, mode, write) {
		Ok(()) => Ok(tmp),
		Err(err) => {
			remove_leftover(&tmp);
			Err(err)
		}
	}
}

fn write_new(file: &Path, mode: Option<u32>, write: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> io::Result<()> {
	let mut options = std::fs::OpenOptions::new();
	options.write(true).create(true).truncate(true);
	#[cfg(unix)]
	if let Some(mode) = mode {
		std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
	}
	#[cfg(not(unix))]
	let _ = mode;
	let mut out = io::BufWriter::new(options.open(file)?);
	write(&mut out)?;
	out.flush()?;
	out.get_ref().sync_all()
}

/// Deletes a file; one that is not there counts as done. Other failures read like Node's
/// `fs.unlinkSync` (`syscall` "unlink") or `fs.rmSync` (`syscall` "rm").
pub fn remove_if_present(file: &Path, syscall: &str) -> Result<(), String> {
	match std::fs::remove_file(file) {
		Err(err) if err.kind() != io::ErrorKind::NotFound => Err(node_error_message(&err, syscall, file)),
		_ => Ok(()),
	}
}

/// Deletes a folder and all it holds; one that is not there counts as done. Other failures read
/// like Node's `fs.rmSync` (`syscall` "rm").
pub fn remove_dir_if_present(dir: &Path) -> Result<(), String> {
	match std::fs::remove_dir_all(dir) {
		Err(err) if err.kind() != io::ErrorKind::NotFound => Err(node_error_message(&err, "rm", dir)),
		_ => Ok(()),
	}
}

/// `err` worded as Node words it, naming the path it failed on, with its kind kept: a log of a
/// failed copy then says which file.
pub fn with_path(err: io::Error, syscall: &str, path: &Path) -> io::Error {
	io::Error::new(err.kind(), node_error_message(&err, syscall, path))
}

/// Copies everything under `from` into the new folder `to`.
pub fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
	std::fs::create_dir(to).map_err(|err| with_path(err, "mkdir", to))?;
	for entry in std::fs::read_dir(from).map_err(|err| with_path(err, "scandir", from))? {
		let entry = entry.map_err(|err| with_path(err, "scandir", from))?;
		copy_entry(&entry, &to.join(entry.file_name()))?;
	}
	Ok(())
}

/// Copies one entry of a folder to `target`: a folder whole, a file flushed, a link as a link
/// (never followed). A socket or pipe holds no data and is left out.
pub fn copy_entry(entry: &std::fs::DirEntry, target: &Path) -> io::Result<()> {
	let kind = entry.file_type().map_err(|err| with_path(err, "lstat", &entry.path()))?;
	if kind.is_symlink() {
		copy_link(&entry.path(), target).map_err(|err| with_path(err, "symlink", &entry.path()))
	} else if kind.is_dir() {
		copy_dir(&entry.path(), target)
	} else if kind.is_file() {
		copy_synced(&entry.path(), target)
	} else {
		Ok(())
	}
}

#[cfg(unix)]
fn copy_link(source: &Path, target: &Path) -> io::Result<()> {
	std::os::unix::fs::symlink(std::fs::read_link(source)?, target)
}

#[cfg(windows)]
fn copy_link(source: &Path, target: &Path) -> io::Result<()> {
	let link = std::fs::read_link(source)?;
	if std::fs::metadata(source).is_ok_and(|meta| meta.is_dir()) { std::os::windows::fs::symlink_dir(link, target) } else { std::os::windows::fs::symlink_file(link, target) }
}

/// A copy that is on the disk before anything renames it into place.
pub fn copy_synced(from: &Path, to: &Path) -> io::Result<()> {
	std::fs::copy(from, to).map_err(|err| io::Error::new(err.kind(), format!("{} -> '{}'", node_error_message(&err, "copyfile", from), to.display())))?;
	flush(to).map_err(|err| with_path(err, "fsync", to))
}

#[cfg(unix)]
fn flush(file: &Path) -> io::Result<()> {
	std::fs::File::open(file)?.sync_all()
}

/// Windows flushes only through a handle open for writing ("Access is denied" otherwise), which a
/// read-only file refuses, so its read-only attribute is cleared for the flush and put back.
#[cfg(windows)]
#[expect(clippy::permissions_set_readonly_false, reason = "Windows has no world-writable bits; the attribute is put back")]
fn flush(file: &Path) -> io::Result<()> {
	let mut permissions = std::fs::metadata(file)?.permissions();
	let read_only = permissions.readonly();
	if read_only {
		permissions.set_readonly(false);
		std::fs::set_permissions(file, permissions.clone())?;
	}
	let flushed = std::fs::OpenOptions::new().write(true).open(file).and_then(|opened| opened.sync_all());
	if read_only {
		permissions.set_readonly(true);
		std::fs::set_permissions(file, permissions)?;
	}
	flushed
}

/// Removes a file or folder the app made and no longer needs: the temp file of a write that
/// failed, a cache entry, the folder of a finished run. Nothing reads it again, so a failure is
/// logged with the caller's place and not passed up; one already gone is no failure.
#[track_caller]
pub fn remove_leftover(path: &Path) {
	let removed = std::fs::symlink_metadata(path).and_then(|meta| if meta.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) });
	if let Err(err) = removed
		&& err.kind() != io::ErrorKind::NotFound
	{
		eprintln!("[{}] could not remove {}: {err}", std::panic::Location::caller(), path.display());
	}
}

/// Renames a file that cannot be read (not valid JSON, a picture that does not decode) to
/// `<file>.corrupt-<Date.now()>`, so the next save cannot overwrite it. Never fails: the read
/// still answers empty.
pub fn set_aside_corrupt(file: &Path) {
	if let Err(err) = set_aside(file) {
		eprintln!("[store] could not set {} aside: {err}", file.display());
	}
}

fn set_aside(file: &Path) -> io::Result<()> {
	let aside = format!("{}.corrupt-{}", file.display(), clock::now_ms());
	std::fs::rename(file, aside)?;
	eprintln!("[store] {} could not be read; kept it aside", file.display());
	Ok(())
}

/// A file's parsed JSON; a missing, unreadable or invalid file reads as None. Only for a file the
/// app does not rewrite or a read that must not rename: a data file the caller may save over uses
/// `load_json`, and one it only reads uses `read_json_or_set_aside`.
pub fn read_json(file: &Path) -> Option<Json> {
	parse(&read_text(file).ok()?).ok()
}

/// What was read, or None when there is nothing at its path.
pub fn if_there<T>(read: io::Result<T>) -> io::Result<Option<T>> {
	match read {
		Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
		read => read.map(Some),
	}
}

/// A file's text, for a caller that may save over the file or keep what it read. None only when
/// there is no such file; the error names the file.
pub fn text_if_there(file: &Path) -> Result<Option<String>, String> {
	if_there(read_text(file)).map_err(|err| node_error_message(&err, "open", file))
}

/// A data file's parsed JSON, for a caller that may save over the file. None means the file holds
/// nothing to lose: it is missing, or it was not valid JSON and is kept aside. A file that is
/// there but could not be read or kept aside is an error, and the caller must not save over it.
pub fn load_json(file: &Path) -> io::Result<Option<Json>> {
	let Some(raw) = if_there(while_held(|| read_text(file)))? else { return Ok(None) };
	match parse(&raw) {
		Ok(parsed) => Ok(Some(parsed)),
		Err(_) => set_aside(file).map(|()| None),
	}
}

/// `load_json` for a caller that never saves over what it read: an error is logged and reads as
/// None too.
pub fn read_json_or_set_aside(file: &Path) -> Option<Json> {
	load_json(file).unwrap_or_else(|err| {
		eprintln!("[store] could not read {}: {err}", file.display());
		None
	})
}

/// Node's error code for an fs error (`err.code`), e.g. "ENOENT".
pub fn error_code(err: &io::Error) -> Option<&'static str> {
	describe(err).map(|(code, _)| code)
}

/// Node's fs error message: `ENOENT: no such file or directory, open '/x'`.
pub fn node_error_message(err: &io::Error, syscall: &str, path: &Path) -> String {
	match describe(err) {
		Some((code, text)) => format!("{code}: {text}, {syscall} '{}'", path.display()),
		None => format!("{err}, {syscall} '{}'", path.display()),
	}
}

/// Why the disk refused a file, as a sentence for the learner. The caller logs the error itself.
pub fn plain_reason(err: &io::Error) -> &'static str {
	use io::ErrorKind as K;
	match err.kind() {
		K::StorageFull => "The disk is full.",
		K::PermissionDenied => "godspeed has no permission to do this.",
		K::ReadOnlyFilesystem => "The disk is read-only.",
		K::NotFound => "It isn't there any more.",
		_ => "The disk refused it.",
	}
}

/// libuv's code and text for an error.
fn describe(err: &io::Error) -> Option<(&'static str, &'static str)> {
	use io::ErrorKind as K;
	// EPERM (1) and EACCES (13) share a kind; the number is the same on macOS and Linux. On
	// Windows 1 is another error.
	if cfg!(unix) && err.raw_os_error() == Some(1) {
		return Some(("EPERM", "operation not permitted"));
	}
	Some(match err.kind() {
		K::NotFound => ("ENOENT", "no such file or directory"),
		K::PermissionDenied => ("EACCES", "permission denied"),
		K::AlreadyExists => ("EEXIST", "file already exists"),
		K::IsADirectory => ("EISDIR", "illegal operation on a directory"),
		K::NotADirectory => ("ENOTDIR", "not a directory"),
		K::DirectoryNotEmpty => ("ENOTEMPTY", "directory not empty"),
		K::ReadOnlyFilesystem => ("EROFS", "read-only file system"),
		K::InvalidFilename => ("ENAMETOOLONG", "name too long"),
		K::CrossesDevices => ("EXDEV", "cross-device link not permitted"),
		K::StorageFull => ("ENOSPC", "no space left on device"),
		K::ResourceBusy => ("EBUSY", "resource busy or locked"),
		K::InvalidInput => ("EINVAL", "invalid argument"),
		_ => return None,
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	fn dir(name: &str) -> std::path::PathBuf {
		let d = std::env::temp_dir().join(format!("gs-base-fsx-{name}-{}", ids::uuid()));
		std::fs::create_dir_all(&d).unwrap();
		d
	}

	#[test]
	fn a_plain_reason_has_no_error_code() {
		let reason = |kind: io::ErrorKind| plain_reason(&io::Error::from(kind));
		assert_eq!(reason(io::ErrorKind::StorageFull), "The disk is full.");
		assert_eq!(reason(io::ErrorKind::NotFound), "It isn't there any more.");
		assert_eq!(plain_reason(&io::Error::other("os error 5")), "The disk refused it.");
	}

	#[test]
	fn atomic_write_replaces_whole_and_leaves_no_temp() {
		let d = dir("write");
		let f = d.join("sub/a.json");
		write_text_atomic(&f, "one").unwrap();
		write_atomic(&f, b"two", Some(0o600)).unwrap();
		assert_eq!(read_text(&f).unwrap(), "two");
		assert_eq!(std::fs::read_dir(d.join("sub")).unwrap().count(), 1);
		set_aside_corrupt(&f);
		assert!(!f.exists());
		let aside = std::fs::read_dir(d.join("sub")).unwrap().next().unwrap().unwrap().file_name();
		assert!(aside.to_string_lossy().starts_with("a.json.corrupt-"));
		std::fs::remove_dir_all(d).unwrap();
	}

	#[cfg(unix)]
	#[test]
	fn text_written_over_a_file_keeps_its_permissions_and_a_link_to_it() {
		use std::os::unix::fs::PermissionsExt;
		let d = dir("over");
		let (file, link) = (d.join("kept/note.md"), d.join("note.md"));
		write_text_atomic(&file, "a longer first text").unwrap();
		std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
		std::os::unix::fs::symlink(&file, &link).unwrap();
		write_text_over(&link, "short").unwrap();
		assert_eq!(std::fs::read_link(&link).unwrap(), file, "the link is still a link");
		assert_eq!(read_text(&file).unwrap(), "short");
		assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);

		std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o400)).unwrap();
		assert_eq!(write_text_over(&file, "new").unwrap_err().kind(), io::ErrorKind::PermissionDenied);
		assert_eq!(read_text(&file).unwrap(), "short");
		assert_eq!(write_text_over(&d.join("gone.md"), "new").unwrap_err().kind(), io::ErrorKind::NotFound);
		assert_eq!((std::fs::read_dir(&d).unwrap().count(), std::fs::read_dir(d.join("kept")).unwrap().count()), (2, 1), "no temp file is left");
		std::fs::remove_dir_all(d).unwrap();
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn text_written_over_a_file_keeps_its_creation_date_and_attributes() {
		use std::os::macos::fs::FileTimesExt;
		let d = dir("over-mac");
		let file = d.join("note.md");
		write_text_atomic(&file, "one").unwrap();
		let created = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
		std::fs::File::options().write(true).open(&file).unwrap().set_times(std::fs::FileTimes::new().set_created(created)).unwrap();
		let xattr = |args: &[&str]| std::process::Command::new("/usr/bin/xattr").args(args).arg(&file).output().unwrap();
		assert!(xattr(&["-w", "godspeed.test", "mine"]).status.success());
		write_text_over(&file, "two").unwrap();
		assert_eq!(read_text(&file).unwrap(), "two");
		assert_eq!(std::fs::metadata(&file).unwrap().created().unwrap(), created);
		assert_eq!(xattr(&["-p", "godspeed.test"]).stdout, b"mine\n");
		std::fs::remove_dir_all(d).unwrap();
	}

	#[test]
	fn a_folder_copies_whole_with_each_file_flushed() {
		let d = dir("copy");
		write_text_atomic(&d.join("from/sub/a.json"), "one").unwrap();
		write_text_atomic(&d.join("from/b.txt"), "two").unwrap();
		// Git makes its object files read-only, so a plugin cloned into the data folder has some.
		let read_only = d.join("from/sub/object");
		write_text_atomic(&read_only, "three").unwrap();
		let mut permissions = std::fs::metadata(&read_only).unwrap().permissions();
		permissions.set_readonly(true);
		std::fs::set_permissions(&read_only, permissions).unwrap();
		#[cfg(unix)]
		std::os::unix::fs::symlink("b.txt", d.join("from/link")).unwrap();
		copy_dir(&d.join("from"), &d.join("to")).unwrap();
		assert_eq!(read_text(&d.join("to/sub/a.json")).unwrap(), "one");
		assert_eq!(read_text(&d.join("to/b.txt")).unwrap(), "two");
		assert_eq!(read_text(&d.join("to/sub/object")).unwrap(), "three");
		assert!(std::fs::metadata(d.join("to/sub/object")).unwrap().permissions().readonly(), "still read-only");
		#[cfg(unix)]
		assert_eq!(std::fs::read_link(d.join("to/link")).unwrap(), Path::new("b.txt"), "a link stays a link");
		std::fs::remove_dir_all(d).unwrap();
	}

	#[cfg(unix)]
	#[test]
	fn a_failed_copy_names_the_file_it_failed_on() {
		use std::os::unix::fs::PermissionsExt;
		let d = dir("copy-fails");
		let locked = d.join("from/sub/pic.png");
		write_text_atomic(&locked, "png").unwrap();
		std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
		let err = copy_dir(&d.join("from"), &d.join("to")).unwrap_err();
		std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
		assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
		assert_eq!(err.to_string(), format!("EACCES: permission denied, copyfile '{}' -> '{}'", locked.display(), d.join("to/sub/pic.png").display()));
		std::fs::remove_dir_all(d).unwrap();
	}

	#[test]
	fn leftover_temps_of_one_file_go_and_other_files_stay() {
		let d = dir("leftovers");
		for name in ["a.json", "a.json.tmp-0123abcd", "a.json.tmp-ffffffff", "a.json.tmp-xyz", "a.json.tmp-0123abcdef", "a.json.corrupt-1", "b.json", "b.json.tmp-0123abcd", "a.jsonx.tmp-0123abcd"] {
			write_text_atomic(&d.join(name), "x").unwrap();
		}
		remove_leftover_temps(&d.join("a.json"));
		let mut left: Vec<String> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
		left.sort();
		assert_eq!(left, ["a.json", "a.json.corrupt-1", "a.json.tmp-0123abcdef", "a.json.tmp-xyz", "a.jsonx.tmp-0123abcd", "b.json", "b.json.tmp-0123abcd"]);
		remove_leftover_temps(&d.join("gone/a.json"));
		std::fs::remove_dir_all(d).unwrap();
	}

	#[test]
	fn a_pair_written_in_pieces_is_whole_or_both_left_as_they_were() {
		let d = dir("pair");
		let (a, b) = (d.join("t.f32"), d.join("t.json"));
		write_atomic_pair(&a, |out| (0..3).try_for_each(|i| out.write_all(&[i])), &b, |out| out.write_all(b"one")).unwrap();
		assert_eq!((std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap()), (vec![0, 1, 2], b"one".to_vec()));
		let stop = |out: &mut dyn Write| {
			out.write_all(b"half")?;
			Err(io::Error::other("stopped"))
		};
		assert_eq!(write_atomic_pair(&a, |out| out.write_all(b"new"), &b, stop).unwrap_err().to_string(), "stopped");
		assert_eq!(write_atomic_pair(&a, stop, &b, |out| out.write_all(b"new")).unwrap_err().to_string(), "stopped");
		assert_eq!((std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap()), (vec![0, 1, 2], b"one".to_vec()));
		assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
		std::fs::remove_dir_all(d).unwrap();
	}

	#[test]
	fn a_batch_written_atomically_stages_every_file_before_renaming_any() {
		let d = dir("batch");
		let (a, b, c) = (d.join("a.jsonl"), d.join("b.jsonl"), d.join("c.json"));
		write_atomic_batch([(a.as_path(), b"a1\n".as_slice()), (b.as_path(), b"b1\n".as_slice()), (c.as_path(), b"{}".as_slice())]).unwrap();
		assert_eq!((std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap(), std::fs::read(&c).unwrap()), (b"a1\n".to_vec(), b"b1\n".to_vec(), b"{}".to_vec()));
		// A staging failure on a later target (its parent path is an existing file) happens before
		// any rename, so earlier targets stay untouched and their staged temp files are cleaned up.
		let impossible = c.join("child.json");
		assert!(write_atomic_batch([(a.as_path(), b"a2\n".as_slice()), (impossible.as_path(), b"nope".as_slice())]).is_err());
		assert_eq!(std::fs::read(&a).unwrap(), b"a1\n");
		let mut entries: Vec<String> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
		entries.sort();
		assert_eq!(entries, ["a.jsonl", "b.jsonl", "c.json"]);
		std::fs::remove_dir_all(d).unwrap();
	}

	#[test]
	fn removing_a_missing_file_is_fine_and_other_failures_read_like_node() {
		let d = dir("remove");
		let f = d.join("a.txt");
		write_text_atomic(&f, "x").unwrap();
		remove_if_present(&f, "rm").unwrap();
		assert!(!f.exists());
		remove_if_present(&f, "rm").unwrap();
		assert!(remove_if_present(&d, "rm").is_err());
		let reason = remove_if_present(&d, "unlink").unwrap_err();
		assert!(reason.ends_with(&format!("unlink '{}'", d.display())), "{reason}");
		std::fs::remove_dir_all(d).unwrap();
	}

	#[test]
	fn json_reads_back_and_a_broken_file_is_set_aside() {
		let d = dir("json");
		let f = d.join("a.json");
		assert_eq!(read_json_or_set_aside(&f), None);
		write_text_atomic(&f, r#"{"a":1}"#).unwrap();
		assert_eq!(read_json_or_set_aside(&f).unwrap()["a"].as_i64(), Some(1));
		write_text_atomic(&f, "{").unwrap();
		assert_eq!(read_json_or_set_aside(&f), None);
		assert!(!f.exists());
		assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
		std::fs::remove_dir_all(d).unwrap();
	}

	#[test]
	fn a_file_that_is_there_but_cannot_be_read_is_an_error_and_not_an_empty_one() {
		let d = dir("json-unreadable");
		assert_eq!(load_json(&d.join("missing.json")).unwrap(), None);
		// A folder where the file should be: every system refuses to read it as a file.
		let held = d.join("held.json");
		std::fs::create_dir(&held).unwrap();
		assert!(load_json(&held).is_err());
		assert_eq!(read_json_or_set_aside(&held), None);
		assert!(held.exists(), "it was not set aside");
		std::fs::remove_dir_all(d).unwrap();
	}

	#[test]
	fn modified_ms_adds_seconds_and_nanoseconds_like_node() {
		let d = dir("mtime");
		let f = d.join("a.txt");
		write_text_atomic(&f, "x").unwrap();
		// A time where (secs + nanos / 1e9) * 1000 gives 1700000000123.457 instead.
		let at = std::time::UNIX_EPOCH + std::time::Duration::new(1_700_000_000, 123_456_900);
		std::fs::File::options().write(true).open(&f).unwrap().set_modified(at).unwrap();
		assert_eq!(modified_ms(&std::fs::metadata(&f).unwrap()), 1_700_000_000_123.456_8);
		std::fs::remove_dir_all(d).unwrap();
	}

	#[test]
	fn a_temp_dir_is_new_each_time_and_a_missing_parent_reads_like_mkdtemp() {
		let d = dir("mkdtemp");
		let one = make_temp_dir(&d, "run-").unwrap();
		let two = make_temp_dir(&d, "run-").unwrap();
		assert_ne!(one, two);
		let name = one.file_name().unwrap().to_string_lossy().into_owned();
		assert!(name.starts_with("run-") && name.len() == 10, "{name}");
		let gone = d.join("gone");
		assert_eq!(make_temp_dir(&gone, "run-").unwrap_err(), format!("ENOENT: no such file or directory, mkdtemp '{}'", gone.join("run-XXXXXX").display()));
		std::fs::remove_dir_all(d).unwrap();
	}

	#[test]
	fn the_long_path_prefix_is_dropped() {
		let plain = |p: &str| without_long_prefix(PathBuf::from(p)).to_string_lossy().into_owned();
		assert_eq!(plain(r"\\?\C:\a\b"), r"C:\a\b");
		assert_eq!(plain(r"\\?\UNC\server\share\a"), r"\\server\share\a");
		assert_eq!(plain(r"\\?\Volume{x}\a"), r"\\?\Volume{x}\a");
		assert_eq!(plain("/a/b"), "/a/b");
	}

	#[tokio::test]
	async fn real_path_and_folder_containment_resolve_links_and_block_escapes() {
		let d = dir("inside");
		let folder = d.join("work");
		let outside = d.join("outside");
		std::fs::create_dir_all(folder.join("sub")).unwrap();
		std::fs::create_dir_all(&outside).unwrap();
		write_text_atomic(&folder.join("sub/a.txt"), "ok").unwrap();
		write_text_atomic(&outside.join("secret.txt"), "no").unwrap();

		let root = try_real_path(&folder).unwrap();
		assert_eq!(real_path(&folder), Some(root.clone()));
		assert_eq!(real_path_async(&folder).await, Some(root.clone()));
		assert!(try_real_path(&d.join("missing")).is_err());
		assert_eq!(real_path(&d.join("missing")), None);
		assert_eq!(real_path_async(&d.join("missing")).await, None);

		assert!(is_path_inside_folder("sub/a.txt", &folder, false));
		assert!(is_path_inside_folder("sub/new/file.txt", &folder, false));
		assert!(is_path_inside_folder(&root.join("sub/a.txt").to_string_lossy(), &folder, false));
		assert!(!is_path_inside_folder(".", &folder, false));
		assert!(is_path_inside_folder(".", &folder, true));
		assert!(!is_path_inside_folder("", &folder, true));
		assert!(!is_path_inside_folder("../outside/secret.txt", &folder, true));
		assert!(!is_path_inside_folder("~/secret.txt", &folder, true));
		assert!(!is_path_inside_folder("sub/\0bad.txt", &folder, true));
		assert!(!is_path_inside_folder(&outside.join("secret.txt").to_string_lossy(), &folder, true));

		#[cfg(unix)]
		{
			std::os::unix::fs::symlink(folder.join("sub/a.txt"), folder.join("inner_link.txt")).unwrap();
			std::os::unix::fs::symlink(&outside, folder.join("escape_dir")).unwrap();
			std::os::unix::fs::symlink(outside.join("not_yet.txt"), folder.join("dangling.txt")).unwrap();
			assert!(is_path_inside_folder("inner_link.txt", &folder, false));
			assert!(!is_path_inside_folder("escape_dir/secret.txt", &folder, false));
			assert!(!is_path_inside_folder("dangling.txt", &folder, false));
		}
		std::fs::remove_dir_all(d).unwrap();
	}

	#[test]
	fn errors_read_like_node() {
		let missing = Path::new("/nonexistent-gs/x");
		let err = std::fs::read(missing).unwrap_err();
		assert_eq!(node_error_message(&err, "open", missing), "ENOENT: no such file or directory, open '/nonexistent-gs/x'");
		assert_eq!(error_code(&err), Some("ENOENT"));
	}

	#[test]
	fn regular_and_missing_files_are_not_dataless() {
		let d = dir("dataless");
		let file = d.join("local.txt");
		write_text_atomic(&file, "hello").unwrap();
		assert!(!is_dataless_file(&file));
		assert!(!is_dataless_file(&d.join("missing.txt")));
		#[cfg(unix)]
		{
			let link = d.join("link.txt");
			std::os::unix::fs::symlink(&file, &link).unwrap();
			assert!(!is_dataless_file(&link));

			let broken = d.join("broken.txt");
			std::os::unix::fs::symlink(d.join("does-not-exist.txt"), &broken).unwrap();
			assert!(!is_dataless_file(&broken));

			let loop_a = d.join("loop_a");
			let loop_b = d.join("loop_b");
			std::os::unix::fs::symlink(&loop_b, &loop_a).unwrap();
			std::os::unix::fs::symlink(&loop_a, &loop_b).unwrap();
			assert!(!is_dataless_file(&loop_a));
		}
		#[cfg(target_os = "macos")]
		{
			assert!(has_dataless_flag(SF_DATALESS));
			assert!(has_dataless_flag(SF_DATALESS | 0x0000_0002));
			assert!(!has_dataless_flag(0));
			assert!(!has_dataless_flag(0x0000_0002));
		}
		std::fs::remove_dir_all(d).unwrap();
	}
}
