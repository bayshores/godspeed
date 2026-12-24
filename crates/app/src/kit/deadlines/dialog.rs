//! Quiet Edit deadline modal built on `kit::dialog::draw`, `kit::choice::segmented`,
//! `kit::field::field`, and `kit::date::{date_field, time_field}`.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Role as A11yRole, ScrollHandle, SharedString, TestSupportExt as _, Toggled, Window, div, px};

use super::model::{FILE_FILTER_FROM, KIND_OPTIONS, dialog_files, file_day_label, filter_dialog_files, lost_with_deadline_line};
use crate::kit::marks::bar_check_box;
use crate::kit::choice::{ChoiceOption, segmented};
use crate::kit::date::{date_field, time_field};
use crate::kit::dialog::{self, Card, FootQuestion};
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::scroll_edges::{under_panel_fades, under_tile_fades};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::deadline_dialog_state::{DeadlineDialogState, DialogAsk};
use crate::records::files::SpaceFile;

const DIALOG_PAGE: &str = "deadline-dialog";
const DIALOG_WIDTH: f32 = 520.;

/// Draws the Edit deadline modal when present, returning `None` once its close animation ends.
pub(crate) fn deadline_dialog_overlay(slot: &mut Option<Entity<DeadlineDialogState>>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let entity = slot.as_ref()?.clone();
	if entity.read(cx).open.as_ref().is_none_or(|open| open.gone(window, cx)) {
		*slot = None;
		return None;
	}
	let title: SharedString = "Edit deadline".into();
	let width = dialog::width(px(DIALOG_WIDTH), window, cx);
	let body = dialog_body(&entity, window, cx);
	let open = entity.update(cx, |d, _| d.open.take())?;
	let e_close = entity.clone();
	let rendered = dialog::draw(
		&open,
		Card { name: DIALOG_PAGE, title, width, body, has_cancel: true },
		move |window, cx| e_close.update(cx, |d, cx| d.request_close(window, cx)),
		window,
		cx,
	);
	entity.update(cx, |d, _| d.open = Some(open));
	Some(rendered)
}

fn dialog_body(entity: &Entity<DeadlineDialogState>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (kind, name_input, date_picker, time_state, time_enabled, busy, error, done) = {
		let s = entity.read(cx);
		(s.draft.kind.clone(), s.name_input.clone(), s.date_picker.clone(), s.time_state.clone(), s.time_enabled, s.busy, s.error.clone(), s.draft.done)
	};
	let kind_idx = KIND_OPTIONS.iter().position(|(k, _)| *k == kind.as_ref()).unwrap_or(1);
	let kind_options: Vec<ChoiceOption> = KIND_OPTIONS.iter().map(|(k, label)| ChoiceOption { id: format!("kind-{k}").into(), label: (*label).into() }).collect();
	let e_kind = entity.clone();
	let kind_seg = segmented(
		"deadline-kind",
		DIALOG_PAGE,
		kind_options,
		kind_idx,
		Rc::new(move |idx, window, cx| {
			if let Some((k, _)) = KIND_OPTIONS.get(idx) {
				e_kind.update(cx, |d, cx| d.set_kind((*k).into(), window, cx));
			}
		}),
		window,
		cx,
	);
	let name_el = field(DIALOG_PAGE, "name", "Name", &name_input, None, window, cx);
	let date_el = date_field(DIALOG_PAGE, "date", &date_picker, "Pick a date", None, window, cx);
	let time_row = time_section(entity, &time_state, time_enabled, busy, window, cx);
	let files_el = files_section(entity, window, cx);
	let done_el = done_checkbox(entity, done, busy, window, cx);
	let foot_el = dialog_footer(entity, window, cx);
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, cx.look().tokens.error_ink()).named(DIALOG_PAGE, "error").wraps());

	let fields = v_flex()
		.w_full()
		.gap(px(14.))
		.child(field_block("Kind", kind_seg, cx))
		.child(field_block("Name", name_el, cx))
		.child(
			h_flex()
				.w_full()
				.flex_wrap()
				.items_end()
				.gap(px(12.))
				.child(div().flex_1().min_w(px(190.)).child(field_block("Date", date_el, cx)))
				.child(div().flex_1().min_w(px(170.)).child(field_block("Time (optional)", time_row, cx))),
		)
		.children(files_el)
		.child(done_el)
		.children(err_el);
	// The fields shrink to scroll once the card meets the window's foot, so the foot's keys stay
	// in reach at every text size. The box cuts off what passes its sides, so it reaches into the
	// dialog's padding to leave room there for a key's light and ring.
	let scroll = window.use_keyed_state("deadline-dialog:scroll", cx, |_, _| ScrollHandle::new()).read(cx).clone();
	let scrollable = div().id(reg("scroll:deadline-dialog")).px(px(12.)).flex_shrink(1.).min_h_0().overflow_y_scroll().track_scroll(&scroll).child(fields).test_support();
	let scrollable = under_panel_fades(scrollable, &scroll).flex_initial().mx(px(-12.));
	v_flex().w_full().max_h(dialog::body_room(window, cx)).gap(px(14.)).child(scrollable).child(div().w_full().flex_none().child(foot_el)).into_any_element()
}

fn field_block(label: &'static str, control: AnyElement, cx: &App) -> AnyElement {
	let muted = cx.look().tokens.bar.muted;
	v_flex().w_full().gap(px(6.)).child(Words::new(label, Role::Ui, muted).named(DIALOG_PAGE, &format!("lbl-{}", label.to_lowercase().replace([' ', '(', ')'], "-")))).child(control).into_any_element()
}

fn time_section(
	entity: &Entity<DeadlineDialogState>,
	time_state: &Entity<gpui_kit::base::TimeFieldState>,
	time_enabled: bool,
	busy: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	if !time_enabled {
		let e = entity.clone();
		let mut btn = keys::plain(DIALOG_PAGE, "add-time", "Add time", cx);
		if !busy {
			btn = btn.on_click(move |_, window, cx| e.update(cx, |d, cx| d.toggle_time(true, window, cx)));
		}
		return btn.into_any_element();
	}
	let e = entity.clone();
	let mut clear = keys::plain(DIALOG_PAGE, "clear-time", "Clear time", cx);
	if !busy {
		clear = clear.on_click(move |_, window, cx| e.update(cx, |d, cx| d.toggle_time(false, window, cx)));
	}
	h_flex()
		.w_full()
		.items_center()
		.gap(px(8.))
		.child(time_field(DIALOG_PAGE, "time", time_state, None, window, cx))
		.child(clear)
		.into_any_element()
}

fn files_section(entity: &Entity<DeadlineDialogState>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let (files, saved_ids, picked_ids, filter_input, filter_query, busy) = {
		let s = entity.read(cx);
		(s.files.clone(), s.saved.file_ids.clone(), s.draft.file_ids.clone(), s.filter_input.clone(), s.filter_query.clone(), s.busy)
	};
	let shown = dialog_files(&files, &saved_ids);
	if shown.is_empty() {
		return None;
	}
	let listed = filter_dialog_files(&shown, &filter_query);
	let filter_el = (shown.len() >= FILE_FILTER_FROM).then(|| field(DIALOG_PAGE, "file-filter", "Filter files", &filter_input, None, window, cx));
	let rows: Vec<AnyElement> = listed
		.iter()
		.map(|file| {
			let checked = picked_ids.contains(&file.id);
			let (e, fid) = (entity.clone(), file.id.clone());
			let day_note = file_day_label(&file.name);
			file_check_row(file, checked, day_note, busy, move |cx| e.update(cx, |d, cx| d.toggle_file(fid.clone(), cx)), window, cx)
		})
		.collect();
	let scroll = window.use_keyed_state("deadline-dialog:files-scroll", cx, |_, _| ScrollHandle::new()).read(cx).clone();
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let empty_el = listed.is_empty().then(|| Words::new("No file matches.", Role::Ui, bar.muted).named(DIALOG_PAGE, "no-files"));
	let list = v_flex()
		.id(reg("scroll:deadline-dialog-files"))
		.w_full()
		.max_h(px(192.))
		.p(px(4.))
		.gap(px(2.))
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.children(rows)
		.children(empty_el)
		.test_support();
	let list_well = div().w_full().flex_none().p(px(4.)).rounded(tokens.radius.row).bg(bar.card).child(under_tile_fades(list, &scroll, bar.card));
	Some(v_flex().w_full().gap(px(6.)).child(Words::new("Files this covers", Role::Ui, bar.muted).named(DIALOG_PAGE, "lbl-files")).children(filter_el).child(list_well).into_any_element())
}

fn file_check_row(file: &SpaceFile, checked: bool, note: Option<String>, busy: bool, on_toggle: impl Fn(&mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
	let bar = cx.look().tokens.bar;
	let checkbox = bar_check_box(ElementId::Name(format!("check-box:deadline-file:{}", file.id).into()), checked, window, cx);
	let note_el = note.map(|n| Words::new(n, Role::Ui, bar.muted).named(DIALOG_PAGE, &format!("fday-{}", file.id)));
	let mut key = Key::new(ctl(DIALOG_PAGE, &format!("file-{}", file.id)), KeyKind::Bar)
		.role(A11yRole::CheckBox)
		.aria_toggled(if checked { Toggled::True } else { Toggled::False })
		.w_full()
		.h(cx.look().tokens.size.key)
		.px(px(8.))
		.gap(px(8.))
		.child(checkbox)
		.child(div().flex_1().min_w_0().child(Words::new(file.name.clone(), Role::Ui, bar.ink).named(DIALOG_PAGE, &format!("fname-{}", file.id)).cut()))
		.children(note_el);
	if !busy {
		key = key.on_click(move |_, _, cx| on_toggle(cx));
	}
	key.into_any_element()
}

fn done_checkbox(entity: &Entity<DeadlineDialogState>, done: bool, busy: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let bar = cx.look().tokens.bar;
	let checkbox = bar_check_box(ElementId::Name("check-box:deadline-done".into()), done, window, cx);
	let e = entity.clone();
	let mut key = Key::new(ctl(DIALOG_PAGE, "done"), KeyKind::Bar)
		.role(A11yRole::CheckBox)
		.aria_toggled(if done { Toggled::True } else { Toggled::False })
		.h(cx.look().tokens.size.key)
		// The key's unseen padding reaches past the edge, so its box stands on the dialog's left line.
		.px(px(8.))
		.ml(px(-8.))
		.gap(px(8.))
		.child(checkbox)
		.child(Words::new("Done", Role::Ui, bar.ink).named(DIALOG_PAGE, "done"));
	if !busy {
		key = key.on_click(move |_, _, cx| e.update(cx, DeadlineDialogState::toggle_done));
	}
	key.into_any_element()
}

fn dialog_footer(entity: &Entity<DeadlineDialogState>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (asking, saved_name, lost, busy) = {
		let s = entity.read(cx);
		(s.asking, s.saved.name.clone(), s.lost, s.busy)
	};
	match asking {
		Some(DialogAsk::Discard) => {
			let (e_keep, e_go) = (entity.clone(), entity.clone());
			let ask = FootQuestion { page: DIALOG_PAGE, ask: "discard", line: "Discard your changes?".into(), note: None, keep: "Keep editing", go: "Discard", quiet: true, busy };
			let foot = dialog::foot_question(ask, move |_, cx| e_keep.update(cx, DeadlineDialogState::cancel_ask), move |window, cx| e_go.update(cx, |d, cx| d.force_close(window, cx)), window, cx);
			div().w_full().pt(px(8.)).child(foot).into_any_element()
		}
		Some(DialogAsk::Remove) => {
			let line = format!("Remove {saved_name}? This can't be undone.").into();
			let ask = FootQuestion { page: DIALOG_PAGE, ask: "remove", line, note: lost_with_deadline_line(lost).map(Into::into), keep: "Cancel", go: "Remove deadline", quiet: false, busy };
			let (e_keep, e_go) = (entity.clone(), entity.clone());
			let foot = dialog::foot_question(ask, move |_, cx| e_keep.update(cx, DeadlineDialogState::cancel_ask), move |window, cx| e_go.update(cx, |d, cx| d.confirm_remove(window, cx)), window, cx);
			div().w_full().pt(px(8.)).child(foot).into_any_element()
		}
		None => {
			let e = entity.clone();
			let mut remove_btn = keys::plain(DIALOG_PAGE, "remove", "Remove deadline", cx);
			if !busy {
				remove_btn = remove_btn.on_click(move |_, _, cx| e.update(cx, DeadlineDialogState::ask_remove));
			}
			let e_cancel = entity.clone();
			let mut cancel_btn = keys::plain(DIALOG_PAGE, "cancel", dialog::CANCEL, cx).disabled(busy);
			if !busy {
				cancel_btn = cancel_btn.on_click(move |_, window, cx| e_cancel.update(cx, |d, cx| d.request_close(window, cx)));
			}
			let e_save = entity.clone();
			let mut save_btn = keys::main(DIALOG_PAGE, "save", "Save", cx);
			if !busy {
				save_btn = save_btn.on_click(move |_, window, cx| e_save.update(cx, |d, cx| d.save(window, cx)));
			}
			h_flex().w_full().items_center().gap(px(8.)).pt(px(8.)).child(remove_btn).child(div().flex_1()).child(cancel_btn).child(save_btn).into_any_element()
		}
	}
}
