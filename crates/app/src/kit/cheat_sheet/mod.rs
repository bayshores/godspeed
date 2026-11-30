//! Quiet widgets for Cheat Sheet Studio: top-bar crumb & export actions, PDF canvas with version
//! switcher and drag-to-point overlay, sheet chat with rules and `AskedOn::Sheet` approval cards.

pub(crate) mod approvals;
pub(crate) mod canvas;
pub(crate) mod chat;
pub(crate) mod head;

/// Page test-id prefix shared by all Cheat Sheet Studio controls and text nodes.
pub(crate) const PAGE: &str = "cheat-sheet";
