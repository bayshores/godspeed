//! A page in a window of its own: a gpui window that holds the system's web view (WKWebView,
//! WebView2 or WebKitGTK, through wry) over its whole area. The page may load only its own
//! address, opens no other window and downloads nothing, and keeps no cookie or storage after the
//! window closes. What it posts to its parent comes to the window's owner as a `PageEvent`.

use std::cell::Cell;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, Context, Entity, EventEmitter, Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowOptions, div, px, size};
use gs_json::Json;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{BackgroundThrottlingPolicy, NewWindowResponse, Rect, WebView, WebViewBuilder};

use super::scheme::{self, Page};

/// In a frame, `parent.postMessage` reaches the app. In a window of its own the page is its own
/// parent, so its posts are sent through wry's channel to the app instead.
const PARENT: &str = r#"Object.defineProperty(window, "postMessage", { value: (message) => window.ipc.postMessage(JSON.stringify(message)) });"#;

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
	/// Taken before the window closes: the web view must not outlive the window it draws in.
	view: Option<WebView>,
	/// The window it is drawn in.
	window: AnyWindowHandle,
	_events: Task<()>,
	_bounds: Subscription,
}

impl EventEmitter<PageEvent> for PageWindow {}

impl PageWindow {
	/// Opens `page` in a new window, shown or hidden.
	pub(crate) fn open(page: Page, show: bool, cx: &mut App) -> Result<Entity<Self>, String> {
		let options = WindowOptions {
			titlebar: Some(TitlebarOptions { title: Some(page.title().to_owned().into()), ..Default::default() }),
			window_bounds: Some(WindowBounds::centered(None, size(px(480.), px(640.)), cx)),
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

	fn new(page: &Page, window: &mut Window, cx: &mut Context<Self>) -> (Self, Result<(), String>) {
		let (sender, mut events) = unbounded_channel();
		let built = build(page, sender, window);
		let _events = cx.spawn(async move |this, cx| {
			while let Some(event) = events.recv().await {
				if this.update(cx, |_, cx| cx.emit(event)).is_err() {
					return;
				}
			}
		});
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
		let Some(view) = &self.view else { return };
		if let Err(err) = view.evaluate_script(script) {
			eprintln!("[browser] couldn't run a script in the page: {err}");
		}
	}

	/// True when this browser window is currently the active (focused) OS window.
	pub(crate) fn is_active(&self, cx: &App) -> bool {
		cx.active_window().is_some_and(|active| active == self.window)
	}

	/// Raises this browser window to the front if it is still open.
	pub(crate) fn focus(page: &Entity<Self>, cx: &mut App) {
		let window = page.read(cx).window;
		let _ = window.update(cx, |_, window, _| window.activate_window());
	}

	/// Closes the window showing `page`, unless the learner already has: the web view goes first.
	pub(crate) fn close(page: &Entity<Self>, cx: &mut App) {
		let Some(window) = page.update(cx, |this, _| this.view.take().map(|_| this.window)) else { return };
		// Err only when the window is already gone.
		let _ = window.update(cx, |_, window, _| window.remove_window());
	}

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

/// The window's whole area.
fn whole(window: &Window) -> Rect {
	let area = window.viewport_size();
	Rect { position: LogicalPosition::new(0., 0.).into(), size: LogicalSize::new(f64::from(f32::from(area.width)), f64::from(f32::from(area.height))).into() }
}

fn build(page: &Page, events: UnboundedSender<PageEvent>, window: &Window) -> wry::Result<WebView> {
	let entry = page.entry();
	// With its slash, so that an address which only begins with the origin's letters does not pass.
	let origin = format!("{}/", scheme::origin());
	let posted = events.clone();
	let opened = Cell::new(false);
	WebViewBuilder::new()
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
			// The entry loads once; empty frames of the page's own are fine. wry asks for frames too.
			if (url == entry && !opened.replace(true)) || url.starts_with("about:") {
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
		.with_background_throttling(BackgroundThrottlingPolicy::Disabled)
		.with_bounds(whole(window))
		.build_as_child(window)
}
