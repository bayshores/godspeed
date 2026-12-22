//! Lessons, turns, questions from earlier and catch-up. Live turn state lives in `ActiveTurns`
//! and pending human approvals live in `Approvals` on `TurnsState`.

pub mod active_turns;
pub mod agent_catch_up;
pub mod approvals;
pub mod attachments;
pub mod chat_handler;
pub mod chats;
pub mod compaction;
pub mod deadline_lesson;
mod desk_files;
pub mod files_lesson;
pub mod folder_chats;
pub mod homework;
pub mod learner_sent;
pub(crate) mod job_host;
pub(crate) mod lesson_session;
mod lesson_setup;
pub mod lesson_events;
pub use lesson_setup::ideas_picks;
pub mod lesson_problems;
pub mod lessons;
mod problem_pages;
pub mod test_watch;
pub mod terminal_views;
pub mod reply_nudges;
pub mod review;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
pub(crate) mod stand_in;
pub mod step_names;
pub mod turn_service;
pub mod turn_work;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicU64;

use gs_core::study::reply_nudges::Nudge;
use parking_lot::Mutex;

pub use active_turns::{abort_turn, attach_turn, clear_turn_failure, is_turn_running, running_turn, turn_failure};
pub use gs_engine::turn::ui_stream::{StreamToolCall, TurnStreamEvent};
pub use agent_catch_up::catch_up;
pub use approvals::answer_approval;
pub use chat_handler::{TurnStartOutcome, handle_chat_input, handle_tracked_input};
pub use lesson_setup::every_turn_rules_for;
pub use lessons::create_lesson;

/// The turn registries inside `App`.
#[derive(Default)]
pub struct TurnsState {
	/// Live turns (liveness, running handles, desk work, parked dismissals, failures).
	pub(crate) active: active_turns::ActiveTurns,
	/// Pending permission questions and Plan Cards across turns and background jobs.
	pub(crate) approvals: approvals::Approvals,
	/// The tests the terminals started (test-watch).
	tests: Mutex<test_watch::Tests>,
	/// The chats the terminals show (terminal-views).
	terminal_views: terminal_views::TerminalViews,
	/// The quiet-wait timer of each chat's summary: its number, so a newer one replaces it.
	refine_timers: Mutex<HashMap<String, u64>>,
	refine_count: Mutex<u64>,
	/// Chats whose summary is being written.
	refining: Mutex<HashSet<String>>,
	/// The leftover-extraction timer of each chat: its number, so a newer one replaces it.
	leftover_timers: Mutex<HashMap<String, u64>>,
	leftover_count: Mutex<u64>,
	/// Each chat's kept boundary that a shortening could not move past, said once in the log.
	compaction_skips: Mutex<HashSet<(String, String)>>,
	/// The questions from earlier skipped in each lesson's sitting (review).
	review_skips: Mutex<HashMap<String, review::Skips>>,
	/// The reply nudges each Study lesson was given, by chat and topic (reply-nudges).
	nudged: Mutex<HashSet<(String, String, Nudge)>>,
	/// Each Study lesson's latest wall note, by chat (reply-nudges).
	walls: Mutex<HashMap<String, reply_nudges::Wall>>,
	/// What the teacher reads before its next reply in each lesson (reply-nudges).
	notes: Mutex<HashMap<String, Vec<String>>>,
	/// Each lesson's open agent session (lesson-session).
	sessions: Mutex<HashMap<String, lesson_session::Kept>>,
	/// The page shapes of each PDF a Document panel showed, by its path (lesson_problems).
	page_shapes: Mutex<HashMap<String, lesson_problems::PageShapes>>,
	/// Numbers each use of an open session, so an idle timer can tell whether its session was used since.
	session_uses: AtomicU64,
	/// One carry-over of the terminal's old chats at a time, so two reads of the list at once
	/// never carry a chat over twice.
	pub(crate) carrying_talk: Mutex<()>,
}
