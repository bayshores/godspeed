//! The trial's three samples: a copy of the owner's data, an empty folder, and a copy with no
//! deadlines. Each has its own services `App`, and holds its folder's lock for the whole run.

use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use gs_base::config::Paths;
use gs_server::data_lock;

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
/// build's does, so nothing names a folder outside the root.
pub(crate) async fn open_all(root: &Path) -> Result<[Sample; 3], String> {
	let resources = std::env::current_dir().map_err(|err| format!("cannot read the current folder: {err}"))?;
	let mut samples = Vec::new();
	for kind in SampleKind::ALL {
		let data = root.join(kind.folder());
		let mut paths = Paths::new(data.clone(), root.join("home"), root.join("tmp"), resources.clone());
		paths.default_agent_folder = data.join("godspeed-folder");
		let Ok(lock) = data_lock::lock(&paths).await else {
			return Err(format!("another godspeed is using {}", data.display()));
		};
		samples.push(Sample { kind, app: gs_services::App::new(paths, None), _lock: lock });
	}
	samples.try_into().map_err(|_| "the trial needs its three samples".to_owned())
}
