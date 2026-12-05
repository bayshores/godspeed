//! Typed in-process channel between the services and the desktop app's shell integrations
//! (notifications, window navigation, macOS menu bar countdown, and headless demo/SVG probes).

pub mod demo;
mod link;
mod messages;

pub use link::ShellLink;
pub use messages::{CountdownRow, DemoOutcome, DemoResult, SvgOutcome, ToServer, ToShell};
