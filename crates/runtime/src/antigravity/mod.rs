//! Antigravity (`agy acp`) runtime: JSON-RPC 2.0 over stdio and per-session loopback Streamable
//! HTTP MCP server for godspeed's teaching tools.

pub(crate) mod agent;
pub(crate) mod mcp_http;
pub(crate) mod wire;

#[cfg(test)]
mod tests;
