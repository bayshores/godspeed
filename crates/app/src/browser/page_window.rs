//! A page in a window of its own: a gpui window that holds the system's web view (WKWebView or
//! WebView2, through wry) over its whole area, or on Linux a GTK window that holds WebKitGTK
//! (`gtk_host`). The page may load only its own
//! address, opens no other window and downloads nothing, and keeps no cookie or storage after the
//! window closes. What it posts to its parent comes to the window's owner as a `PageEvent`.

use std::cell::Cell;
use std::time::{Duration, Instant};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, EventEmitter, Task, Window, div};
#[cfg(not(target_os = "linux"))]
use gpui_kit::{Subscription, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use gs_json::Json;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
#[cfg(not(target_os = "linux"))]
use wry::Rect;
#[cfg(not(target_os = "linux"))]
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{BackgroundThrottlingPolicy, NewWindowResponse, WebView, WebViewBuilder};

#[cfg(target_os = "linux")]
use super::gtk_host::GtkHost;
use super::Host;
use super::demo_page;
use super::scheme::{self, Page};

/// In a frame, `parent.postMessage` reaches the app. In a window of its own the page is its own
/// parent, so its posts are sent through wry's channel to the app instead.
const PARENT: &str = r#"Object.defineProperty(window, "postMessage", { value: (message) => window.ipc.postMessage(JSON.stringify(message)) });"#;

/// How soon after a load a demo may load again.
pub(crate) const RELOAD_GAP: Duration = Duration::from_secs(1);

/// The loads of a demo's own address. A Reset may load the page again, but a page that reloads
/// itself as it loads is refused, since it would never stop.
#[derive(Default)]
pub(super) struct DemoLoads(Cell<Option<Instant>>);

impl DemoLoads {
	/// Whether the demo may load at `now`; if so, that is its last load.
	pub(super) fn may_load(&self, now: Instant) -> bool {
		let settled = self.0.get().is_none_or(|last| now.duration_since(last) >= RELOAD_GAP);
		if settled {
			self.0.set(Some(now));
		}
		settled
	}
}

/// What the page did, for the window's owner.
pub(crate) enum PageEvent {
	/// A message the page posted to its parent.
	Message(Json),
	/// The page tried to go to another address, which was refused.
	Left(String),
	/// The learner closed the window with its own close button.
	Closed,
}

pub(crate) struct PageWindow {
	/// Taken before the window closes: the web view must not outlive the window it draws in. On
	/// Linux the GTK window holds it.
	#[cfg(not(target_os = "linux"))]
	view: Option<WebView>,
	/// The window it is drawn in.
	window: Host,
	_events: Task<()>,
	#[cfg(not(target_os = "linux"))]
	_bounds: Subscription,
}

/// The window's size when it opens.
const SIZE: (f32, f32) = (480., 640.);

impl EventEmitter<PageEvent> for PageWindow {}

impl PageWindow {
	/// Opens `page` in a new GTK window, shown or hidden.
	#[cfg(target_os = "linux")]
	pub(crate) fn open(page: Page, show: bool, cx: &mut App) -> Result<Entity<Self>, String> {
		let (sender, events) = unbounded_channel();
		let closed = sender.clone();
		let on_close = move || {
			// Err only once the window is closing and nobody listens.
			let _ = closed.send(PageEvent::Closed);
		};
		let window = GtkHost::open(page.title(), SIZE, show, on_close, |window| {
			use wry::WebViewBuilderExtUnix as _;
			build(&page, sender, WebViewBuilder::new()).build_gtk(window)
		}, cx)
		.map_err(|err| format!("cannot show {} in a browser: {err}", page.title()))?;
		Ok(cx.new(|cx| Self { window, _events: forward(events, cx) }))
	}

	/// Opens `page` in a new window, shown or hidden.
	#[cfg(not(target_os = "linux"))]
	pub(crate) fn open(page: Page, show: bool, cx: &mut App) -> Result<Entity<Self>, String> {
		let options = WindowOptions {
			titlebar: Some(TitlebarOptions { title: Some(page.title().to_owned().into()), ..Default::default() }),
			window_bounds: Some(WindowBounds::centered(None, size(px(SIZE.0), px(SIZE.1)), cx)),
			show,
			focus: show,
			..Default::default()
		};
		let mut built = Err(String::new());
		let mut shown = None;
		let handle = cx
			.open_window(options, |window, cx| {
				let this = cx.new(|cx| {
					let (this, result) = Self::new(&page, window, cx);
					built = result;
					this
				});
				shown = Some(this.clone());
				this
			})
			.map_err(|err| format!("cannot open the window for {}: {err}", page.title()))?;
		match (built, shown) {
			(Ok(()), Some(shown)) => Ok(shown),
			(built, _) => {
				// Err only when the window is already gone.
				let _ = handle.update(cx, |_, window, _| window.remove_window());
				Err(format!("cannot show {} in a browser: {}", page.title(), built.err().unwrap_or_default()))
			}
		}
	}

	#[cfg(not(target_os = "linux"))]
	fn new(page: &Page, window: &mut Window, cx: &mut Context<Self>) -> (Self, Result<(), String>) {
		let (sender, events) = unbounded_channel();
		let built = build(page, sender, WebViewBuilder::new().with_bounds(whole(window))).build_as_child(window);
		let _events = forward(events, cx);
		let _bounds = cx.observe_window_bounds(window, |this, window, _| this.fit(window));
		let this = cx.entity().downgrade();
		// The learner closed the window: the web view goes first, and the window's owner hears of it.
		window.on_window_should_close(cx, move |_, cx| {
			// Err only when the page is already gone, and then nobody is left to tell.
			let _ = this.update(cx, |this, cx| {
				this.view.take();
				cx.emit(PageEvent::Closed);
			});
			true
		});
		let result = built.as_ref().map(|_| ()).map_err(ToString::to_string);
		(Self { view: built.ok(), window: window.window_handle(), _events, _bounds }, result)
	}

	/// Sends `message` to the page as a message from its parent.
	pub(crate) fn post(&self, message: &Json) {
		self.run(&format!("window.dispatchEvent(new MessageEvent(\"message\", {{ data: {}, source: window }}))", gs_json::stringify(message)));
	}

	/// Runs `script` in the page, as the app and not as the page: its policy does not apply.
	pub(crate) fn run(&self, script: &str) {
		let Some(view) = self.view() else { return };
		if let Err(err) = view.evaluate_script(script) {
			eprintln!("[browser] couldn't run a script in the page: {err}");
		}
	}

	#[cfg(not(target_os = "linux"))]
	fn view(&self) -> Option<&WebView> {
		self.view.as_ref()
	}

	#[cfg(target_os = "linux")]
	fn view(&self) -> Option<&WebView> {
		self.window.view()
	}

	/// True when this browser window is currently the active (focused) OS window.
	#[cfg(not(target_os = "linux"))]
	pub(crate) fn is_active(&self, cx: &App) -> bool {
		cx.active_window().is_some_and(|active| active == self.window)
	}

	/// True when this browser window is currently the active (focused) OS window.
	#[cfg(target_os = "linux")]
	pub(crate) fn is_active(&self, _: &App) -> bool {
		self.window.is_active()
	}

	/// Raises this browser window to the front if it is still open.
	#[cfg(not(target_os = "linux"))]
	pub(crate) fn focus(page: &Entity<Self>, cx: &mut App) {
		let window = page.read(cx).window;
		let _ = window.update(cx, |_, window, _| window.activate_window());
	}

	/// Raises this browser window to the front if it is still open.
	#[cfg(target_os = "linux")]
	pub(crate) fn focus(page: &Entity<Self>, cx: &mut App) {
		page.read(cx).window.present();
	}

	/// Closes the window showing `page`, unless the learner already has: the web view goes first.
	#[cfg(not(target_os = "linux"))]
	pub(crate) fn close(page: &Entity<Self>, cx: &mut App) {
		let Some(window) = page.update(cx, |this, _| this.view.take().map(|_| this.window)) else { return };
		// Err only when the window is already gone.
		let _ = window.update(cx, |_, window, _| window.remove_window());
	}

	/// Closes the window showing `page`, unless the learner already has: the web view goes first.
	#[cfg(target_os = "linux")]
	pub(crate) fn close(page: &Entity<Self>, cx: &mut App) {
		page.update(cx, |this, _| this.window.close());
	}

	#[cfg(not(target_os = "linux"))]
	fn fit(&self, window: &Window) {
		let Some(view) = &self.view else { return };
		if let Err(err) = view.set_bounds(whole(window)) {
			eprintln!("[browser] couldn't fit the page to its window: {err}");
		}
	}
}

impl Render for PageWindow {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		div().size_full().bg(cx.theme().background)
	}
}

/// What the page posts and does reaches the page window's owner; on Linux the learner's close
/// comes this way too, and the web view goes before its window.
fn forward(mut events: UnboundedReceiver<PageEvent>, cx: &mut Context<PageWindow>) -> Task<()> {
	cx.spawn(async move |this, cx| {
		while let Some(event) = events.recv().await {
			// A GTK window's own close button leaves the closing to the app.
			#[cfg(target_os = "linux")]
			if matches!(event, PageEvent::Closed) && this.update(cx, |this, _| this.window.close()).is_err() {
				return;
			}
			if this.update(cx, |_, cx| cx.emit(event)).is_err() {
				return;
			}
		}
	})
}

/// The window's whole area.
#[cfg(not(target_os = "linux"))]
fn whole(window: &Window) -> Rect {
	let area = window.viewport_size();
	Rect { position: LogicalPosition::new(0., 0.).into(), size: LogicalSize::new(f64::from(f32::from(area.width)), f64::from(f32::from(area.height))).into() }
}

/// Whether the page at `entry` may go to `url`: to its own address when `may_load` says so, and to a
/// place in itself. Empty frames of its own are fine too: wry asks for frames as well.
pub(super) fn may_go(url: &str, entry: &str, may_load: impl FnOnce() -> bool) -> bool {
	if url == entry { may_load() } else { scheme::is_place_in(url, entry) || url.starts_with("about:") }
}

/// `builder` set up for `page`: it loads only the page's own address and tells `events` what the
/// page posts and where it tried to go.
fn build<'a>(page: &Page, events: UnboundedSender<PageEvent>, builder: WebViewBuilder<'a>) -> WebViewBuilder<'a> {
	let entry = page.entry();
	// With its slash, so that an address which only begins with the origin's letters does not pass.
	let origin = format!("{}/", scheme::origin());
	let posted = events.clone();
	let opened = Cell::new(false);
	let loads = DemoLoads::default();
	let is_demo = matches!(page, Page::Demo { .. });
	let builder = builder
		.with_url(&entry)
		.with_asynchronous_custom_protocol(scheme::NAME.to_owned(), scheme::server(page))
		.with_initialization_script_for_main_only(PARENT, true)
		.with_ipc_handler(move |request| {
			// Only the page itself speaks for it.
			if !request.uri().to_string().starts_with(&origin) {
				return;
			}
			match gs_json::parse(request.body()) {
				Ok(message) => {
					// Err only once the window is closing and nobody listens.
					let _ = posted.send(PageEvent::Message(message));
				}
				Err(err) => eprintln!("[browser] the page posted a message that is not JSON: {err}"),
			}
		})
		.with_navigation_handler(move |url| {
			// Only a demo may load again. A plugin's page that does so at a part of itself (`#part`) looks
			// like a press on a link to that part, so its session stops it when it greets again.
			let may_load = || if is_demo { loads.may_load(Instant::now()) } else { !opened.replace(true) };
			if may_go(&url, &entry, may_load) {
				return true;
			}
			// Err only once the window is closing and nobody listens.
			let _ = events.send(PageEvent::Left(url));
			false
		})
		.with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
		.with_download_started_handler(|_, _| false)
		.with_incognito(true)
		// Timers keep running in a window nobody looks at, as in a hidden self-test.
		.with_background_throttling(BackgroundThrottlingPolicy::Disabled);
	if is_demo { demo_page::sealed(builder).with_initialization_script_for_main_only(demo_page::tell_first_error(), true) } else { builder }
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_demo_loads_again_on_a_reset_and_not_while_it_loads() {
		let loads = DemoLoads::default();
		let opened = Instant::now();
		assert!(loads.may_load(opened));
		assert!(!loads.may_load(opened + RELOAD_GAP / 2), "a page that reloads itself would never stop");
		let reset = opened + RELOAD_GAP;
		assert!(loads.may_load(reset));
		assert!(!loads.may_load(reset + RELOAD_GAP / 2));
		assert!(loads.may_load(reset + RELOAD_GAP), "every reset works, not only the first");
	}

	#[test]
	fn a_plugins_page_follows_links_to_its_own_parts_and_leaves_for_nothing_else() {
		let entry = "godspeed://localhost/plugin-files/hello/index.html";
		let opened = Cell::new(false);
		let goes = |url: &str| may_go(url, entry, || !opened.replace(true));
		assert!(goes(entry), "the page does not open");
		for part in ["#part-2", "#"] {
			assert!(goes(&format!("{entry}{part}")), "a link to {part} was taken for leaving the page");
		}
		assert!(!goes(entry), "the page loaded a second time");
		for away in [format!("{entry}?x=1#part-2").as_str(), "godspeed://localhost/plugin-files/hello/other.html", "https://example.com/#part-2"] {
			assert!(!goes(away), "the page left for {away}");
		}
	}
}
