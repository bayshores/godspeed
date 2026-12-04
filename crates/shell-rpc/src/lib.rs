//! The line protocol between the desktop shell and godspeed-server: one JSON object per line on
//! the server's stdin (shell to server) and stdout (server to shell), `t` naming the message.

pub mod demo;
mod lines;
mod link;
mod login;
mod messages;

pub use lines::read_lines;
pub use link::ShellLink;
pub use messages::{CountdownRow, DemoOutcome, DemoResult, SvgOutcome, ToServer, ToShell};
