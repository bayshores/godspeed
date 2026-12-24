//! The server's one extraction pipeline (server/extraction.ts): every front door (lesson runs,
//! notes imports, space files) shares its registry. A lesson's facts land in its space's graph,
//! a run that wrote a space graph queues a topic grouping, and every stage runs on the learner's
//! agent with related ideas from the local search.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use gs_agent::extraction::extraction::{Extraction, ExtractionHost, ExtractionState};
use gs_agent::subagents::job_agent::JobAgent;
use gs_base::clock;
use gs_base::events::Events;
use gs_base::locks::Locks;
use gs_core::graph::duplicates::Nearest;
use gs_json::Json;
use gs_store::chats::ChatStore;
use gs_store::graph::GraphStores;

use super::topics::schedule_topic_grouping;
use crate::App;
use crate::jobs::job_agent::job_agent;

pub use gs_agent::extraction::extraction::{ImportOutcome, NotesImportError, NotesImportInput};

struct AppHost(Arc<App>);

impl ExtractionHost for AppHost {
	fn chats(&self) -> &ChatStore {
		&self.0.stores.chats
	}
	fn graphs(&self) -> &Arc<GraphStores> {
		&self.0.stores.graphs
	}
	fn events(&self) -> &Events {
		&self.0.events
	}
	fn locks(&self) -> &Locks {
		&self.0.locks
	}
	fn job_agent(&self) -> Arc<dyn JobAgent> {
		job_agent(&self.0)
	}
	fn state(&self) -> &ExtractionState {
		&self.0.graph.extraction
	}
	fn on_lesson_read(&self, chat_id: &str, failed: bool) {
		self.0.graph.failed_reads.lock().ended(chat_id, failed, clock::now_ms());
	}
	fn on_graph_written(&self, scope: Option<&str>) {
		// "No space" has no topics.
		if let Some(space_id) = scope {
			schedule_topic_grouping(&self.0, space_id);
		}
	}
	fn related_facts<'a>(&'a self, scope: Option<&'a str>, nodes: &'a [Json], text: &'a str, limit: usize) -> BoxFuture<'a, Result<Vec<String>, String>> {
		Box::pin(self.0.search.related_facts(scope, nodes, text, limit))
	}
	fn similar_facts<'a>(&'a self, scope: Option<&'a str>, nodes: &'a [Json], new: &'a [Json], limit: usize) -> BoxFuture<'a, Result<Vec<Nearest>, String>> {
		Box::pin(self.0.search.similar_facts(scope, nodes, new, limit))
	}
}

/// The extraction pipeline (`run_extraction`, `import_notes`).
pub fn extraction(app: &Arc<App>) -> Extraction {
	Extraction::new(Arc::new(AppHost(app.clone())))
}
