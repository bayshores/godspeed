//! Pure view-model helpers for Settings → Plugins: manifest summary text, addable catalog entries,
//! and update detection.

use crate::records::settings_plugins::{InstalledPluginRecord, InstalledPluginState, ListedPluginRecord};

fn join_words(words: &[String]) -> String {
	match words.len() {
		0 => String::new(),
		1 => words[0].clone(),
		n => format!("{} and {}", words[..n - 1].join(", "), words[n - 1]),
	}
}

/// What godspeed states about a plugin from its manifest ("Uses Quigley and the space's facts.").
pub(crate) fn plugin_facts(network: &[String], uses: &[String], agent_name: &str) -> String {
	let mut parts = Vec::new();
	if uses.iter().any(|u| u == "agent") {
		parts.push(agent_name.to_owned());
	}
	if uses.iter().any(|u| u == "space") {
		parts.push("the space's facts".to_owned());
	}
	parts.extend(network.iter().cloned());
	if parts.is_empty() { String::new() } else { format!("Uses {}.", join_words(&parts)) }
}

/// The description line under a plugin's name: its sentence followed by godspeed's facts.
pub(crate) fn plugin_line(description: &str, network: &[String], uses: &[String], agent_name: &str) -> String {
	let trimmed = description.trim();
	let about = if trimmed.ends_with(['.', '!', '?']) { trimmed.to_owned() } else { format!("{trimmed}.") };
	let facts = plugin_facts(network, uses, agent_name);
	if facts.is_empty() { about } else { format!("{about} {facts}") }
}

/// Listed plugins that are not yet installed, in catalog order.
pub(crate) fn addable_plugins<'a>(listed: &'a [ListedPluginRecord], installed: &[InstalledPluginRecord]) -> Vec<&'a ListedPluginRecord> {
	listed.iter().filter(|entry| !installed.iter().any(|p| p.id == entry.id)).collect()
}

/// Returns the catalog entry if an installed plugin came from the catalog and a newer tag/repo/path exists.
pub(crate) fn update_for_plugin<'a>(plugin: &InstalledPluginRecord, listed: &'a [ListedPluginRecord]) -> Option<&'a ListedPluginRecord> {
	let InstalledPluginState::Loaded(loaded) = &plugin.state else { return None };
	let source = loaded.source.as_ref()?;
	listed.iter().find(|e| e.id == plugin.id && (e.repo != source.repo || e.tag != source.tag || e.path != source.path))
}

#[cfg(test)]
mod tests {
	use std::collections::HashMap;

	use super::*;
	use crate::records::settings_plugins::{LoadedPlugin, PluginSourceRecord};

	#[test]
	fn plugin_line_addable_and_update_detection_match_spec() {
		assert_eq!(
			plugin_line("Flashcards for spaced review", &["anki.example".to_owned()], &["agent".to_owned(), "space".to_owned()], "Quigley"),
			"Flashcards for spaced review. Uses Quigley, the space's facts and anki.example."
		);
		let installed = vec![InstalledPluginRecord {
			id: "cards".to_owned(),
			folder: "/tmp/cards".to_owned(),
			state: InstalledPluginState::Loaded(Box::new(LoadedPlugin {
				name: "Cards".to_owned(),
				description: "Cards".to_owned(),
				version: "1.0.0".to_owned(),
				author: "Team".to_owned(),
				network: Vec::new(),
				uses: Vec::new(),
				enabled: true,
				values: HashMap::new(),
				settings: Vec::new(),
				source: Some(PluginSourceRecord { repo: "org/cards".to_owned(), tag: "v1.0.0".to_owned(), path: None }),
			})),
		}];
		let listed = vec![
			ListedPluginRecord { id: "cards".to_owned(), repo: "org/cards".to_owned(), tag: "v1.1.0".to_owned(), path: None, name: "Cards".to_owned(), description: "Cards".to_owned(), network: Vec::new(), uses: Vec::new() },
			ListedPluginRecord { id: "quiz".to_owned(), repo: "org/quiz".to_owned(), tag: "v1.0.0".to_owned(), path: None, name: "Quiz".to_owned(), description: "Quiz".to_owned(), network: Vec::new(), uses: Vec::new() },
		];
		assert_eq!(addable_plugins(&listed, &installed).len(), 1);
		assert!(update_for_plugin(&installed[0], &listed).is_some());
	}
}
