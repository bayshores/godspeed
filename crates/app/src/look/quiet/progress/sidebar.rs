//! The lists of a space's sidebar, built from the space's model: what each key in them does.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, Window, div};

use crate::kit::one_window::chats_rail::{clear_find, toggle_all_chats};
use crate::kit::one_window::files_column::{self, SidebarListsSpec};
use crate::look::compose::SidebarParts;
use crate::pages::{Place, SpacePage};

/// The sidebar's lists for its space: Find, `Space overview`, the chats, the files and what was
/// made. Nothing while the space's lists are not read; the page says so.
pub(crate) fn sidebar_lists(sidebar: &SidebarParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let model = &sidebar.model;
	let Some(shown) = model.shown.ready() else {
		return div().into_any_element();
	};
	model.page.update(cx, |page, cx| page.flush_pending_find_clear(window, cx));
	let space = model.space.id.clone();

	let (frame, id) = (model.frame.clone(), space.clone());
	let on_overview = Rc::new(move |_: &mut Window, cx: &mut App| frame.update(cx, |frame, cx| frame.go(Place::Space { id: id.clone(), page: SpacePage::Progress }, cx)));
	let (frame, id) = (model.frame.clone(), space.clone());
	let on_new_chat = Rc::new(move |window: &mut Window, cx: &mut App| frame.update(cx, |frame, cx| frame.go_new_chat(id.clone(), true, window, cx)));
	let page = model.page.clone();
	let on_clear_find = Rc::new(move |window: &mut Window, cx: &mut App| {
		page.update(cx, |page, cx| {
			clear_find(&mut page.find_query, &page.find, window, cx);
			cx.notify();
		});
	});
	let (frame, id) = (model.frame.clone(), space.clone());
	let on_open_chat = Rc::new(move |chat_id: SharedString, _: &mut Window, cx: &mut App| frame.update(cx, |frame, cx| frame.open_sidebar_chat(id.clone(), chat_id, cx)));
	let (frame, id) = (model.frame.clone(), space.clone());
	let on_add_files = Rc::new(move |_: &mut Window, cx: &mut App| frame.update(cx, |frame, cx| frame.add_files_to_space(id.clone(), cx)));
	let (frame, id) = (model.frame.clone(), space.clone());
	let on_drop_paths = Rc::new(move |paths, cx: &mut App| frame.update(cx, |frame, cx| frame.drop_paths_into_space(id.clone(), paths, cx)));
	let page = model.page.clone();
	let on_toggle_group = Rc::new(move |key: SharedString, _: &mut Window, cx: &mut App| page.update(cx, |page, cx| page.toggle_file_group(key, cx)));
	let (frame, id) = (model.frame.clone(), space);
	let on_open_file = Rc::new(move |file_id: SharedString, window: &mut Window, cx: &mut App| {
		frame.update(cx, |frame, cx| frame.open_sidebar_file(id.clone(), file_id, window, cx));
	});

	files_column::sidebar_lists(
		SidebarListsSpec {
			space: &model.space.id,
			space_color: model.space.color_index,
			active_chat_id: sidebar.chat.as_ref(),
			chats: &shown.left_chats,
			total_chats: shown.total_space_chats,
			chats_expanded: model.earlier_expanded,
			chats_expanded_at: model.earlier_expanded_at,
			find_input: &model.find_input,
			find_query: &model.find_query,
			files_view: &shown.left_files,
			selected_file_id: model.open_right_file.as_ref().map(|file| file.file_id.as_ref()),
			reading_file_id: sidebar.reading_file.as_ref(),
			collapsed: &model.files_collapsed,
			file_tools: &sidebar.file_tools,
			made: &shown.made,
			scroll: &model.files_scroll,
			frame: &model.frame,
			on_overview,
			on_new_chat,
			on_clear_find,
			on_open_chat,
			on_toggle_all_chats: toggle_all_chats(&model.page, |page| &mut page.earlier),
			on_add_files,
			on_drop_paths,
			on_toggle_group,
			on_open_file,
		},
		window,
		cx,
	)
}
