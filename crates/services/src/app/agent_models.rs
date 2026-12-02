//! GET /api/agent/models: the models the picked agent offers, in its own order, with their effort
//! levels, for the card's model and effort pickers. The ones new chats and lessons start on are
//! saved in agent-folder.json.

use std::sync::Arc;

use gs_json::{Json, json};

use super::agents::runtime;
use crate::App;

/// `default` marks the agent's own default, which is what no saved model means. `efforts` are the
/// model's reasoning effort levels, none when it takes no effort, and `defaultEffort` the one it
/// runs at when none is sent, null when the agent does not say.
pub async fn agent_models(app: &Arc<App>) -> Result<Json, String> {
	let runtime = runtime(app);
	let models: Json = runtime
		.models()
		.await?
		.into_iter()
		.map(|model| json!({ "id": model.id, "name": model.name, "default": model.default, "efforts": model.efforts, "defaultEffort": model.default_effort }))
		.collect();
	Ok(json!({ "agent": runtime.agent().name(), "models": models }))
}
