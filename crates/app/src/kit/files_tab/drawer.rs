//! Global Quick File Tree drawer (`⌘B` / `toggle-file-tree`), hosted in `kit::pane::resizable_pane`
//! and accessible from any page in the frame.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::model::{DRAWER_WIDTH_KEY, confirm_copy};
use super::tree::{TreeCallbacks, TreeViewSpec, file_tree};
use super::tree_model::tree_node_key;
use crate::frame::Frame;
use crate::kit::choice::{ChoiceOption, SelectSpec, select};
use crate::kit::dialog::{self, AskFirst};
use crate::kit::field::field;
use crate::kit::keys;
use crate::kit::pane::{PaneBounds, PaneSpec, resizable_pane};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::pages::file_tree::FileTreeDrawerPage;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::spaces::Space;

const DRAWER_PAGE: &str = "file-drawer";
pub(crate) const DRAWER_BOUNDS: PaneBounds = PaneBounds { initial: 320., min: 260., max: 520. };

/// Rendering inputs for the global Quick File Tree drawer.
pub(crate) struct DrawerSpec<'a> {
	pub(crate) frame: &'a Entity<Frame>,
	pub(crate) drawer: &'a Entity<FileTreeDrawerPage>,
	pub(crate) spaces: &'a [Space],
	pub(crate) place: &'a Place,
	pub(crate) saved_width: Option<f32>,
	pub(crate) takes_page: bool,
}

/// Draws the global Quick File Tree drawer when open: header with Full view + Close, optional
/// space selector, filter field, shared live `file_tree`, and selected-node quick action bar.
pub(crate) fn quick_file_tree_drawer(spec: DrawerSpec<'_>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if !spec.drawer.read(cx).open {
		return None;
	}
	let (space_id, selected, selected_full, filter_input, filter_query) = {
		let state = spec.drawer.read(cx);
		(
			state.space_id.clone(),
			state.browse.selected_node(state.tree.ready()),
			state.selected_full_path(),
			state.filter_input.clone(),
			state.filter_query.clone(),
		)
	};

	let header = drawer_header(spec.drawer, space_id.is_some(), spec.place, cx);
	let space_picker = drawer_space_picker(spec.drawer, spec.spaces, space_id.as_ref(), window, cx);
	let filter_row = space_id.is_some().then(|| drawer_filter_row(spec.drawer, &filter_input, &filter_query, window, cx));
	let body = drawer_body(spec.drawer, space_id.is_some(), selected.as_ref(), window, cx);
	let quick_bar = selected.zip(selected_full).map(|(node, full)| drawer_quick_bar(spec.drawer, &node, full, cx));

	let inner = crate::kit::sheet::sheet(None, cx)
		.id(reg_fills("file-drawer", "quick file tree drawer fills the panel height"))
		.flex()
		.flex_col()
		.size_full()
		.min_h_0()
		.overflow_hidden()
		.child(header)
		.children(space_picker)
		.children(filter_row)
		.child(body)
		.children(quick_bar)
		.test_support();

	if spec.takes_page {
		return Some(inner.into_any_element());
	}
	let width = spec.saved_width.unwrap_or(DRAWER_BOUNDS.initial).clamp(DRAWER_BOUNDS.min, DRAWER_BOUNDS.max);
	let f = spec.frame.clone();
	Some(resizable_pane(
		PaneSpec { page: DRAWER_PAGE, thing: "resize".into(), width, bounds: DRAWER_BOUNDS },
		inner,
		Rc::new(move |next, _, cx| f.update(cx, |frame, cx| frame.set_pane_width(DRAWER_WIDTH_KEY, next, cx))),
		window,
		cx,
	))
}

fn drawer_header(drawer: &Entity<FileTreeDrawerPage>, has_space: bool, place: &Place, cx: &App) -> AnyElement {
	let on_files_tab = matches!(place, Place::Space { page: SpacePage::Files, .. });
	let full_view_btn = (has_space && !on_files_tab).then(|| {
		let d = drawer.clone();
		keys::quiet(DRAWER_PAGE, "full-view", "Full view", cx).h(cx.look().tokens.size.bar_key).on_click(move |_, _, cx| d.update(cx, FileTreeDrawerPage::open_full_files_tab))
	});
	let d_close = drawer.clone();
	let close_btn = keys::icon(DRAWER_PAGE, "close", PixelGlyph::Close, "Close file tree", cx).on_click(move |_, _, cx| d_close.update(cx, FileTreeDrawerPage::close));
	let tokens = &cx.look().tokens;
	h_flex()
		.w_full()
		.flex_none()
		.items_center()
		.gap(px(8.))
		.px(px(12.))
		.py(px(10.))
		.child(PixelIcon::new(PixelGlyph::Tree).color(tokens.text.two))
		.child(div().flex_1().min_w_0().child(Words::new("Files", Role::Section, tokens.text.one).named(DRAWER_PAGE, "title")))
		.children(full_view_btn)
		.child(close_btn)
		.into_any_element()
}

fn drawer_space_picker(drawer: &Entity<FileTreeDrawerPage>, spaces: &[Space], space_id: Option<&SharedString>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if spaces.len() <= 1 {
		return None;
	}
	let picked = space_id.and_then(|id| spaces.iter().position(|s| &s.id == id));
	let ids: Vec<SharedString> = spaces.iter().map(|s| s.id.clone()).collect();
	let options: Vec<ChoiceOption> = spaces.iter().map(|s| ChoiceOption { id: format!("drawer-sp-{}", s.id).into(), label: s.name.clone() }).collect();
	let d = drawer.clone();
	Some(
		div()
			.w_full()
			.flex_none()
			.px(px(12.))
			.pb(px(8.))
			.child(select(
				SelectSpec { id: "drawer-space".into(), page: DRAWER_PAGE, thing: "space".into(), placeholder: "Choose space".into(), options, picked },
				Rc::new(move |idx, _, cx| {
					if let Some(id) = ids.get(idx).cloned() {
						d.update(cx, |drawer, cx| drawer.pick_space(id, cx));
					}
				}),
				window,
				cx,
			))
			.into_any_element(),
	)
}

fn drawer_filter_row(drawer: &Entity<FileTreeDrawerPage>, filter_input: &Entity<gpui_kit::component::input::InputState>, query: &str, window: &mut Window, cx: &mut App) -> AnyElement {
	let clear_btn = (!query.is_empty()).then(|| {
		let d = drawer.clone();
		keys::icon(DRAWER_PAGE, "clear-filter", PixelGlyph::Close, "Clear filter", cx).on_click(move |_, window, cx| d.update(cx, |drawer, cx| drawer.clear_filter(window, cx)))
	});
	h_flex()
		.w_full()
		.flex_none()
		.px(px(12.))
		.pb(px(8.))
		.gap(px(6.))
		.items_center()
		.child(div().flex_1().min_w_0().child(field(DRAWER_PAGE, "filter", filter_input, None, window, cx)))
		.children(clear_btn)
		.into_any_element()
}

fn drawer_body(drawer: &Entity<FileTreeDrawerPage>, has_space: bool, selected: Option<&crate::records::files::TreeNode>, window: &mut Window, cx: &mut App) -> AnyElement {
	if !has_space {
		let text_two = cx.look().tokens.text.two;
		return div()
			.flex_1()
			.px(px(12.))
			.py(px(8.))
			.child(Words::new("Create a space to browse its files here.", Role::Ui, text_two).named(DRAWER_PAGE, "no-space").wraps())
			.into_any_element();
	}
	let (tree_read, expanded, filter_query, creating_in, renaming, edit_input, error, busy) = {
		let state = drawer.read(cx);
		(
			state.tree.clone(),
			state.browse.expanded.clone(),
			state.filter_query.clone(),
			state.browse.creating_in.clone(),
			state.browse.renaming.clone(),
			state.edit_input.clone(),
			state.error.clone(),
			state.busy,
		)
	};
	match &tree_read {
		Read::Waiting { .. } => div().flex_1().px(px(12.)).py(px(8.)).child(Words::new("Loading files...", Role::Ui, cx.look().tokens.text.two).named(DRAWER_PAGE, "loading")).into_any_element(),
		Read::Failed(why) => div().flex_1().px(px(12.)).py(px(8.)).child(Words::new(why.clone(), Role::Ui, cx.look().tokens.status.wrong).named(DRAWER_PAGE, "failed").wraps()).into_any_element(),
		Read::Ready(tree) => {
			let selected_key = selected.map(tree_node_key);
			let cb = drawer_tree_callbacks(drawer);
			div()
				.flex_1()
				.min_h_0()
				.px(px(8.))
				.flex()
				.flex_col()
				.child(file_tree(
					TreeViewSpec {
						page: DRAWER_PAGE,
						tree,
						selected_key,
						expanded: &expanded,
						filter_query: &filter_query,
						creating_in: creating_in.as_ref(),
						renaming: renaming.as_ref(),
						edit_input: &edit_input,
						error: error.as_ref(),
						busy,
					},
					cb,
					window,
					cx,
				))
				.into_any_element()
		}
	}
}

fn drawer_quick_bar(drawer: &Entity<FileTreeDrawerPage>, node: &crate::records::files::TreeNode, full: String, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (d1, d2, d3, d4) = (drawer.clone(), drawer.clone(), drawer.clone(), drawer.clone());
	let (name, rel, f_copy, f_open) = (node.name().to_owned(), node.rel_path().to_owned(), full.clone(), full);
	let rel_display = rel.clone();
	v_flex()
		.id(reg("file-drawer:quick-bar"))
		.w_full()
		.flex_none()
		.p(px(12.))
		.gap(px(8.))
		.bg(tokens.surface.page)
		.border_t_1()
		.border_color(tokens.surface.border)
		.child(Words::new(rel_display, Role::Ui, tokens.text.one).named(DRAWER_PAGE, "sel-path").cut())
		.child(
			h_flex()
				.w_full()
				.flex_wrap()
				.gap(px(6.))
				.child(keys::plain(DRAWER_PAGE, "copy-name", "Name", cx).h(px(26.)).on_click(move |_, _, cx| {
					let frame = d1.read(cx).frame.clone();
					crate::pages::files_state::copy_with_notice(&frame, name.clone(), "Copied name", cx);
				}))
				.child(keys::plain(DRAWER_PAGE, "copy-path", "Path", cx).h(px(26.)).on_click(move |_, _, cx| {
					let frame = d2.read(cx).frame.clone();
					crate::pages::files_state::copy_with_notice(&frame, f_copy.clone(), "Copied path", cx);
				}))
				.child(keys::plain(DRAWER_PAGE, "mention", "Mention", cx).h(px(26.)).on_click(move |_, _, cx| {
					let frame = d3.read(cx).frame.clone();
					crate::pages::files_state::mention_in_chat(&frame, &rel, cx);
				}))
				.child(keys::plain(DRAWER_PAGE, "open", "Open", cx).h(px(26.)).on_click(move |_, _, cx| {
					d4.update(cx, |d, cx| {
						if crate::pages::files_state::launch_or_report(&f_open, false, &mut d.error) {
							cx.notify();
						}
					});
				})),
		)
		.test_support()
		.into_any_element()
}

/// Modal confirmation dialog for Trash actions started from the Quick File Tree drawer.
pub(crate) fn drawer_confirm_dialog(drawer: &Entity<FileTreeDrawerPage>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let gone = drawer.read(cx).browse.confirm.as_ref().is_some_and(|m| m.open.gone(window, cx));
	if gone {
		drawer.update(cx, |d, _| d.browse.confirm = None);
		return None;
	}
	let modal = drawer.update(cx, |d, _| d.browse.confirm.take())?;
	let empty = std::collections::HashMap::new();
	let copy = confirm_copy(&modal.change, "this space", &[], &empty);
	let (d_cancel, d_confirm) = (drawer.clone(), drawer.clone());
	let rendered = dialog::ask_first(
		&modal.open,
		AskFirst { name: "drawer-confirm", title: copy.title, body: copy.body, action: copy.action, danger: copy.danger, busy: modal.busy, error: modal.error.clone() },
		move |window, cx| {
			d_cancel.update(cx, |d, cx| {
				d.browse.close_confirm(window, cx);
				cx.notify();
			});
		},
		move |window, cx| d_confirm.update(cx, |d, cx| d.finish_confirm(window, cx)),
		window,
		cx,
	);
	drawer.update(cx, |d, _| d.browse.confirm = Some(modal));
	Some(rendered)
}

fn drawer_tree_callbacks(drawer: &Entity<FileTreeDrawerPage>) -> TreeCallbacks {
	let (d1, d2, d3, d4, d5, d6, d7, d8, d9, d10, d11) = (
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
	);
	TreeCallbacks {
		on_select: Rc::new(move |node, _, cx| d1.update(cx, |d, cx| d.select_node(node, cx))),
		on_toggle_dir: Rc::new(move |rel, _, cx| {
			d2.update(cx, |d, cx| {
				d.browse.toggle_dir(rel);
				cx.notify();
			});
		}),
		on_toggle_all: Rc::new(move |_, cx| {
			d3.update(cx, |d, cx| {
				d.browse.toggle_all_dirs(d.tree.ready());
				cx.notify();
			});
		}),
		on_start_new_folder: Rc::new(move |parent, window, cx| d4.update(cx, |d, cx| d.start_new_folder(parent, window, cx))),
		on_start_rename: Rc::new(move |rel, cur, window, cx| d5.update(cx, |d, cx| d.start_rename(rel, &cur, window, cx))),
		on_commit_edit: Rc::new(move |_, cx| d6.update(cx, FileTreeDrawerPage::commit_edit)),
		on_cancel_edit: Rc::new(move |_, cx| {
			d7.update(cx, |d, cx| {
				d.browse.cancel_edit();
				cx.notify();
			});
		}),
		on_copy: Rc::new(move |text, label, _, cx| {
			let frame = d8.read(cx).frame.clone();
			crate::pages::files_state::copy_with_notice(&frame, text, label, cx);
		}),
		on_mention: Rc::new(move |rel, _, cx| {
			let frame = d9.read(cx).frame.clone();
			crate::pages::files_state::mention_in_chat(&frame, &rel, cx);
		}),
		on_open: Rc::new(move |path, reveal, _, cx| {
			d10.update(cx, |d, cx| {
				if crate::pages::files_state::launch_or_report(&path, reveal, &mut d.error) {
					cx.notify();
				}
			});
		}),
		on_trash: Rc::new(move |node, window, cx| d11.update(cx, |d, cx| d.ask_trash(&node, window, cx))),
		on_drop_files: None,
		on_move_kind: None,
		on_remove_copied: None,
	}
}
