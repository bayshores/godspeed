//! Widgets for the Space Files tab and the global Quick File Tree drawer (`⌘B`):
//! pure models (`model`, `tree_model`), cards and dialogs (`cards`), grouped file rows (`rows`),
//! the live folder tree (`tree`), the split-view inspector and inline preview (`preview`), and the
//! global drawer (`drawer`).

pub(crate) mod cards;
pub(crate) mod drawer;
pub(crate) mod model;
pub(crate) mod preview;
mod preview_body;
mod row_menu;
pub(crate) mod rows;
pub(crate) mod tree;
mod tree_keys;
pub(crate) mod tree_model;
