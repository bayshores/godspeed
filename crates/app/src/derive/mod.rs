//! Rust ports of what today's browser works out from the server's records, each named after the
//! function it ports and carrying its TypeScript tests.

pub(crate) mod activity;
pub(crate) mod all_facts;
pub(crate) mod bar_lines;
pub(crate) mod bar_look;
pub(crate) mod bar_tabs;
pub(crate) mod chat_pair;
pub(crate) mod corner_card;
pub(crate) mod deadline_keys;
pub(crate) mod effort;
pub(crate) mod follow;
pub(crate) mod graph;
pub(crate) mod graph_drag;
pub(crate) mod graph_figures;
pub(crate) mod graph_foot;
pub(crate) mod graph_glide;
pub(crate) mod graph_layout;
pub(crate) mod haptic;
pub(crate) mod dates;
pub(crate) mod ideas;
pub(crate) mod learner_files;
pub(crate) mod leaving_rows;
pub(crate) mod lesson;
pub(crate) mod lesson_box;
pub(crate) mod lesson_dock;
pub(crate) mod lesson_layout;
pub(crate) mod mock;
pub(crate) mod models;
pub(crate) mod one_window;
pub(crate) mod plan_map;
pub(crate) mod plan_window;
pub(crate) mod progress;
pub(crate) mod search;
pub(crate) mod settings_agent;
pub(crate) mod settings_plugins;
pub(crate) mod space_dialog;
pub(crate) mod space_page;
pub(crate) mod sky_match;
pub(crate) mod sky_place;
pub(crate) mod space_sky;
pub(crate) mod spaces;
pub(crate) mod test_runs;
pub(crate) mod time_left;

/// A point of a drawing or a view, in points.
pub(crate) type P = (f32, f32);
