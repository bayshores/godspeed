//! Lazy "More" action menu for a space file row.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, SharedString, Window};
use gs_core::spaces::file_state::FileKind;

use super::model::{FileConfirm, can_build_facts, can_remove, can_retry, file_browser_name, kind_title};
use super::rows::PAGE;
use crate::kit::keys;
use crate::kit::menu::{self, MenuItem};
use crate::kit::pixel_icon::PixelGlyph;
use crate::pages::files::FilesPage;
use crate::records::files::{FileOrigin, SpaceFile};

fn row_menu_item(id: String, label: impl Into<SharedString>, danger: bool, on_pick: impl Fn(&mut Window, &mut App) + 'static) -> MenuItem {
	MenuItem { id: id.into(), square: None, label: label.into(), end: None, danger, on_pick: Rc::new(on_pick) }
}

pub(super) fn row_more_menu(page: &Entity<FilesPage>, file: &SpaceFile, pfx: &str, disabled: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let trigger = keys::icon(PAGE, &format!("{pfx}more-{}", file.id), PixelGlyph::More, "More", cx).when(disabled, |el| el.opacity(0.4));
	let other = if file.kind == FileKind::Study { FileKind::Info } else { FileKind::Study };
	let show_build = can_build_facts(file);
	let show_retry = can_retry(file);
	let show_remove = can_remove(file);
	let page = page.clone();
	let file_id = file.id.clone();
	let file_name = file.name.clone();
	let mention_rel = if file.origin == FileOrigin::Linked { file.path.clone() } else { file.name.clone() };
	let pfx_owned = pfx.to_owned();
	menu::menu_lazy(
		SharedString::from(format!("file-row:{pfx}{}", file.id)),
		trigger,
		Anchor::TopRight,
		move || {
			let mut items = Vec::with_capacity(8);
			if show_build {
				let (p, id) = (page.clone(), file_id.clone());
				items.push(row_menu_item(format!("{pfx_owned}build-{file_id}"), "Build facts", false, move |_, cx| p.update(cx, |p, cx| p.build_facts(id.clone(), cx))));
			}
			{
				let (p, id) = (page.clone(), file_id.clone());
				items.push(row_menu_item(format!("{pfx_owned}move-{file_id}"), format!("Move to {}", kind_title(other)), false, move |window, cx| {
					if let Some(f) = p.read(cx).file_by_id(&id) {
						p.update(cx, |p, cx| p.set_kind(f, other, window, cx));
					}
				}));
			}
			if show_retry {
				let (p, id) = (page.clone(), file_id.clone());
				items.push(row_menu_item(format!("{pfx_owned}retry-{file_id}"), "Retry", false, move |_, cx| p.update(cx, |p, cx| p.retry_file(id.clone(), cx))));
			}
			{
				let (p, name) = (page.clone(), file_name.to_string());
				items.push(row_menu_item(format!("{pfx_owned}copy-name-{file_id}"), "Copy file name", false, move |_, cx| {
					let frame = p.read(cx).frame.clone();
					crate::pages::files_state::copy_with_notice(&frame, name.clone(), "Copied file name", cx);
				}));
			}
			{
				let (p, id) = (page.clone(), file_id.clone());
				items.push(row_menu_item(format!("{pfx_owned}copy-path-{file_id}"), "Copy path", false, move |_, cx| {
					if let Some(f) = p.read(cx).file_by_id(&id) {
						p.update(cx, |p, cx| p.copy_file_path(&f, cx));
					}
				}));
			}
			{
				let (p, rel) = (page.clone(), mention_rel.to_string());
				items.push(row_menu_item(format!("{pfx_owned}mention-{file_id}"), "Mention in chat", false, move |_, cx| {
					let frame = p.read(cx).frame.clone();
					crate::pages::files_state::mention_in_chat(&frame, &rel, cx);
				}));
			}
			{
				let (p, id) = (page.clone(), file_id.clone());
				items.push(row_menu_item(format!("{pfx_owned}show-{file_id}"), format!("Show in {}", file_browser_name()), false, move |_, cx| {
					p.update(cx, |p, cx| p.reveal_space_file(&id, cx));
				}));
			}
			if show_remove {
				let (p, id) = (page, file_id.clone());
				items.push(row_menu_item(format!("{pfx_owned}remove-{file_id}"), "Remove", true, move |window, cx| {
					if let Some(f) = p.read(cx).file_by_id(&id) {
						p.update(cx, |p, cx| p.ask_confirm(FileConfirm::Remove(f), window, cx));
					}
				}));
			}
			items
		},
		window,
		cx,
	)
}
