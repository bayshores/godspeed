//! Platform-specific update installation run on quit after services stop:
//! - macOS: unpacks `.app.tar.gz` into a sibling staging dir, replaces the enclosing `.app` bundle
//!   with backup/rollback (falling back to an admin prompt if not writable).
//! - Windows: writes the verified `-setup.exe` to temp and launches NSIS in passive mode. It still
//!   runs when this app quits, so a later start deletes the file.
//! - Linux: atomically replaces `$APPIMAGE` when running as an AppImage, or installs the `.deb`
//!   through `pkexec apt-get` when installed from one.
//!
//! When the learner asked for a restart, the app then starts again, whether or not the install
//! worked.

#[cfg(any(test, target_os = "macos", target_os = "linux"))]
use std::ffi::OsString;
#[cfg(any(test, target_os = "macos", target_os = "linux"))]
use std::io::Cursor;
#[cfg(any(test, target_os = "macos", target_os = "linux"))]
use std::path::Component;
use std::path::{Path, PathBuf};

#[cfg(any(test, target_os = "macos", target_os = "linux"))]
use flate2::read::GzDecoder;
use gs_base::child_env::own_appimage_path;
#[cfg(any(test, target_os = "macos", target_os = "linux"))]
use tar::Archive;

/// Unpacks a gzipped tar archive into `dest`, rejecting path traversal (`..`, absolute paths,
/// prefixes), symlink-ancestor writes, and escaping symlinks or hard links. When `strip_top` is
/// true, removes the single leading archive folder (such as `godspeed.app/` inside macOS
/// `.app.tar.gz` bundles).
#[cfg(any(test, target_os = "macos", target_os = "linux"))]
pub(crate) fn unpack_tar_gz(bytes: &[u8], dest: &Path, strip_top: bool) -> Result<Vec<PathBuf>, String> {
	std::fs::create_dir_all(dest).map_err(|err| format!("couldn't create staging folder: {err}"))?;
	let canonical_dest = gs_base::fsx::try_real_path(dest).map_err(|err| format!("couldn't resolve staging folder: {err}"))?;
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
		reject_symlink_ancestors(dest, &rel)?;
		let target = dest.join(&rel);
		if std::fs::symlink_metadata(&target).is_ok_and(|meta| meta.file_type().is_symlink()) {
			return Err(format!("refused overwrite through existing symlink in update archive: {}", rel.display()));
		}
		let entry_type = entry.header().entry_type();
		if entry_type.is_symlink() {
			let link = entry.link_name().map_err(|err| format!("invalid archive link target: {err}"))?.ok_or_else(|| {
				format!("missing symlink target in update archive: {}", rel.display())
			})?;
			check_symlink_stays_inside(dest, &rel, &link)?;
		}
		if entry_type.is_hard_link() {
			let link = entry.link_name().map_err(|err| format!("invalid archive link target: {err}"))?.ok_or_else(|| {
				format!("missing hard link target in update archive: {}", rel.display())
			})?;
			let link_rel = safe_relative_path(&link, strip_top)?;
			if link_rel.as_os_str().is_empty() {
				return Err(format!("refused empty hard link target in update archive: {}", rel.display()));
			}
			reject_symlink_ancestors(dest, &link_rel)?;
			let link_source = dest.join(&link_rel);
			let meta = std::fs::symlink_metadata(&link_source).map_err(|err| format!("couldn't resolve hard link target {}: {err}", link_rel.display()))?;
			if meta.file_type().is_symlink() {
				return Err(format!("refused hard link to symlink in update archive: {}", link_rel.display()));
			}
			let canonical_source = gs_base::fsx::try_real_path(&link_source).map_err(|err| format!("couldn't verify hard link target {}: {err}", link_rel.display()))?;
			if !canonical_source.starts_with(&canonical_dest) {
				return Err(format!("refused escaping hard link target in update archive: {}", link.display()));
			}
			ensure_safe_parent(&target, &canonical_dest)?;
			std::fs::hard_link(&link_source, &target).map_err(|err| format!("couldn't create hard link {}: {err}", rel.display()))?;
			unpacked.push(target);
			continue;
		}
		ensure_safe_parent(&target, &canonical_dest)?;
		entry.unpack(&target).map_err(|err| format!("couldn't unpack {}: {err}", rel.display()))?;
		unpacked.push(target);
	}
	Ok(unpacked)
}

#[cfg(any(test, target_os = "macos", target_os = "linux"))]
fn ensure_safe_parent(target: &Path, canonical_dest: &Path) -> Result<(), String> {
	if let Some(parent) = target.parent() {
		std::fs::create_dir_all(parent).map_err(|err| format!("couldn't create parent folder: {err}"))?;
		let canonical_parent = gs_base::fsx::try_real_path(parent).map_err(|err| format!("couldn't verify parent folder: {err}"))?;
		if !canonical_parent.starts_with(canonical_dest) {
			return Err(format!("refused path escaping staging folder: {}", target.display()));
		}
	}
	Ok(())
}

#[cfg(any(test, target_os = "macos", target_os = "linux"))]
fn reject_symlink_ancestors(dest: &Path, rel: &Path) -> Result<(), String> {
	let Some(parent) = rel.parent() else { return Ok(()) };
	let mut cur = dest.to_path_buf();
	for comp in parent.components() {
		if let Component::Normal(part) = comp {
			cur.push(part);
			match std::fs::symlink_metadata(&cur) {
				Ok(meta) if meta.file_type().is_symlink() => {
					return Err(format!("refused symlink ancestor in update archive: {}", rel.display()));
				}
				Ok(meta) if !meta.is_dir() => {
					return Err(format!("refused non-directory ancestor in update archive: {}", rel.display()));
				}
				Ok(_) => {}
				Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
				Err(err) => return Err(format!("couldn't inspect ancestor folder {}: {err}", cur.display())),
			}
		}
	}
	Ok(())
}

#[cfg(any(test, target_os = "macos", target_os = "linux"))]
fn check_symlink_stays_inside(dest: &Path, entry_rel: &Path, link: &Path) -> Result<(), String> {
	let mut resolved: Vec<OsString> = entry_rel
		.parent()
		.into_iter()
		.flat_map(Path::components)
		.filter_map(|c| match c {
			Component::Normal(part) => Some(part.to_os_string()),
			_ => None,
		})
		.collect();
	resolve_symlink_components(dest, &mut resolved, link, 16)
}

#[cfg(any(test, target_os = "macos", target_os = "linux"))]
fn resolve_symlink_components(dest: &Path, resolved: &mut Vec<OsString>, link: &Path, hops_left: usize) -> Result<(), String> {
	for comp in link.components() {
		match comp {
			Component::CurDir => {}
			Component::ParentDir => {
				if resolved.pop().is_none() {
					return Err(format!("refused escaping link target in update archive: {}", link.display()));
				}
			}
			Component::Normal(part) => {
				resolved.push(part.to_os_string());
				let candidate = resolved.iter().fold(dest.to_path_buf(), |acc, p| acc.join(p));
				if std::fs::symlink_metadata(&candidate).is_ok_and(|meta| meta.file_type().is_symlink()) {
					let next_hops = hops_left.checked_sub(1).ok_or_else(|| format!("refused symlink loop in update archive: {}", link.display()))?;
					let nested = std::fs::read_link(&candidate).map_err(|err| format!("couldn't read staged symlink: {err}"))?;
					resolved.pop();
					resolve_symlink_components(dest, resolved, &nested, next_hops)?;
				}
			}
			Component::RootDir | Component::Prefix(_) => {
				return Err(format!("refused absolute link target in update archive: {}", link.display()));
			}
		}
	}
	Ok(())
}

#[cfg(any(test, target_os = "macos", target_os = "linux"))]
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

/// Whether no update can replace the app running from `exe` until the learner moves it. A Mac app
/// opened from its disk image sits on a read-only volume, and so does the copy macOS makes of a
/// downloaded app that was never moved (App Translocation). An administrator cannot write there
/// either.
pub(crate) fn must_move(exe: &Path) -> bool {
	mac_bundle_from_exe(exe)
		.is_some_and(|bundle| bundle.components().any(|part| part.as_os_str() == "AppTranslocation") || on_read_only_volume(&bundle))
}

#[cfg(target_os = "macos")]
fn on_read_only_volume(path: &Path) -> bool {
	match rustix::fs::statvfs(path) {
		Ok(volume) => volume.f_flag.contains(rustix::fs::StatVfsMountFlags::RDONLY),
		Err(err) => {
			// Taken for writable, so an update is still offered and its install says what is wrong.
			eprintln!("[updater] couldn't read the volume of {}: {err}", path.display());
			false
		}
	}
}

/// Only a Mac runs an app from its download.
#[cfg(not(target_os = "macos"))]
fn on_read_only_volume(_path: &Path) -> bool {
	false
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

/// Installs verified update `bytes` for the running platform, then starts the app again when
/// `restart` is set. `exe` is the running program as it was found at the start, since on Linux a
/// replaced program no longer has a path.
pub(crate) fn install_verified(version: &str, bytes: &[u8], restart: bool, exe: Option<&Path>) -> Result<(), String> {
	let exe = exe.ok_or("the running program is unknown");
	#[cfg(target_os = "macos")]
	let installed = exe.map_err(str::to_owned).and_then(|exe| install_macos(version, bytes, exe));
	#[cfg(target_os = "windows")]
	let installed = install_windows(version, bytes, restart);
	#[cfg(target_os = "linux")]
	let installed = exe.map_err(str::to_owned).and_then(|exe| install_linux(version, bytes, exe));
	#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
	let installed = {
		let _ = (version, bytes);
		Err("updates are not supported on this platform".to_owned())
	};
	start_after_install(installed, restart, cfg!(windows), || {
		let exe = exe?;
		start_app(&app_to_start(exe, own_appimage_path("APPIMAGE", exe)))
	})
}

/// Runs `start` when the learner asked for a restart, and returns `installed`. After an install
/// that failed or was cancelled the old app is still in place, so it starts again too.
/// `installer_starts_app` is for Windows, where a running installer starts the app itself and
/// could not replace one that already runs.
fn start_after_install(
	installed: Result<(), String>,
	restart: bool,
	installer_starts_app: bool,
	start: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
	if restart
		&& (installed.is_err() || !installer_starts_app)
		&& let Err(err) = start()
	{
		eprintln!("updater error: couldn't start the app again: {err}");
	}
	installed
}

/// What to open to start the app that runs from `exe`: its AppImage, since the program itself sits
/// in a mount that goes away, or its Mac bundle, or else the program.
fn app_to_start(exe: &Path, appimage: Option<PathBuf>) -> PathBuf {
	appimage.or_else(|| mac_bundle_from_exe(exe)).unwrap_or_else(|| exe.to_path_buf())
}

fn start_app(app: &Path) -> Result<(), String> {
	use std::process::Command;

	// On a Mac `open` starts even when the app is missing, and its own error is seen by nobody.
	if !app.exists() {
		return Err(format!("{} is missing", app.display()));
	}
	let mut command = if cfg!(target_os = "macos") {
		let mut open = Command::new("open");
		open.arg("-n").arg(app);
		open
	} else {
		Command::new(app)
	};
	command.spawn().map_err(|err| format!("{}: {err}", app.display()))?;
	Ok(())
}

#[cfg(target_os = "macos")]
fn install_macos(version: &str, bytes: &[u8], exe: &Path) -> Result<(), String> {
	use std::os::unix::fs::PermissionsExt;
	use std::process::Command;

	let bundle = mac_bundle_from_exe(exe).ok_or_else(|| format!("executable is not inside a .app bundle: {}", exe.display()))?;
	let parent = bundle.parent().ok_or("bundle has no parent folder")?;
	let stamp = format!("{}-{}", version, gs_base::ids::uuid());
	let staging = parent.join(format!(".godspeed-update-staged-{stamp}"));
	let backup = parent.join(format!(".godspeed-update-backup-{stamp}"));

	// Stage beside the bundle when writable so renames stay on one volume; otherwise stage in temp
	// and replace via the administrator prompt (keeping the backup beside the bundle on its volume).
	let (staged_dir, backup_dir, needs_privileged) = if std::fs::create_dir(&staging).is_ok() {
		(staging, backup, false)
	} else {
		let tmp = std::env::temp_dir();
		(tmp.join(format!("godspeed-update-staged-{stamp}")), backup, true)
	};

	if let Err(err) = unpack_tar_gz(bytes, &staged_dir, true) {
		cleanup_dir(&staged_dir, "staged update folder");
		return Err(err);
	}
	if let Err(err) = std::fs::set_permissions(&staged_dir, std::fs::Permissions::from_mode(0o755)) {
		cleanup_dir(&staged_dir, "staged update folder");
		return Err(format!("couldn't set bundle permissions: {err}"));
	}

	if needs_privileged {
		install_macos_privileged(&bundle, &staged_dir, &backup_dir)?;
	} else {
		match replace_dir_with_backup(&bundle, &staged_dir, &backup_dir) {
			Ok(()) => {}
			Err(err) if matches!(err.kind(), std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::CrossesDevices) => {
				install_macos_privileged(&bundle, &staged_dir, &backup_dir)?;
			}
			Err(err) => {
				cleanup_dir(&staged_dir, "staged update folder");
				return Err(format!("couldn't replace app bundle: {err}"));
			}
		}
	}

	if let Err(err) = Command::new("touch").arg(&bundle).status() {
		eprintln!("[updater] couldn't touch updated bundle: {err}");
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

/// How the name of an update's installer in the temp folder starts and ends.
#[cfg(any(test, target_os = "windows"))]
const INSTALLER_NAME: (&str, &str) = ("godspeed-update-", "-setup.exe");

/// Deletes the installers of earlier updates, half-written ones too, from `dir`. One that is still running cannot be
/// deleted, and goes at the next start.
#[cfg(any(test, target_os = "windows"))]
pub(super) fn remove_old_installers(dir: &Path) {
	let entries = match std::fs::read_dir(dir) {
		Ok(entries) => entries,
		Err(err) => return eprintln!("[updater] couldn't look for old installers in {}: {err}", dir.display()),
	};
	let (start, end) = INSTALLER_NAME;
	for entry in entries.flatten() {
		let name = entry.file_name();
		let name = name.to_string_lossy();
		if name.starts_with(start) && name.contains(end) && entry.file_type().is_ok_and(|kind| kind.is_file()) {
			gs_base::fsx::remove_leftover(&entry.path());
		}
	}
}

#[cfg(target_os = "windows")]
fn install_windows(version: &str, bytes: &[u8], restart: bool) -> Result<(), String> {
	use std::process::Command;

	let (start, end) = INSTALLER_NAME;
	let installer = std::env::temp_dir().join(format!("{start}{version}-{}{end}", gs_base::ids::uuid()));
	gs_base::fsx::write_atomic(&installer, bytes, None).map_err(|err| format!("couldn't write Windows installer: {err}"))?;
	let mut cmd = Command::new(&installer);
	cmd.arg("/P").arg("/UPDATE");
	if restart {
		cmd.arg("/R");
	}
	cmd.spawn().inspect_err(|_| gs_base::fsx::remove_leftover(&installer)).map_err(|err| format!("couldn't start Windows installer: {err}"))?;
	Ok(())
}

#[cfg(target_os = "linux")]
fn install_linux(version: &str, bytes: &[u8], exe: &Path) -> Result<(), String> {
	use std::os::unix::fs::PermissionsExt;

	let Some(appimage) = own_appimage_path("APPIMAGE", exe) else {
		if super::verify::installed_from_deb(exe) {
			return install_deb(version, bytes);
		}
		return Err("the app runs neither from an AppImage nor from the .deb".to_owned());
	};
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
	std::fs::rename(&staged_file, &appimage).map_err(|err| format!("couldn't replace AppImage: {err}"))
}

/// Installs the downloaded `.deb` as root: pkexec asks for the password in the desktop's own
/// prompt, and apt installs any library a newer version added, which `dpkg -i` would leave missing.
#[cfg(target_os = "linux")]
fn install_deb(version: &str, bytes: &[u8]) -> Result<(), String> {
	use std::process::Command;

	if !is_deb(bytes) {
		return Err("the Linux update is not a .deb package".to_owned());
	}
	let file = std::env::temp_dir().join(format!("godspeed-update-{version}-{}.deb", gs_base::ids::uuid()));
	gs_base::fsx::write_atomic(&file, bytes, Some(0o644)).map_err(|err| format!("couldn't write the .deb update: {err}"))?;
	let status = Command::new("pkexec").args(["apt-get", "install", "-y"]).arg(&file).status();
	gs_base::fsx::remove_leftover(&file);
	match status {
		Ok(status) if status.success() => Ok(()),
		Ok(status) => Err(format!("the .deb update did not install (pkexec apt-get {status})")),
		Err(err) => Err(format!("couldn't run pkexec to install the .deb update: {err}")),
	}
}

/// A `.deb` is an `ar` archive whose first member is `debian-binary`.
#[cfg(any(test, target_os = "linux"))]
fn is_deb(bytes: &[u8]) -> bool {
	bytes.starts_with(b"!<arch>\ndebian-binary")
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

	#[cfg(unix)]
	#[test]
	fn unpack_tar_gz_rejects_symlink_chain_escape_and_unpacks_intra_bundle_hardlink() {
		// 1. Chained symlink ancestor escape: `a/b/c -> ../..` (points to dest), then `a/b/c/d -> ../../..`
		let dir = std::env::temp_dir().join(format!("gs-updater-chain-{}", gs_base::ids::uuid()));
		let chain_archive = {
			let gz = GzEncoder::new(Vec::new(), Compression::default());
			let mut builder = tar::Builder::new(gz);
			let mut h1 = tar::Header::new_gnu();
			h1.set_entry_type(tar::EntryType::Symlink);
			h1.set_size(0);
			h1.set_mode(0o777);
			h1.set_cksum();
			builder.append_link(&mut h1, "a/b/c", "../..").unwrap();
			let mut h2 = tar::Header::new_gnu();
			h2.set_entry_type(tar::EntryType::Regular);
			h2.set_size(4);
			h2.set_mode(0o644);
			h2.set_cksum();
			builder.append_data(&mut h2, "a/b/c/evil.txt", &b"evil"[..]).unwrap();
			builder.into_inner().unwrap().finish().unwrap()
		};
		assert!(unpack_tar_gz(&chain_archive, &dir, false).is_err(), "writing through a symlink ancestor must be rejected");
		let _ = std::fs::remove_dir_all(&dir);

		// 2. Chained symlink target escape: `a/b/c -> ../..`, then `d/e -> ../a/b/c/../outside`
		let dir2 = std::env::temp_dir().join(format!("gs-updater-chain2-{}", gs_base::ids::uuid()));
		let chain_target = {
			let gz = GzEncoder::new(Vec::new(), Compression::default());
			let mut builder = tar::Builder::new(gz);
			let mut h1 = tar::Header::new_gnu();
			h1.set_entry_type(tar::EntryType::Symlink);
			h1.set_size(0);
			h1.set_mode(0o777);
			h1.set_cksum();
			builder.append_link(&mut h1, "a/b/c", "../..").unwrap();
			let mut h2 = tar::Header::new_gnu();
			h2.set_entry_type(tar::EntryType::Symlink);
			h2.set_size(0);
			h2.set_mode(0o777);
			h2.set_cksum();
			builder.append_link(&mut h2, "d/e", "../a/b/c/../outside").unwrap();
			builder.into_inner().unwrap().finish().unwrap()
		};
		assert!(unpack_tar_gz(&chain_target, &dir2, false).is_err(), "chained symlink escaping dest must be rejected");
		let _ = std::fs::remove_dir_all(&dir2);

		// 3. Valid intra-bundle hardlink with strip_top = true creates a real hardlink inside dest.
		let dir3 = std::env::temp_dir().join(format!("gs-updater-hardlink-{}", gs_base::ids::uuid()));
		let hardlink_archive = {
			let gz = GzEncoder::new(Vec::new(), Compression::default());
			let mut builder = tar::Builder::new(gz);
			let mut h1 = tar::Header::new_gnu();
			h1.set_entry_type(tar::EntryType::Regular);
			h1.set_size(5);
			h1.set_mode(0o644);
			h1.set_cksum();
			builder.append_data(&mut h1, "godspeed.app/Contents/MacOS/orig", &b"hello"[..]).unwrap();
			let mut h2 = tar::Header::new_gnu();
			h2.set_entry_type(tar::EntryType::Link);
			h2.set_size(0);
			h2.set_mode(0o644);
			h2.set_cksum();
			builder.append_link(&mut h2, "godspeed.app/Contents/MacOS/alias", "godspeed.app/Contents/MacOS/orig").unwrap();
			builder.into_inner().unwrap().finish().unwrap()
		};
		unpack_tar_gz(&hardlink_archive, &dir3, true).unwrap();
		assert_eq!(std::fs::read(dir3.join("Contents/MacOS/alias")).unwrap(), b"hello");
		let _ = std::fs::remove_dir_all(&dir3);
	}

	#[test]
	fn only_an_ar_archive_led_by_debian_binary_counts_as_a_deb() {
		assert!(is_deb(b"!<arch>\ndebian-binary   1700000000  0     0     100644  4         `\n2.0\n"));
		assert!(!is_deb(b"\x7fELF"));
		assert!(!is_deb(b"!<arch>\nother"));
	}

	#[test]
	fn a_restart_starts_the_app_again_after_a_failed_install_too() {
		// Installed or not, restart asked for, the installer starts the app itself: whether godspeed starts it.
		for (worked, restart, installer_starts_app, starts) in [
			(true, true, false, true),
			(false, true, false, true),
			(true, false, false, false),
			(false, false, false, false),
			(true, true, true, false),
			(false, true, true, true),
		] {
			let installed = if worked { Ok(()) } else { Err("cancelled".to_owned()) };
			let mut started = 0;
			let result = start_after_install(installed.clone(), restart, installer_starts_app, || {
				started += 1;
				Err("the start failed".to_owned())
			});
			assert_eq!(started, usize::from(starts), "worked {worked}, restart {restart}, by the installer {installer_starts_app}");
			assert_eq!(result, installed, "a start that failed is no install that failed");
		}
	}

	#[test]
	fn the_app_to_start_is_the_appimage_the_bundle_or_the_program() {
		let mounted = Path::new("/tmp/.mount_godspeed/usr/bin/godspeed");
		assert_eq!(app_to_start(mounted, Some(PathBuf::from("/home/sam/godspeed.AppImage"))), PathBuf::from("/home/sam/godspeed.AppImage"));
		assert_eq!(app_to_start(Path::new("/Applications/godspeed.app/Contents/MacOS/godspeed"), None), PathBuf::from("/Applications/godspeed.app"));
		assert_eq!(app_to_start(Path::new("/usr/bin/godspeed"), None), PathBuf::from("/usr/bin/godspeed"));
	}

	#[test]
	fn a_missing_app_is_an_error_to_start() {
		let gone = std::env::temp_dir().join(format!("gs-updater-gone-{}", gs_base::ids::uuid()));
		assert!(start_app(&gone).is_err());
	}

	#[test]
	fn only_installers_of_earlier_updates_are_deleted_from_the_temp_folder() {
		let dir = std::env::temp_dir().join(format!("gs-updater-installers-{}", gs_base::ids::uuid()));
		std::fs::create_dir_all(&dir).unwrap();
		for name in ["godspeed-update-0.6.89-x-setup.exe", "godspeed-update-0.6.89-y-setup.exe.tmp-1f", "godspeed-update-notes.txt", "other-setup.exe"] {
			gs_base::fsx::write_text_atomic(&dir.join(name), "x").unwrap();
		}
		remove_old_installers(&dir);
		let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
		left.sort();
		assert_eq!(left, ["godspeed-update-notes.txt", "other-setup.exe"]);
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[test]
	fn an_app_opened_from_its_download_must_move_and_an_installed_one_need_not() {
		assert!(must_move(Path::new("/private/var/folders/x/AppTranslocation/ID/d/godspeed.app/Contents/MacOS/godspeed")));
		assert!(!must_move(Path::new("/Applications/godspeed.app/Contents/MacOS/godspeed")));
		assert!(!must_move(Path::new("/tmp/target/debug/godspeed-app")));
	}

	/// The Mac's own system volume is read-only, as a disk image is. A folder that only needs an
	/// administrator is no reason to move.
	#[cfg(target_os = "macos")]
	#[test]
	fn a_read_only_volume_is_told_from_a_folder_that_needs_an_administrator() {
		assert!(on_read_only_volume(Path::new("/System/Applications")));
		assert!(!on_read_only_volume(Path::new("/Library")));
		assert!(!on_read_only_volume(&std::env::temp_dir()));
	}

	#[test]
	fn mac_bundle_path_and_quoting_helpers_behave_cleanly() {
		assert_eq!(mac_bundle_from_exe(Path::new("/Applications/godspeed.app/Contents/MacOS/godspeed")), Some(PathBuf::from("/Applications/godspeed.app")));
		assert_eq!(mac_bundle_from_exe(Path::new("/tmp/target/debug/godspeed-app")), None);
		assert_eq!(shell_quote("/Applications/Sean's App.app"), "'/Applications/Sean'\\''s App.app'");
		assert_eq!(applescript_quote(r#"mv "a" \b"#), r#""mv \"a\" \\b""#);
	}
}
