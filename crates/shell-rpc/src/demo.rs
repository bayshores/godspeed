//! Shared scripts, limits, and result parsing for headless demo verification.

use std::time::Duration;

use gs_json::Json;

use crate::DemoResult;

/// A demo's page size.
pub const DEMO_SIZE: (u32, u32) = (800, 600);

/// How long a page gets to load, and the page error when it runs out.
pub const LOAD_LIMIT: Duration = Duration::from_secs(30);
pub const LOAD_TIMED_OUT: &str = "Navigation timeout of 30000 ms exceeded";

/// How long a loaded demo runs (animations, async CDN loads) before it is read.
pub const SETTLE: Duration = Duration::from_secs(2);

/// A page stuck in a loop never answers; this keeps the queue moving.
pub const ANSWER_LIMIT: Duration = Duration::from_secs(15);
pub const NO_ANSWER: &str = "the page did not answer within 15 s";

/// What counts as an error of a demo, for the check it passes and for the window that shows it. A
/// function that calls `thrown(text)` for an uncaught error and `unloaded(text, tag)` for a file that
/// did not load. It listens with capture, because the error of a file never bubbles up to the window.
/// The browser's notice that it put off a resize is no error, and neither is a request the page
/// itself stopped.
pub const HEAR_ERRORS: &str = r#"(thrown, unloaded) => {
  addEventListener("error", (e) => {
    if (e instanceof ErrorEvent) {
      const text = e.message || String(e.error);
      if (!text.startsWith("ResizeObserver loop")) thrown(text);
      return;
    }
    const t = e.target, u = t && (t.currentSrc || t.src || t.href), tag = String(t && t.tagName).toLowerCase();
    // A module script written in the page has no address: what did not load is a file it imports.
    if (u || tag === "script") unloaded((u || "a file that a module script imports") + " (" + tag + " failed to load)", tag);
  }, true);
  addEventListener("unhandledrejection", (e) => {
    const why = e.reason;
    if (!why || why.name !== "AbortError") thrown("Uncaught (in promise) " + ((why && why.message) || why));
  });
}"#;

/// Records what a demo gets wrong (console errors, uncaught errors, failed loads), from
/// document start in the page's own world.
pub fn recorder() -> String {
	format!("(() => {{\n  const hearErrors = {HEAR_ERRORS};\n{RECORD}\n}})();")
}

const RECORD: &str = r#"  const rec = { consoleErrors: [], pageErrors: [], failedRequests: [] };
  const push = (k, m) => { if (rec[k].length < 50) rec[k].push(String(m).slice(0, 500)); };
  const fmt = (a) => a.map((x) => { try { return x instanceof Error ? x.message : typeof x === "object" ? JSON.stringify(x) : String(x); } catch { return String(x); } }).join(" ");
  const ce = console.error.bind(console);
  console.error = (...a) => { push("consoleErrors", fmt(a)); ce(...a); };
  hearErrors((text) => push("pageErrors", text), (text) => push("failedRequests", text));
  const f = window.fetch;
  window.fetch = function (input, init) {
    const u = typeof input === "string" ? input : (input && input.url) || String(input);
    return f.call(this, input, init).catch((err) => { if (!err || err.name !== "AbortError") push("failedRequests", u + " (" + err + ")"); throw err; });
  };
  const XO = XMLHttpRequest.prototype.open, XS = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function (m, u, ...r) { this.__u = u; return XO.call(this, m, u, ...r); };
  XMLHttpRequest.prototype.send = function (...a) { this.addEventListener("error", () => push("failedRequests", this.__u + " (xhr error)")); return XS.apply(this, a); };
  Object.defineProperty(window, "__gsDemoReport", { value: () => JSON.stringify(rec) });"#;

/// The body of an async function that runs the probe (an expression or statements; a promise is
/// awaited) and reads the record. `probeSource` is only a string when there is a probe.
pub const READ: &str = r#"let probe;
if (typeof probeSource === "string") {
  try { probe = { json: JSON.stringify(await (0, eval)(probeSource)) }; }
  catch (e) { probe = { error: String((e && e.message) || e) }; }
}
const read = window.__gsDemoReport;
return JSON.stringify({ report: read ? JSON.parse(read()) : null, probe });"#;

/// The run's result from what the page recorded (`answer`, the JSON from READ) and the errors
/// it could not record itself (it never loaded, or never answered).
pub fn result(answer: Option<&str>, mut errors: Vec<String>) -> DemoResult {
	let answer = answer.and_then(|text| gs_json::parse(text).ok()).unwrap_or(Json::Null);
	let list = |key: &str| -> Vec<String> {
		answer["report"][key].items().iter().filter_map(|item| item.as_str().map(str::to_owned)).collect()
	};
	let mut result = DemoResult { console_errors: list("consoleErrors"), page_errors: list("pageErrors"), failed_requests: list("failedRequests"), ..DemoResult::default() };
	result.page_errors.append(&mut errors);
	let probe = &answer["probe"];
	if let Some(err) = probe["error"].as_str() {
		result.page_errors.push(format!("probe failed: {err}"));
	}
	// A probe whose value was undefined comes back without `json`, and stays absent.
	result.probe_result = probe["json"].as_str().and_then(|json| gs_json::parse(json).ok());
	result.ok = result.console_errors.is_empty() && result.page_errors.is_empty() && result.failed_requests.is_empty();
	result
}

#[cfg(test)]
mod tests {
	use gs_json::{json, stringify};

	use super::*;

	#[test]
	fn the_check_counts_errors_by_the_rule_the_shown_window_uses() {
		assert!(recorder().contains(HEAR_ERRORS));
		assert_eq!(recorder().matches("addEventListener(\"unhandledrejection\"").count(), 1, "a second rule for errors");
	}

	#[test]
	fn the_result_holds_what_the_page_recorded_and_what_it_could_not() {
		let answer = stringify(&json!({
			"report": { "consoleErrors": ["a"], "pageErrors": ["b"], "failedRequests": ["c"] },
			"probe": { "json": "{\"n\":1}" },
		}));
		let result = super::result(Some(&answer), vec![NO_ANSWER.to_owned()]);
		assert_eq!(result.console_errors, ["a"]);
		assert_eq!(result.page_errors, ["b", NO_ANSWER]);
		assert_eq!(result.failed_requests, ["c"]);
		assert_eq!(result.probe_result, Some(json!({ "n": 1 })));
		assert!(!result.ok);
	}

	#[test]
	fn a_failed_probe_is_a_page_error_and_an_undefined_one_stays_absent() {
		let failed = stringify(&json!({ "report": { "consoleErrors": [], "pageErrors": [], "failedRequests": [] }, "probe": { "error": "nope" } }));
		let result = super::result(Some(&failed), Vec::new());
		assert_eq!(result.page_errors, ["probe failed: nope"]);
		assert_eq!(result.probe_result, None);
		let undefined = stringify(&json!({ "report": { "consoleErrors": [], "pageErrors": [], "failedRequests": [] }, "probe": {} }));
		assert_eq!(super::result(Some(&undefined), Vec::new()), DemoResult { ok: true, ..DemoResult::default() });
	}

	#[test]
	fn a_page_that_never_answered_has_only_the_errors_around_it() {
		let result = super::result(None, vec![LOAD_TIMED_OUT.to_owned()]);
		assert_eq!(result.page_errors, [LOAD_TIMED_OUT]);
		assert!(!result.ok);
	}
}
