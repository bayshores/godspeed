//! Global "Sync files" dialog body: lets the learner pick whole spaces or individual files across
//! every open space (linked folders, manual uploads, and quiet no-file spaces), drop files onto
//! manual or empty spaces, scan all linked folders on demand, and apply only what is checked.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::spaces::linked_folder::folder_source;
use gs_core::spaces::sync_overview::{ManualReminder, SpaceSyncMode, SpaceSyncStatus, SyncFileItem, SyncItemKind};

use super::dialog::{self, Open};
use super::files_in::{DropSpec, drop_zone};
use super::keys::{Key, KeyKind};
use super::marks::{check_box, square};
use super::pixel;
use super::words::{Role, TipPlace, Words};
use super::{ctl, reg};
use crate::frame::Frame;
use crate::look::ActiveLook as _;

const PAGE: &str = "sync-dialog";
/// Standard wide dialog width from `docs/ui-rules.md` ("780 for a list or a document").
const DIALOG_W: f32 = 780.;
/// Right-aligned width for waiting-file size labels so status text shares one vertical column.
const SIZE_COL_W: f32 = 136.;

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
		},
		!view.busy,
		close,
		window,
		cx,
	)
}

fn dialog_body(view: &SyncDialogView<'_>, window: &Window, cx: &App) -> AnyElement {
	let bar = cx.look().tokens.bar;

	let total_items: usize = view.overview.iter().map(SpaceSyncStatus::attention_count).sum();
	let spaces_needing: usize = view.overview.iter().filter(|s| s.attention_count() > 0).count();
	let summary_el = if total_items == 0 {
		Words::new("All spaces are up to date", Role::Ui, bar.muted).named(PAGE, "summary").italic()
	} else {
		let item_word = if total_items == 1 { "item" } else { "items" };
		let space_word = if spaces_needing == 1 { "space" } else { "spaces" };
		Words::new(format!("{total_items} {item_word} across {spaces_needing} {space_word}"), Role::Ui, bar.ink).named(PAGE, "summary")
	};

	let has_linked = view.overview.iter().any(|s| s.mode == SpaceSyncMode::LinkedFolder);
	let scan_btn = has_linked.then(|| {
		let frame = view.frame.clone();
		let label = if view.scanning { "Scanning..." } else { "Scan folders" };
		let mut key = dialog::plain_key(PAGE, "scan-all", label, cx).disabled(view.busy || view.scanning);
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
		vec![Words::new("No open spaces yet.", Role::Ui, bar.muted).named(PAGE, "empty").italic().into_any_element()]
	} else {
		view.overview.iter().map(|space| space_row(space, view, cx)).collect()
	};

	let max_list_h = (window.viewport_size().height - px(280.)).clamp(px(180.), px(440.));
	let list = v_flex()
		.id(reg("scroll:sync-dialog-list"))
		.w_full()
		.max_h(max_list_h)
		.overflow_y_scroll()
		.gap(px(10.))
		.children(rows)
		.test_support();

	let (selected_count, selected_waiting, selected_tokens, selected_spaces) = selection_stats(view.overview, view.unchecked);
	let foot = dialog_footer(selected_count, selected_waiting, selected_tokens, selected_spaces, view, cx);
	let err = view.error.map(|msg| Words::new(msg.clone(), Role::Ui, bar.wrong).named(PAGE, "error").wraps());

	v_flex()
		.w_full()
		.gap(px(16.))
		.child(head)
		.child(list)
		.children(err)
		.child(foot)
		.into_any_element()
}

fn space_row(space: &SpaceSyncStatus, view: &SyncDialogView<'_>, cx: &App) -> AnyElement {
	match space.mode {
		SpaceSyncMode::LinkedFolder => linked_space_row(space, view, cx),
		SpaceSyncMode::ManualUploads => manual_space_row(space, view, cx),
		SpaceSyncMode::NoFiles => no_files_space_row(space, view, cx),
	}
}

/// Space-level select-all checkbox whose 16 px mark sits flush at the card's left content edge,
/// sharing one vertical left rail with file checkboxes underneath and non-checkbox space squares.
fn space_checkbox(space: &SpaceSyncStatus, all_checked: bool, disabled: bool, frame: &Entity<Frame>, cx: &App) -> AnyElement {
	let bar = cx.look().tokens.bar;
	let frame = frame.clone();
	let space_id = space.space_id.clone();
	let ids: Vec<String> = space.items.iter().map(|i| i.file_id.clone()).collect();
	let mut key = Key::new(ctl(PAGE, &format!("space-cb-{}", space.space_id)), KeyKind::Bar)
		.w(px(22.))
		.h(px(28.))
		.flex_none()
		.justify_start()
		.disabled(disabled)
		.child(check_box(all_checked, (bar.ink, bar.border, bar.fill), cx));
	if !disabled {
		key = key.on_click(move |_, _, cx| frame.update(cx, |f, cx| f.sync_toggle_space(&space_id, &ids, !all_checked, cx)));
	}
	key.into_any_element()
}

fn space_card_shell(cx: &App) -> gpui_kit::Div {
	let bar = cx.look().tokens.bar;
	v_flex().relative().w_full().child(pixel::notched_backdrop(bar.card, None))
}

/// Source label for a linked folder, avoiding duplicating the space's own name.
fn linked_source_label(space: &SpaceSyncStatus) -> String {
	match space.linked_folder.as_deref().map(folder_source).filter(|s| !s.is_empty()) {
		Some(src) if !src.eq_ignore_ascii_case(space.space_name.trim()) => src,
		_ => "Linked folder".to_owned(),
	}
}

fn linked_space_row(space: &SpaceSyncStatus, view: &SyncDialogView<'_>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let color_index = space.color_index % tokens.spaces.len();
	let disabled = view.busy || view.scanning;
	let selected_in_space = space
		.items
		.iter()
		.filter(|item| !view.unchecked.contains(&(space.space_id.clone(), item.file_id.clone())))
		.count();
	let all_checked = !space.items.is_empty() && selected_in_space == space.items.len();
	let source_label = linked_source_label(space);

	// Up-to-date linked space with no folder problem stays a compact single row matching the
	// height of a no-files row (56 px) so quiet rows share one rhythm.
	if space.items.is_empty() && space.folder_problem.is_none() {
		return space_card_shell(cx)
			.min_h(px(56.))
			.justify_center()
			.px(px(16.))
			.py(px(8.))
			.child(
				h_flex()
					.w_full()
					.flex_wrap()
					.items_center()
					.justify_between()
					.gap_x(px(12.))
					.gap_y(px(4.))
					.child(
						h_flex()
							.min_w_0()
							.items_center()
							.gap(px(10.))
							.child(square(color_index, cx))
							.child(Words::new(space.space_name.clone(), Role::Ui, bar.ink).named(PAGE, &format!("name-{}", space.space_id)).cut()),
					)
					.child(Words::new(format!("{source_label}, up to date"), Role::Ui, bar.muted).named(PAGE, &format!("mode-{}", space.space_id)).italic()),
			)
			.into_any_element();
	}

	let (mode_text, mode_color): (SharedString, _) = if let Some(problem) = &space.folder_problem {
		(problem_short(problem).into(), bar.wrong)
	} else {
		(source_label.into(), bar.muted)
	};

	let mut head_left = h_flex().flex_1().min_w_0().items_center().gap(px(8.));
	if !space.items.is_empty() {
		head_left = head_left.child(space_checkbox(space, all_checked, disabled, view.frame, cx));
	}
	head_left = head_left
		.child(square(color_index, cx))
		.child(div().flex_1().min_w_0().child(Words::new(space.space_name.clone(), Role::Section, bar.ink).named(PAGE, &format!("name-{}", space.space_id)).cut()));

	let count_el = (!space.items.is_empty()).then(|| {
		Words::new(format!("{selected_in_space} of {}", space.items.len()), Role::Count, bar.muted)
			.named(PAGE, &format!("count-{}", space.space_id))
	});

	let head_row = h_flex().w_full().items_center().justify_between().gap(px(10.)).child(head_left).children(count_el);
	// Align subtitle directly with the space square (30 px after the 22 px checkbox + 8 px gap).
	let sub_pl = if space.items.is_empty() { px(18.) } else { px(30.) };
	let sub_row = div().pl(sub_pl).child(Words::new(mode_text, Role::Ui, mode_color).named(PAGE, &format!("mode-{}", space.space_id)).italic().wraps());
	let file_rows: Vec<AnyElement> = space.items.iter().map(|item| file_row(&space.space_id, item, view, cx)).collect();
	let files_list = (!file_rows.is_empty()).then(|| v_flex().w_full().pt(px(4.)).gap(px(2.)).children(file_rows));

	space_card_shell(cx)
		.px(px(16.))
		.py(px(14.))
		.gap(px(4.))
		.child(head_row)
		.child(sub_row)
		.children(files_list)
		.into_any_element()
}

fn manual_space_row(space: &SpaceSyncStatus, view: &SyncDialogView<'_>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let color_index = space.color_index % tokens.spaces.len();
	let disabled = view.busy || view.scanning;
	let selected_in_space = space
		.items
		.iter()
		.filter(|item| !view.unchecked.contains(&(space.space_id.clone(), item.file_id.clone())))
		.count();
	let all_checked = !space.items.is_empty() && selected_in_space == space.items.len();

	let (mode_text, mode_color): (SharedString, _) = match &space.manual_reminder {
		Some(ManualReminder::BeforeDeadline { deadline_name, days_until, days_since_upload }) => {
			let due = match *days_until {
				0 => "today".to_owned(),
				1 => "tomorrow".to_owned(),
				n => format!("in {n} days"),
			};
			let ago = day_phrase(*days_since_upload);
			(format!("Manual uploads, {deadline_name} {due} (last added {ago})").into(), bar.soon)
		}
		Some(ManualReminder::Stale { days_since_upload }) => {
			let ago = day_phrase(*days_since_upload);
			(format!("Manual uploads, last added {ago}").into(), bar.soon)
		}
		None if space.muted => ("Manual uploads, reminders off".into(), bar.muted),
		None if space.snoozed => ("Manual uploads, marked up to date".into(), bar.muted),
		None => ("Manual uploads, up to date".into(), bar.muted),
	};

	let mut head_left = h_flex().flex_1().min_w_0().items_center().gap(px(8.));
	if !space.items.is_empty() {
		head_left = head_left.child(space_checkbox(space, all_checked, disabled, view.frame, cx));
	}
	head_left = head_left
		.child(square(color_index, cx))
		.child(div().flex_1().min_w_0().child(Words::new(space.space_name.clone(), Role::Section, bar.ink).named(PAGE, &format!("name-{}", space.space_id)).cut()));

	let mut right = h_flex().flex_none().items_center().gap(px(8.));

	let frame_mute = view.frame.clone();
	let id_mute = space.space_id.clone();
	let next_muted = !space.muted;
	let mut mute_btn = dialog::quiet_key(PAGE, &format!("mute-{}", space.space_id), if space.muted { "Unmute" } else { "Mute" }, cx).disabled(disabled);
	if !disabled {
		mute_btn = mute_btn.on_click(move |_, _, cx| frame_mute.update(cx, |f, cx| f.sync_toggle_mute(&id_mute, next_muted, cx)));
	}
	right = right.child(mute_btn);

	if space.manual_reminder.is_some() {
		let frame_snooze = view.frame.clone();
		let id_snooze = space.space_id.clone();
		let mut up_btn = dialog::plain_key(PAGE, &format!("snooze-{}", space.space_id), "Up to date", cx).disabled(disabled);
		if !disabled {
			up_btn = up_btn.on_click(move |_, _, cx| frame_snooze.update(cx, |f, cx| f.sync_snooze_space(&id_snooze, cx)));
		}
		right = right.child(up_btn);
	}

	let frame_add = view.frame.clone();
	let id_add = space.space_id.clone();
	let mut add_btn = dialog::plain_key(PAGE, &format!("add-{}", space.space_id), "Add files", cx).disabled(disabled);
	if !disabled {
		add_btn = add_btn.on_click(move |_, _, cx| frame_add.update(cx, |f, cx| f.sync_add_files(&id_add, cx)));
	}
	right = right.child(add_btn);

	let head_row = h_flex().w_full().flex_wrap().items_center().justify_between().gap_x(px(12.)).gap_y(px(8.)).child(head_left).child(right);
	let sub_pl = if space.items.is_empty() { px(18.) } else { px(30.) };
	let sub_row = div().pl(sub_pl).child(Words::new(mode_text, Role::Ui, mode_color).named(PAGE, &format!("mode-{}", space.space_id)).italic().wraps());
	let file_rows: Vec<AnyElement> = space.items.iter().map(|item| file_row(&space.space_id, item, view, cx)).collect();
	let files_list = (!file_rows.is_empty()).then(|| v_flex().w_full().pt(px(4.)).gap(px(2.)).children(file_rows));

	let card = space_card_shell(cx)
		.px(px(16.))
		.py(px(14.))
		.gap(px(4.))
		.child(head_row)
		.child(sub_row)
		.children(files_list);

	let frame_drop = view.frame.clone();
	let id_drop = space.space_id.clone();
	drop_zone(
		DropSpec {
			id: ElementId::Name(format!("sync-drop:{}", space.space_id).into()),
			page: PAGE,
			thing: format!("drop-{}", space.space_id).into(),
			label: format!("Drop files into {}", space.space_name).into(),
		},
		card,
		Rc::new(move |paths, cx| frame_drop.update(cx, |f, cx| f.sync_copy_paths(&id_drop, paths, cx))),
		cx,
	)
}

fn no_files_space_row(space: &SpaceSyncStatus, view: &SyncDialogView<'_>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let color_index = space.color_index % tokens.spaces.len();
	let disabled = view.busy || view.scanning;

	let left = h_flex()
		.flex_1()
		.min_w_0()
		.items_center()
		.gap(px(10.))
		.child(square(color_index, cx))
		.child(div().min_w_0().child(Words::new(space.space_name.clone(), Role::Ui, bar.muted).named(PAGE, &format!("name-{}", space.space_id)).cut()));

	let frame_add = view.frame.clone();
	let id_add = space.space_id.clone();
	let mut add_btn = dialog::quiet_key(PAGE, &format!("add-{}", space.space_id), "Add files", cx).disabled(disabled);
	if !disabled {
		add_btn = add_btn.on_click(move |_, _, cx| frame_add.update(cx, |f, cx| f.sync_add_files(&id_add, cx)));
	}

	let right = h_flex()
		.flex_none()
		.items_center()
		.gap(px(8.))
		.child(Words::new("No files", Role::Ui, bar.muted).named(PAGE, &format!("mode-{}", space.space_id)).italic())
		.child(add_btn);

	let card = space_card_shell(cx).px(px(16.)).py(px(8.)).child(
		h_flex()
			.w_full()
			.flex_wrap()
			.items_center()
			.justify_between()
			.gap(px(10.))
			.child(left)
			.child(right),
	);

	let frame_drop = view.frame.clone();
	let id_drop = space.space_id.clone();
	drop_zone(
		DropSpec {
			id: ElementId::Name(format!("sync-drop:{}", space.space_id).into()),
			page: PAGE,
			thing: format!("drop-{}", space.space_id).into(),
			label: format!("Drop files into {}", space.space_name).into(),
		},
		card,
		Rc::new(move |paths, cx| frame_drop.update(cx, |f, cx| f.sync_copy_paths(&id_drop, paths, cx))),
		cx,
	)
}

fn file_row(space_id: &str, item: &SyncFileItem, view: &SyncDialogView<'_>, cx: &App) -> AnyElement {
	let bar = cx.look().tokens.bar;
	let checked = !view.unchecked.contains(&(space_id.to_owned(), item.file_id.clone()));
	let disabled = view.busy || view.scanning;

	let (tag_text, tag_color) = match item.kind {
		SyncItemKind::FailedRead => {
			let timed_out = item.error.as_deref().is_some_and(|e| e.to_ascii_lowercase().contains("timed out"));
			(if timed_out { "Timed out, retry" } else { "Read failed, retry" }, bar.wrong)
		}
		SyncItemKind::WaitingApproval => ("Waiting for facts", bar.muted),
	};

	let size_el = (item.kind == SyncItemKind::WaitingApproval && !item.size_label.is_empty()).then(|| {
		h_flex()
			.min_w(px(SIZE_COL_W))
			.flex_none()
			.justify_end()
			.child(Words::new(item.size_label.clone(), Role::Count, bar.muted).named(PAGE, &format!("size-{}", item.file_id)))
	});

	let frame = view.frame.clone();
	let sid = space_id.to_owned();
	let fid = item.file_id.clone();
	// 0 px left inset + 14 px gap aligns the 16 px checkbox with the space checkbox and the file
	// name at 30 px directly under the space header's square and subtitle.
	let mut key = Key::new(ctl(PAGE, &format!("file-cb-{space_id}-{}", item.file_id)), KeyKind::Bar)
		.w_full()
		.h(px(36.))
		.pl(px(0.))
		.pr(px(0.))
		.gap(px(14.))
		.disabled(disabled)
		.child(check_box(checked, (bar.ink, bar.border, bar.fill), cx))
		.child(
			div()
				.flex_1()
				.min_w_0()
				.child(
					Words::new(item.name.clone(), Role::Ui, if checked { bar.ink } else { bar.muted })
						.named(PAGE, &format!("file-{}", item.file_id))
						.cut()
						.tip_place(TipPlace::AboveWithin),
				),
		)
		.child(
			h_flex()
				.flex_none()
				.items_center()
				.gap(px(12.))
				.child(Words::new(tag_text, Role::Ui, tag_color).named(PAGE, &format!("tag-{}", item.file_id)).italic())
				.children(size_el),
		);
	if !disabled {
		key = key.on_click(move |_, _, cx| frame.update(cx, |f, cx| f.sync_toggle_file(&sid, &fid, cx)));
	}
	key.into_any_element()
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
	} else if selected_spaces == 1 {
		let fw = if selected_count == 1 { "file" } else { "files" };
		format!("{selected_count} {fw} selected").into()
	} else {
		let fw = if selected_count == 1 { "file" } else { "files" };
		format!("{selected_count} {fw} selected across {selected_spaces} spaces").into()
	};

	let keep_btn = (selected_waiting > 0).then(|| {
		let frame = view.frame.clone();
		let mut key = dialog::plain_key(PAGE, "keep-searchable", "Keep searchable", cx).disabled(disabled);
		if !disabled {
			key = key.on_click(move |_, window, cx| frame.update(cx, |f, cx| f.sync_apply_selected(true, window, cx)));
		}
		key
	});

	let sync_label: SharedString = if view.busy {
		"Syncing...".into()
	} else if selected_count == 0 {
		"Sync selected".into()
	} else if selected_waiting == 0 {
		format!("Retry {selected_count}").into()
	} else if selected_tokens > 0 {
		let k = ((selected_tokens + 500) / 1_000).max(1);
		format!("Sync {selected_count} (~{k}k tok)").into()
	} else {
		format!("Sync {selected_count}").into()
	};

	let frame = view.frame.clone();
	let mut sync_btn = dialog::main_key(PAGE, "sync-selected", sync_label, cx).disabled(disabled);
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
		.child(Words::new(note, Role::Ui, bar.muted).named(PAGE, "foot-note").italic())
		.child(h_flex().flex_none().items_center().gap(px(8.)).children(keep_btn).child(sync_btn))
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

fn day_phrase(days: i64) -> String {
	if days == 1 { "1 day ago".to_owned() } else { format!("{days} days ago") }
}

fn problem_short(problem: &str) -> &'static str {
	match problem {
		"missing" => "Folder missing",
		"not-responding" => "Folder not responding (check Drive)",
		"empty" => "Folder appears empty",
		"too-many-files" => "Folder hit file limit",
		_ => "Folder problem",
	}
}
