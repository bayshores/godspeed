//! A file's row in the sidebar's `Files` list: a symbol for its kind, its name on one line, which
//! opens it, and its More key with the file's tools, shown on the row under the pointer, the open
//! one and while its menu is open; a right-click opens the same menu. A file being renamed shows
//! its name's field in the row instead.

use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::assets::IconName;
use gpui_kit::{Anchor, Animation, AnimationExt as _, AnyElement, App, ElementId, Entity, FocusHandle, Hsla, MouseButton, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::contracts::space::{is_code_file, is_recording_file, is_transcript_file};

use super::chats_rail::{AFTER_SYMBOL, CHAT_ROW, ROW_SIDE, row_symbol};
use super::files_column::{KeyCallback, PAGE, ROW_PAD};
use crate::derive::one_window::LeftFileRow;
use crate::kit::dialog::{self, AskFirst};
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::menu::{self, MenuItem};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup::{self, OnAction};
use crate::kit::words::{self, Role, TipPlace, Words};
use crate::kit::{ctl, focus, reg};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};
use crate::os::open::file_browser_name;
use crate::pages::space_files::{LinkedFile, SpaceFileTools};
use crate::reading::cite::names_slides;

/// What a file's row is drawn with: its page's name, and whether it is live or on its way out with
/// the space it belongs to, taking no press.
pub(super) struct FileRow<'a> {
	pub(super) page: &'a str,
	pub(super) live: bool,
	pub(super) file: &'a LeftFileRow,
	pub(super) space: &'a SharedString,
	pub(super) tools: &'a Entity<SpaceFileTools>,
	pub(super) spot: Hsla,
	/// How far in its name starts.
	pub(super) left: f32,
	pub(super) selected: bool,
	/// The teacher is reading this file: a wash of the space's color breathes under the row.
	pub(super) reading: bool,
	pub(super) on_open: &'a KeyCallback,
}

pub(super) fn file_row(row: FileRow<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let FileRow { page, live, file, space, tools, spot, left, selected, reading, on_open } = row;
	if live && tools.read(cx).renaming() == Some(&file.id) {
		return rename_row(tools, left, window, cx);
	}
	// The row's keys and its `···`'s, which show the `···` as the pointer over the row does.
	let keys_of = |thing: &str| ElementId::Name(format!("{page}:{thing}-keys-{}", file.id).into());
	let (row_keys, more_keys) = (focus::handle(&keys_of("file"), window, cx), focus::handle(&keys_of("more"), window, cx));
	let tokens = &cx.look().tokens;
	let (file_id, open) = (file.id.clone(), on_open.clone());
	let new_dot = file.is_new.then(|| {
		div()
			.id(reg(&format!("{page}:new-{}", file.id)))
			.flex_none()
			.size(px(NEW_DOT))
			.rounded_full()
			.bg(spot)
			.tooltip(|window, cx| words::tip("New", window, cx))
			.test_support()
	});
	let name = Words::new(file.name.clone(), Role::Ui, tokens.text.one).named(page, &format!("file-{}", file.id)).fades().publish_cut();
	let key = Key::new(ctl(page, &format!("file-{}", file.id)), KeyKind::Row)
		.with_focus(row_keys.clone())
		.list_row()
		.slid(selected)
		.aria_label(if file.is_new { format!("{}, new", file.name).into() } else { file.name.clone() })
		.cut_tip(file.name.clone(), format!("{page}:file-{}", file.id), TipPlace::AboveWithin)
		.flex_1()
		.min_w_0()
		.min_h(px(CHAT_ROW))
		.pl(px(left))
		.pr(px(ROW_SIDE))
		.py(px(ROW_PAD))
		.gap(px(AFTER_SYMBOL))
		.child(row_symbol(file_symbol(&file.name), cx))
		.child(div().flex_1().min_w_0().flex().child(name))
		.children(new_dot)
		.on_click(move |_, window, cx| open(file_id.clone(), window, cx))
		.leaving(!live);
	let (radius, breath) = (tokens.radius.row, cx.look().moves.reading);
	let menu_id = menu_id(file);
	let over = window.use_keyed_state(ElementId::Name(format!("{page}:over-{}", file.id).into()), cx, |_, _| false);
	let keyed = focus::within(&row_keys, window, cx) || focus::within(&more_keys, window, cx);
	let wanted = live && (*over.read(cx) || selected || keyed || popup::is_shown(&menu_id, cx));
	let hover = cx.look().moves.hover;
	let more_shown = motion::to(format!("{page}:more-{}", file.id), if wanted { 1. } else { 0. }, if wanted { hover.enter } else { hover.leave }, Travel::Tone, window, cx);
	// Faded out, it is not drawn, so nothing unseen takes a press or the keys.
	let more = (wanted || more_shown > 0.001).then(|| {
		let more = if live { more_menu(file, space, tools, more_keys, window, cx) } else { more_key(page, file, cx).leaving(true).into_any_element() };
		div().flex_none().opacity(more_shown).child(more)
	});
	let parent = window.current_view();
	let line = h_flex()
		.id(ElementId::Name(format!("{page}:file-line-{}", file.id).into()))
		.w_full()
		.min_w_0()
		.items_start()
		.child(key)
		.children(more)
		.on_hover(move |hovered, _, cx| {
			over.update(cx, |over, _| *over = *hovered);
			cx.notify(parent);
		})
		.when(live, |line| {
			line.on_mouse_down(MouseButton::Right, move |_, window, cx| {
				cx.stop_propagation();
				// The menu is registered while the row's `···` is drawn, which the pointer on the row shows.
				if !popup::open(&menu_id, window, cx) {
					eprintln!("[sidebar file row] a right-click found no menu {menu_id}: the row's More key was not drawn");
				}
			})
		});
	if !reading {
		return line.into_any_element();
	}
	let wash = div().absolute().inset_0().rounded(radius);
	let wash = if cx.reduce_motion() {
		wash.bg(spot.opacity(breath.steady())).into_any_element()
	} else {
		wash.with_animation("sidebar:reading-wash", Animation::new(breath.period).repeat(), move |wash, delta| wash.bg(spot.opacity(breath.at(delta)))).into_any_element()
	};
	div().id(reg(&format!("{page}:reading-{}", file.id))).relative().w_full().child(wash).child(line).test_support().into_any_element()
}

/// How big the dot that marks a file new is.
const NEW_DOT: f32 = 7.;

/// The symbol for a file's kind, read from its name: a recording, captions, slides, code, or
/// pages of text.
fn file_symbol(name: &str) -> IconName {
	if is_recording_file(name) {
		IconName::FilePlay
	} else if is_transcript_file(name) {
		IconName::Captions
	} else if names_slides(name) {
		IconName::Presentation
	} else if is_code_file(name) {
		IconName::FileCode
	} else {
		IconName::FileText
	}
}

/// What the id of every file's tools menu starts with.
const MENU: &str = "file-menu:";

/// What a file's tools menu is registered as, so its More key and a right-click open the same one.
fn menu_id(file: &LeftFileRow) -> SharedString {
	format!("{MENU}{}", file.id).into()
}

/// Whether a file's tools menu is open.
pub(crate) fn menu_open(cx: &App) -> bool {
	popup::any_open(MENU, cx)
}

/// A file row's More key: inside its row, the row's height and a key wide, counted with its row.
fn more_key(page: &str, file: &LeftFileRow, cx: &App) -> Key {
	keys::icon(page, &format!("more-{}", file.id), PixelGlyph::More, "More", cx).list_row().h(px(CHAT_ROW))
}

/// The row's More key and the tools under it. Renaming and the Trash act inside a linked folder,
/// so a file copied into the space has neither.
fn more_menu(file: &LeftFileRow, space: &SharedString, tools: &Entity<SpaceFileTools>, keys: FocusHandle, window: &mut Window, cx: &mut App) -> AnyElement {
	let trigger = more_key(PAGE, file, cx).with_focus(keys);
	let id = menu_id(file);
	let (file, space, tools) = (file.clone(), space.clone(), tools.clone());
	menu::menu_lazy(
		id,
		trigger,
		Anchor::TopRight,
		move |_| {
			let item = |thing: &str, label: SharedString, danger: bool, on_pick: OnAction| MenuItem { id: format!("file-{thing}-{}", file.id).into(), square: None, label, end: None, danger, on_pick };
			let mut items = Vec::with_capacity(6);
			let (t, name) = (tools.clone(), file.name.to_string());
			items.push(item("copy-name", "Copy name".into(), false, Rc::new(move |_, cx| t.update(cx, |tools, cx| tools.copy_name(name.clone(), cx)))));
			let (t, sp, id) = (tools.clone(), space.clone(), file.id.clone());
			items.push(item("copy-path", "Copy full path".into(), false, Rc::new(move |_, cx| t.update(cx, |tools, cx| tools.copy_path(&sp, &id, cx)))));
			// The teacher finds a linked file by its path in the folder, and a copied one by its name.
			let (t, said) = (tools.clone(), if file.linked { file.path.clone() } else { file.name.clone() });
			items.push(item("mention", "Mention in chat".into(), false, Rc::new(move |_, cx| t.update(cx, |tools, cx| tools.mention(&said, cx)))));
			let (t, sp, id) = (tools.clone(), space.clone(), file.id.clone());
			items.push(item("show", format!("Show in {}", file_browser_name()).into(), false, Rc::new(move |_, cx| t.update(cx, |tools, cx| tools.show(&sp, &id, cx)))));
			if file.linked {
				let linked = LinkedFile { space: space.clone(), path: file.path.clone(), name: file.name.clone() };
				let (t, id, renamed) = (tools.clone(), file.id.clone(), linked.clone());
				items.push(item("rename", "Rename".into(), false, Rc::new(move |window, cx| t.update(cx, |tools, cx| tools.start_rename(id.clone(), renamed.clone(), window, cx)))));
				let t = tools.clone();
				items.push(item("trash", "Move to Trash".into(), true, Rc::new(move |window, cx| t.update(cx, |tools, cx| tools.ask_trash(linked.clone(), window, cx)))));
			}
			items
		},
		window,
		cx,
	)
}

/// The row of the file being renamed: its name's field, Save and Cancel.
fn rename_row(tools: &Entity<SpaceFileTools>, left: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let input = tools.read(cx).name_input.clone();
	let (save, cancel) = (tools.clone(), tools.clone());
	let tokens = &cx.look().tokens;
	// On a glass tile the size of Cancel's beside it, so both look like keys.
	let save = Key::new(ctl(PAGE, "rename-save"), KeyKind::Tile)
		.size(tokens.size.key)
		.justify_center()
		.tip("Save")
		.child(PixelIcon::new(PixelGlyph::Check).size(px(12.)).color(tokens.text.one))
		.on_click(move |_, _, cx| save.update(cx, |tools, cx| tools.commit_rename(cx)));
	h_flex()
		.w_full()
		.min_w_0()
		.pl(px(left))
		.gap(px(6.))
		.items_center()
		.child(div().flex_1().min_w_0().child(field(PAGE, "rename", &input, None, window, cx)))
		.child(save)
		.child(keys::close(PAGE, "rename-cancel", cx).tip("Cancel").aria_label("Cancel").on_click(move |_, _, cx| {
			cancel.update(cx, |tools, cx| tools.cancel_rename(cx));
		}))
		.into_any_element()
}

/// The question before a file moves to the Trash, over the window.
pub(crate) fn trash_dialog(tools: &Entity<SpaceFileTools>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if tools.read(cx).trash.as_ref().is_some_and(|ask| ask.open.gone(window, cx)) {
		tools.update(cx, |tools, _| tools.trash = None);
	}
	let ask = tools.update(cx, |tools, _| tools.trash.take())?;
	let (cancel, confirm) = (tools.clone(), tools.clone());
	let drawn = dialog::ask_first(
		&ask.open,
		AskFirst {
			name: "file-trash",
			title: format!("Move {} to Trash?", ask.file.name).into(),
			body: "This file moves to your Trash and leaves this space along with its facts. You can restore it from Trash later.".into(),
			action: "Move to Trash".into(),
			danger: true,
			busy: ask.busy,
			error: ask.error.clone(),
		},
		move |window, cx| cancel.update(cx, |tools, cx| tools.close_trash(window, cx)),
		move |window, cx| confirm.update(cx, |tools, cx| tools.finish_trash(window, cx)),
		window,
		cx,
	);
	tools.update(cx, |tools, _| tools.trash = Some(ask));
	Some(drawn)
}
