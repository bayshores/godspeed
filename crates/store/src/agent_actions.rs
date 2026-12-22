//! data/agent-actions.json, the activity log,
//! oldest first. Rewritten whole on each change; small by design.

use gs_base::config::Paths;
use gs_base::locks::Locks;
use gs_core::records::agent_actions::parse_agent_actions;
use gs_json::{Json, json};

use crate::app_file::AppFile;

pub struct AgentActionsStore {
	file: AppFile,
}

impl AgentActionsStore {
	pub fn new(paths: &Paths, locks: &Locks) -> AgentActionsStore {
		AgentActionsStore { file: AppFile::new(paths, locks, "agent-actions.json", 1) }
	}

	/// Oldest first. A missing file reads as no actions; a broken one is set aside. Err when the
	/// file cannot be read, since the log is saved back whole.
	pub fn read_agent_actions(&self) -> Result<Vec<Json>, String> {
		self.file.update(|saved| Ok((None, parse_agent_actions(saved))))
	}

	pub fn write_agent_actions(&self, actions: &[Json]) -> Result<(), String> {
		self.file.write(json!({ "actions": actions.to_vec() }))
	}
}
