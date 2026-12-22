//! Typed messages passed in-process between the services and the desktop app.

use gs_json::Json;
use tokio::sync::oneshot;

/// Services to desktop shell. Request variants carry their own typed reply channel so replies
/// pair at compile time and dropped requests wake the caller immediately.
#[derive(Debug)]
pub enum ToShell {
	/// Run a demo's HTML and report what went wrong in it.
	Demo { html: String, probe: Option<String>, reply: oneshot::Sender<Result<DemoResult, String>> },
	/// Snapshot an SVG resvg could not draw, as a PNG of exactly `width` × `height` px.
	Svg { svg: String, width: u32, height: u32, reply: oneshot::Sender<Result<String, String>> },
	/// Show a system notification (a deadline reminder) unless the window has the focus.
	/// Answers whether the notification went to the system.
	Notify { title: String, body: String, reply: oneshot::Sender<bool> },
	/// Bring the window forward for `page`, an app path with its `?space=`. A window opened for this
	/// goes there. One that was open goes there only when `learner_asked`: a page the agent opened
	/// reaches it as an activity entry, which never leaves unsent words.
	ShowWindow { page: String, learner_asked: bool },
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

/// What one headless demo run saw, as the services' demo checks read it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DemoResult {
	/// Console messages of type "error".
	pub console_errors: Vec<String>,
	/// Uncaught exceptions (window.onerror, unhandled rejections).
	pub page_errors: Vec<String>,
	/// Requests that failed (CDN scripts that did not load).
	pub failed_requests: Vec<String>,
	/// Absent when no probe ran; a probe that gave `null` is `Some(Json::Null)`.
	pub probe_result: Option<Json>,
	/// True when nothing above recorded anything.
	pub ok: bool,
}
