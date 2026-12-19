//! Native OS integrations for `godspeed-app` (menus, the lone Alt, safe openers, bug report URL,
//! the log file, single instance handoff, the terminal command, focus-aware notifications, native
//! printing, the trackpad's tap, and in-process `ShellLink`).

pub(crate) mod bug_report;
pub(crate) mod haptic;
#[cfg(any(test, not(target_os = "macos")))]
pub(crate) mod lone_alt;
pub(crate) mod log_file;
#[cfg(target_os = "macos")]
pub(crate) mod mac;
pub(crate) mod menus;
pub(crate) mod notify;
pub(crate) mod open;
pub(crate) mod print;
pub(crate) mod shell_bridge;
pub(crate) mod single_instance;
pub(crate) mod terminal_command;
#[cfg(target_os = "windows")]
pub(crate) mod win_window;
