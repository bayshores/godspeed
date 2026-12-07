//! The lesson's widgets: its plan, the record of what the learner sent, the printed page, the wait
//! while the teacher works and Your turn with its choices. Behaviour and words live here once; the
//! look places them.

pub(crate) mod approvals;
pub(crate) mod book;
pub(crate) mod check_card;
pub(crate) mod checkpoint;
mod choice_keys;
pub(crate) mod choices;
pub(crate) mod code_question;
pub(crate) mod doc_panel;
pub(crate) mod end_notes;
pub(crate) mod figure;
pub(crate) mod figure_image;
pub(crate) mod foot;
pub(crate) mod focus;
pub(crate) mod more;
#[cfg(all(test, target_os = "macos"))]
mod p3_tests;
pub(crate) mod plan;
pub(crate) mod plan_map;
pub(crate) mod problem;
pub(crate) mod record;
pub(crate) mod review;
pub(crate) mod seen;
pub(crate) mod sheet_panel;
pub(crate) mod turn;
pub(crate) mod wait;
