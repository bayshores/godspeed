//! The `Made` list of a space's sidebar: the files, mocks and notes the teacher made there.

use gpui_kit::assets::IconName;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px};

use super::chats_rail::{AFTER_SYMBOL, CHAT_ROW, ROW_SIDE, head_height, row_symbol};
use super::files_column::{KeyCallback, ROW_PAD};
use crate::derive::one_window::{MadeItem, MadeKind};
use crate::frame::{Frame, go_to};
use crate::kit::changing::Named;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::words::{Role, TipPlace, Words};
use crate::kit::{ROW_GAP, ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::{Place, SpacePage};

/// What was made: its rows, taking no press while they leave. A file opens with `open_file`, as the
/// Files rows do.
pub(super) fn made_list(named: &Named, items: &[MadeItem], open_file: &KeyCallback, frame: &Entity<Frame>, window: &mut Window, cx: &App) -> AnyElement {
	let page = named.page.as_str();
	let rows: Vec<AnyElement> = items.iter().map(|item| made_row(page, item, open_file, frame, window, cx).leaving(!named.live).into_any_element()).collect();
	v_flex()
		.id(reg(&format!("{page}:made")))
		.w_full()
		.gap(px(ROW_GAP))
		.children(rows)
		.test_support()
		.into_any_element()
}

/// The `Made` head, as high as the heads of Chats and Files, which hold a key.
pub(super) fn made_head(page: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	div().h(px(head_height(tokens))).pl(px(ROW_SIDE)).flex().items_center().child(Words::new("Made", Role::Body, tokens.text.one).named(page, "made-head")).into_any_element()
}

fn made_row(
	page: &str,
	item: &MadeItem,
	open_file: &KeyCallback,
	frame: &Entity<Frame>,
	window: &mut Window,
	cx: &App,
) -> Key {
	let tokens = &cx.look().tokens;
	let icon_name = match &item.kind {
		MadeKind::File { .. } => IconName::FileText,
		MadeKind::Mock { .. } => IconName::CalendarClock,
		MadeKind::Note { .. } => IconName::Pencil,
	};
	let title = Words::new(item.title.clone(), Role::Ui, tokens.text.one).named(page, &format!("made-{}", item.id)).fades().publish_cut();
	let mut key = Key::new(ctl(page, &format!("made-{}", item.id)), KeyKind::Row)
		.list_row()
		.cut_tip(item.title.clone(), format!("{page}:made-{}", item.id), TipPlace::AboveWithin)
		.w_full()
		.min_w_0()
		.min_h(px(CHAT_ROW))
		.px(px(ROW_SIDE))
		.py(px(ROW_PAD))
		.gap(px(AFTER_SYMBOL))
		.child(row_symbol(icon_name, cx))
		.child(div().flex_1().min_w_0().flex().child(title))
		// A file has no count; nothing is drawn for it.
		.when(!item.meta.is_empty(), |key| {
			key.child(div().flex_none().h(tokens.type_.ui.line).flex().items_center().child(Words::new(item.meta.clone(), Role::Count, tokens.text.two).named(page, &format!("made-meta-{}", item.id))))
		});

	match &item.kind {
		MadeKind::File { file_id } => {
			let (fid, open) = (file_id.clone(), open_file.clone());
			key = key.on_click(move |_, window, cx| open(fid.clone(), window, cx));
		}
		MadeKind::Mock { space_id, mock_id } => {
			key = key.on_click(go_to(frame, Place::Mock { space: space_id.clone(), mock: mock_id.clone() }, window));
		}
		MadeKind::Note { space_id, path, obsidian } => {
			let f = frame.clone();
			let sp = space_id.clone();
			let note_path = path.clone();
			let obsidian = *obsidian;
			key = key.on_click(move |_, _, cx| {
				if let Some(p) = &note_path
					&& !p.is_empty()
				{
					f.update(cx, |frame, cx| frame.open_vault_note(p, obsidian, cx));
				} else {
					f.update(cx, |frame, cx| frame.go(Place::Space { id: sp.clone(), page: SpacePage::Graph }, cx));
				}
			});
		}
	}
	key
}
