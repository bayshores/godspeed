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

/// Whether the computer shuts down, restarts or signs the learner out. Only Windows is asked: there
/// an update is installed by a program of its own, which ends with the computer. Elsewhere this
/// process puts the new app in place before it quits.
pub(crate) fn computer_ends() -> bool {
	#[cfg(target_os = "windows")]
	return win_window::computer_ends();
	#[cfg(not(target_os = "windows"))]
	false
}
