//! The data files, read and written exactly as the Node server does.

pub mod settings;
pub mod prompt_overrides;
pub mod agent_notes;
pub mod agent_rules;
pub mod agent_actions;
pub mod asked;
pub mod search_key;
pub mod jobs;
pub mod graph;
pub mod chats;
pub mod spaces;
pub mod old_sheets;
pub mod mocks;
pub mod reminders;
pub mod vault_notes;
pub mod backgrounds;
mod app_file;
mod file_cache;

use std::path::Path;
use std::sync::Arc;

use gs_base::config::Paths;
use gs_base::events::Events;
use gs_base::fsx;
use gs_base::locks::Locks;

/// A file's text, for a caller that may save over the file or keep what it read. None only when
/// there is no such file.
pub(crate) fn text_if_there(file: &Path) -> Result<Option<String>, String> {
	match fsx::read_text(file) {
		Ok(text) => Ok(Some(text)),
		Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
		Err(err) => Err(fsx::node_error_message(&err, "open", file)),
	}
}

/// The ids of the `<id>.json` files in `dir` (made if missing), sorted.
pub(crate) fn json_ids_in(dir: &Path) -> Vec<String> {
	if std::fs::create_dir_all(dir).is_err() {
		return Vec::new();
	}
	let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
	let mut ids: Vec<String> = entries.flatten().filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".json").map(str::to_owned)).collect();
	ids.sort();
	ids
}

/// Every store, built once at start-up and shared by the services.
pub struct Stores {
	pub settings: settings::SettingsStore,
	pub prompt_overrides: prompt_overrides::PromptOverrides,
	pub agent_notes: agent_notes::AgentNotesStore,
	pub agent_rules: agent_rules::AgentRulesStore,
	pub agent_actions: agent_actions::AgentActionsStore,
	pub asked: asked::AskedStore,
	pub search_key: search_key::SearchKeyStore,
	/// The lesson tools hold these for a whole turn, so they are shared.
	pub jobs: Arc<jobs::JobStore>,
	pub graphs: Arc<graph::GraphStores>,
	pub chats: Arc<chats::ChatStore>,
	pub spaces: spaces::SpaceStore,
	pub mocks: mocks::MockStore,
	pub reminders: reminders::RemindersStore,
	pub vault_notes: vault_notes::VaultNotesStore,
	pub backgrounds: backgrounds::BackgroundStore,
}

impl Stores {
	pub fn new(paths: &Paths, events: &Events, locks: &Locks) -> Stores {
		Stores {
			settings: settings::SettingsStore::new(paths, locks),
			prompt_overrides: prompt_overrides::PromptOverrides::new(paths),
			agent_notes: agent_notes::AgentNotesStore::new(paths, locks),
			agent_rules: agent_rules::AgentRulesStore::new(paths, locks),
			agent_actions: agent_actions::AgentActionsStore::new(paths, locks),
			asked: asked::AskedStore::new(paths, locks),
			search_key: search_key::SearchKeyStore::new(paths),
			jobs: Arc::new(jobs::JobStore::new(paths, events, locks)),
			graphs: Arc::new(graph::GraphStores::new(paths, locks)),
			chats: Arc::new(chats::ChatStore::new(paths, events, locks)),
			spaces: spaces::SpaceStore::new(paths, events, locks),
			mocks: mocks::MockStore::new(paths, locks),
			reminders: reminders::RemindersStore::new(paths, locks),
			vault_notes: vault_notes::VaultNotesStore::new(paths, locks),
			backgrounds: backgrounds::BackgroundStore::new(paths),
		}
	}
}
