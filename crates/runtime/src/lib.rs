//! Runs the learner's own coding agent (Claude Code, Codex, or Antigravity) as a child process and
//! speaks its protocol: `codex app-server`'s JSON-RPC, `agy acp`'s JSON-RPC 2.0 with a loopback
//! Streamable HTTP MCP server, or JSON lines with godspeed's Claude helper on the Agent SDK. It
//! knows nothing about lessons: a session takes input and godspeed's tools and gives back the same
//! events for every agent.

mod antigravity;
mod claude;
mod cli_login;
mod codex;
mod event;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod health;
mod jsonrpc;
mod line_run;
mod login;
mod models;
mod outputs;
mod own_runs;
mod pending;
mod pipes;
pub mod process;
mod session;
#[cfg(all(test, unix))]
mod stand_ins;
#[cfg(test)]
mod test_peer;
mod update;

pub use event::{Ask, Change, End, OWN_TOOL_OUTPUT_MAX, Part, SessionEvent, ToolCall, ToolReply, Usage, Verdict, cap_utf8};
pub use health::{AgentHealth, Check, Outcome, Problem};
pub use line_run::LineRun;
pub use login::{Login, LoginControl};
pub use models::Model;
pub use own_runs::{OwnRun, OwnRuns};
pub use session::{Runtime, Session, SessionSpec, ToolSpec, WEB_SEARCH_TOOL};
pub use update::Update;
