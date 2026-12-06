//! Widgets specific to the unified Study hub: live desk steps with permission and interactive
//! plan approval cards (`approval`), `"Start from facts"` graph picker (`facts_picker`), and the
//! Quiet writing row with model picker, Ask/Study/Send actions, stop, and error retry (`writing`).

pub(crate) mod approval;
pub(crate) mod facts_picker;
pub(crate) mod quick_check;
pub(crate) mod writing;

/// Test-id page prefix shared by all Study hub widgets and views.
pub(crate) const PAGE: &str = "study";
