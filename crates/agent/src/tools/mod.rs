//! The lesson agents' tools: each closes over small ports the services fill in, so no tool imports a service.

pub mod space;
pub mod fn_tool;
mod grade;
pub mod graph;
pub mod heal;
pub mod homework;
pub mod jobs;
pub mod lesson;
pub mod lesson_parts;
pub mod mermaid_plan;
pub mod open_page;
pub mod plan;
pub mod plot;
pub mod ports;
pub mod practice;
pub mod probe;
mod problem_piece;
pub mod questions;
pub mod rules;
pub mod side;
pub mod space_actions;
#[cfg(test)]
mod test_record;
pub mod topic_done;
pub mod vault_note;
pub mod visual;
pub mod work_plan;
