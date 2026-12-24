//! Pages that run in a browser window of their own, which exists only while its page is open: an
//! installed plugin's page and a teacher's demo.

mod demo;
mod demo_page;
#[cfg(target_os = "linux")]
mod gtk_host;
pub(crate) mod headless_probe;
mod page_window;
mod plugin_look;
mod plugin_session;
mod plugin_talk;
mod scheme;

pub(crate) use demo::{DemoEvent, DemoSession};
#[cfg(target_os = "linux")]
pub(crate) use gtk_host::left as gtk_left;
pub(crate) use page_window::{PageEvent, PageWindow, RELOAD_GAP};
pub(crate) use plugin_session::{PluginSession, PluginSessionEvent, READY_WITHIN};
pub(crate) use plugin_talk::Handshake;
pub(crate) use scheme::Page;

/// The window a page's web view lives in: a gpui window of its own, or on Linux, where gpui's window
/// has no handle wry can draw in, a GTK one.
#[cfg(not(target_os = "linux"))]
type Host = gpui_kit::AnyWindowHandle;
#[cfg(target_os = "linux")]
type Host = gtk_host::GtkHost;
