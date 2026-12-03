//! On Linux a page's web view lives in a GTK window of its own: gpui's Linux window has no handle
//! wry can draw in (wry wants an X11 Xlib window; gpui gives XCB at most, and nothing on Wayland).
//! gpui's loop does not run GTK's, so while a GTK window is open the app runs GTK's events itself.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::App;
use gtk::prelude::*;
use wry::{WebView, WebViewExtUnix as _};

/// How often GTK's waiting events run while a window is open: once a frame.
const PUMP_EVERY: Duration = Duration::from_millis(16);

thread_local! {
	/// The GTK windows open now; GTK's events run while there is one.
	static OPEN: Cell<usize> = const { Cell::new(0) };
}

/// A GTK window holding one web view.
pub(super) struct GtkHost {
	window: gtk::Window,
	/// Set once the app closes the window, so the close is not refused as the learner's.
	closing: Rc<Cell<bool>>,
}

impl GtkHost {
	/// Opens a window `width` × `height` titled `title`, shown or hidden, and builds its web view
	/// in it. The window's own close button calls `on_close` and leaves the closing to the app,
	/// which must drop the web view before it calls `close`.
	pub(super) fn open(
		title: &str,
		(width, height): (f32, f32),
		show: bool,
		on_close: impl Fn() + 'static,
		build: impl FnOnce(&gtk::Window) -> wry::Result<WebView>,
		cx: &mut App,
	) -> Result<(Self, WebView), String> {
		gtk::init().map_err(|err| format!("cannot start GTK: {err}"))?;
		let window = gtk::Window::new(gtk::WindowType::Toplevel);
		window.set_title(title);
		let size = |n: f32| n.round() as i32;
		window.set_default_size(size(width), size(height));
		window.set_position(gtk::WindowPosition::Center);
		let closing = Rc::new(Cell::new(false));
		let app_closes = closing.clone();
		window.connect_delete_event(move |_, _| {
			if app_closes.get() {
				return gtk::glib::Propagation::Proceed;
			}
			on_close();
			gtk::glib::Propagation::Stop
		});
		let view = match build(&window) {
			Ok(view) => view,
			Err(err) => {
				closing.set(true);
				window.close();
				return Err(err.to_string());
			}
		};
		if show {
			window.show_all();
			window.present();
		} else {
			// GTK sizes nothing in a hidden window, and an unsized view lays its page out at 0 × 0.
			view.webview().size_allocate(&gtk::Allocation::new(0, 0, size(width), size(height)));
		}
		if OPEN.replace(OPEN.get() + 1) == 0 {
			run_gtk_events(cx);
		}
		Ok((Self { window, closing }, view))
	}

	pub(super) fn is_active(&self) -> bool {
		self.window.is_active()
	}

	pub(super) fn present(&self) {
		self.window.present();
	}

	/// Closes the window, once; its web view must be dropped first.
	pub(super) fn close(&self) {
		if self.closing.replace(true) {
			return;
		}
		self.window.close();
		OPEN.set(OPEN.get().saturating_sub(1));
	}
}

/// Runs GTK's waiting events once a frame until no GTK window is open.
fn run_gtk_events(cx: &mut App) {
	cx.spawn(async move |cx| {
		while OPEN.get() > 0 {
			while gtk::events_pending() {
				gtk::main_iteration_do(false);
			}
			cx.background_executor().timer(PUMP_EVERY).await;
		}
		// The last window's close runs its last events.
		while gtk::events_pending() {
			gtk::main_iteration_do(false);
		}
	})
	.detach();
}
