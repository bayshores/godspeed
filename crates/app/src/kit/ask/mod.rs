//! Widgets specific to the Ask page: live desk steps with permission and interactive plan
//! approval cards (`approval`) and the Quiet writing row with model picker, ideas trigger, stop,
//! send, and error retry (`writing`).

pub(crate) mod approval;
pub(crate) mod writing;

/// Test-id page prefix shared by all Ask widgets and views.
pub(crate) const PAGE: &str = "ask";
