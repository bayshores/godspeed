//! `ask_agent`: a plugin's request for model work, sent to the learner's own agent as one submit
//! job, as a cheat sheet message is. One request at a time per plugin, so a plugin can't queue up
//! the agent's work. A running request is background work: the activity feed lists it under the
//! plugin's name, as it lists a deadline request.

use std::sync::Arc;

use gs_agent::subagents::plugin_asker::{PluginAsk, ask_for_plugin};
use gs_base::clock;
use gs_base::events::EventKind;
use gs_engine::turn::abort::Abort;
use gs_json::{Json, json, stringify};

use super::installed::installed_manifest;
use super::manifest::uses;
use super::state::{resolve_state, saved_entry};
use crate::App;
use crate::jobs::job_agent::job_agent;
use crate::outcome::{Outcome, Stop, refuse};

/// The most a prompt, and the schema, may take.
const ASK_MAX_BYTES: usize = 4096;

/// Ends the plugin's turn when the request does, however it ends: the agent's work is stopped
/// when the window stops waiting, and the plugin may ask again.
struct Asking {
	app: Arc<App>,
	id: String,
	abort: Abort,
}

impl Drop for Asking {
	fn drop(&mut self) {
		self.abort.abort();
		self.app.plugins.asking.lock().remove(&self.id);
		self.app.events.emit(EventKind::ActivityChanged, json!({}));
	}
}

/// The running requests, as the activity feed's request rows: `{ id, title, startedAt }`.
pub(crate) fn plugin_ask_rows(app: &App) -> Vec<Json> {
	app.plugins.asking.lock().values().cloned().collect()
}

/// The agent's answer, matching `schema`.
pub async fn ask_agent(app: &Arc<App>, id: &str, prompt: &str, schema: &Json) -> Outcome<Json> {
	let manifest = installed_manifest(app, id)?;
	if !uses(&manifest, "agent") {
		return refuse("This plugin doesn't say it uses the agent.");
	}
	if !resolve_state(&manifest, &saved_entry(app, id)?).0 {
		return refuse("This plugin is off.");
	}
	if gs_base::text::trim(prompt).is_empty() {
		return refuse("Say what the agent should do.");
	}
	if prompt.len() > ASK_MAX_BYTES {
		return refuse("A request can be at most 4 KB.");
	}
	if schema.as_obj().is_none() || stringify(schema).len() > ASK_MAX_BYTES {
		return refuse("The answer's schema must be a JSON Schema object of at most 4 KB.");
	}
	let name = manifest["name"].str_or_empty().to_owned();
	{
		let mut asking = app.plugins.asking.lock();
		if asking.contains_key(id) {
			return refuse("The teacher is still on this plugin's last request.");
		}
		asking.insert(id.to_owned(), json!({ "id": format!("plugin:{id}"), "title": name.clone(), "startedAt": clock::now_ms() }));
	}
	app.events.emit(EventKind::ActivityChanged, json!({}));
	let asking = Asking { app: app.clone(), id: id.to_owned(), abort: Abort::new() };
	let ask = PluginAsk { name, prompt: prompt.to_owned(), schema: schema.clone(), signal: asking.abort.clone() };
	let answer = ask_for_plugin(job_agent(app).as_ref(), ask).await.map_err(|e| Stop::Refuse(e.to_string()));
	drop(asking);
	answer
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::plugins::state::set_state;
	use crate::plugins::test_plugin::install_test_plugin;

	fn refusal(outcome: Outcome<Json>) -> String {
		match outcome {
			Err(Stop::Refuse(message)) => message,
			other => panic!("{other:?}"),
		}
	}

	#[tokio::test]
	async fn requests_the_plugin_may_not_make_are_refused() {
		let root = scratch_dir("plugin-ask");
		let app = test_app(&root);
		let schema = json!({ "type": "object" });
		assert!(!refusal(ask_agent(&app, "memes", "hi", &schema).await).is_empty());
		install_test_plugin(&app, &json!({ "uses": [] }));
		assert_eq!(refusal(ask_agent(&app, "memes", "hi", &schema).await), "This plugin doesn't say it uses the agent.");
		let manifest = install_test_plugin(&app, &json!({}));
		assert_eq!(refusal(ask_agent(&app, "memes", " ", &schema).await), "Say what the agent should do.");
		assert_eq!(refusal(ask_agent(&app, "memes", &"x".repeat(4097), &schema).await), "A request can be at most 4 KB.");
		assert_eq!(refusal(ask_agent(&app, "memes", "hi", &json!("string")).await), "The answer's schema must be a JSON Schema object of at most 4 KB.");
		assert_eq!(refusal(ask_agent(&app, "memes", "hi", &json!({ "description": "x".repeat(4096) })).await), "The answer's schema must be a JSON Schema object of at most 4 KB.");
		app.plugins.asking.lock().insert("memes".to_owned(), json!({}));
		assert_eq!(refusal(ask_agent(&app, "memes", "hi", &schema).await), "The teacher is still on this plugin's last request.");
		set_state(&app, "memes", &manifest, &json!({ "enabled": false })).unwrap();
		assert_eq!(refusal(ask_agent(&app, "memes", "hi", &schema).await), "This plugin is off.");
	}

	#[test]
	fn a_running_request_is_in_the_activity_feed_until_it_ends() {
		let app = test_app(&scratch_dir("plugin-ask-feed"));
		let row = json!({ "id": "plugin:memes", "title": "Memes", "startedAt": 1 });
		app.plugins.asking.lock().insert("memes".to_owned(), row.clone());
		let asking = Asking { app: app.clone(), id: "memes".to_owned(), abort: Abort::new() };
		assert_eq!(crate::jobs::observability::activity_feed(&app)["requests"], json!([row]));
		drop(asking);
		assert_eq!(crate::jobs::observability::activity_feed(&app)["requests"], json!([]));
	}
}
