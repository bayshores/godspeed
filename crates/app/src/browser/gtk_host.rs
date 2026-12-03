//! On Linux a page's web view lives in a GTK window of its own: gpui's Linux window has no handle
//! wry can draw in (wry wants an X11 Xlib window; gpui gives XCB at most, and nothing on Wayland).
//! gpui's loop does not run GTK's, so while a GTK window is open the app runs GTK's events itself.

use std::cell::Cell;
use std::time::Duration;

use gpui_kit::App;
use gtk::prelude::*;
use wry::{WebView, WebViewExtUnix as _};

/// How often GTK's waiting events run while a window is open: once a frame. That wakes the main
/// thread 60 times a second while a page is open, and a GTK step (a file the page asks for, a
/// message it posts) waits up to a frame; gpui gives no way to wake on GLib's own file descriptors.
const PUMP_EVERY: Duration = Duration::from_millis(16);

/// The most GTK events run in one frame, so a page that floods them cannot hold the app's window.
const MOST_PER_FRAME: usize = 64;

thread_local! {
	/// The GTK windows open now; GTK's events run while there is one.
	static OPEN: Cell<usize> = const { Cell::new(0) };
	/// Whether the loop that runs GTK's events is going. There is only ever one, even when a window
	/// closes and the next opens before the loop looks again.
	static PUMPING: Cell<bool> = const { Cell::new(false) };
}

/// A GTK window holding one web view. Closing it, or dropping it, drops the web view and then
/// destroys the window.
pub(super) struct GtkHost {
	/// Dropped before the window goes: the web view must not outlive the window it draws in. None
	/// once closed.
	view: Option<WebView>,
	window: gtk::Window,
}

impl GtkHost {
	/// Opens a window `width` × `height` titled `title`, shown or hidden, and builds its web view
	/// in it. The window's own close button calls `on_close` and leaves the closing to the app.
	pub(super) fn open(
		title: &str,
		(width, height): (f32, f32),
		show: bool,
		on_close: impl Fn() + 'static,
		build: impl FnOnce(&gtk::Window) -> wry::Result<WebView>,
		cx: &mut App,
	) -> Result<Self, String> {
		gtk::init().map_err(|err| format!("cannot start GTK: {err}"))?;
		let window = gtk::Window::new(gtk::WindowType::Toplevel);
		window.set_title(title);
		let size = |n: f32| n.round() as i32;
		window.set_default_size(size(width), size(height));
		window.set_position(gtk::WindowPosition::Center);
		// Destroying the window sends no delete event, so this hears only the learner's close.
		window.connect_delete_event(move |_, _| {
			on_close();
			gtk::glib::Propagation::Stop
		});
		let view = match build(&window) {
			Ok(view) => view,
			Err(err) => {
				destroy(&window);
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
		if opened() {
			run_gtk_events(cx);
		}
		Ok(Self { view: Some(view), window })
	}

	/// The web view, until the window closes.
	pub(super) fn view(&self) -> Option<&WebView> {
		self.view.as_ref()
	}

	pub(super) fn is_active(&self) -> bool {
		self.view.is_some() && self.window.is_active()
	}

	pub(super) fn present(&self) {
		if self.view.is_some() {
			self.window.present();
		}
	}

	/// Drops the web view, then destroys the window; once closed, does nothing.
	pub(super) fn close(&mut self) {
		if self.view.take().is_none() {
			return;
		}
		destroy(&self.window);
		closed();
	}
}

impl Drop for GtkHost {
	fn drop(&mut self) {
		self.close();
	}
}

/// The GTK windows still there and whether GTK's events still run, for the self-test: none and
/// false once every page window closed.
pub(crate) fn left() -> (usize, bool) {
	let windows = if gtk::is_initialized_main_thread() { gtk::Window::list_toplevels().len() } else { 0 };
	(windows, PUMPING.get())
}

/// Destroys `window` now, shown or not: GTK's close does nothing to a window never shown.
#[expect(unsafe_code, reason = "destroying a GTK widget is unsafe, since its state must not be read after")]
fn destroy(window: &gtk::Window) {
	// SAFETY: every caller destroys the window once, after its web view is gone, and reads nothing
	// of it again (`GtkHost` checks `view` before each read).
	unsafe { window.destroy() }
}

/// Counts a window as open; true when the loop that runs GTK's events must start.
fn opened() -> bool {
	OPEN.set(OPEN.get() + 1);
	!PUMPING.replace(true)
}

fn closed() {
	OPEN.set(OPEN.get().saturating_sub(1));
}

/// Whether the loop runs again; false once no window is open, and then the loop is over.
fn pump_goes_on() -> bool {
	let on = OPEN.get() > 0;
	if !on {
		PUMPING.set(false);
	}
	on
}

/// Runs GTK's waiting events once a frame until no GTK window is open.
fn run_gtk_events(cx: &mut App) {
	cx.spawn(async move |cx| {
		loop {
			run_waiting();
			if !pump_goes_on() {
				// The last window's close ran its last events above.
				return;
			}
			cx.background_executor().timer(PUMP_EVERY).await;
		}
	})
	.detach();
}

/// Runs up to `MOST_PER_FRAME` of GTK's waiting events.
fn run_waiting() {
	for _ in 0..MOST_PER_FRAME {
		if !gtk::events_pending() {
			return;
		}
		gtk::main_iteration_do(false);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_window_opened_as_the_last_closes_keeps_the_one_loop_running() {
		assert!(opened(), "the first window starts the loop");
		closed();
		assert!(!opened(), "a window opened before the loop looks again starts no second loop");
		assert!(pump_goes_on(), "the loop goes on for the new window");
		closed();
		assert!(!pump_goes_on(), "the loop ends once no window is open");
		assert!(opened(), "the next window starts a loop again");
		closed();
		assert!(!pump_goes_on());
	}
}
