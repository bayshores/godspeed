//! The models an agent offers, for the model picker: Codex's `model/list`, and Claude Code's
//! through the helper. Asking makes no model call.

use gs_base::clock;

use crate::session::{Connection, Runtime};

/// One model the agent offers. `default` is the agent's own default: what runs when the learner
/// picks none.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
	pub id: String,
	pub name: String,
	pub default: bool,
	/// The reasoning efforts the model takes, in the agent's order; none when it takes no effort.
	pub efforts: Vec<String>,
	/// The effort the model runs at when none is sent, when the agent says (Codex does, Claude
	/// Code does not).
	pub default_effort: Option<String>,
}

/// The id of the row that stands for the agent's own default instead of naming one model (Claude
/// Code's `default`). A saved model of this id reads as no pick.
pub(crate) const OWN_DEFAULT: &str = "default";

/// The words for the default that runs `model`.
pub(crate) fn default_name(model: &str) -> String {
	format!("Default ({model})")
}

impl Model {
	/// The model `id` names, or the agent's default for None.
	pub fn find<'a>(models: &'a [Model], id: Option<&str>) -> Option<&'a Model> {
		models.iter().find(|model| id.map_or(model.default, |id| model.id == id))
	}

	/// Whether the row only stands for the agent's own default, which a picker's Default row
	/// already is.
	pub fn stands_for_default(&self) -> bool {
		self.id == OWN_DEFAULT
	}

	/// The Default row's label, what runs when no model is saved: "Default (Opus 5.5)".
	pub fn default_label(models: &[Model]) -> String {
		match Model::find(models, None) {
			Some(model) if model.stands_for_default() => model.name.clone(),
			Some(model) => default_name(&model.name),
			None => "Default".to_owned(),
		}
	}

	/// Whether the model takes `level`: one it does not is never sent, so its default runs.
	pub fn offers(&self, level: &str) -> bool {
		self.efforts.iter().any(|offered| offered == level)
	}
}

/// Asking takes at most this long; Claude Code starts to answer.
const LIST_MS: i64 = 15_000;

impl Runtime {
	/// The agent's models, asked now. The answer, a failure too, is kept for `model`.
	pub async fn models(&self) -> Result<Vec<Model>, String> {
		let listing = async {
			match self.connection().await? {
				Connection::Codex(codex) => codex.models().await,
				Connection::Claude(claude) => claude.models().await,
				Connection::Antigravity(agy) => agy.models().await,
			}
		};
		let models = clock::within(LIST_MS, listing).await.unwrap_or_else(|| Err("the agent took too long to list its models".to_owned()));
		*self.listed.lock() = Some(models.clone());
		models
	}

	/// The model `id` names, or the agent's default for None, from the last list. The agent is
	/// asked only when nothing was listed yet, since Claude Code starts a program to answer. After
	/// a failed list no model is found and the agent is not asked again, so a turn never waits on
	/// it twice; listing again from Study or a lesson tries anew.
	pub async fn model(&self, id: Option<&str>) -> Result<Option<Model>, String> {
		let listed = self.listed.lock().clone();
		let models = match listed {
			Some(Ok(models)) => models,
			Some(Err(_)) => return Ok(None),
			None => self.models().await?,
		};
		Ok(Model::find(&models, id).cloned())
	}
}

#[cfg(test)]
mod tests {
	use super::Model;

	fn model(id: &str, default: bool, efforts: &[&str]) -> Model {
		Model { id: id.into(), name: id.to_uppercase(), default, efforts: efforts.iter().map(|level| (*level).to_owned()).collect(), default_effort: None }
	}

	#[test]
	fn a_model_is_found_by_its_id_or_as_the_agents_default_and_offers_only_its_own_levels() {
		let models = [model("default", true, &["low", "high"]), model("sonnet", false, &[])];
		let found = |id: Option<&str>| Model::find(&models, id).map(|model| model.id.as_str());
		assert_eq!((found(Some("sonnet")), found(None), found(Some("gone"))), (Some("sonnet"), Some("default"), None));
		assert!(models[0].offers("high"));
		assert!(!models[0].offers("max") && !models[1].offers("high"));
	}

	#[test]
	fn the_default_row_names_the_model_it_runs_once() {
		let mut claude = [model("default", true, &[]), model("sonnet", false, &[])];
		claude[0].name = "Default (Opus 5.5)".into();
		assert_eq!(Model::default_label(&claude), "Default (Opus 5.5)");
		assert!(claude[0].stands_for_default() && !claude[1].stands_for_default());
		let codex = [model("gpt-5.5", true, &[]), model("gpt-5.5-mini", false, &[])];
		assert_eq!(Model::default_label(&codex), "Default (GPT-5.5)");
		assert!(!codex[0].stands_for_default());
		assert_eq!(Model::default_label(&codex[1..]), "Default");
	}
}
