//! Runs what the server asks the shell's browser to do: a demo check or an SVG snapshot, each in
//! a hidden view of its own. The scripts a demo page runs, the loopback rules and the result are
//! the same on every system.

use gs_shell_rpc::DemoResult;
pub use gs_shell_rpc::demo::{ANSWER_LIMIT, DEMO_SIZE, LOAD_LIMIT, LOAD_TIMED_OUT, NO_ANSWER, NO_SNAPSHOT, READ, RECORDER, SETTLE, result, svg_page};

#[cfg(target_os = "macos")]
pub use crate::mac::demo::{run, svg};

#[cfg(not(target_os = "macos"))]
pub use crate::demo_webview::{run, svg};

pub struct DemoJob {
	pub html: String,
	/// A script whose value comes back as the probe result.
	pub probe: Option<String>,
}

/// Draw `svg` as a PNG of exactly `width` × `height` px.
pub struct SvgJob {
	pub svg: String,
	pub width: u32,
	pub height: u32,
}

pub type DemoDone = Box<dyn FnOnce(Result<DemoResult, String>) + Send>;
pub type SvgDone = Box<dyn FnOnce(Result<Vec<u8>, String>) + Send>;

/// The page's origin on the Mac and Linux: an https one, so a demo gets localStorage and real
/// error messages, and one that can never resolve.
#[cfg(not(windows))]
pub const ORIGIN: &str = "https://demo.invalid/";

/// WebKit content blockers have no alternation, so one rule per host shape. Each allows a user
/// name before the host, which WebKit keeps in the URL; localhost covers its subdomains and a
/// trailing dot, which resolve to this machine too; and `[::` is every IPv6 form of it
/// (`[::1]`, `[::]`, IPv4 inside IPv6), since no public address starts with `::`. Windows checks
/// the same hosts in code (win/demo.rs).
#[cfg(not(windows))]
pub const BLOCK_LOOPBACK: &str = r#"[
 {"trigger":{"url-filter":"^[a-z]+://([^/]*@)?127\\."},"action":{"type":"block"}},
 {"trigger":{"url-filter":"^[a-z]+://([^/]*@)?([^/]*\\.)?localhost\\.?[:/]"},"action":{"type":"block"}},
 {"trigger":{"url-filter":"^[a-z]+://([^/]*@)?\\[::"},"action":{"type":"block"}},
 {"trigger":{"url-filter":"^[a-z]+://([^/]*@)?0\\.0\\.0\\.0"},"action":{"type":"block"}}
]"#;
