//! Global "Sync files" dialog shell, header, scrollable space list, and footer actions.

use std::collections::HashSet;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::spaces::sync_overview::{SpaceSyncMode, SpaceSyncStatus, SyncItemKind};

use super::dialog::{self, Open};
use super::keys::{self, Key};
use super::reg;
use super::scroll_edges::{SCROLL_GUTTER, with_panel_fades};
use super::sync_dialog_rows::space_row;
use super::words::{Role, Words};
use crate::frame::Frame;
use crate::look::ActiveLook as _;

pub(super) const PAGE: &str = "sync-dialog";
/// Standard wide dialog width from `docs/ui-rules.md` ("780 for a list or a document").
const DIALOG_W: f32 = 780.;
/// The spaces' list stands at most this tall, and less where the window leaves less room.
const LIST_MOST: f32 = 440.;

/// Live state rendered inside the Sync files dialog.
pub(crate) struct SyncDialogView<'a> {
	pub(crate) overview: &'a [SpaceSyncStatus],
	pub(crate) unchecked: &'a HashSet<(String, String)>,
	pub(crate) busy: bool,
	pub(crate) scanning: bool,
	pub(crate) error: Option<&'a SharedString>,
	pub(crate) frame: &'a Entity<Frame>,
}

/// Renders the complete Sync files modal overlay using the app's standard `dialog::draw_with` shell.
pub(crate) fn sync_dialog(
	open: &Open,
	view: SyncDialogView<'_>,
	close: impl Fn(&mut Window, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let body = dialog_body(&view, window, cx);
	dialog::draw_with(
		open,
		dialog::Card {
			name: "sync-files",
			title: "Sync files".into(),
			width: dialog::width(px(DIALOG_W), window, cx),
			body,
			has_cancel: false,
		},
		!view.busy,
		close,
		window,
		cx,
	)
}

/// Compact `30 px` plain key for row-level and header actions inside the dialog, leaving the
/// `40 px` keys for the dialog footer.
pub(super) fn small_plate_key(thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	keys::plain(PAGE, thing, words, cx).snug().px(px(12.))
}

pub(crate) fn file_noun(n: usize) -> &'static str {
	if n == 1 { "file" } else { "files" }
}

/// The dialog's first line, and whether anything waits for the learner.
fn summary_words(overview: &[SpaceSyncStatus]) -> (String, bool) {
	let total_items: usize = overview.iter().map(SpaceSyncStatus::attention_count).sum();
	if total_items > 0 {
		let spaces_needing = overview.iter().filter(|s| s.attention_count() > 0).count();
		let item_word = if total_items == 1 { "item" } else { "items" };
		let space_word = if spaces_needing == 1 { "space" } else { "spaces" };
		return (format!("{total_items} {item_word} across {spaces_needing} {space_word}"), true);
	}
	let reading: usize = overview.iter().map(|space| space.reading).sum();
	let words = if reading > 0 { format!("Reading {reading} {}", file_noun(reading)) } else { "All spaces are up to date".to_owned() };
	(words, false)
}

fn dialog_body(view: &SyncDialogView<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let bar = cx.look().tokens.bar;

	let (summary, waits) = summary_words(view.overview);
	let summary_el = Words::new(summary, Role::Ui, if waits { bar.ink } else { bar.muted }).named(PAGE, "summary");

	let has_linked = view.overview.iter().any(|s| s.mode == SpaceSyncMode::LinkedFolder);
	let scan_btn = has_linked.then(|| {
		let frame = view.frame.clone();
		let label = if view.scanning { "Scanning…" } else { "Scan folders" };
		let mut key = small_plate_key("scan-all", label, cx).disabled(view.busy || view.scanning);
		if !view.busy && !view.scanning {
			key = key.on_click(move |_, _, cx| frame.update(cx, Frame::sync_rescan_all));
		}
		key
	});

	let head = h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(summary_el)
		.children(scan_btn);

	let rows: Vec<AnyElement> = if view.overview.is_empty() {
		vec![Words::new("No open spaces yet.", Role::Ui, bar.muted).named(PAGE, "empty").into_any_element()]
	} else {
		view.overview.iter().map(|space| space_row(space, view, window, cx)).collect()
	};

	let scroll = window
		.use_keyed_state("sync-dialog:scroll", cx, |_, _| ScrollHandle::new())
		.read(cx)
		.clone();
	let list = div()
		.id(reg("scroll:sync-dialog-list"))
		.w_full()
		.max_h(px(LIST_MOST))
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.child(v_flex().w_full().gap(px(10.)).children(rows))
		.test_support();
	let list_el = with_panel_fades(list, &scroll).mr(px(-SCROLL_GUTTER));

	let (selected_count, selected_waiting, selected_tokens, selected_spaces) = selection_stats(view.overview, view.unchecked);
	let foot = dialog_footer(selected_count, selected_waiting, selected_tokens, selected_spaces, view, cx);
	let err = view.error.map(|msg| Words::new(msg.clone(), Role::Ui, cx.look().tokens.error_ink()).named(PAGE, "error").wraps());

	// Only the list shrinks when the dialog is taller than the window: it scrolls.
	v_flex()
		.w_full()
		.min_h_0()
		.gap(px(16.))
		.child(head)
		.child(list_el)
		.children(err)
		.child(foot)
		.into_any_element()
}

fn dialog_footer(
	selected_count: usize,
	selected_waiting: usize,
	selected_tokens: u64,
	selected_spaces: usize,
	view: &SyncDialogView<'_>,
	cx: &App,
) -> AnyElement {
	let bar = cx.look().tokens.bar;
	let disabled = view.busy || view.scanning || selected_count == 0;

	let note: SharedString = if selected_count == 0 {
		"No files selected".into()
	} else {
		let scope = if selected_spaces > 1 {
			format!("{selected_count} selected across {selected_spaces} spaces")
		} else {
			format!("{selected_count} selected")
		};
		if selected_waiting > 0 && selected_tokens > 0 {
			let k = ((selected_tokens + 500) / 1_000).max(1);
			format!("{scope}, 0 tokens searchable, ~{k}k to build").into()
		} else if selected_waiting > 0 {
			format!("{scope}, 0 tokens searchable").into()
		} else {
			format!("{scope} to retry").into()
		}
	};

	let keep_btn = (selected_waiting > 0).then(|| {
		let frame = view.frame.clone();
		let mut key = keys::plain(PAGE, "keep-searchable", "Keep searchable", cx).disabled(disabled);
		if !disabled {
			key = key.on_click(move |_, window, cx| frame.update(cx, |f, cx| f.sync_apply_selected(true, window, cx)));
		}
		key
	});

	let sync_label: SharedString = if view.busy {
		"Applying…".into()
	} else if selected_count == 0 {
		"Build facts".into()
	} else if selected_waiting == 0 {
		format!("Retry {selected_count}").into()
	} else {
		format!("Build facts ({selected_count})").into()
	};

	let frame = view.frame.clone();
	let mut sync_btn = keys::main(PAGE, "sync-selected", sync_label, cx).disabled(disabled);
	if !disabled {
		sync_btn = sync_btn.on_click(move |_, window, cx| frame.update(cx, |f, cx| f.sync_apply_selected(false, window, cx)));
	}

	h_flex()
		.w_full()
		.flex_wrap()
		.pt(px(4.))
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(Words::new(note, Role::Ui, bar.muted).named(PAGE, "foot-note"))
		.child(h_flex().flex_none().ml_auto().items_center().gap(px(8.)).children(keep_btn).child(sync_btn))
		.into_any_element()
}

fn selection_stats(overview: &[SpaceSyncStatus], unchecked: &HashSet<(String, String)>) -> (usize, usize, u64, usize) {
	let mut count = 0usize;
	let mut waiting = 0usize;
	let mut tokens = 0u64;
	let mut spaces = 0usize;
	for space in overview {
		let mut in_space = 0usize;
		for item in &space.items {
			if !unchecked.contains(&(space.space_id.clone(), item.file_id.clone())) {
				count += 1;
				in_space += 1;
				if item.kind == SyncItemKind::WaitingApproval {
					waiting += 1;
					tokens = tokens.saturating_add(item.estimated_tokens);
				}
			}
		}
		if in_space > 0 {
			spaces += 1;
		}
	}
	(count, waiting, tokens, spaces)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_first_line_never_says_up_to_date_while_files_are_being_read() {
		let space = |reading, folder_problem: Option<&str>| SpaceSyncStatus {
			space_id: "s_1".into(),
			space_name: "Biology".into(),
			color_index: 0,
			mode: SpaceSyncMode::LinkedFolder,
			linked_folder: Some("/tmp/biology".into()),
			folder_problem: folder_problem.map(str::to_owned),
			items: Vec::new(),
			unreadable_line: None,
			reading,
			manual_reminder: None,
			muted: false,
			snoozed: false,
		};
		assert_eq!(summary_words(&[space(0, None), space(0, None)]), ("All spaces are up to date".to_owned(), false));
		assert_eq!(summary_words(&[space(1, None), space(0, None)]), ("Reading 1 file".to_owned(), false));
		assert_eq!(summary_words(&[space(2, None), space(1, None)]), ("Reading 3 files".to_owned(), false));
		assert_eq!(summary_words(&[space(2, None), space(0, Some("missing"))]), ("1 item across 1 space".to_owned(), true), "what waits for the learner comes first");
	}
}
