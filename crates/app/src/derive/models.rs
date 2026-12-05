//! The teacher's model as Study's and a lesson's model key show it. Both read a saved model through
//! `Model::find`, as effort choices do, so a saved model the agent does not list shows as its own
//! id everywhere, with no effort levels: that id is what runs.

use gpui_kit::SharedString;
use gs_services::app::agent_models::Model;

/// One choice in the model menu; `model` None is the agent's own default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModelChoice {
	pub(crate) model: Option<String>,
	pub(crate) label: String,
}

/// The model choices, one Default first ("Default (Opus 5.5)"), then the models the agent lists.
/// Claude Code's own `default` row is that Default choice, not a second one, so a saved `default`
/// from older data picks it. The choice `saved` shows as, none for a model the agent does not list.
pub(crate) fn model_choices(models: &[Model], saved: Option<&str>) -> (Vec<ModelChoice>, Option<usize>) {
	let listed = models.iter().filter(|model| !model.stands_for_default()).map(|model| ModelChoice { model: Some(model.id.clone()), label: model.name.clone() });
	let choices: Vec<ModelChoice> = std::iter::once(ModelChoice { model: None, label: Model::default_label(models) }).chain(listed).collect();
	let picked = match saved {
		None => Some(0),
		Some(_) => Model::find(models, saved).and_then(|found| if found.stands_for_default() { Some(0) } else { choices.iter().position(|choice| choice.model.as_deref() == Some(found.id.as_str())) }),
	};
	(choices, picked)
}

/// The model label shown on the closed model key: the name of the model `current` names, or of the
/// agent's default for None (unwrapping a `"Default (<name>)"` wrapper so Claude Code matches
/// Codex's short name on the trigger, while the open menu keeps `"Default (<name>)"`), else the
/// raw id when the list hasn't loaded yet or does not hold it.
pub(crate) fn shown_model(models: &[Model], current: Option<&str>) -> Option<SharedString> {
	let current = current.filter(|id| !id.is_empty());
	match Model::find(models, current) {
		Some(model) => {
			let compact = model.name.strip_prefix("Default (").and_then(|rest| rest.strip_suffix(')')).filter(|inner| !inner.is_empty()).unwrap_or(&model.name);
			Some(compact.to_owned().into())
		}
		None => current.map(|id| SharedString::from(id.to_owned())),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn row(id: &str, name: &str, default: bool) -> Model {
		Model { id: id.into(), name: name.into(), default, efforts: Vec::new(), default_effort: None }
	}

	#[test]
	fn one_default_choice_names_the_model_it_runs_and_an_unlisted_saved_model_picks_none() {
		let claude = [row("default", "Default (Opus 5.5)", true), row("sonnet", "Sonnet", false)];
		let (choices, picked) = model_choices(&claude, Some("sonnet"));
		let shown: Vec<(Option<&str>, &str)> = choices.iter().map(|choice| (choice.model.as_deref(), choice.label.as_str())).collect();
		assert_eq!((shown, picked), (vec![(None, "Default (Opus 5.5)"), (Some("sonnet"), "Sonnet")], Some(1)));
		assert_eq!(model_choices(&claude, Some("default")).1, Some(0), "a saved `default` from older data is the Default choice");
		assert_eq!(model_choices(&claude, None).1, Some(0));
		assert_eq!(model_choices(&claude, Some("custom")).1, None, "a saved model the agent does not list picks no choice");
		let codex = [row("gpt", "GPT", true), row("mini", "MINI", false)];
		let labels: Vec<String> = model_choices(&codex, None).0.into_iter().map(|choice| choice.label).collect();
		assert_eq!(labels, ["Default (GPT)", "GPT", "MINI"], "Codex's default is a real model, listed after Default");
		assert_eq!(model_choices(&codex, Some("gpt")).1, Some(1));
	}

	#[test]
	fn the_model_key_names_the_picked_model_the_default_or_the_raw_id() {
		let models = [row("sonnet", "Sonnet 4.5", true), row("opus", "Opus 4.5", false)];
		assert_eq!(shown_model(&models, None).as_deref(), Some("Sonnet 4.5"));
		assert_eq!(shown_model(&models[1..], None), None, "no default row names no model");
		assert_eq!(shown_model(&models, Some("opus")).as_deref(), Some("Opus 4.5"));
		assert_eq!(shown_model(&models, Some("custom")).as_deref(), Some("custom"));
		// Claude Code's own default row unwraps its "Default (...)" wrapper on the closed key so it
		// matches Codex's short name; bare "Default" stays "Default".
		let claude = [row("default", "Default (Opus 5.5)", true), row("sonnet", "Sonnet", false)];
		assert_eq!((shown_model(&claude, None).as_deref(), shown_model(&claude, Some("default")).as_deref()), (Some("Opus 5.5"), Some("Opus 5.5")));
		let bare = [row("default", "Default", true)];
		assert_eq!(shown_model(&bare, None).as_deref(), Some("Default"));
	}
}
