//! Pages that run in a browser window of their own, which exists only while its page is open: an
//! installed plugin's page and a teacher's demo.

mod demo;
pub(crate) mod headless_probe;
mod page_window;
mod plugin_session;
mod plugin_talk;
mod scheme;

pub(crate) use demo::{DemoEvent, DemoSession};
pub(crate) use page_window::{PageEvent, PageWindow};
pub(crate) use plugin_session::{PluginSession, PluginSessionEvent};
pub(crate) use plugin_talk::Handshake;
