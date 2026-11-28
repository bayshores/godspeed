//! Quiet: a near-black window with one rounded panel inset in it, a sidebar on the window's own
//! tone, no lines anywhere.

mod frame;
mod home;
mod home_box;
mod home_sparse;
mod sidebar;
mod tokens;

#[cfg(target_os = "macos")]
pub(crate) use self::frame::traffic_lights;
pub(crate) use self::frame::frame;
pub(crate) use self::home::home;
pub(crate) use self::tokens::{moves, tokens};
