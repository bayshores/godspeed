//! Update feed parsing, platform selection, semver comparison, and minisign signature verification
//! for godspeed's standalone updater. Speaks the exact `latest.json` feed and base64-encoded
//! minisign key format published by `scripts/release-feeds.mjs`.

use std::path::Path;

use gs_base::base64;
use gs_core::records::changelog::{compare_versions, is_version};
use gs_json::Json;
use minisign_verify::{PublicKey, Signature};

/// Default release feed URL published on GitHub Releases.
pub(crate) const DEFAULT_ENDPOINT: &str = "https://github.com/bayshores/godspeed/releases/latest/download/latest.json";

/// Default base64-encoded minisign public key. Every released install checks updates with this
/// key, so it never changes.
pub(crate) const DEFAULT_PUBKEY: &str =
	"dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IENFMjlGNDg1OERGQUJENzMKUldSenZmcU5oZlFwemk0cTZVSzBJaWZWOG0yYTdiUTZLNWxzNy8wWDlwYlUwQ2E4SGRNS29MbVYK";

/// Returns the updater endpoint configured at compile time, or the default GitHub Releases feed.
pub(crate) fn configured_endpoint() -> &'static str {
	match option_env!("GS_UPDATER_ENDPOINT") {
		Some(url) if !url.trim().is_empty() => url,
		_ => DEFAULT_ENDPOINT,
	}
}

/// Returns the minisign public key configured at compile time, or the default signing key.
pub(crate) fn configured_pubkey() -> &'static str {
	match option_env!("GS_UPDATER_PUBKEY") {
		Some(key) => key,
		None => DEFAULT_PUBKEY,
	}
}

/// Supported desktop targets published in `latest.json`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(test), expect(dead_code, reason = "other platform targets are constructed on their respective OS/arch"))]
pub(crate) enum PlatformTarget {
	DarwinAarch64,
	WindowsX86_64,
	LinuxX86_64,
	LinuxX86_64Deb,
}

/// Where the `.deb` installs the app; an AppImage's program runs from its own mount instead.
const DEB_BINARY: &str = "/usr/bin/godspeed";

/// Whether the program `exe` stands where the `.deb` puts it; it then updates from the feed's `.deb`.
pub(crate) fn installed_from_deb(exe: &Path) -> bool {
	exe == Path::new(DEB_BINARY)
}

/// Whether this user can put a new file in the place of `file`. That takes a folder they can write
/// to, whatever the mode of the file itself is.
#[cfg(any(all(test, unix), all(target_os = "linux", target_arch = "x86_64")))]
fn can_be_replaced(file: &Path) -> bool {
	use rustix::fs::{Access, access};
	use rustix::io::Errno;
	let Some(folder) = file.parent() else { return false };
	match access(folder, Access::WRITE_OK | Access::EXEC_OK) {
		Ok(()) => true,
		Err(Errno::ACCESS | Errno::PERM | Errno::ROFS) => false,
		Err(err) => {
			// The update is still offered, and its install says what is wrong.
			eprintln!("[updater] couldn't check the folder {}: {err}", folder.display());
			true
		}
	}
}

/// The Linux download that can replace this app. An unpacked AppImage, one in a folder this user
/// cannot write to, or a program from anywhere else, has none: nothing could install it.
#[cfg(any(test, all(target_os = "linux", target_arch = "x86_64")))]
fn linux_target(from_replaceable_appimage: bool, from_deb: bool) -> Option<PlatformTarget> {
	match (from_replaceable_appimage, from_deb) {
		(true, _) => Some(PlatformTarget::LinuxX86_64),
		(false, true) => Some(PlatformTarget::LinuxX86_64Deb),
		(false, false) => None,
	}
}

impl PlatformTarget {
	/// Target for the running program `exe`, or `None` where no update can be installed: on an
	/// unsupported architecture, and in a Linux copy that is neither an AppImage this user can
	/// replace nor the installed `.deb`.
	pub(crate) fn current(exe: Option<&Path>) -> Option<PlatformTarget> {
		// Only Linux has more than one kind of install to tell apart.
		let _ = exe;
		#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
		{
			Some(PlatformTarget::DarwinAarch64)
		}
		#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
		{
			Some(PlatformTarget::WindowsX86_64)
		}
		#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
		{
			exe.and_then(|exe| {
				let appimage = gs_base::child_env::own_appimage_path("APPIMAGE", exe);
				linux_target(appimage.is_some_and(|appimage| can_be_replaced(&appimage)), installed_from_deb(exe))
			})
		}
		#[cfg(not(any(
			all(target_os = "macos", target_arch = "aarch64"),
			all(target_os = "windows", target_arch = "x86_64"),
			all(target_os = "linux", target_arch = "x86_64")
		)))]
		{
			None
		}
	}

	/// `platforms` keys checked in order in `latest.json`: godspeed's bundle-specific key first,
	/// then the plain target key as fallback.
	pub(crate) fn feed_keys(self) -> &'static [&'static str] {
		match self {
			PlatformTarget::DarwinAarch64 => &["darwin-aarch64-app", "darwin-aarch64"],
			PlatformTarget::WindowsX86_64 => &["windows-x86_64-nsis", "windows-x86_64"],
			PlatformTarget::LinuxX86_64 => &["linux-x86_64-appimage", "linux-x86_64"],
			PlatformTarget::LinuxX86_64Deb => &["linux-x86_64-deb"],
		}
	}
}

/// One platform's downloadable artifact from `latest.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FeedEntry {
	pub(crate) version: String,
	pub(crate) url: String,
	pub(crate) signature: String,
}

fn clean_version(raw: &str) -> &str {
	raw.trim().trim_start_matches('v')
}

/// True when `candidate` is a valid `"x.y.z"` version strictly newer than `current`.
pub(crate) fn is_newer_version(current: &str, candidate: &str) -> bool {
	let cur = clean_version(current);
	let cand = clean_version(candidate);
	is_version(&Json::from(cand)) && compare_versions(cand, cur) > 0.0
}

fn allowed_download_url(url: &str) -> bool {
	let Ok(parsed) = reqwest::Url::parse(url) else { return false };
	parsed.scheme() == "https" || (parsed.scheme() == "http" && matches!(parsed.host_str(), Some("127.0.0.1" | "localhost")))
}

/// Parses `latest.json` and extracts the entry for `target`, or `Ok(None)` if this platform is
/// absent from the feed.
pub(crate) fn parse_feed_for_target(json_text: &str, target: PlatformTarget) -> Result<Option<FeedEntry>, String> {
	let root = gs_json::parse(json_text).map_err(|err| format!("invalid update feed JSON: {err}"))?;
	let raw_version = root["version"].as_str().map(clean_version).filter(|v| is_version(&Json::from(*v))).ok_or("update feed has no valid version")?;
	let Some(platforms) = root["platforms"].as_obj() else {
		return Err("update feed has no platforms object".to_owned());
	};
	let entry = target.feed_keys().iter().find_map(|key| platforms.get(key));
	let Some(entry) = entry else {
		return Ok(None);
	};
	let url = entry["url"].as_str().map(str::trim).filter(|u| !u.is_empty()).ok_or("update platform entry has no url")?;
	if !allowed_download_url(url) {
		return Err(format!("refused insecure update download URL: {url}"));
	}
	let signature = entry["signature"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or("update platform entry has no signature")?;
	Ok(Some(FeedEntry { version: raw_version.to_owned(), url: url.to_owned(), signature: signature.to_owned() }))
}

fn decode_minisign_text(encoded: &str, label: &str) -> Result<String, String> {
	let trimmed = encoded.trim();
	if trimmed.is_empty() {
		return Err(format!("{label} is empty"));
	}
	if trimmed.starts_with("untrusted comment:") {
		return Ok(trimmed.to_owned());
	}
	let raw = base64::decode(trimmed);
	String::from_utf8(raw).map_err(|_| format!("{label} is not valid UTF-8 after base64 decoding"))
}

fn signed_version_from_comment(trusted_comment: &str) -> Option<&str> {
	trusted_comment.split('\t').find_map(|field| field.strip_prefix("version:"))
}

/// Validates `bytes` against the base64-encoded minisign `signature_b64` and `pubkey_b64`.
/// If the verified trusted comment includes a `version:<v>` field, verifies it matches
/// `announced_version` so an unsigned feed cannot pair a newer version string with an older archive.
pub(crate) fn verify_archive_signature(bytes: &[u8], signature_b64: &str, pubkey_b64: &str, announced_version: &str) -> Result<(), String> {
	let pubkey_text = decode_minisign_text(pubkey_b64, "update signing key")?;
	let public_key = PublicKey::decode(&pubkey_text).map_err(|err| format!("invalid update public key: {err}"))?;
	let sig_text = decode_minisign_text(signature_b64, "update signature")?;
	let signature = Signature::decode(&sig_text).map_err(|err| format!("invalid update signature: {err}"))?;
	public_key.verify(bytes, &signature, true).map_err(|err| format!("signature verification failed: {err}"))?;

	if let Some(signed_ver) = signed_version_from_comment(signature.trusted_comment()) {
		let signed_clean = clean_version(signed_ver);
		let announced_clean = clean_version(announced_version);
		let matches = if is_version(&Json::from(signed_clean)) && is_version(&Json::from(announced_clean)) {
			compare_versions(signed_clean, announced_clean) == 0.0
		} else {
			signed_clean == announced_clean
		};
		if !matches {
			return Err(format!("signed version {signed_ver} does not match announced version {announced_version}"));
		}
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	// Valid minisign test keypair and prehashed signature over `b"test"` from minisign-verify.
	const TEST_PUBKEY_PLAIN: &str = "untrusted comment: minisign public key\nRWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3\n";
	const TEST_SIG_PLAIN: &str = "untrusted comment: signature from minisign secret key\nRUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\ntrusted comment: timestamp:1633700835\tfile:test\tprehashed\nwLMDjy9FLAuxZ3q4NlEvkgtyhrr0gtTu6KC4KBJdITbbOeAi1zBIYo0v4iTgt8jJpIidRJnp94ABQkJAgAooBQ==";

	#[test]
	fn semver_comparison_handles_ordering_v_prefix_and_invalid_strings() {
		assert!(is_newer_version("0.6.83", "0.6.84"));
		assert!(is_newer_version("0.6.83", "v0.6.84"));
		assert!(is_newer_version("0.6.9", "0.6.10"));
		assert!(is_newer_version("0.6.83", "1.0.0"));
		assert!(!is_newer_version("0.6.83", "0.6.83"));
		assert!(!is_newer_version("0.6.84", "0.6.83"));
		assert!(!is_newer_version("0.6.83", "not-a-version"));
	}

	#[test]
	fn a_linux_copy_that_nothing_can_replace_has_no_target() {
		assert_eq!(linux_target(true, false), Some(PlatformTarget::LinuxX86_64));
		assert_eq!(linux_target(false, true), Some(PlatformTarget::LinuxX86_64Deb));
		assert_eq!(linux_target(false, false), None);
	}

	#[cfg(unix)]
	#[test]
	fn a_file_in_a_folder_this_user_cannot_write_to_cannot_be_replaced() {
		use std::os::unix::fs::PermissionsExt as _;
		let dir = std::env::temp_dir().join(format!("gs-updater-replaceable-{}", gs_base::ids::uuid()));
		let appimage = dir.join("godspeed.AppImage");
		gs_base::fsx::write_atomic(&appimage, b"old", None).unwrap();
		assert!(can_be_replaced(&appimage));
		std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
		let replaceable = can_be_replaced(&appimage);
		std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
		std::fs::remove_dir_all(&dir).unwrap();
		// Root can write to every folder.
		assert_eq!(replaceable, rustix::process::getuid().is_root());
		assert!(can_be_replaced(&dir.join("gone").join("godspeed.AppImage")), "a folder that could not be checked is not one that refuses");
	}

	#[test]
	fn default_pubkey_decodes_cleanly() {
		let decoded = decode_minisign_text(DEFAULT_PUBKEY, "default pubkey").expect("base64 decodes");
		assert!(PublicKey::decode(&decoded).is_ok(), "shipped pubkey must decode cleanly");
	}

	#[test]
	fn parse_feed_selects_every_target_with_bundle_and_plain_keys() {
		let bundle_feed = r#"{
			"version": "0.7.0",
			"platforms": {
				"darwin-aarch64-app": { "url": "https://example.com/mac-arm.app.tar.gz", "signature": "SIG_ARM" },
				"windows-x86_64-nsis": { "url": "https://example.com/win.exe", "signature": "SIG_WIN" },
				"linux-x86_64-appimage": { "url": "https://example.com/linux.AppImage", "signature": "SIG_LIN" },
				"linux-x86_64-deb": { "url": "https://example.com/linux.deb", "signature": "SIG_DEB" }
			}
		}"#;
		for (target, expected_sig) in [
			(PlatformTarget::DarwinAarch64, "SIG_ARM"),
			(PlatformTarget::WindowsX86_64, "SIG_WIN"),
			(PlatformTarget::LinuxX86_64, "SIG_LIN"),
			(PlatformTarget::LinuxX86_64Deb, "SIG_DEB"),
		] {
			let entry = parse_feed_for_target(bundle_feed, target).unwrap().expect("entry present");
			assert_eq!(entry.version, "0.7.0");
			assert_eq!(entry.signature, expected_sig);
		}

		let plain_feed = r#"{
			"version": "v0.7.1",
			"platforms": {
				"darwin-aarch64": { "url": "http://127.0.0.1:48070/app.tar.gz", "signature": "SIG_PLAIN" }
			}
		}"#;
		let fallback = parse_feed_for_target(plain_feed, PlatformTarget::DarwinAarch64).unwrap().expect("fallback present");
		assert_eq!(fallback.version, "0.7.1");
		assert_eq!(fallback.signature, "SIG_PLAIN");
		assert_eq!(parse_feed_for_target(plain_feed, PlatformTarget::WindowsX86_64).unwrap(), None);

		for bad in ["http://evil.example/app.tar.gz", "http://localhost.evil.com/app.tar.gz", "http://127.0.0.1.evil.com/app.tar.gz"] {
			let insecure_feed = format!(r#"{{"version":"0.7.2","platforms":{{"darwin-aarch64":{{"url":"{bad}","signature":"SIG"}}}}}}"#);
			assert!(parse_feed_for_target(&insecure_feed, PlatformTarget::DarwinAarch64).is_err(), "{bad} must be rejected");
		}
	}

	#[test]
	fn minisign_verifies_valid_payload_and_rejects_tampered_bytes_or_wrong_key() {
		let pubkey_b64 = base64::encode(TEST_PUBKEY_PLAIN.as_bytes());
		let sig_b64 = base64::encode(TEST_SIG_PLAIN.as_bytes());

		assert!(verify_archive_signature(b"test", &sig_b64, &pubkey_b64, "0.7.0").is_ok());
		assert!(verify_archive_signature(b"tampered", &sig_b64, &pubkey_b64, "0.7.0").is_err());
		assert!(verify_archive_signature(b"test", &sig_b64, DEFAULT_PUBKEY, "0.7.0").is_err());
		assert!(verify_archive_signature(b"test", "not-a-signature", &pubkey_b64, "0.7.0").is_err());
	}
}
