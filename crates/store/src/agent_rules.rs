//! data/agent-rules.json, which teaching rules an
//! agent saved and when. Read-modify-write; at most one entry per rule.

use gs_base::config::Paths;
use gs_base::locks::Locks;
use gs_core::records::agent_rules::parse_saved_rules;
use gs_json::{Json, json};

use crate::app_file::AppFile;

pub struct AgentRulesStore {
	file: AppFile,
}

impl AgentRulesStore {
	pub fn new(paths: &Paths, locks: &Locks) -> AgentRulesStore {
		AgentRulesStore { file: AppFile::new(paths, locks, "agent-rules.json", 1) }
	}

	/// Reads the saved rules (oldest first; a missing file reads as none, a broken one is set
	/// aside), lets `change` decide, and saves the rules it returns (nothing for None), all under
	/// the file's lock. A caller that also reads settings takes settings.json's lock first.
	pub fn update_saved_rules<T>(&self, change: impl FnOnce(Vec<Json>) -> Result<(Option<Vec<Json>>, T), String>) -> Result<T, String> {
		self.file.update(|saved| {
			let (rules, result) = change(parse_saved_rules(saved))?;
			Ok((rules.map(|rules| json!({ "rules": rules })), result))
		})
	}
}
