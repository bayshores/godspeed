//! What a demo's page may do and which of its errors count, the same in the window that shows it and
//! in the hidden one that tests it.

use gs_shell_rpc::demo::HEAR_ERRORS;
use wry::{PermissionResponse, WebViewBuilder};

/// A demo's policy, which a page cannot lift: the sandbox. Without `allow-forms` Windows' browser
/// never tells the page's own script that a form was sent. The window refuses to go where a form
/// leads. WebKit hides the text of every uncaught error of a page without an origin, so there the page
/// keeps the origin of its own address, where nothing but the demo is served. Windows' browser shows
/// the text either way.
pub(super) const POLICY: &str = if cfg!(windows) { "sandbox allow-scripts allow-forms" } else { "sandbox allow-scripts allow-forms allow-same-origin" };

/// Refuses the storage a page with an origin has, as the sandbox does for one without, so a demo that
/// needs it fails its check. WebKit also hides an error thrown by a script the app adds, but counts a
/// function made with `new Function` as the page's own. A worker still has `indexedDB` and `caches`,
/// which go with the window.
const NO_STORAGE: &str = r#"(() => {
  const refusal = (name) => new Function(`throw new DOMException("${name} is not available: the demo runs in a sandbox", "SecurityError")`);
  for (const name of ["localStorage", "sessionStorage", "caches"]) Object.defineProperty(window, name, { get: refusal(name), set: refusal(name) });
  IDBFactory.prototype.open = refusal("indexedDB");
})();"#;

/// `builder` with what every demo is refused: storage, in its frames too, and the camera, the microphone and all else a
/// browser asks leave for. On the Mac wry would allow the camera and the microphone unasked.
pub(super) fn sealed(builder: WebViewBuilder<'_>) -> WebViewBuilder<'_> {
	let builder = builder.with_permission_handler(|_| PermissionResponse::Deny);
	if cfg!(windows) { builder } else { builder.with_initialization_script_for_main_only(NO_STORAGE, false) }
}

/// Posts the first error of each load to the page's parent, since those that follow are mostly its
/// results. As a script of the app's it runs before the page's own, so it also hears what breaks while
/// the page loads. Of the files that do not load only a script breaks a demo.
pub(super) fn tell_first_error() -> String {
	format!(
		r#"(() => {{
  const hearErrors = {HEAR_ERRORS};
  let told = false;
  const tell = (message) => {{
    if (told) return;
    told = true;
    window.postMessage({{ type: "demo-error", message }});
  }};
  hearErrors(tell, (text, tag) => {{ if (tag === "script") tell(text); }});
}})();"#
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// What the sandbox gives back to a demo.
	fn given() -> Vec<&'static str> {
		POLICY.strip_prefix("sandbox ").expect("a demo's policy is a sandbox").split(' ').collect()
	}

	#[test]
	fn a_demo_may_send_a_form_and_opens_and_moves_nothing() {
		assert!(given().contains(&"allow-forms"));
		for refused in ["allow-popups", "allow-modals", "allow-downloads", "allow-top-navigation"] {
			assert!(!given().iter().any(|given| given.starts_with(refused)), "{refused}");
		}
	}

	#[test]
	fn a_demo_keeps_its_origin_only_where_the_browser_needs_it_to_tell_an_error() {
		assert_eq!(given().contains(&"allow-same-origin"), !cfg!(windows));
	}

	#[test]
	fn the_shown_window_counts_errors_by_the_rule_the_check_uses() {
		assert!(tell_first_error().contains(HEAR_ERRORS));
	}
}
