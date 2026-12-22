//! The server's services: what the routes call.

pub mod turns;
pub mod jobs;
pub mod spaces;
pub mod vault;
pub mod graph;
pub mod app;
pub mod mocks;
pub mod plugins;
pub mod outcome;
pub mod workspace;

use std::sync::Arc;

use gs_agent::fs_tools::protected::Protected;
use gs_base::config::Paths;
use gs_base::events::Events;
use gs_base::locks::Locks;
pub use gs_search::embed::rest_before_exit;
use gs_store::Stores;

/// The whole server's state: every route gets an `Arc<App>`. Each service
/// area owns its own field's type.
pub struct App {
	pub paths: Paths,
	pub protected: Arc<Protected>,
	pub events: Events,
	pub locks: Locks,
	pub stores: Stores,
	pub pdf: gs_pdf::worker::Pdf,
	pub search: gs_search::index::Search,
	/// The teacher's round of work, for Follow's slip.
	/// The learner's agent program, which runs the lessons.
	pub agents: app::agents::AgentsState,
	/// The runs of the learner's own code in flight, which a quit ends.
	pub own_runs: gs_runtime::OwnRuns,
	pub turns: turns::TurnsState,
	pub jobs: jobs::JobsState,
	pub spaces: spaces::SpacesState,
	pub vault: vault::VaultState,
	pub graph: graph::GraphState,
	pub misc: app::MiscState,
	pub mocks: mocks::MocksState,
	pub plugins: plugins::PluginsState,
	/// In-process handle to the desktop app's shell integrations (notifications, demo/SVG probes,
	/// window navigation, and macOS menu bar countdown).
	pub shell: Option<gs_shell_rpc::ShellLink>,
}

impl App {
	pub fn new(paths: Paths, shell: Option<gs_shell_rpc::ShellLink>) -> Arc<App> {
		let events = Events::new();
		let locks = Locks::new();
		let stores = Stores::new(&paths, &events, &locks);
		let protected = Arc::new(Protected::new(&paths.home, &paths.data));
		Arc::new(App {
			stores,
			protected,
			pdf: gs_pdf::worker::Pdf::from_env(&paths.resources),
			search: gs_search::index::Search::new(&paths),
			agents: Default::default(),
			own_runs: Default::default(),
			turns: Default::default(),
			jobs: Default::default(),
			spaces: Default::default(),
			vault: Default::default(),
			graph: Default::default(),
			misc: Default::default(),
			mocks: Default::default(),
			plugins: Default::default(),
			shell,
			paths,
			events,
			locks,
		})
	}
}
