//! Space cards, file rows, and animated checkboxes rendered inside the global Sync files dialog.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, Entity, Pixels, Role as A11yRole, SharedString, Toggled, Window, div, px};
use gs_base::text::same_name;
use gs_core::contracts::space::READ_STOPPED;
use gs_core::spaces::linked_folder::folder_source;
use gs_core::spaces::sync_overview::{ManualReminder, SpaceSyncMode, SpaceSyncStatus, SyncFileItem, SyncItemKind};

use super::ctl;
use super::files_in::{DropSpec, drop_zone_while};
use super::keys::{Key, KeyKind};
use super::marks::{bar_check_box, square};
use super::pixel;
use super::sync_dialog::{PAGE, SyncDialogView, file_noun, small_plate_key};
use super::words::{Role, TipPlace, Words};
use crate::frame::Frame;
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};

/// Right-aligned width for waiting-file size labels so status text shares one vertical column.
const SIZE_COL_W: f32 = 136.;

/// How far a space's checkbox key reaches past its card's edge, so the mark inside stands on it.
const CHECKBOX_PULL: f32 = 12.;

pub(super) fn space_row(space: &SpaceSyncStatus, view: &SyncDialogView<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	match space.mode {
		SpaceSyncMode::LinkedFolder => linked_space_row(space, view, window, cx),
		SpaceSyncMode::ManualUploads => manual_space_row(space, view, window, cx),
		SpaceSyncMode::NoFiles => no_files_space_row(space, view, cx),
	}
}

/// Space-level select-all checkbox whose 16 px mark sits flush at the card's left content edge,
/// sharing one vertical left rail with file checkboxes underneath and non-checkbox space squares.
fn space_checkbox(space: &SpaceSyncStatus, all_checked: bool, disabled: bool, frame: &Entity<Frame>, window: &mut Window, cx: &mut App) -> AnyElement {
	let frame = frame.clone();
	let space_id = space.space_id.clone();
	let ids: Vec<String> = space.items.iter().map(|i| i.file_id.clone()).collect();
	let cb = bar_check_box(ElementId::Name(format!("sync-cb:space:{}", space.space_id).into()), all_checked, window, cx);
	let mut key = Key::new(ctl(PAGE, &format!("space-cb-{}", space.space_id)), KeyKind::Bar)
		.role(A11yRole::CheckBox)
		.aria_label(format!("All files in {}", space.space_name))
		.aria_toggled(if all_checked { Toggled::True } else { Toggled::False })
		.size(cx.look().tokens.size.key)
		.ml(px(-CHECKBOX_PULL))
		.flex_none()
		.justify_center()
		.disabled(disabled)
		.child(cb);
	if !disabled {
		key = key.on_click(move |_, _, cx| frame.update(cx, |f, cx| f.sync_toggle_space(&space_id, &ids, !all_checked, cx)));
	}
	key.into_any_element()
}

/// How far a card's second line goes in, so it starts under the space's name: past the name's
/// square and, where the space lists files, the checkbox key before it.
fn name_inset(space: &SpaceSyncStatus, cx: &App) -> Pixels {
	let square = px(10. + 8.);
	if space.items.is_empty() { square } else { cx.look().tokens.size.key - px(CHECKBOX_PULL) + px(8.) + square }
}

fn space_card_shell(cx: &App) -> Div {
	let bar = cx.look().tokens.bar;
	v_flex().relative().w_full().child(pixel::notched_backdrop(bar.card, None))
}

/// Source label for a linked folder, avoiding duplicating the space's own name.
fn linked_source_label(linked_folder: Option<&str>, space_name: &str) -> String {
	match linked_folder.map(folder_source).filter(|s| !s.is_empty()) {
		Some(src) if !same_name(&src, space_name.trim()) => src,
		_ => "Linked folder".to_owned(),
	}
}

fn linked_space_row(space: &SpaceSyncStatus, view: &SyncDialogView<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (bar, spaces_len) = {
		let tokens = &cx.look().tokens;
		(tokens.bar, tokens.spaces.len())
	};
	let color_index = space.color_index % spaces_len;
	let disabled = view.busy || view.scanning;
	let selected_in_space = space
		.items
		.iter()
		.filter(|item| !view.unchecked.contains(&(space.space_id.clone(), item.file_id.clone())))
		.count();
	let all_checked = !space.items.is_empty() && selected_in_space == space.items.len();
	let source_label = linked_source_label(space.linked_folder.as_deref(), &space.space_name);
	let unreadable = space.unreadable_line.clone().map(|line| {
		let words = Words::new(line, Role::Ui, bar.muted).named(PAGE, &format!("unreadable-{}", space.space_id)).clamped(3).tip_place(TipPlace::AboveWithin);
		div().w_full().pl(name_inset(space, cx)).child(words)
	});

	// Up-to-date linked space with no folder problem stays a compact single row matching the
	// height of a no-files row (50 px: 30 px small key + 20 px vertical padding), and grows only for
	// the line about files that can't be read.
	if space.items.is_empty() && space.folder_problem.is_none() {
		return space_card_shell(cx)
			.min_h(px(50.))
			.justify_center()
			.px(px(16.))
			.py(px(10.))
			.gap(px(4.))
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
							.gap(px(8.))
							.child(square(color_index, cx))
							.child(Words::new(space.space_name.clone(), Role::Section, bar.ink).named(PAGE, &format!("name-{}", space.space_id)).cut()),
					)
					.child(Words::new(linked_words(&source_label, space.reading), Role::Ui, bar.muted).named(PAGE, &format!("mode-{}", space.space_id))),
			)
			.children(unreadable)
			.into_any_element();
	}

	let (mode_text, mode_color): (SharedString, _) = if let Some(problem) = &space.folder_problem {
		(problem_short(problem).into(), cx.look().tokens.error_ink())
	} else {
		(source_label.into(), bar.muted)
	};

	let mut head_left = h_flex().flex_1().min_w_0().items_center().gap(px(8.));
	if !space.items.is_empty() {
		head_left = head_left.child(space_checkbox(space, all_checked, disabled, view.frame, window, cx));
	}
	head_left = head_left
		.child(square(color_index, cx))
		.child(div().flex_1().min_w_0().child(Words::new(space.space_name.clone(), Role::Section, bar.ink).named(PAGE, &format!("name-{}", space.space_id)).cut()));

	let count_el = (!space.items.is_empty()).then(|| {
		Words::new(format!("{selected_in_space} of {}", space.items.len()), Role::Count, bar.muted)
			.named(PAGE, &format!("count-{}", space.space_id))
	});

	let head_row = h_flex().w_full().items_center().justify_between().gap(px(10.)).child(head_left).children(count_el);
	let sub_row = div().pl(name_inset(space, cx)).child(Words::new(mode_text, Role::Ui, mode_color).named(PAGE, &format!("mode-{}", space.space_id)).wraps());
	let has_size_col = space.items.iter().any(|i| i.kind == SyncItemKind::WaitingApproval && !i.size_label.is_empty());
	let file_rows: Vec<AnyElement> = space.items.iter().map(|item| file_row(&space.space_id, item, has_size_col, view, window, cx)).collect();
	let files_list = (!file_rows.is_empty()).then(|| v_flex().mx(px(-8.)).pt(px(4.)).gap(px(2.)).children(file_rows));

	space_card_shell(cx)
		.px(px(16.))
		.py(px(14.))
		.gap(px(4.))
		.child(head_row)
		.child(sub_row)
		.children(files_list)
		.children(unreadable)
		.into_any_element()
}

/// What a linked folder's row says when nothing in it waits for the learner.
fn linked_words(source: &str, reading: usize) -> String {
	if reading > 0 { format!("{source}, reading {reading} {}", file_noun(reading)) } else { format!("{source}, up to date") }
}

/// The line under a space of copied files that has no reminder. A space that lists files under it
/// still has work waiting, and one whose files are being read is not done, so the line never says
/// either is up to date.
fn unreminded_words(space: &SpaceSyncStatus) -> SharedString {
	if space.muted {
		"Manual uploads, reminders off".into()
	} else if !space.items.is_empty() {
		"Manual uploads".into()
	} else if space.reading > 0 {
		format!("Manual uploads, reading {} {}", space.reading, file_noun(space.reading)).into()
	} else if space.snoozed {
		"Manual uploads, marked up to date".into()
	} else {
		"Manual uploads, up to date".into()
	}
}

fn manual_space_row(space: &SpaceSyncStatus, view: &SyncDialogView<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (bar, spaces_len) = {
		let tokens = &cx.look().tokens;
		(tokens.bar, tokens.spaces.len())
	};
	let color_index = space.color_index % spaces_len;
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
		None => (unreminded_words(space), bar.muted),
	};

	let mut head_left = h_flex().flex_1().min_w_0().items_center().gap(px(8.));
	if !space.items.is_empty() {
		head_left = head_left.child(space_checkbox(space, all_checked, disabled, view.frame, window, cx));
	}
	head_left = head_left
		.child(square(color_index, cx))
		.child(div().flex_1().min_w_0().child(Words::new(space.space_name.clone(), Role::Section, bar.ink).named(PAGE, &format!("name-{}", space.space_id)).cut()));

	let mut right = h_flex().flex_none().items_center().gap(px(8.));

	let frame_mute = view.frame.clone();
	let id_mute = space.space_id.clone();
	let next_muted = !space.muted;
	let mut mute_btn = small_plate_key(&format!("mute-{}", space.space_id), if space.muted { "Unmute" } else { "Mute" }, cx).disabled(disabled);
	if !disabled {
		mute_btn = mute_btn.on_click(move |_, _, cx| frame_mute.update(cx, |f, cx| f.sync_toggle_mute(&id_mute, next_muted, cx)));
	}
	right = right.child(mute_btn);

	if space.manual_reminder.is_some() {
		let frame_snooze = view.frame.clone();
		let id_snooze = space.space_id.clone();
		let mut up_btn = small_plate_key(&format!("snooze-{}", space.space_id), "Up to date", cx).disabled(disabled);
		if !disabled {
			up_btn = up_btn.on_click(move |_, _, cx| frame_snooze.update(cx, |f, cx| f.sync_snooze_space(&id_snooze, cx)));
		}
		right = right.child(up_btn);
	}

	let frame_add = view.frame.clone();
	let id_add = space.space_id.clone();
	let mut add_btn = small_plate_key(&format!("add-{}", space.space_id), "Add files", cx).disabled(disabled);
	if !disabled {
		add_btn = add_btn.on_click(move |_, _, cx| frame_add.update(cx, |f, cx| f.sync_add_files(&id_add, cx)));
	}
	right = right.child(add_btn);

	let head_row = h_flex().w_full().flex_wrap().items_center().justify_between().gap_x(px(12.)).gap_y(px(8.)).child(head_left).child(right);
	let tone_mv = cx.look().moves.hover.enter;
	let sub_color = window.with_element_namespace(ElementId::Name(format!("sync-sub:{}", space.space_id).into()), |window| {
		motion::to("tone", mode_color, tone_mv, Travel::Tone, window, cx)
	});
	let sub_row = div().pl(name_inset(space, cx)).child(Words::new(mode_text, Role::Ui, sub_color).named(PAGE, &format!("mode-{}", space.space_id)).wraps());
	let has_size_col = space.items.iter().any(|i| i.kind == SyncItemKind::WaitingApproval && !i.size_label.is_empty());
	let file_rows: Vec<AnyElement> = space.items.iter().map(|item| file_row(&space.space_id, item, has_size_col, view, window, cx)).collect();
	let files_list = (!file_rows.is_empty()).then(|| v_flex().mx(px(-8.)).pt(px(4.)).gap(px(2.)).children(file_rows));

	let card = space_card_shell(cx)
		.px(px(16.))
		.py(px(14.))
		.gap(px(4.))
		.child(head_row)
		.child(sub_row)
		.children(files_list);

	let frame_drop = view.frame.clone();
	let id_drop = space.space_id.clone();
	drop_zone_while(
		!disabled,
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
		.gap(px(8.))
		.child(square(color_index, cx))
		.child(div().min_w_0().child(Words::new(space.space_name.clone(), Role::Section, bar.muted).named(PAGE, &format!("name-{}", space.space_id)).cut()));

	let frame_add = view.frame.clone();
	let id_add = space.space_id.clone();
	let mut add_btn = small_plate_key(&format!("add-{}", space.space_id), "Add files", cx).disabled(disabled);
	if !disabled {
		add_btn = add_btn.on_click(move |_, _, cx| frame_add.update(cx, |f, cx| f.sync_add_files(&id_add, cx)));
	}

	let right = h_flex()
		.flex_none()
		.items_center()
		.gap(px(10.))
		.child(Words::new("No files", Role::Ui, bar.muted).named(PAGE, &format!("mode-{}", space.space_id)))
		.child(add_btn);

	let card = space_card_shell(cx).min_h(px(50.)).justify_center().px(px(16.)).py(px(10.)).child(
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
	drop_zone_while(
		!disabled,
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

fn file_row(space_id: &str, item: &SyncFileItem, has_size_col: bool, view: &SyncDialogView<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (bar, ink_mv) = {
		let look = cx.look();
		(look.tokens.bar, look.moves.hover.enter)
	};
	let checked = !view.unchecked.contains(&(space_id.to_owned(), item.file_id.clone()));
	let disabled = view.busy || view.scanning;

	let timed_out = item.error.as_deref().is_some_and(|e| e.to_ascii_lowercase().contains("timed out"));
	let (tag_text, tag_color) = match item.kind {
		SyncItemKind::FailedRead if item.error.as_deref() == Some(READ_STOPPED) => ("Stopped", bar.muted),
		SyncItemKind::FailedRead => (if timed_out { "Timed out, retry" } else { "Could not be read" }, cx.look().tokens.error_ink()),
		SyncItemKind::WaitingApproval => ("Waiting for facts", bar.muted),
	};
	// A locked file or a missing program fails again on every retry until the learner acts on it, so
	// the row says why. The tag already says that a read timed out.
	let why = item.error.clone().filter(|_| !timed_out).map(|error| {
		Words::new(error, Role::Ui, bar.muted).named(PAGE, &format!("why-{}", item.file_id)).clamped(3).tip_place(TipPlace::AboveWithin)
	});

	let size_el = has_size_col.then(|| {
		let label = (item.kind == SyncItemKind::WaitingApproval && !item.size_label.is_empty()).then(|| {
			Words::new(item.size_label.clone(), Role::Count, bar.muted).named(PAGE, &format!("size-{}", item.file_id))
		});
		h_flex().min_w(px(SIZE_COL_W)).flex_none().justify_end().children(label)
	});

	let cb_ns = ElementId::Name(format!("sync-cb:file:{space_id}:{}", item.file_id).into());
	let cb = bar_check_box(cb_ns.clone(), checked, window, cx);
	let name_color = window.with_element_namespace(cb_ns, |window| {
		motion::to("ink", if checked { bar.ink } else { bar.muted }, ink_mv, Travel::Tone, window, cx)
	});

	let frame = view.frame.clone();
	let sid = space_id.to_owned();
	let fid = item.file_id.clone();
	// Inside the `-8 px` horizontal bleed list, `px(8.)` gives crisp hover breathing room while
	// keeping the 16 px checkbox on the space checkbox rail and the file name at 30 px.
	let mut key = Key::new(ctl(PAGE, &format!("file-cb-{space_id}-{}", item.file_id)), KeyKind::Bar)
		.role(A11yRole::CheckBox)
		.aria_toggled(if checked { Toggled::True } else { Toggled::False })
		.w_full()
		.px(px(8.))
		.py(px(6.))
		.gap(px(14.))
		.disabled(disabled)
		.child(cb)
		.child(
			v_flex()
				.flex_1()
				.min_w_0()
				.child(
					h_flex()
						.w_full()
						.items_center()
						.gap(px(14.))
						.child(
							div()
								.flex_1()
								.min_w_0()
								.child(
									Words::new(item.name.clone(), Role::Ui, name_color)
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
								.child(Words::new(tag_text, Role::Ui, tag_color).named(PAGE, &format!("tag-{}", item.file_id)))
								.children(size_el),
						),
				)
				.children(why),
		);
	if !disabled {
		key = key.on_click(move |_, _, cx| frame.update(cx, |f, cx| f.sync_toggle_file(&sid, &fid, cx)));
	}
	key.into_any_element()
}

fn day_phrase(days: i64) -> String {
	if days == 1 { "1 day ago".to_owned() } else { format!("{days} days ago") }
}

fn problem_short(problem: &str) -> &'static str {
	match problem {
		"missing" => "Folder missing",
		"not-responding" => "Folder not responding (check Drive)",
		"refused" => "godspeed isn't allowed to read this folder",
		"empty" => "Folder appears empty",
		"too-many-files" => "Folder hit file limit",
		_ => "Folder problem",
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_folder_godspeed_is_not_allowed_to_read_is_told_in_its_own_words() {
		assert_eq!(problem_short("refused"), "godspeed isn't allowed to read this folder");
	}

	#[test]
	fn a_space_with_files_waiting_or_being_read_is_never_called_up_to_date() {
		let waiting = SyncFileItem {
			file_id: "f_1".into(),
			name: "notes.pdf".into(),
			kind: SyncItemKind::WaitingApproval,
			error: None,
			estimated_tokens: 100,
			size_label: String::new(),
		};
		let words = |items: &[SyncFileItem], reading, muted, snoozed| {
			unreminded_words(&SpaceSyncStatus {
				space_id: "s_1".into(),
				space_name: "Biology".into(),
				color_index: 0,
				mode: SpaceSyncMode::ManualUploads,
				linked_folder: None,
				folder_problem: None,
				items: items.to_vec(),
				unreadable_line: None,
				reading,
				manual_reminder: None,
				muted,
				snoozed,
			})
		};
		let one = [waiting];
		assert_eq!(words(&one, 0, false, false), "Manual uploads");
		assert_eq!(words(&one, 0, false, true), "Manual uploads");
		assert_eq!(words(&[], 3, false, false), "Manual uploads, reading 3 files");
		assert_eq!(words(&[], 1, false, true), "Manual uploads, reading 1 file");
		assert_eq!(words(&[], 0, false, false), "Manual uploads, up to date");
		assert_eq!(words(&[], 0, false, true), "Manual uploads, marked up to date");
		assert_eq!(words(&one, 0, true, false), "Manual uploads, reminders off");
		assert_eq!((linked_words("Drive folder", 2), linked_words("Drive folder", 0)), ("Drive folder, reading 2 files".to_owned(), "Drive folder, up to date".to_owned()));
	}

	#[test]
	fn a_linked_folder_named_like_its_space_is_not_named_again() {
		let label = |folder| linked_source_label(Some(folder), "\u{dc}bungen ");
		assert_eq!(label("/home/me/Lectures"), "Lectures");
		for folder in ["/home/me/\u{dc}bungen", "/home/me/U\u{308}BUNGEN"] {
			assert_eq!(label(folder), "Linked folder", "{folder}");
		}
	}
}
