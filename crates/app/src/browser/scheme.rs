//! The address a page in a browser window is served at: a scheme of the app's own, which no
//! other page can reach. A plugin's files come from its folder with the policy the server gives
//! them today: code only from its own folder, the network only at its manifest's hosts, and a
//! sandbox, so the page has an origin of its own with no storage and no cookie. A demo is the
//! teacher's HTML in the same sandbox, with the network open and with forms allowed.

use std::borrow::Cow;
use std::sync::Arc;

use gs_base::tasks;
use gs_services::App;
use gs_services::plugins::{FILES_PREFIX, decoded_path, file_address, file_type, plugin_csp, served_file};
use wry::http::{Request, Response, StatusCode, header};
use wry::{RequestAsyncResponder, WebViewId};

pub(crate) const NAME: &str = "godspeed";

/// Where a demo's page is.
const DEMO_PATH: &str = "/demo/index.html";

/// A demo's only rule, which a page cannot lift: the sandbox. Without `allow-forms` Windows' browser
/// never tells the page's own script that a form was sent. The window refuses to go where a form
/// leads.
const DEMO_POLICY: &str = "sandbox allow-scripts allow-forms";

/// The server writes a plugin's policy for its own address and port; the scheme's address takes
/// that address's place, so any port will do.
const SERVER_PORT: &str = "0";

/// Where the scheme's pages are: wry serves a scheme of ours as an http address on Windows.
pub(crate) fn origin() -> String {
	if cfg!(windows) { format!("http://{NAME}.localhost") } else { format!("{NAME}://localhost") }
}

/// A page to show in a browser window.
#[derive(Clone)]
pub(crate) enum Page {
	/// An installed plugin's page, `entry` being its manifest's entry file.
	Plugin { app: Arc<App>, id: String, entry: String, title: String },
	/// A demo's HTML, its bridge already in it.
	Demo { title: String, html: Arc<str> },
}

impl Page {
	pub(crate) fn title(&self) -> &str {
		match self {
			Page::Plugin { title, .. } | Page::Demo { title, .. } => title,
		}
	}

	/// The address the window opens, escaped as the browser reports it back.
	pub(crate) fn entry(&self) -> String {
		match self {
			Page::Plugin { id, entry, .. } => format!("{}{}", origin(), file_address(id, entry)),
			Page::Demo { .. } => format!("{}{DEMO_PATH}", origin()),
		}
	}
}

/// Whether `url` is a place in the page at `entry`, as the page's links to its own parts are. It is
/// never another page.
pub(super) fn is_place_in(url: &str, entry: &str) -> bool {
	url.split_once('#').is_some_and(|(page, _)| page == entry)
}

/// Answers the page's requests for its own files; anything else is not found.
pub(crate) fn server(page: &Page) -> impl Fn(WebViewId, Request<Vec<u8>>, RequestAsyncResponder) + Send + Sync + 'static {
	let page = page.clone();
	move |_, request, responder| {
		let Some(path) = decoded_path(request.uri().path()) else { return responder.respond(not_found()) };
		match &page {
			Page::Demo { html, .. } if path == DEMO_PATH => responder.respond(answer(html.as_bytes().to_vec(), "text/html; charset=utf-8", DEMO_POLICY)),
			Page::Demo { .. } => responder.respond(not_found()),
			Page::Plugin { app, id, .. } => {
				let (app, id) = (app.clone(), id.clone());
				tasks::detach("plugin file", async move { responder.respond(plugin_file(&app, &id, &path).await) });
			}
		}
	}
}

async fn plugin_file(app: &App, id: &str, path: &str) -> Response<Cow<'static, [u8]>> {
	let Some(file) = path.strip_prefix(&format!("{FILES_PREFIX}/{id}/")) else { return not_found() };
	let Some((bytes, manifest)) = served_file(app, id, file).await else { return not_found() };
	let mut response = answer(bytes, file_type(file), &plugin_policy(id, &manifest["network"].strs()));
	// A plugin author reinstalls a folder often; the page must see the new files, as the server says.
	response.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-cache"));
	response
}

/// The server's policy for plugin `id`, with the scheme's address in place of the server's.
fn plugin_policy(id: &str, network: &[&str]) -> String {
	plugin_csp(SERVER_PORT, id, network).replace(&format!("http://localhost:{SERVER_PORT}"), &origin())
}

fn answer(body: Vec<u8>, kind: &str, policy: &str) -> Response<Cow<'static, [u8]>> {
	Response::builder()
		.header(header::CONTENT_TYPE, kind)
		.header(header::CONTENT_SECURITY_POLICY, policy)
		// Module scripts load in CORS mode from the sandbox's origin, which has no name.
		.header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
		.header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
		.body(Cow::Owned(body))
		.unwrap_or_else(|err| {
			eprintln!("[browser] couldn't answer the page: {err}");
			not_found()
		})
}

fn not_found() -> Response<Cow<'static, [u8]>> {
	let mut response = Response::new(Cow::Borrowed(&[][..]));
	*response.status_mut() = StatusCode::NOT_FOUND;
	response
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_plugin_and_a_demo_open_at_the_schemes_own_address() {
		let demo = Page::Demo { title: "Demo".to_owned(), html: Arc::from("") };
		assert_eq!(demo.entry(), format!("{}/demo/index.html", origin()));
		assert!(origin().contains(NAME));
	}

	#[test]
	fn only_a_link_to_a_part_of_the_page_itself_is_a_place_in_it() {
		let entry = Page::Demo { title: "Demo".to_owned(), html: Arc::from("") }.entry();
		for (url, within) in [
			(format!("{entry}#part-2"), true),
			(format!("{entry}#"), true),
			(entry.clone(), false),
			(format!("{entry}?again=1#part-2"), false),
			(format!("{}/demo/other.html#part-2", origin()), false),
			("https://example.com/#part-2".to_owned(), false),
			(format!("https://example.com/#{entry}"), false),
		] {
			assert_eq!(is_place_in(&url, &entry), within, "{url}");
		}
	}

	#[test]
	fn a_demo_may_use_forms_and_still_has_no_origin_of_the_apps() {
		assert!(DEMO_POLICY.split(' ').any(|word| word == "allow-forms"));
		assert!(!DEMO_POLICY.contains("allow-same-origin"));
	}

	#[test]
	fn a_plugins_policy_names_the_schemes_address_where_the_server_names_its_own() {
		let policy = plugin_policy("probe", &[]);
		assert!(policy.contains(&format!("script-src {}/plugin-files/probe/ 'unsafe-inline'", origin())), "{policy}");
		assert!(policy.contains("connect-src 'none'") && policy.ends_with("sandbox allow-scripts"), "{policy}");
		assert!(!policy.contains("localhost:0/"), "{policy}");
	}
}
