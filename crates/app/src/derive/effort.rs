//! The teacher's model and reasoning effort as Settings › Teacher and Ask's model key show them:
//! each choice's label, the Default choice that names what runs when none is saved, and which
//! choice a saved one shows as.

use gs_services::app::agent_models::Model;

/// One choice in Settings' model picker; `model` None is the agent's own default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModelChoice {
	pub(crate) model: Option<String>,
	pub(crate) label: String,
}

/// The model choices, one Default first ("Default (Opus 5.5)"), and the one `saved` shows as. Claude
/// Code's own `default` row is that Default choice, so it is not listed twice, and a saved model
/// no choice names, that row's id too, shows as Default.
pub(crate) fn model_choices(models: &[Model], saved: Option<&str>) -> (Vec<ModelChoice>, usize) {
	let listed = models.iter().filter(|model| !model.stands_for_default()).map(|model| ModelChoice { model: Some(model.id.clone()), label: model.name.clone() });
	let choices: Vec<ModelChoice> = std::iter::once(ModelChoice { model: None, label: Model::default_label(models) }).chain(listed).collect();
	let picked = saved.and_then(|saved| choices.iter().position(|choice| choice.model.as_deref() == Some(saved))).unwrap_or(0);
	(choices, picked)
}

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

/// The model's effort choices, Default first, and the one `wanted` shows as: a level the model
/// does not offer shows as Default, since none is sent then. No choices when the model takes no
/// effort.
pub(crate) fn effort_choices(model: &Model, wanted: Option<&str>) -> (Vec<EffortChoice>, usize) {
	if model.efforts.is_empty() {
		return (Vec::new(), 0);
	}
	let default = match &model.default_effort {
		Some(level) => format!("Default ({})", effort_label(level)),
		None => "Default".to_owned(),
	};
	let levels = model.efforts.iter().map(|level| EffortChoice { level: Some(level.clone()), label: effort_label(level) });
	let choices: Vec<EffortChoice> = std::iter::once(EffortChoice { level: None, label: default }).chain(levels).collect();
	let picked = wanted.filter(|wanted| model.offers(wanted)).and_then(|wanted| choices.iter().position(|choice| choice.level.as_deref() == Some(wanted))).unwrap_or(0);
	(choices, picked)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn model(id: &str, default: bool, efforts: &[&str], default_effort: Option<&str>) -> Model {
		Model { id: id.into(), name: id.to_uppercase(), default, efforts: efforts.iter().map(|level| (*level).to_owned()).collect(), default_effort: default_effort.map(str::to_owned) }
	}

	#[test]
	fn one_default_choice_names_the_model_it_runs_and_an_unlisted_saved_model_shows_as_it() {
		let mut claude = [model("default", true, &["high"], None), model("sonnet", false, &[], None)];
		claude[0].name = "Default (Opus 5.5)".into();
		let (choices, picked) = model_choices(&claude, Some("sonnet"));
		let shown: Vec<(Option<&str>, &str)> = choices.iter().map(|choice| (choice.model.as_deref(), choice.label.as_str())).collect();
		assert_eq!((shown, picked), (vec![(None, "Default (Opus 5.5)"), (Some("sonnet"), "SONNET")], 1));
		assert_eq!(model_choices(&claude, Some("default")).1, 0, "a saved `default` from older data is the Default choice");
		assert_eq!(model_choices(&claude, None).1, 0);
		let codex = [model("gpt", true, &[], None), model("mini", false, &[], None)];
		let labels: Vec<String> = model_choices(&codex, None).0.into_iter().map(|choice| choice.label).collect();
		assert_eq!(labels, ["Default (GPT)", "GPT", "MINI"], "Codex's default is a real model, listed after Default");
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
}
