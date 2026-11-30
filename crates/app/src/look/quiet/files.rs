//! Quiet's Space Files tab (`Place::Space { page: SpacePage::Files }` and `Place::NoSpace(SpacePage::Files)`):
//! - Top toolbar: Find field, Groups / Folders view toggle, Linked folder popover (or Link a folder),
//!   and Add files button.
//! - Summary header: file count, study/info breakdown, new/removed notes, live linked-folder status,
//!   Show shortcuts in Finder, and Pick files to study.
//! - Groups mode: 2-column wide layout (Recent changes in the side column, collapsible file groups
//!   in the main column), empty state, and empty-Find "Search inside files" calling `gs_services`.
//! - Folders mode: resizable split view with live `FileTree` on the left and `FileInspector` +
//!   inline preview (Markdown, text/code, PDF) on the right, stacking cleanly on narrow rooms.
//! - Full-page OS file drop zone (`kit::files_in::drop_zone`) and sticky `PickedBar` at foot.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, SharedString, TestSupportExt as _, Window, div, px};

use crate::frame::Frame;
use crate::kit::choice::{ChoiceOption, segmented};
use crate::kit::field::field;
use crate::kit::files_in::{DropSpec, drop_zone};
use crate::kit::files_tab::cards::{folder_status_row, link_folder_field, linked_folder_button, picked_bar, recent_changes_card, search_inside_card, waiting_files_card};
use crate::kit::files_tab::model::{
	FilesViewMode, SPLIT_WIDTH_KEY, ask_inside_line, file_browser_name, files_summary, grouped_and_filtered, new_since, recent_changes, removed_lately,
};
use crate::kit::files_tab::preview::{file_inspector, page_tree_callbacks};
use crate::kit::files_tab::rows::{PAGE, RowContext, file_group_card};
use crate::kit::files_tab::tree::{TreeViewSpec, file_tree};
use crate::kit::files_tab::tree_model::tree_node_key;
use crate::kit::keys;
use crate::kit::pane::{PaneBounds, PaneSpec, resizable_pane};
use crate::kit::placeholder::block;
use crate::kit::words::{Role, Words};
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::pages::files::FilesPage;
use crate::pages::files_state::{copy_with_notice, launch_or_report};
use crate::records::Read;
use crate::records::files::{SearchFilesResult, SpaceFilesData, SpaceTreeData};

const SPLIT_BOUNDS: PaneBounds = PaneBounds { initial: 320., min: 240., max: 520. };

/// Everything needed to draw the Files tab for a room.
pub(crate) struct FilesModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<FilesPage>,
	pub(crate) space_id: Option<SharedString>,
	pub(crate) color_index: usize,
	pub(crate) teacher: SharedString,
	pub(crate) now_ms: i64,
	pub(crate) split_width: Option<f32>,
}

struct PageSnapshot {
	tree_read: Read<SpaceTreeData>,
	view_mode: FilesViewMode,
	find_input: Entity<InputState>,
	find_query: String,
	collapsed: HashSet<SharedString>,
	show_all_recent: bool,
	linking: bool,
	search_inside: Option<Read<SearchFilesResult>>,
	busy: bool,
	error: Option<SharedString>,
	boxes: bool,
}

/// Renders the Space Files tab (or No-space Files prompt when `model.space_id` is `None`).
pub(crate) fn files(model: &FilesModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let side = cx.look().tokens.space.page_side.at(room.width);
	if model.space_id.is_none() {
		let text_two = cx.look().tokens.text.two;
		return v_flex()
			.id(reg_fills(&format!("files:no-space:{}", room.width.name()), "centers the pick-a-space message"))
			.size_full()
			.p(side)
			.child(Words::new("Pick a space to see its files.", Role::Body, text_two).named(PAGE, "pick-space"))
			.test_support()
			.into_any_element();
	}

	let (record_read, snap) = {
		let state = model.page.read(cx);
		(
			state.record.clone(),
			PageSnapshot {
				tree_read: state.tree.clone(),
				view_mode: state.view_mode,
				find_input: state.find_input.clone(),
				find_query: state.find_query.clone(),
				collapsed: state.collapsed.clone(),
				show_all_recent: state.show_all_recent,
				linking: state.linking,
				search_inside: state.search_inside.clone(),
				busy: state.busy,
				error: state.error.clone(),
				boxes: state.boxes_shown(),
			},
		)
	};

	let body: AnyElement = match &record_read {
		Read::Waiting { .. } => v_flex()
			.w_full()
			.gap(px(16.))
			.child(block(px(420.), px(44.), cx))
			.child(block(px(560.), px(96.), cx))
			.child(block(px(560.), px(120.), cx))
			.into_any_element(),
		Read::Failed(_) => {
			let p = model.page.clone();
			let text_two = cx.look().tokens.text.two;
			v_flex()
				.w_full()
				.gap(px(12.))
				.child(Words::new("Couldn't load this space's files.", Role::Body, text_two).named(PAGE, "load-failed"))
				.child(h_flex().child(keys::plain(PAGE, "retry-load", "Try again", cx).on_click(move |_, _, cx| p.update(cx, FilesPage::reload))))
				.into_any_element()
		}
		Read::Ready(record) => ready_content(model, record, &snap, room, window, cx),
	};

	let foot = record_read.ready().and_then(|record| picked_bar(&model.page, &record.files, cx));
	let scroll_col = v_flex()
		.id(reg(&format!("scroll:files:{}", room.width.name())))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.child(v_flex().w_full().px(side).pt(px(12.)).pb(px(36.)).gap(px(16.)).child(body))
		.test_support();
	let inner = v_flex().size_full().min_h_0().child(scroll_col).children(foot);
	let p_drop = model.page.clone();
	let sized_inner = div()
		.w_full()
		.when(room.size.height > px(0.), |el| el.h(room.size.height))
		.when(room.size.height <= px(0.), |el| el.size_full())
		.min_h_0()
		.overflow_hidden()
		.flex()
		.flex_col()
		.child(inner);
	div()
		.id(reg_fills("files:page", "files tab fills the page panel height"))
		.size_full()
		.min_h_0()
		.overflow_hidden()
		.flex()
		.flex_col()
		.child(drop_zone(
			DropSpec { id: ElementId::Name("files-drop-page".into()), page: PAGE, thing: "drop-page".into(), label: "Drop to add files".into() },
			sized_inner,
			Rc::new(move |paths, cx| p_drop.update(cx, |p, cx| p.add_paths(paths, cx))),
			cx,
		))
		.test_support()
		.into_any_element()
}

fn ready_content(model: &FilesModel, record: &SpaceFilesData, snap: &PageSnapshot, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let toolbar = toolbar_row(model, record, snap, window, cx);
	let link_form = snap.linking.then(|| link_folder_field(&model.page, snap.busy, window, cx));
	let summary = summary_card(model, record, snap.boxes, cx);
	let err_el = snap.error.as_ref().map(|msg| Words::new(msg.clone(), Role::Ui, cx.look().tokens.status.wrong).named(PAGE, "error").wraps());
	let waiting = record.waiting_proposal.as_ref().map(|prop| waiting_files_card(&model.page, prop, snap.busy, cx));
	let has_any = !record.files.is_empty() || record.linked_folder.is_some();

	let main_body: AnyElement = if snap.view_mode == FilesViewMode::Folders && has_any {
		folders_split(model, record, &snap.tree_read, room, window, cx)
	} else {
		groups_body(model, record, snap, room, window, cx)
	};

	v_flex()
		.w_full()
		.min_w_0()
		.gap(px(16.))
		.child(toolbar)
		.children(link_form)
		.children(summary)
		.children(err_el)
		.children(waiting)
		.child(main_body)
		.into_any_element()
}

fn toolbar_row(model: &FilesModel, record: &SpaceFilesData, snap: &PageSnapshot, window: &mut Window, cx: &mut App) -> AnyElement {
	let has_files = !record.files.is_empty();
	let has_any = has_files || record.linked_folder.is_some();
	let find_box = has_files.then(|| {
		let clear_btn = (!snap.find_query.is_empty()).then(|| {
			let p = model.page.clone();
			keys::icon(PAGE, "clear-find", IconName::Close, "Clear search", cx).on_click(move |_, window, cx| p.update(cx, |p, cx| p.clear_find(window, cx)))
		});
		h_flex()
			.flex_1()
			.min_w(px(180.))
			.max_w(px(320.))
			.gap(px(6.))
			.items_center()
			.child(div().flex_1().min_w_0().child(field(PAGE, "find", &snap.find_input, None, window, cx)))
			.children(clear_btn)
	});

	let mode_toggle = has_any.then(|| {
		let p = model.page.clone();
		segmented(
			"files-view",
			PAGE,
			vec![ChoiceOption { id: "view-groups".into(), label: "Groups".into() }, ChoiceOption { id: "view-folders".into(), label: "Folders".into() }],
			usize::from(snap.view_mode == FilesViewMode::Folders),
			Rc::new(move |idx, _, cx| p.update(cx, |p, cx| p.set_view_mode(if idx == 1 { FilesViewMode::Folders } else { FilesViewMode::Groups }, cx))),
			window,
			cx,
		)
	});

	let folder_btn: Option<AnyElement> = if let Some(path) = &record.linked_folder {
		Some(linked_folder_button(&model.page, path.clone(), &record.folder_status, snap.busy, window, cx))
	} else if !snap.linking {
		let p = model.page.clone();
		let mut btn = keys::plain(PAGE, "link-folder", "Link a folder", cx).h(cx.look().tokens.size.bar_key);
		if !snap.busy {
			btn = btn.on_click(move |_, window, cx| p.update(cx, |p, cx| p.open_link_field(window, cx)));
		}
		Some(btn.into_any_element())
	} else {
		None
	};

	let p_add = model.page.clone();
	let mut add_btn = keys::plain(PAGE, "add-files", "Add files", cx).h(cx.look().tokens.size.bar_key);
	if !snap.busy {
		add_btn = add_btn.on_click(move |_, _, cx| p_add.update(cx, FilesPage::pick_files_to_add));
	}

	h_flex()
		.id(reg("files:toolbar"))
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(8.))
		.children(find_box)
		.child(div().flex_1())
		.children(mode_toggle)
		.children(folder_btn)
		.child(add_btn)
		.test_support()
		.into_any_element()
}

fn summary_card(model: &FilesModel, record: &SpaceFilesData, boxes: bool, cx: &App) -> Option<AnyElement> {
	if record.files.is_empty() && record.linked_folder.is_none() && record.shortcuts_dir.is_none() {
		return None;
	}
	let tokens = &cx.look().tokens;
	let count = record.files.len();
	let count_block = (count > 0).then(|| {
		let accent = tokens.spaces[model.color_index].fill;
		v_flex()
			.w(px(76.))
			.flex_none()
			.py(px(10.))
			.px(px(12.))
			.rounded(tokens.radius.row)
			.bg(accent)
			.items_center()
			.justify_center()
			.child(Words::new(count.to_string(), Role::Title, tokens.text.on_main).named(PAGE, "count-num"))
			.child(Words::new(if count == 1 { "file" } else { "files" }, Role::Ui, tokens.text.on_main).named(PAGE, "count-unit"))
	});

	let mut summary_text = files_summary(&record.files);
	if let Some(arrived) = new_since(&record.files, model.now_ms) {
		if !summary_text.is_empty() {
			summary_text.push_str(", ");
		}
		summary_text.push_str(&arrived);
	}
	if let Some(removed) = removed_lately(&record.removed_files, model.now_ms) {
		if !summary_text.is_empty() {
			summary_text.push_str(", ");
		}
		summary_text.push_str(&removed);
	}
	let summary_el = (!summary_text.is_empty()).then(|| Words::new(summary_text, Role::Section, tokens.text.one).named(PAGE, "summary").wraps());
	let status_el = record.linked_folder.as_deref().map(|path| folder_status_row(path, &record.folder_status, model.now_ms, cx));

	let shortcuts_btn = record.shortcuts_dir.clone().map(|dir| {
		let p = model.page.clone();
		keys::quiet(PAGE, "show-shortcuts", format!("Show in {}", file_browser_name()), cx)
			.tip(format!("Shortcuts to these files in your godspeed folder, for you and {}.", model.teacher))
			.on_click(move |_, _, cx| {
				p.update(cx, |p, cx| {
					if launch_or_report(&dir, false, &mut p.error) {
						cx.notify();
					}
				});
			})
	});
	let pick_btn = (count > 0 && !boxes).then(|| {
		let p = model.page.clone();
		keys::plain(PAGE, "pick-to-study", "Pick files to study", cx).on_click(move |_, _, cx| p.update(cx, FilesPage::start_picking))
	});

	Some(
		h_flex()
			.id(reg("files:head"))
			.w_full()
			.flex_wrap()
			.items_center()
			.gap(px(14.))
			.p(px(16.))
			.rounded(tokens.radius.raised)
			.bg(tokens.surface.raised)
			.children(count_block)
			.child(v_flex().flex_1().min_w(px(200.)).gap(px(6.)).children(summary_el).children(status_el))
			.child(h_flex().flex_wrap().items_center().gap(px(8.)).children(shortcuts_btn).children(pick_btn))
			.test_support()
			.into_any_element(),
	)
}

fn groups_body(model: &FilesModel, record: &SpaceFilesData, snap: &PageSnapshot, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	if record.files.is_empty() {
		let tokens = &cx.look().tokens;
		return v_flex()
			.id(reg("files:empty"))
			.w_full()
			.p(px(20.))
			.gap(px(6.))
			.rounded(tokens.radius.raised)
			.bg(tokens.surface.raised)
			.child(Words::new("Add notes, readings, recordings or a syllabus, or drop them here.", Role::Body, tokens.text.one).named(PAGE, "empty-title").wraps())
			.child(Words::new("PDF, Markdown, text, VTT/SRT, audio, video", Role::Ui, tokens.text.two).named(PAGE, "empty-types").wraps())
			.test_support()
			.into_any_element();
	}

	let groups = grouped_and_filtered(&record.files, &snap.find_query);
	let searching = !snap.find_query.trim().is_empty();
	if searching && groups.is_empty() {
		let (p_search, p_copy) = (model.page.clone(), model.page.clone());
		let ask_line = ask_inside_line(&snap.find_query);
		let tokens = &cx.look().tokens;
		let no_match_card = h_flex()
			.id(reg("files:no-match"))
			.w_full()
			.flex_wrap()
			.items_center()
			.justify_between()
			.gap(px(12.))
			.p(px(16.))
			.rounded(tokens.radius.raised)
			.bg(tokens.surface.raised)
			.child(div().flex_1().min_w(px(180.)).child(Words::new(format!("No file names have \"{}\".", snap.find_query.trim()), Role::Body, tokens.text.two).named(PAGE, "no-match").wraps()))
			.child(
				h_flex()
					.flex_wrap()
					.gap(px(8.))
					.child(keys::plain(PAGE, "search-inside", "Search inside files", cx).on_click(move |_, _, cx| p_search.update(cx, FilesPage::search_inside_now)))
					.child(
						keys::quiet(PAGE, "ask-inside", format!("Ask {} to look inside", model.teacher), cx)
							.on_click(move |_, _, cx| {
								let frame = p_copy.read(cx).frame.clone();
								copy_with_notice(&frame, ask_line.clone(), "Copied prompt for Ask", cx);
							}),
					),
			)
			.test_support();
		let results = snap.search_inside.as_ref().map(|res| search_inside_card(&model.page, res, cx));
		return v_flex().w_full().gap(px(12.)).child(no_match_card).children(results).into_any_element();
	}

	let changes = recent_changes(&record.files, &record.removed_files, model.now_ms);
	let show_recent = !searching && !changes.is_empty();
	let recent_el = show_recent.then(|| recent_changes_card(&model.page, &changes, snap.collapsed.contains(&SharedString::from("recent-changes")), snap.show_all_recent, window, cx));
	let row_ctx = RowContext { frame: &model.frame, page: &model.page, now_ms: model.now_ms, color_index: model.color_index };
	let group_cards: Vec<AnyElement> = groups
		.iter()
		.map(|g| {
			let is_collapsed = !searching && snap.collapsed.contains(&g.key);
			file_group_card(row_ctx, g, record, is_collapsed, window, cx)
		})
		.collect();

	if matches!(room.width, Width::Wide | Width::VeryWide) && show_recent {
		h_flex()
			.w_full()
			.items_start()
			.gap(px(16.))
			.child(v_flex().flex_1().min_w_0().gap(px(12.)).children(group_cards))
			.child(div().w(px(360.)).flex_none().children(recent_el))
			.into_any_element()
	} else {
		v_flex().w_full().gap(px(12.)).children(recent_el).children(group_cards).into_any_element()
	}
}

fn folders_split(model: &FilesModel, record: &SpaceFilesData, tree_read: &Read<SpaceTreeData>, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	match tree_read {
		Read::Waiting { .. } => Words::new("Loading folder tree...", Role::Ui, cx.look().tokens.text.two).named(PAGE, "tree-loading").into_any_element(),
		Read::Failed(_) => {
			let p = model.page.clone();
			let text_two = cx.look().tokens.text.two;
			v_flex()
				.w_full()
				.gap(px(10.))
				.child(Words::new("Couldn't load this folder's tree.", Role::Body, text_two).named(PAGE, "tree-failed"))
				.child(h_flex().child(keys::plain(PAGE, "retry-tree", "Try again", cx).on_click(move |_, _, cx| p.update(cx, FilesPage::reload_tree))))
				.into_any_element()
		}
		Read::Ready(tree) => {
			let (selected, expanded, filter_query, creating_in, renaming, edit_input, error, busy) = {
				let state = model.page.read(cx);
				(
					state.browse.selected_node(state.tree.ready()),
					state.browse.expanded.clone(),
					state.find_query.clone(),
					state.browse.creating_in.clone(),
					state.browse.renaming.clone(),
					state.tree_edit_input.clone(),
					state.error.clone(),
					state.busy,
				)
			};
			let selected_key = selected.as_ref().map(tree_node_key);
			let cb = page_tree_callbacks(&model.page, record);
			let tree_el = file_tree(
				TreeViewSpec {
					page: PAGE,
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
			);
			let tokens = &cx.look().tokens;
			let tree_card = v_flex()
				.id(reg("files:tree-pane"))
				.w_full()
				.h(px(520.))
				.p(px(12.))
				.rounded(tokens.radius.raised)
				.bg(tokens.surface.raised)
				.overflow_hidden()
				.child(tree_el)
				.test_support();
			let row_ctx = RowContext { frame: &model.frame, page: &model.page, now_ms: model.now_ms, color_index: model.color_index };
			let inspector = file_inspector(row_ctx, record, tree, selected.as_ref(), window, cx);
			if room.size.width >= px(880.) {
				let width = model.split_width.unwrap_or(SPLIT_BOUNDS.initial).clamp(SPLIT_BOUNDS.min, SPLIT_BOUNDS.max);
				let f = model.frame.clone();
				let right_panel = resizable_pane(
					PaneSpec { page: PAGE, thing: "split-resize".into(), width: (f32::from(room.size.width) - width - 96.).clamp(320., 1200.), bounds: PaneBounds { initial: 520., min: 320., max: 1200. } },
					inspector,
					Rc::new(move |next_right, _, cx| {
						let tree_w = (f32::from(room.size.width) - next_right - 96.).clamp(SPLIT_BOUNDS.min, SPLIT_BOUNDS.max);
						f.update(cx, |frame, cx| frame.set_pane_width(SPLIT_WIDTH_KEY, tree_w, cx));
					}),
					window,
					cx,
				);
				h_flex().w_full().items_start().gap(px(14.)).child(div().flex_1().min_w(px(240.)).child(tree_card)).child(right_panel).into_any_element()
			} else {
				v_flex().w_full().gap(px(14.)).child(tree_card).child(inspector).into_any_element()
			}
		}
	}
}
