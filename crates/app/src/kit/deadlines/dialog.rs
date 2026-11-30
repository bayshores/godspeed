//! Quiet Add / Edit deadline modal built on `kit::dialog::draw`, `kit::choice::segmented`,
//! `kit::field::field`, and `kit::date::{date_field, time_field}`.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::spaces::file_state::FileKind;

use super::model::{FILE_FILTER_FROM, KIND_OPTIONS, file_day_label, filter_dialog_files, mocks_removed_line};
use crate::kit::choice::{ChoiceOption, segmented};
use crate::kit::date::{date_field, time_field};
use crate::kit::dialog::{self, Card};
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::deadline_dialog_state::{DeadlineDialogState, DialogAsk};
use crate::records::files::SpaceFile;

const DIALOG_PAGE: &str = "deadline-dialog";
const DIALOG_WIDTH: f32 = 520.;

/// Draws the Add / Edit deadline modal when present, returning `None` once its close animation ends.
pub(crate) fn deadline_dialog_overlay(slot: &mut Option<Entity<DeadlineDialogState>>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let entity = slot.as_ref()?.clone();
	if entity.read(cx).open.as_ref().is_none_or(|open| open.gone(window, cx)) {
		*slot = None;
		return None;
	}
	let is_edit = entity.read(cx).saved.is_some();
	let title: SharedString = if is_edit { "Edit deadline" } else { "Add a deadline" }.into();
	let width = dialog::width(px(DIALOG_WIDTH), window, cx);
	let body = dialog_body(&entity, window, cx);
	let open = entity.update(cx, |d, _| d.open.take())?;
	let e_close = entity.clone();
	let rendered = dialog::draw(
		&open,
		Card { name: DIALOG_PAGE, title, width, body },
		move |window, cx| e_close.update(cx, |d, cx| d.request_close(window, cx)),
		window,
		cx,
	);
	entity.update(cx, |d, _| d.open = Some(open));
	Some(rendered)
}

fn dialog_body(entity: &Entity<DeadlineDialogState>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (kind, name_input, date_picker, time_state, time_enabled, busy, error, is_edit, done) = {
		let s = entity.read(cx);
		(s.draft.kind.clone(), s.name_input.clone(), s.date_picker.clone(), s.time_state.clone(), s.time_enabled, s.busy, s.error.clone(), s.saved.is_some(), s.draft.done)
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
	let name_el = field(DIALOG_PAGE, "name", &name_input, None, window, cx);
	let date_el = date_field(DIALOG_PAGE, "date", &date_picker, "Pick a date", None, window, cx);
	let time_row = time_section(entity, &time_state, time_enabled, busy, window, cx);
	let files_el = files_section(entity, window, cx);
	let done_el = is_edit.then(|| done_checkbox(entity, done, busy, cx));
	let foot_el = dialog_footer(entity, cx);
	let tokens = &cx.look().tokens;
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named(DIALOG_PAGE, "error").wraps());

	let max_body_h = (window.viewport_size().height - px(180.)).max(px(220.));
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
		.children(done_el)
		.children(err_el);
	let scrollable = div()
		.id(reg("scroll:deadline-dialog"))
		.w_full()
		.max_h(max_body_h)
		.overflow_y_scroll()
		.child(fields)
		.test_support();
	v_flex().w_full().gap(px(14.)).child(scrollable).child(foot_el).into_any_element()
}

fn field_block(label: &'static str, control: AnyElement, cx: &App) -> AnyElement {
	let text_two = cx.look().tokens.text.two;
	v_flex().w_full().gap(px(6.)).child(Words::new(label, Role::Ui, text_two).named(DIALOG_PAGE, &format!("lbl-{}", label.to_lowercase().replace([' ', '(', ')'], "-")))).child(control).into_any_element()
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
	let mut clear = keys::quiet(DIALOG_PAGE, "clear-time", "Clear time", cx);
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
	let (files, picked_ids, filter_input, filter_query, busy) = {
		let s = entity.read(cx);
		(s.files.clone(), s.draft.file_ids.clone(), s.filter_input.clone(), s.filter_query.clone(), s.busy)
	};
	let shown: Vec<&SpaceFile> = files.iter().filter(|f| f.kind == FileKind::Study || picked_ids.contains(&f.id)).collect();
	if shown.is_empty() {
		return None;
	}
	let listed = filter_dialog_files(&shown, &filter_query);
	let filter_el = (shown.len() >= FILE_FILTER_FROM).then(|| field(DIALOG_PAGE, "file-filter", &filter_input, None, window, cx));
	let rows: Vec<AnyElement> = listed
		.iter()
		.map(|file| {
			let checked = picked_ids.contains(&file.id);
			let (e, fid) = (entity.clone(), file.id.clone());
			let day_note = file_day_label(&file.name);
			file_check_row(file, checked, day_note, busy, move |cx| e.update(cx, |d, cx| d.toggle_file(fid.clone(), cx)), cx)
		})
		.collect();
	let tokens = &cx.look().tokens;
	let empty_el = listed.is_empty().then(|| Words::new("No file matches.", Role::Ui, tokens.text.two).named(DIALOG_PAGE, "no-files"));
	let list_well = v_flex()
		.id(reg("deadline-dialog:files"))
		.w_full()
		.max_h(px(200.))
		.p(px(8.))
		.gap(px(2.))
		.rounded(tokens.radius.row)
		.bg(tokens.surface.hover)
		.overflow_y_scroll()
		.children(rows)
		.children(empty_el)
		.test_support();
	Some(v_flex().w_full().gap(px(6.)).child(Words::new("Files this covers", Role::Ui, tokens.text.two).named(DIALOG_PAGE, "lbl-files")).children(filter_el).child(list_well).into_any_element())
}

fn file_check_row(file: &SpaceFile, checked: bool, note: Option<String>, busy: bool, on_toggle: impl Fn(&mut App) + 'static, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let box_bg = if checked { tokens.text.one } else { tokens.surface.track };
	let mark = checked.then(|| Icon::new(IconName::Check).size(px(11.)).text_color(tokens.text.on_main));
	let checkbox = div().size(px(16.)).flex_none().rounded(px(4.)).bg(box_bg).flex().items_center().justify_center().children(mark);
	let note_el = note.map(|n| Words::new(n, Role::Ui, tokens.text.three).named(DIALOG_PAGE, &format!("fday-{}", file.id)));
	let mut key = Key::new(ctl(DIALOG_PAGE, &format!("file-{}", file.id)), KeyKind::Flat)
		.w_full()
		.h(px(32.))
		.px(px(8.))
		.gap(px(8.))
		.child(checkbox)
		.child(div().flex_1().min_w_0().child(Words::new(file.name.clone(), Role::Ui, tokens.text.one).named(DIALOG_PAGE, &format!("fname-{}", file.id)).cut()))
		.children(note_el);
	if !busy {
		key = key.on_click(move |_, _, cx| on_toggle(cx));
	}
	key.into_any_element()
}

fn done_checkbox(entity: &Entity<DeadlineDialogState>, done: bool, busy: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let box_bg = if done { tokens.text.one } else { tokens.surface.track };
	let mark = done.then(|| Icon::new(IconName::Check).size(px(11.)).text_color(tokens.text.on_main));
	let checkbox = div().size(px(16.)).flex_none().rounded(px(4.)).bg(box_bg).flex().items_center().justify_center().children(mark);
	let e = entity.clone();
	let mut key = Key::new(ctl(DIALOG_PAGE, "done"), KeyKind::Flat).h(px(32.)).px(px(6.)).gap(px(8.)).child(checkbox).child(Words::new("Done", Role::Ui, tokens.text.one).named(DIALOG_PAGE, "done"));
	if !busy {
		key = key.on_click(move |_, _, cx| e.update(cx, DeadlineDialogState::toggle_done));
	}
	key.into_any_element()
}

fn dialog_footer(entity: &Entity<DeadlineDialogState>, cx: &App) -> AnyElement {
	let (asking, saved_name, mock_count, busy) = {
		let s = entity.read(cx);
		(s.asking, s.saved.as_ref().map(|d| d.name.clone()), s.mock_count, s.busy)
	};
	let tokens = &cx.look().tokens;
	match asking {
		Some(DialogAsk::Discard) => {
			let (e_keep, e_go) = (entity.clone(), entity.clone());
			let mut keep = keys::plain(DIALOG_PAGE, "discard-keep", "Keep editing", cx);
			let mut go = keys::quiet(DIALOG_PAGE, "discard-go", "Discard", cx);
			if !busy {
				keep = keep.on_click(move |_, _, cx| e_keep.update(cx, DeadlineDialogState::cancel_ask));
				go = go.on_click(move |_, window, cx| e_go.update(cx, |d, cx| d.force_close(window, cx)));
			}
			h_flex()
				.id(reg("deadline-dialog:discard"))
				.w_full()
				.flex_wrap()
				.items_center()
				.gap(px(8.))
				.pt(px(8.))
				.child(div().flex_1().min_w(px(160.)).child(Words::new("Discard your changes?", Role::Ui, tokens.text.one).named(DIALOG_PAGE, "discard-line")))
				.child(keep)
				.child(go)
				.test_support()
				.into_any_element()
		}
		Some(DialogAsk::Remove) => {
			let name = saved_name.unwrap_or_else(|| "this deadline".into());
			let note = mocks_removed_line(mock_count).map(|line| Words::new(line, Role::Ui, tokens.text.two).named(DIALOG_PAGE, "remove-mocks").wraps());
			let (e_keep, e_go) = (entity.clone(), entity.clone());
			let mut cancel = keys::plain(DIALOG_PAGE, "remove-cancel", "Cancel", cx);
			let mut confirm = keys::danger(DIALOG_PAGE, "remove-confirm", "Remove deadline", cx);
			if !busy {
				cancel = cancel.on_click(move |_, _, cx| e_keep.update(cx, DeadlineDialogState::cancel_ask));
				confirm = confirm.on_click(move |_, window, cx| e_go.update(cx, |d, cx| d.confirm_remove(window, cx)));
			}
			v_flex()
				.id(reg("deadline-dialog:remove"))
				.w_full()
				.gap(px(8.))
				.pt(px(8.))
				.child(Words::new(format!("Remove {name}? This can't be undone."), Role::Ui, tokens.text.one).named(DIALOG_PAGE, "remove-line").wraps())
				.children(note)
				.child(h_flex().w_full().justify_end().gap(px(8.)).child(cancel).child(confirm))
				.test_support()
				.into_any_element()
		}
		None => {
			let remove_btn = saved_name.is_some().then(|| {
				let e = entity.clone();
				let mut btn = keys::quiet(DIALOG_PAGE, "remove", "Remove deadline", cx);
				if !busy {
					btn = btn.on_click(move |_, _, cx| e.update(cx, DeadlineDialogState::ask_remove));
				}
				btn
			});
			let save_label = if saved_name.is_some() { "Save" } else { "Add deadline" };
			let e_save = entity.clone();
			let mut save_btn = keys::main(DIALOG_PAGE, "save", save_label, cx);
			if !busy {
				save_btn = save_btn.on_click(move |_, window, cx| e_save.update(cx, |d, cx| d.save(window, cx)));
			}
			h_flex().w_full().items_center().gap(px(8.)).pt(px(8.)).children(remove_btn).child(div().flex_1()).child(save_btn).into_any_element()
		}
	}
}
