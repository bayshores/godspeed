//! Opens a pre-filled GitHub issue template containing only the app version, OS name/version,
//! and CPU architecture — never any learner data.

use std::fmt::Write as _;

use gs_base::config::VERSION;

use super::open::open_external_url;

const ISSUES_NEW: &str = "https://github.com/bayshores/godspeed/issues/new?body=";

/// Spawns a background thread to query `os_info` and open the bug-report URL in the browser.
pub(crate) fn open() {
	let arch = arch_label(std::env::consts::ARCH);
	std::thread::spawn(move || {
		let os_ver = os_info::get().version().to_string();
		let link = build_url(VERSION, std::env::consts::OS, &os_ver, arch);
		if let Err(err) = open_external_url(&link) {
			eprintln!("[bug-report] couldn't open bug report page: {err}");
		}
	});
}

fn arch_label(arch: &'static str) -> &'static str {
	match arch {
		"aarch64" => "arm64",
		"x86_64" => "x64",
		other => other,
	}
}

/// Builds the GitHub new-issue URL for `(version, os, os_version, arch)`.
pub(crate) fn build_url(version: &str, os: &str, os_version: &str, arch: &str) -> String {
	let platform = match os {
		"macos" => "macOS",
		"windows" => "Windows",
		"linux" => "Linux",
		other => other,
	};
	let template = format!(
		"### What happened\n\n### What you expected\n\n### Steps to reproduce\n\n---\ngodspeed {version} on {platform} {os_version} {arch}"
	);
	format!("{ISSUES_NEW}{}", percent_encode_component(&template))
}

/// Encodes a query-parameter value identically to JavaScript's `encodeURIComponent`.
pub(crate) fn percent_encode_component(input: &str) -> String {
	let mut out = String::with_capacity(input.len() * 2);
	for byte in input.bytes() {
		if matches!(byte, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')') {
			out.push(char::from(byte));
		} else {
			let _ = write!(out, "%{byte:02X}");
		}
	}
	out
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn builds_issue_url_with_template_version_and_os() {
		let body = "### What happened\n\n### What you expected\n\n### Steps to reproduce\n\n---\ngodspeed 0.6.83 on macOS 26.0.1 arm64";
		let link = build_url("0.6.83", "macos", "26.0.1", "arm64");
		assert_eq!(link, format!("{ISSUES_NEW}{}", percent_encode_component(body)));
		assert!(link.starts_with("https://github.com/bayshores/godspeed/issues/new?body=%23%23%23%20What%20happened%0A%0A"));
	}

	#[test]
	fn labels_windows_and_linux_platforms() {
		assert!(build_url("1.0.0", "windows", "10.0", "x64").ends_with(&percent_encode_component("godspeed 1.0.0 on Windows 10.0 x64")));
		assert!(build_url("1.0.0", "linux", "6.8", "x64").ends_with(&percent_encode_component("godspeed 1.0.0 on Linux 6.8 x64")));
		assert_eq!(arch_label("aarch64"), "arm64");
		assert_eq!(arch_label("x86_64"), "x64");
	}

	#[test]
	fn percent_encodes_like_js_encode_uri_component() {
		assert_eq!(percent_encode_component("a b·c/?(x)!~*'"), "a%20b%C2%B7c%2F%3F(x)!~*'");
	}
}
