//! The background jobs: the agent they run on, the wake pipeline, and the activity feed.

pub mod job_agent;
mod lifecycle;
pub mod observability;
mod pump;
mod wake;

use std::sync::Arc;

use gs_agent::subagents::aborts::JobAborts;
use gs_agent::subagents::bg_llm_semaphore::BgLlmSlots;

pub use lifecycle::{AbortRefusal, abort_job, list_all_jobs};
pub use wake::{note_steers_durable, steer_live_chat};
pub(crate) use wake::{close_to_steers, deliver_job_result, discard_chat_deliveries, hand_off_eligible, park_steers, prepare_turn_steers, resume_moved_chat, settle_steers, steer_waits};
#[cfg(test)]
pub(crate) use wake::{fake_respawn, fake_wake_turns};

/// The jobs' live state inside `App`.
#[derive(Default)]
pub struct JobsState {
	pub(crate) wake: parking_lot::Mutex<wake::Wake>,
	/// The running jobs' aborts: the job runner registers into it, the dock's END fires it.
	pub aborts: Arc<JobAborts>,
	/// The permits every job's agent session runs under.
	pub(crate) pool: Arc<BgLlmSlots>,
}

#[cfg(test)]
#[path = "jobs_tests.rs"]
mod tests;
