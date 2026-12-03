//! GET /api/agent/models: the models the picked agent offers, in its own order, with their effort
//! levels, for the card's model and effort pickers. The ones new chats and lessons start on are
//! saved in agent-folder.json.

use std::sync::Arc;

use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::{Json, json};
pub use gs_runtime::Model;

use super::agents::runtime;
use crate::App;

/// The picked agent and the models it offers, asked now.
pub async fn agent_model_list(app: &Arc<App>) -> Result<(FolderAgent, Vec<Model>), String> {
	let runtime = runtime(app);
	Ok((runtime.agent(), runtime.models().await?))
}

/// `default` marks the agent's own default, which is what no saved model means. `efforts` are the
/// model's reasoning effort levels, none when it takes no effort, and `defaultEffort` the one it
/// runs at when none is sent, null when the agent does not say.
pub async fn agent_models(app: &Arc<App>) -> Result<Json, String> {
	let (agent, models) = agent_model_list(app).await?;
	let models: Json = models
		.into_iter()
		.map(|model| json!({ "id": model.id, "name": model.name, "default": model.default, "efforts": model.efforts, "defaultEffort": model.default_effort }))
		.collect();
	Ok(json!({ "agent": agent.name(), "models": models }))
}
