//! Platform-specific update installation run on quit after services stop:
//! - macOS: unpacks `.app.tar.gz` into a sibling staging dir, replaces the enclosing `.app` bundle
//!   with backup/rollback (falling back to an admin prompt if not writable), and optionally relaunches.
//! - Windows: writes the verified `-setup.exe` to temp and launches NSIS in passive mode.
//! - Linux: atomically replaces `$APPIMAGE` when running as an AppImage, or skips cleanly for `.deb`.

use std::io::Cursor;
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use tar::Archive;

/// Unpacks a gzipped tar archive into `dest`, rejecting path traversal (`..`, absolute paths,
/// or prefixes). When `strip_top` is true, removes the single leading archive folder (such as
/// `godspeed.app/` inside macOS `.app.tar.gz` bundles).
#[cfg_attr(not(any(test, target_os = "macos", target_os = "linux")), expect(dead_code, reason = "used on macOS and Linux updater installs and unit tests"))]
pub(crate) fn unpack_tar_gz(bytes: &[u8], dest: &Path, strip_top: bool) -> Result<Vec<PathBuf>, String> {
	std::fs::create_dir_all(dest).map_err(|err| format!("couldn't create staging folder: {err}"))?;
	let decoder = GzDecoder::new(Cursor::new(bytes));
	let mut archive = Archive::new(decoder);
	let mut unpacked = Vec::new();
	let entries = archive.entries().map_err(|err| format!("couldn't read update archive: {err}"))?;
	for entry in entries {
		let mut entry = entry.map_err(|err| format!("corrupt archive entry: {err}"))?;
		let raw_path = entry.path().map_err(|err| format!("invalid archive entry path: {err}"))?.into_owned();
		let rel = safe_relative_path(&raw_path, strip_top)?;
		if rel.as_os_str().is_empty() {
			continue;
		}
		let entry_type = entry.header().entry_type();
		if entry_type.is_symlink() || entry_type.is_hard_link() {
			let link = entry.link_name().map_err(|err| format!("invalid archive link target: {err}"))?;
			if let Some(link) = link {
				check_link_stays_inside(&rel, &link, entry_type.is_hard_link(), strip_top)?;
			}
		}
		let target = dest.join(&rel);
		if let Some(parent) = target.parent() {
			std::fs::create_dir_all(parent).map_err(|err| format!("couldn't create parent folder: {err}"))?;
		}
		entry.unpack(&target).map_err(|err| format!("couldn't unpack {}: {err}", rel.display()))?;
		unpacked.push(target);
	}
	Ok(unpacked)
}

fn check_link_stays_inside(entry_rel: &Path, link: &Path, is_hard_link: bool, strip_top: bool) -> Result<(), String> {
	if is_hard_link {
		let _ = safe_relative_path(link, strip_top)?;
		return Ok(());
	}
	let mut depth = entry_rel.parent().map_or(0usize, |p| p.components().filter(|c| matches!(c, Component::Normal(_))).count());
	for comp in link.components() {
		match comp {
			Component::CurDir => {}
			Component::Normal(_) => depth += 1,
			Component::ParentDir => {
				let Some(next) = depth.checked_sub(1) else {
					return Err(format!("refused escaping link target in update archive: {}", link.display()));
				};
				depth = next;
			}
			Component::RootDir | Component::Prefix(_) => {
				return Err(format!("refused absolute link target in update archive: {}", link.display()));
			}
		}
	}
	Ok(())
}

fn safe_relative_path(raw: &Path, strip_top: bool) -> Result<PathBuf, String> {
	let mut out = PathBuf::new();
	let mut skipped = !strip_top;
	for comp in raw.components() {
		match comp {
			Component::CurDir => {}
			Component::Normal(part) => {
				if !skipped {
					skipped = true;
					continue;
				}
				out.push(part);
			}
			Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
				return Err(format!("refused unsafe path in update archive: {}", raw.display()));
			}
		}
	}
	Ok(out)
}

/// Locates the enclosing `.app` bundle from an executable path (`.../godspeed.app/Contents/MacOS/godspeed`).
#[cfg_attr(not(any(test, target_os = "macos")), expect(dead_code, reason = "used on macOS updater installs and unit tests"))]
pub(crate) fn mac_bundle_from_exe(exe: &Path) -> Option<PathBuf> {
	let macos_dir = exe.parent()?;
	if macos_dir.file_name().and_then(|n| n.to_str()) != Some("MacOS") {
		return None;
	}
	let contents_dir = macos_dir.parent()?;
	if contents_dir.file_name().and_then(|n| n.to_str()) != Some("Contents") {
		return None;
	}
	let bundle = contents_dir.parent()?;
	bundle.extension().and_then(|e| e.to_str()).filter(|e| e.eq_ignore_ascii_case("app")).map(|_| bundle.to_path_buf())
}

/// Quotes `text` safely for POSIX `/bin/sh` using single quotes.
#[cfg_attr(not(any(test, target_os = "macos")), expect(dead_code, reason = "used on macOS admin install fallback and unit tests"))]
pub(crate) fn shell_quote(text: &str) -> String {
	format!("'{}'", text.replace('\'', "'\\''"))
}

/// Quotes `text` as an AppleScript string literal.
#[cfg_attr(not(any(test, target_os = "macos")), expect(dead_code, reason = "used on macOS admin install fallback and unit tests"))]
pub(crate) fn applescript_quote(text: &str) -> String {
	let escaped = text.replace('\\', "\\\\").replace('"', "\\\"");
	format!("\"{escaped}\"")
}

/// Installs verified update `bytes` for the running platform.
#[cfg_attr(not(test), expect(dead_code, reason = "wired into app shell quit hook"))]
pub(crate) fn install_verified(version: &str, bytes: &[u8], restart: bool) -> Result<(), String> {
	#[cfg(target_os = "macos")]
	{
		install_macos(version, bytes, restart)
	}
	#[cfg(target_os = "windows")]
	{
		install_windows(version, bytes, restart)
	}
	#[cfg(target_os = "linux")]
	{
		install_linux(version, bytes, restart)
	}
	#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
	{
		let _ = (version, bytes, restart);
		Err("updates are not supported on this platform".to_owned())
	}
}

#[cfg(target_os = "macos")]
fn install_macos(version: &str, bytes: &[u8], restart: bool) -> Result<(), String> {
	use std::os::unix::fs::PermissionsExt;
	use std::process::Command;

	let exe = std::env::current_exe().map_err(|err| format!("couldn't locate executable: {err}"))?;
	let bundle = mac_bundle_from_exe(&exe).ok_or_else(|| format!("executable is not inside a .app bundle: {}", exe.display()))?;
	let parent = bundle.parent().ok_or("bundle has no parent folder")?;
	let stamp = format!("{}-{}", version, gs_base::ids::uuid());
	let staging = parent.join(format!(".godspeed-update-staged-{stamp}"));
	let backup = parent.join(format!(".godspeed-update-backup-{stamp}"));

	// Stage beside the bundle when writable so renames stay on one volume; otherwise stage in temp.
	let (staged_dir, backup_dir) = if std::fs::create_dir(&staging).is_ok() {
		(staging, backup)
	} else {
		let tmp = std::env::temp_dir();
		(tmp.join(format!("godspeed-update-staged-{stamp}")), tmp.join(format!("godspeed-update-backup-{stamp}")))
	};

	if let Err(err) = unpack_tar_gz(bytes, &staged_dir, true) {
		cleanup_dir(&staged_dir, "staged update folder");
		return Err(err);
	}
	std::fs::set_permissions(&staged_dir, std::fs::Permissions::from_mode(0o755)).map_err(|err| format!("couldn't set bundle permissions: {err}"))?;

	let replaced = replace_dir_with_backup(&bundle, &staged_dir, &backup_dir);
	match replaced {
		Ok(()) => {}
		Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
			install_macos_privileged(&bundle, &staged_dir, &backup_dir)?;
		}
		Err(err) => {
			cleanup_dir(&staged_dir, "staged update folder");
			return Err(format!("couldn't replace app bundle: {err}"));
		}
	}

	if let Err(err) = Command::new("touch").arg(&bundle).status() {
		eprintln!("[updater] couldn't touch updated bundle: {err}");
	}
	if restart
		&& let Err(err) = Command::new("open").arg("-n").arg(&bundle).spawn()
	{
		eprintln!("updater error: couldn't relaunch updated bundle: {err}");
	}
	Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn cleanup_dir(path: &Path, label: &str) {
	if let Err(err) = std::fs::remove_dir_all(path)
		&& err.kind() != std::io::ErrorKind::NotFound
	{
		eprintln!("[updater] couldn't remove {label} ({}): {err}", path.display());
	}
}

#[cfg(target_os = "macos")]
fn replace_dir_with_backup(target: &Path, staged: &Path, backup: &Path) -> std::io::Result<()> {
	std::fs::rename(target, backup)?;
	if let Err(err) = std::fs::rename(staged, target) {
		if let Err(restore_err) = std::fs::rename(backup, target) {
			eprintln!("[updater] couldn't restore previous bundle from {}: {restore_err}", backup.display());
		}
		return Err(err);
	}
	cleanup_dir(backup, "previous bundle backup");
	Ok(())
}

#[cfg(target_os = "macos")]
fn install_macos_privileged(bundle: &Path, staged: &Path, backup: &Path) -> Result<(), String> {
	use std::process::Command;

	let b = shell_quote(&bundle.to_string_lossy());
	let s = shell_quote(&staged.to_string_lossy());
	let bak = shell_quote(&backup.to_string_lossy());
	let cmd = format!("mv {b} {bak} && (mv {s} {b} && rm -rf {bak} || (mv {bak} {b}; exit 1))");
	let script = format!("do shell script {} with administrator privileges", applescript_quote(&cmd));
	let output = Command::new("osascript").arg("-e").arg(&script).output().map_err(|err| format!("couldn't run administrator install prompt: {err}"))?;
	if !output.status.success() {
		cleanup_dir(staged, "staged update folder");
		let stderr = String::from_utf8_lossy(&output.stderr);
		return Err(format!("administrator install failed: {}", stderr.trim()));
	}
	Ok(())
}

#[cfg(target_os = "windows")]
fn install_windows(version: &str, bytes: &[u8], restart: bool) -> Result<(), String> {
	use std::process::Command;

	let installer = std::env::temp_dir().join(format!("godspeed-update-{version}-{}-setup.exe", gs_base::ids::uuid()));
	gs_base::fsx::write_atomic(&installer, bytes, None).map_err(|err| format!("couldn't write Windows installer: {err}"))?;
	let mut cmd = Command::new(&installer);
	cmd.arg("/P").arg("/UPDATE");
	if restart {
		cmd.arg("/R");
	}
	cmd.spawn().map_err(|err| format!("couldn't start Windows installer: {err}"))?;
	Ok(())
}

#[cfg(target_os = "linux")]
fn install_linux(version: &str, bytes: &[u8], restart: bool) -> Result<(), String> {
	use std::os::unix::fs::PermissionsExt;
	use std::process::Command;

	let Some(appimage_os) = std::env::var_os("APPIMAGE") else {
		eprintln!("updater: skipping install for {version} (not running from an AppImage)");
		return Ok(());
	};
	let appimage = PathBuf::from(appimage_os);
	let parent = appimage.parent().ok_or("APPIMAGE has no parent folder")?;
	let stamp = format!("{version}-{}", gs_base::ids::uuid());
	let staged_file = parent.join(format!(".godspeed-update-{stamp}.AppImage"));
	let perms = std::fs::metadata(&appimage).map(|m| m.permissions()).unwrap_or_else(|_| std::fs::Permissions::from_mode(0o755));

	// Support both raw AppImage payloads (as scripts/release-assets.mjs signs) and gzipped tarballs.
	let is_gzip = bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b;
	if is_gzip {
		let tmp_dir = parent.join(format!(".godspeed-update-dir-{stamp}"));
		let res = unpack_tar_gz(bytes, &tmp_dir, false).and_then(|unpacked| {
			let extracted = unpacked.into_iter().find(|p| p.is_file()).ok_or_else(|| "Linux update archive held no file".to_owned())?;
			std::fs::rename(&extracted, &staged_file).map_err(|err| format!("couldn't stage extracted AppImage: {err}"))
		});
		cleanup_dir(&tmp_dir, "Linux update staging folder");
		res?;
	} else {
		gs_base::fsx::write_atomic(&staged_file, bytes, None).map_err(|err| format!("couldn't write staged AppImage: {err}"))?;
	}
	std::fs::set_permissions(&staged_file, perms).map_err(|err| format!("couldn't set AppImage permissions: {err}"))?;
	std::fs::rename(&staged_file, &appimage).map_err(|err| format!("couldn't replace AppImage: {err}"))?;
	if restart
		&& let Err(err) = Command::new(&appimage).spawn()
	{
		eprintln!("updater error: couldn't relaunch updated AppImage: {err}");
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use flate2::Compression;
	use flate2::write::GzEncoder;

	use super::*;

	fn build_tar_gz(entries: &[(&str, &[u8])]) -> Vec<u8> {
		let gz = GzEncoder::new(Vec::new(), Compression::default());
		let mut builder = tar::Builder::new(gz);
		for &(path, data) in entries {
			let mut header = tar::Header::new_gnu();
			header.set_size(data.len() as u64);
			header.set_mode(0o644);
			header.set_cksum();
			builder.append_data(&mut header, path, data).unwrap();
		}
		builder.into_inner().unwrap().finish().unwrap()
	}

	#[test]
	fn unpack_tar_gz_extracts_bundle_and_strips_top_folder() {
		let dir = std::env::temp_dir().join(format!("gs-updater-unpack-{}", gs_base::ids::uuid()));
		let archive = build_tar_gz(&[("godspeed.app/Contents/Info.plist", b"<plist/>"), ("godspeed.app/Contents/MacOS/godspeed", b"bin")]);
		let files = unpack_tar_gz(&archive, &dir, true).unwrap();
		assert_eq!(files.len(), 2);
		assert_eq!(std::fs::read(dir.join("Contents/Info.plist")).unwrap(), b"<plist/>");
		assert_eq!(std::fs::read(dir.join("Contents/MacOS/godspeed")).unwrap(), b"bin");
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[test]
	fn unpack_tar_gz_refuses_path_traversal() {
		let dir = std::env::temp_dir().join(format!("gs-updater-bad-{}", gs_base::ids::uuid()));
		// Build a raw tar entry with `../escape.txt` by hand so tar::Builder doesn't reject it first.
		let mut raw = [0u8; 1024];
		let name = b"../escape.txt";
		raw[..name.len()].copy_from_slice(name);
		raw[100..107].copy_from_slice(b"0000644");
		raw[108..115].copy_from_slice(b"0000000");
		raw[116..123].copy_from_slice(b"0000000");
		raw[124..135].copy_from_slice(b"00000000000");
		raw[136..147].copy_from_slice(b"00000000000");
		raw[148..156].copy_from_slice(b"        ");
		raw[156] = b'0';
		let sum: u32 = raw[..512].iter().map(|&b| u32::from(b)).sum();
		let chk = format!("{sum:06o}\0 ");
		raw[148..156].copy_from_slice(chk.as_bytes());
		let mut gz = GzEncoder::new(Vec::new(), Compression::default());
		std::io::Write::write_all(&mut gz, &raw).unwrap();
		let bytes = gz.finish().unwrap();

		assert!(unpack_tar_gz(&bytes, &dir, false).is_err());
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn replace_dir_with_backup_swaps_and_cleans_backup() {
		let root = std::env::temp_dir().join(format!("gs-updater-swap-{}", gs_base::ids::uuid()));
		let target = root.join("godspeed.app");
		let staged = root.join("staged");
		let backup = root.join("backup");
		std::fs::create_dir_all(&target).unwrap();
		std::fs::create_dir_all(&staged).unwrap();
		gs_base::fsx::write_text_atomic(&target.join("ver.txt"), "old").unwrap();
		gs_base::fsx::write_text_atomic(&staged.join("ver.txt"), "new").unwrap();
		replace_dir_with_backup(&target, &staged, &backup).unwrap();
		assert_eq!(std::fs::read_to_string(target.join("ver.txt")).unwrap(), "new");
		assert!(!backup.exists());
		assert!(!staged.exists());
		let _ = std::fs::remove_dir_all(&root);
	}

	#[test]
	fn unpack_tar_gz_refuses_escaping_relative_links_and_allows_intra_bundle_symlink() {
		let dir = std::env::temp_dir().join(format!("gs-updater-symlink-{}", gs_base::ids::uuid()));
		let make_link_archive = |kind: tar::EntryType, entry_path: &str, target: &str| {
			let gz = GzEncoder::new(Vec::new(), Compression::default());
			let mut builder = tar::Builder::new(gz);
			let mut header = tar::Header::new_gnu();
			header.set_entry_type(kind);
			header.set_size(0);
			header.set_mode(0o777);
			header.set_cksum();
			builder.append_link(&mut header, entry_path, target).unwrap();
			builder.into_inner().unwrap().finish().unwrap()
		};

		let escaping_symlink = make_link_archive(tar::EntryType::Symlink, "godspeed.app/Contents/MacOS/foo", "../../../etc/passwd");
		assert!(unpack_tar_gz(&escaping_symlink, &dir, true).is_err(), "escaping relative symlink must be rejected");

		let escaping_hardlink = make_link_archive(tar::EntryType::Link, "godspeed.app/Contents/MacOS/bar", "../../../etc/passwd");
		assert!(unpack_tar_gz(&escaping_hardlink, &dir, true).is_err(), "escaping relative hardlink must be rejected");

		let inside = make_link_archive(tar::EntryType::Symlink, "godspeed.app/Contents/MacOS/helper", "../Resources/helper");
		assert!(unpack_tar_gz(&inside, &dir, true).is_ok(), "intra-bundle relative symlink should unpack");
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[test]
	fn mac_bundle_path_and_quoting_helpers_behave_cleanly() {
		assert_eq!(mac_bundle_from_exe(Path::new("/Applications/godspeed.app/Contents/MacOS/godspeed")), Some(PathBuf::from("/Applications/godspeed.app")));
		assert_eq!(mac_bundle_from_exe(Path::new("/tmp/target/debug/godspeed-app")), None);
		assert_eq!(shell_quote("/Applications/Sean's App.app"), "'/Applications/Sean'\\''s App.app'");
		assert_eq!(applescript_quote(r#"mv "a" \b"#), r#""mv \"a\" \\b""#);
	}
}
