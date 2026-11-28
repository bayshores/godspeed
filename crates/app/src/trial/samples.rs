//! The trial's three samples: a copy of the owner's data, an empty folder, and a copy with no
//! deadlines. Each has its own services `App`, and holds its folder's lock for the whole run where
//! the folder can be locked.

use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use gs_base::config::Paths;
use gs_base::data_lock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SampleKind {
	YourData,
	NewLearner,
	NoDeadlines,
}

impl SampleKind {
	pub(crate) const ALL: [SampleKind; 3] = [SampleKind::YourData, SampleKind::NewLearner, SampleKind::NoDeadlines];

	/// Its folder in the trial root.
	pub(crate) fn folder(self) -> &'static str {
		match self {
			SampleKind::YourData => "your-data",
			SampleKind::NewLearner => "new-learner",
			SampleKind::NoDeadlines => "no-deadlines",
		}
	}

	/// Its name on the trial bar.
	pub(crate) fn name(self) -> &'static str {
		match self {
			SampleKind::YourData => "Your data",
			SampleKind::NewLearner => "New learner",
			SampleKind::NoDeadlines => "No deadlines",
		}
	}
}

pub(crate) struct Sample {
	pub(crate) kind: SampleKind,
	pub(crate) app: Arc<gs_services::App>,
	_lock: Option<File>,
}

/// Opens every sample of `root`, a trial root the guard has let through. The services' home and
/// temp folders are the root's own, and the agent folder sits inside the sample, as a debug
/// build's does. A sample whose `agent-folder.json` names a folder outside the root is refused.
pub(crate) async fn open_all(root: &Path) -> Result<[Sample; 3], String> {
	let resources = std::env::current_dir().map_err(|err| format!("cannot read the current folder: {err}"))?;
	let mut samples = Vec::new();
	for kind in SampleKind::ALL {
		let data = root.join(kind.folder());
		let mut paths = Paths::new(data.clone(), root.join("home"), root.join("tmp"), resources.clone());
		paths.default_agent_folder = data.join("godspeed-folder");
		let lock = match data_lock::lock(&paths).await {
			Ok(Some(lock)) => Some(lock),
			Ok(None) => {
				eprintln!("[trial] {} cannot be locked, so it is open without its lock", data.display());
				None
			}
			Err(data_lock::HeldElsewhere) => return Err(format!("another godspeed is using {}", data.display())),
		};
		let app = gs_services::App::new(paths, None);
		agent_folder_inside(root, &app)?;
		samples.push(Sample { kind, app, _lock: lock });
	}
	samples.try_into().map_err(|_| "the trial needs its three samples".to_owned())
}

/// Err when the agent folder `app` would use lies outside `root`: a copied `agent-folder.json`
/// may name the owner's real godspeed folder.
fn agent_folder_inside(root: &Path, app: &gs_services::App) -> Result<(), String> {
	let folder = gs_services::app::agent_folder::agent_folder_view(app)["folder"].str_or_empty().to_owned();
	if super::whole_where_it_exists(Path::new(&folder)).starts_with(root) {
		return Ok(());
	}
	Err(format!("the trial will not open {}: its agent-folder.json names {folder}, outside the trial root", app.paths.data.display()))
}

#[cfg(test)]
mod tests {
	use gs_base::{fsx, ids};
	use gs_json::{json, stringify};

	use super::*;

	#[test]
	fn a_sample_whose_agent_folder_file_names_a_folder_outside_the_root_is_refused() {
		let made = std::env::temp_dir().join(format!("gs-trial-{}", ids::uuid()));
		for folder in ["data", "home", "tmp"] {
			std::fs::create_dir_all(made.join(folder)).unwrap();
		}
		let root = std::fs::canonicalize(&made).unwrap();
		let mut paths = Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone());
		paths.default_agent_folder = root.join("data/godspeed-folder");
		let app = gs_services::App::new(paths, None);
		assert_eq!(agent_folder_inside(&root, &app), Ok(()), "the sample's own folder");
		fsx::write_text_atomic(&root.join("data/agent-folder.json"), &stringify(&json!({ "folder": root.join("data/mine").to_string_lossy() }))).unwrap();
		assert_eq!(agent_folder_inside(&root, &app), Ok(()), "a folder inside the root it names");
		fsx::write_text_atomic(&root.join("data/agent-folder.json"), &stringify(&json!({ "folder": "/Users/someone/godspeed" }))).unwrap();
		assert!(agent_folder_inside(&root, &app).is_err_and(|why| why.contains("/Users/someone/godspeed")));
		std::fs::remove_dir_all(&root).unwrap();
	}
}
