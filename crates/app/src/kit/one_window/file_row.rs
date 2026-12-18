//! A file's row in the sidebar's `Files` list: its name, which opens it, and its More key with
//! the file's tools. A file being renamed shows its name's field in the row instead.

use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, Animation, AnimationExt as _, AnyElement, App, Entity, Hsla, SharedString, TestSupportExt as _, Window, div, px};

use super::chats_rail::{CHAT_ROW, ROW_SIDE};
use super::files_column::{KeyCallback, PAGE};
use crate::derive::one_window::LeftFileRow;
use crate::kit::dialog::{self, AskFirst};
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::menu::{self, MenuItem};
use crate::kit::pixel_icon::PixelGlyph;
use crate::kit::popup::OnAction;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::os::open::file_browser_name;
use crate::pages::space_files::{LinkedFile, SpaceFileTools};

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
	let tokens = &cx.look().tokens;
	let (file_id, open) = (file.id.clone(), on_open.clone());
	let new_badge = file.is_new.then(|| {
		div()
			.flex_none()
			.h(px(22.))
			.px(px(6.))
			.rounded(tokens.radius.mark_key)
			.bg(tokens.surface.highlight)
			.flex()
			.items_center()
			.child(Words::new("New", Role::Small, tokens.text.max).named(page, &format!("new-{}", file.id)))
	});
	let key = Key::new(ctl(page, &format!("file-{}", file.id)), KeyKind::Row)
		.list_row()
		.slid(selected)
		.flex_1()
		.min_w_0()
		.items_start()
		.min_h(px(CHAT_ROW))
		.pl(px(left))
		.pr(px(ROW_SIDE))
		.py(px(5.))
		.gap(px(8.))
		.child(div().flex_1().min_w_0().child(Words::new(file.name.clone(), Role::Ui, tokens.text.one).named(page, &format!("file-{}", file.id)).clamped(2)))
		.children(new_badge)
		.on_click(move |_, window, cx| open(file_id.clone(), window, cx))
		.leaving(!live);
	let (radius, breath) = (tokens.radius.row, cx.look().moves.reading);
	let more = if live { more_menu(file, space, tools, window, cx) } else { more_key(page, file, cx).leaving(true).into_any_element() };
	let line = h_flex().w_full().min_w_0().items_start().child(key).child(more);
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

/// A file row's More key: inside its row, the row's height and a key wide, counted with its row.
fn more_key(page: &str, file: &LeftFileRow, cx: &App) -> Key {
	keys::icon(page, &format!("more-{}", file.id), PixelGlyph::More, "More", cx).list_row().h(px(CHAT_ROW))
}

/// The row's More key and the tools under it. Renaming and the Trash act inside a linked folder,
/// so a file copied into the space has neither.
fn more_menu(file: &LeftFileRow, space: &SharedString, tools: &Entity<SpaceFileTools>, window: &mut Window, cx: &mut App) -> AnyElement {
	let trigger = more_key(PAGE, file, cx);
	let (file, space, tools) = (file.clone(), space.clone(), tools.clone());
	menu::menu_lazy(
		SharedString::from(format!("file-menu:{}", file.id)),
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
	h_flex()
		.w_full()
		.min_w_0()
		.pl(px(left))
		.gap(px(6.))
		.items_center()
		.child(div().flex_1().min_w_0().child(field(PAGE, "rename", &input, None, window, cx)))
		.child(keys::icon(PAGE, "rename-save", PixelGlyph::Check, "Save", cx).on_click(move |_, _, cx| save.update(cx, |tools, cx| tools.commit_rename(cx))))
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
