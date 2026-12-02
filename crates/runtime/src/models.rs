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

/// Asking takes at most this long; Claude Code starts to answer.
const LIST_MS: i64 = 15_000;

impl Runtime {
	/// The agent's models, asked now. The list is kept for `model`.
	pub async fn models(&self) -> Result<Vec<Model>, String> {
		let listing = async {
			match self.connection().await? {
				Connection::Codex(codex) => codex.models().await,
				Connection::Claude(claude) => claude.models().await,
			}
		};
		let models = clock::within(LIST_MS, listing).await.unwrap_or_else(|| Err("the agent took too long to list its models".to_owned()))?;
		*self.listed.lock() = Some(models.clone());
		Ok(models)
	}

	/// The model `id` names, or the agent's default for None, from the last list. The agent is
	/// asked only when nothing was listed yet: Claude Code starts a program to answer.
	pub async fn model(&self, id: Option<&str>) -> Result<Option<Model>, String> {
		let listed = self.listed.lock().clone();
		let models = match listed {
			Some(models) => models,
			None => self.models().await?,
		};
		Ok(models.into_iter().find(|model| id.map_or(model.default, |id| model.id == id)))
	}
}
