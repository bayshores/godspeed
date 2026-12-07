//! Widgets for quick chats and the unified composer: live desk steps with permission and
//! interactive plan approval cards (`approval`), inline quick check (`quick_check`), and the
//! Quiet writing row with model picker, Ask/Study/Send actions, stop, and error retry (`writing`).

pub(crate) mod approval;
pub(crate) mod quick_check;
pub(crate) mod writing;

/// Test-id page prefix shared by composer and quick-chat widgets.
pub(crate) const PAGE: &str = "study";
