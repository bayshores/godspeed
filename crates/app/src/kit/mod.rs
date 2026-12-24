//! The look's widgets. Behaviour, words and state live here once; the look gives tokens and
//! placement.
//!
//! Every control, text and region the layout check reads has a test id: `ctl:<page>:<thing>`,
//! `txt:<page>:<thing>` (`cut:` for a line the design cuts with an ellipsis) and `reg:<name>`
//! (`reg:scroll:` for a region that scrolls; `reg_fills` marks a region allowed to stretch past
//! what it holds, with the reason; `clipping` a box that clips what it holds on purpose).
//! `test_support()` adds no layout node.

pub(crate) mod agent_card;
mod agent_card_state;
pub(crate) mod ask;
pub(crate) mod backdrop;
pub(crate) mod bar_sheet;
pub(crate) mod bar_tile;
pub(crate) mod changing;
pub(crate) mod chips;
pub(crate) mod choice;
pub(crate) mod color_part;
pub(crate) mod command_copy;
pub(crate) mod corner_card;
pub(crate) mod corner_room;
pub(crate) mod cull;
pub(crate) mod date;
pub(crate) mod deadlines;
pub(crate) mod demo_card;
pub(crate) mod dialog;
pub(crate) mod error_line;
mod fade_end;
pub(crate) mod rise_in;
pub(crate) mod field;
pub(crate) mod figure_sheet;
pub(crate) mod files_in;
pub(crate) mod files_out;
pub(crate) mod focus;
pub(crate) mod glass;
pub(crate) mod fold;
pub(crate) mod follow_slip;
pub(crate) mod gone;
pub(crate) mod graph;
pub(crate) mod gap_notice;
pub(crate) mod overdue_notice;
pub(crate) mod icons;
pub(crate) mod ideas_card;
mod key_ranks;
pub(crate) mod keymap;
pub(crate) mod keys;
pub(crate) mod knob;
pub(crate) mod lesson;
pub(crate) mod marks;
pub(crate) mod menu;
pub(crate) mod message_files;
pub(crate) mod meters;
pub(crate) mod mock;
mod model_card;
pub(crate) mod model_key;
pub(crate) mod move_lesson;
pub(crate) mod notice;
pub(crate) mod old_setup_notice;
pub(crate) mod onboarding;
pub(crate) mod one_window;
pub(crate) mod outline_text;
pub(crate) mod pan_zoom;
pub(crate) mod pane;
pub(crate) mod pixel;
pub(crate) mod pixel_icon;
pub(crate) mod placeholder;
pub(crate) mod popup;
pub(crate) mod press;
pub(crate) mod scroll_edges;
pub(crate) mod search;
pub(crate) mod sync_dialog;
mod sync_dialog_rows;
pub(crate) mod settings;
pub(crate) mod settings_plugins;
mod settings_plugins_sheets;
pub(crate) mod settings_instructions;
pub(crate) mod settings_teacher;
mod settings_teacher_setup;
mod settings_teaching;
mod settings_teaching_panels;
pub(crate) mod sheet;
pub(crate) mod shortcuts;
pub(crate) mod slider;
pub(crate) mod space_check;
pub(crate) mod space_dialogs;
pub(crate) mod space_page;
pub(crate) mod space_sidebar;
pub(crate) mod teacher_sheet;
pub(crate) mod teacher_sheet_flow;
mod teacher_sheet_rows;
pub(crate) mod title_strip;
pub(crate) mod tool_words;
pub(crate) mod update_banner;
pub(crate) mod whats_new;
pub(crate) mod words;
pub(crate) mod writing_row;
pub(crate) mod zoom_strip;

use gpui_kit::prelude::*;
use gpui_kit::{Div, ElementId, Stateful};

pub(crate) fn ctl(page: &str, thing: &str) -> ElementId {
	ElementId::Name(format!("ctl:{page}:{thing}").into())
}

pub(crate) fn reg(name: &str) -> ElementId {
	ElementId::Name(format!("reg:{name}").into())
}

/// Says that what `el` opens is `open` or not. VoiceOver has no such state, so on a Mac the words
/// stand as the control's help.
pub(crate) fn says_open<E: StatefulInteractiveElement>(el: E, open: bool) -> E {
	let el = el.aria_expanded(open);
	if cfg!(target_os = "macos") { el.aria_description(if open { "Open" } else { "Closed" }) } else { el }
}

/// The gap between the rows of a list: chats, files and facts.
pub(crate) const ROW_GAP: f32 = 2.;

/// `el` as a box that clips what it holds on purpose (math cut to its first row, the folded
/// problem's excerpt), named `reg:clip:<name>`: the layout check calls no text cut off in it.
pub(crate) fn clipping(el: Div, name: &str) -> Stateful<Div> {
	clipping_while(true, el, name)
}

/// As `clipping`, for a room that opens, shuts or grows round a control: it clips only while it is
/// `moving`, so the keyboard focus ring outside the control shows whole at rest. The name stays, so
/// what it holds keeps its state.
pub(crate) fn clipping_while(moving: bool, el: Div, name: &str) -> Stateful<Div> {
	el.id(ElementId::Name(format!("reg:clip:{name}").into())).when(moving, |el| el.overflow_hidden())
}

/// A region allowed to stretch past what it holds, with `why` stating the reason, as `data-fills`
/// does in today's app: the layout check's hollow-box rule lets only these through.
pub(crate) fn reg_fills(name: &str, why: &'static str) -> ElementId {
	debug_assert!(!why.trim().is_empty(), "a region allowed to stretch past what it holds must say why");
	ElementId::Name(format!("reg:{name}|fills={why}").into())
}
