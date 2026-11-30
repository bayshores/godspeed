//! Every /api route, one module per area. Each
//! route is an `ApiRoute` (crate::http::route), so OPTIONS and wrong methods answer like Next.

mod agent;
mod app;
mod approvals;
mod chats;
mod cheat_sheets;
mod deadline_requests;
mod space_tree;
mod spaces;
mod graph;
mod jobs;
mod mocks;
mod plugins;
mod proposals;
mod teacher;
mod vault;
mod web_search;

use std::sync::Arc;

use axum::Router;
use gs_services::App;

pub(crate) fn api() -> Router<Arc<App>> {
	Router::new()
		.merge(agent::routes())
		.merge(app::routes())
		.merge(chats::routes())
		.merge(jobs::routes())
		.merge(spaces::routes())
		.merge(space_tree::routes())
		.merge(cheat_sheets::routes())
		.merge(deadline_requests::routes())
		.merge(graph::routes())
		.merge(mocks::routes())
		.merge(plugins::routes())
		.merge(proposals::routes())
		.merge(teacher::routes())
		.merge(vault::routes())
		.merge(web_search::routes())
}
