//! The runs of the learner's own code: a mock answer's examples and a coding problem's test. On a
//! Mac the process ends inside AppKit's quit, where nothing is dropped and no time limit fires, so
//! what a quit must end is on a list it can go through. The agent's own programs are not on it: an
//! update or a sign-in cut off halfway could leave the agent broken.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::fsx;
use parking_lot::Mutex;

use crate::process::kill_group;

/// The runs in flight.
#[derive(Clone, Default)]
pub struct OwnRuns(Arc<Mutex<Runs>>);

#[derive(Default)]
struct Runs {
	/// The app is quitting: nothing starts anymore.
	closed: bool,
	last: u64,
	listed: HashMap<u64, Listed>,
}

struct Listed {
	/// The first process of the run's own process group.
	leader: Option<u32>,
	/// A folder made for this run alone, which goes with it.
	folder: Option<PathBuf>,
}

/// One run's place on the list, given up when dropped. Drop it once the run's programs are ended.
pub struct OwnRun {
	runs: OwnRuns,
	number: u64,
}

impl OwnRuns {
	/// Starts a program with `start`, which gives it with its process id, and lists it. Both happen
	/// under the list's lock, so a program is either on the list a quit goes through or never starts.
	pub fn start<T>(&self, folder: Option<&Path>, start: impl FnOnce() -> Result<(T, Option<u32>), String>) -> Result<(T, OwnRun), String> {
		let mut runs = self.0.lock();
		if runs.closed {
			return Err("godspeed is closing".to_owned());
		}
		let (program, leader) = start()?;
		runs.last += 1;
		let number = runs.last;
		runs.listed.insert(number, Listed { leader, folder: folder.map(Path::to_path_buf) });
		Ok((program, OwnRun { runs: self.clone(), number }))
	}

	/// How many runs are on the list.
	#[cfg(all(test, unix))]
	pub(crate) fn listed(&self) -> usize {
		self.0.lock().listed.len()
	}

	/// Ends every run with all it started, removes its folder, and lets no other run start.
	pub fn stop_all(&self) {
		let listed = {
			let mut runs = self.0.lock();
			runs.closed = true;
			std::mem::take(&mut runs.listed)
		};
		for run in listed.values() {
			kill_group(run.leader);
		}
		for folder in listed.into_values().filter_map(|run| run.folder) {
			fsx::remove_leftover(&folder);
		}
	}
}

impl Drop for OwnRun {
	fn drop(&mut self) {
		self.runs.0.lock().listed.remove(&self.number);
	}
}
