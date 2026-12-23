//! The lesson's widgets: its plan, the record of what the learner sent, the printed page, the wait
//! while the teacher works and Your turn with its choices. Behaviour and words live here once; the
//! look places them.

pub(crate) mod approvals;
pub(crate) mod book;
mod built_blocks;
pub(crate) mod check_card;
mod choice_keys;
pub(crate) mod choices;
pub(crate) mod closed;
pub(crate) mod code_question;
pub(crate) mod doc_panel;
pub(crate) mod end_notes;
pub(crate) mod figure;
pub(crate) mod figure_image;
pub(crate) mod foot;
pub(crate) mod focus;
pub(crate) mod more;
pub(crate) mod move_offer;
#[cfg(all(test, target_os = "macos"))]
mod p3_tests;
pub(crate) mod plan;
pub(crate) mod plan_ended;
pub(crate) mod plan_map;
pub(crate) mod problem;
pub(crate) mod record;
pub(crate) mod review;
pub(crate) mod seen;
pub(crate) mod tool_row;
pub(crate) mod turn;
mod unfold;
pub(crate) mod up_next;
mod verdict;
pub(crate) mod wait;
