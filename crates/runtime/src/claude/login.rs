//! Claude Code's own sign-in, `claude auth login --claudeai`, built on the shared `CliLogin`.

use std::ffi::OsString;

use gs_core::spaces::agent_folder::FolderAgent;

use crate::cli_login::{CliLogin, Ended};
#[cfg(test)]
use crate::cli_login::sign_in_link;
use crate::process::AgentEnv;

const LABEL: &str = "claude auth login";

/// Starts `claude auth login --claudeai`, found as lessons find it, and waits for its sign-in link.
pub(crate) async fn start(env: &AgentEnv) -> Result<(CliLogin, String, Ended), String> {
	let claude = env.find_agent(FolderAgent::Claude).await?;
	let mut launch = env.launch(claude).await?;
	launch.args.extend(["auth", "login", "--claudeai"].map(OsString::from));
	CliLogin::start(LABEL, &launch, &env.vars().await).await
}

#[cfg(test)]
mod tests;
