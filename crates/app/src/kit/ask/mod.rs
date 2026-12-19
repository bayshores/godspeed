//! Widgets for the overview composer: inline quick check (`quick_check`) and the Quiet writing
//! row with model picker and Ask/Study actions (`writing`).

pub(crate) mod quick_check;
mod quick_check_motion;
pub(crate) mod writing;

/// Test-id page prefix shared by composer widgets.
pub(crate) const PAGE: &str = "study";
