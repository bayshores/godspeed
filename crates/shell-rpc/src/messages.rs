//! Typed messages passed in-process between the services and the desktop app.

use gs_json::Json;

/// Services to desktop shell.
#[derive(Debug, Clone, PartialEq)]
pub enum ToShell {
	/// Run a demo's HTML and report what went wrong in it.
	Demo { id: u64, html: String, probe: Option<String> },
	/// Snapshot an SVG resvg could not draw, as a PNG of exactly `width` × `height` px.
	Svg { id: u64, svg: String, width: u32, height: u32 },
	/// Show a system notification (a deadline reminder) unless the window has the focus.
	Notify { id: u64, title: String, body: String },
	/// The agent opened a page: bring the window forward, and send a window made again (or still
	/// loading) to `page`, an app path with its `?space=`.
	ShowWindow { page: String },
	/// The menu bar item (Mac): the time left to the nearest deadline beside the logo, or the logo
	/// alone, and a menu row for each coming deadline.
	MenuBarCountdown { title: Option<String>, rows: Vec<CountdownRow> },
	/// The setting turned the menu bar item off: remove it.
	MenuBarCountdownOff,
}

/// One deadline in the menu bar item's menu, and the app page it opens.
#[derive(Debug, Clone, PartialEq)]
pub struct CountdownRow {
	pub text: String,
	pub page: String,
}

/// Desktop shell to services.
#[derive(Debug, Clone, PartialEq)]
pub enum ToServer {
	DemoDone { id: u64, outcome: DemoOutcome },
	SvgDone { id: u64, outcome: SvgOutcome },
	/// Whether the notification went to the system.
	NotifyDone { id: u64, shown: bool },
}

/// Result or error text from running a demo check.
#[derive(Debug, Clone, PartialEq)]
pub enum DemoOutcome {
	Result(DemoResult),
	Error(String),
}

/// Base64 PNG or error text from rendering an SVG fallback.
#[derive(Debug, Clone, PartialEq)]
pub enum SvgOutcome {
	Png(String),
	Error(String),
}

/// What one demo run saw, as the services' demo checks read it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DemoResult {
	pub console_errors: Vec<String>,
	pub page_errors: Vec<String>,
	pub failed_requests: Vec<String>,
	/// Absent when no probe ran; a probe that gave `null` is `Some(Json::Null)`.
	pub probe_result: Option<Json>,
	pub ok: bool,
}
