//! The teacher's reasoning effort as Settings › Teacher and Ask's model key show it: each level's
//! label, the Default choice that names the model's own level, and which choice a saved level
//! shows as.

use crate::records::settings_agent::AgentModelOption;

/// One choice in an effort picker; `level` None is the model's own default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EffortChoice {
	pub(crate) level: Option<String>,
	pub(crate) label: String,
}

/// A level as the agents name it, capitalized: "xhigh" reads "Extra high".
pub(crate) fn effort_label(level: &str) -> String {
	if level == "xhigh" {
		return "Extra high".to_owned();
	}
	let mut chars = level.chars();
	chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// The model `id` names, or the agent's default model for None.
pub(crate) fn model_row<'a>(models: &'a [AgentModelOption], id: Option<&str>) -> Option<&'a AgentModelOption> {
	models.iter().find(|model| id.map_or(model.is_default, |id| model.id == id))
}

/// The model's effort choices, Default first, and the one `wanted` shows as: a level the model
/// does not offer shows as Default, since none is sent then. No choices when the model takes no
/// effort.
pub(crate) fn effort_choices(model: &AgentModelOption, wanted: Option<&str>) -> (Vec<EffortChoice>, usize) {
	if model.efforts.is_empty() {
		return (Vec::new(), 0);
	}
	let default = match &model.default_effort {
		Some(level) => format!("Default ({})", effort_label(level)),
		None => "Default".to_owned(),
	};
	let levels = model.efforts.iter().map(|level| EffortChoice { level: Some(level.clone()), label: effort_label(level) });
	let choices: Vec<EffortChoice> = std::iter::once(EffortChoice { level: None, label: default }).chain(levels).collect();
	let picked = wanted.and_then(|wanted| choices.iter().position(|choice| choice.level.as_deref() == Some(wanted))).unwrap_or(0);
	(choices, picked)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn model(id: &str, default: bool, efforts: &[&str], default_effort: Option<&str>) -> AgentModelOption {
		AgentModelOption { id: id.into(), name: id.to_uppercase(), is_default: default, efforts: efforts.iter().map(|level| (*level).to_owned()).collect(), default_effort: default_effort.map(str::to_owned) }
	}

	#[test]
	fn levels_read_as_plain_words() {
		let labels: Vec<String> = ["low", "medium", "high", "xhigh", "max", "minimal", "none"].map(effort_label).to_vec();
		assert_eq!(labels, ["Low", "Medium", "High", "Extra high", "Max", "Minimal", "None"]);
	}

	#[test]
	fn default_names_the_models_own_level_and_a_level_it_lacks_shows_as_default() {
		let codex = model("gpt", true, &["low", "medium", "high"], Some("medium"));
		let (choices, picked) = effort_choices(&codex, Some("high"));
		let labels: Vec<&str> = choices.iter().map(|choice| choice.label.as_str()).collect();
		assert_eq!((labels, picked), (vec!["Default (Medium)", "Low", "Medium", "High"], 3));
		assert_eq!(effort_choices(&codex, Some("max")).1, 0, "a saved level this model does not offer");
		assert_eq!(effort_choices(&codex, None).1, 0);
		assert_eq!(effort_choices(&model("opus", true, &["high"], None), None).0[0].label, "Default", "Claude Code names no default level");
		assert!(effort_choices(&model("haiku", false, &[], None), Some("high")).0.is_empty(), "a model that takes no effort has no picker");
	}

	#[test]
	fn the_model_row_is_the_one_named_or_the_agents_default() {
		let models = [model("default", true, &[], None), model("sonnet", false, &[], None)];
		assert_eq!(model_row(&models, Some("sonnet")).map(|m| m.id.as_str()), Some("sonnet"));
		assert_eq!(model_row(&models, None).map(|m| m.id.as_str()), Some("default"));
		assert!(model_row(&models, Some("gone")).is_none());
	}
}
