//! Typed views of the services' records. The services hand out `gs_json::Json`; each page gets
//! structs holding only the fields it shows, made here and nowhere else. A missing field reads as
//! empty or `None`, never as a panic.

pub(crate) mod activity;
pub(crate) mod ask;
pub(crate) mod cheat_sheet;
pub(crate) mod deadlines;
pub(crate) mod deadlines_page;
pub(crate) mod feed;
mod feed_read;
pub(crate) mod files;
pub(crate) mod files_ops;
pub(crate) mod graph;
pub(crate) mod lesson;
pub(crate) mod lesson_approvals;
pub(crate) mod lesson_items;
pub(crate) mod lesson_panels;
pub(crate) mod lesson_questions;
pub(crate) mod lesson_sheets;
pub(crate) mod lesson_start;
pub(crate) mod mock;
pub(crate) mod plugins_runtime;
pub(crate) mod progress;
pub(crate) mod send;
pub(crate) mod settings_agent;
pub(crate) mod settings_page;
pub(crate) mod settings_plugins;
pub(crate) mod space_study;
pub(crate) mod spaces;
pub(crate) mod ticks;

use std::time::Instant;

/// A read from the services: still waiting since it began, its answer, or why it failed.
#[derive(Clone, Debug)]
pub(crate) enum Read<T> {
	Waiting { since: Instant },
	Ready(T),
	Failed(String),
}

impl<T> Read<T> {
	pub(crate) fn ready(&self) -> Option<&T> {
		match self {
			Read::Ready(value) => Some(value),
			Read::Waiting { .. } | Read::Failed(_) => None,
		}
	}

	/// The same state with `change` made to an answer.
	pub(crate) fn map<U>(&self, change: impl FnOnce(&T) -> U) -> Read<U> {
		match self {
			Read::Waiting { since } => Read::Waiting { since: *since },
			Read::Ready(value) => Read::Ready(change(value)),
			Read::Failed(why) => Read::Failed(why.clone()),
		}
	}
}
