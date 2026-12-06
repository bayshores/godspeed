//! Quiet's Space Files tab (`Place::Space { page: SpacePage::Files }`):
//! - Summary header: file count, study/info breakdown, new/removed notes, live linked-folder status,
//!   the Groups / Folders view, Show shortcuts in Finder, and Pick files to study. Find, the linked
//!   folder and Add files are words in the top bar (`top_bar/menus.rs`).
//! - Groups mode: 2-column wide layout (Recent changes in the side column, collapsible file groups
//!   in the main column), empty state, and empty-Find "Search inside files" calling `gs_services`.
//! - Folders mode: resizable split view with live file tree on the left and file inspector +
//!   inline preview (Markdown, text/code, PDF) on the right, stacking cleanly on narrow rooms.
//! - Full-page OS file drop zone (`kit::files_in::drop_zone`) and sticky `PickedBar` at foot.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Pixels, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::corner_room;
use crate::frame::Frame;
use crate::kit::choice::{ChoiceOption, segmented_on_page};
use crate::kit::files_in::{DropSpec, drop_zone};
use crate::kit::files_tab::cards::{folder_status_row, new_files_card, picked_bar, recent_changes_card, search_inside_card};
use crate::kit::pixel::SheetEdge;
use crate::kit::files_tab::model::{FIRST_NEW_SHOWN, FIRST_RECENT_SHOWN, FilesViewMode, SPLIT_WIDTH_KEY, ask_inside_line, file_browser_name};
use crate::kit::files_tab::preview::{file_inspector, page_tree_callbacks};
use crate::kit::files_tab::rows::{CullWindow, GROUP_CARD_GAP, GROUP_HEAD_HEIGHT, PAGE, RowContext, file_group_card, group_card_height, groups_top_y};
use crate::kit::files_tab::tree::{TreeViewSpec, file_tree, file_tree_cached};
use crate::kit::files_tab::tree_model::tree_node_key;
use crate::kit::deadlines::cards::{BlockSize, count_block};
use crate::kit::keys;
use crate::kit::pane::{PaneBounds, PaneSpec, resizable_pane};
use crate::kit::placeholder::block;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::pages::files::FilesPage;
use crate::pages::files_cache::FilesTimedView;
use crate::pages::files_state::launch_or_report;
use crate::records::Read;
use crate::records::files::{SearchFilesResult, SpaceFilesData};

const SPLIT_BOUNDS: PaneBounds = PaneBounds { initial: 320., min: 240., max: 520. };
const CULL_ROW_THRESHOLD: usize = 40;
const CULL_OVERSCAN: f32 = 360.0;

/// Everything needed to draw the Files tab for a room.
pub(crate) struct FilesModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<FilesPage>,
	pub(crate) color_index: usize,
	pub(crate) teacher: SharedString,
	pub(crate) now_ms: i64,
	pub(crate) split_width: Option<f32>,
}

struct PageSnapshot {
	view_mode: FilesViewMode,
	find_query: String,
	collapsed: HashSet<SharedString>,
	show_all_new: bool,
	new_leaving: Option<Moment>,
	show_all_recent: bool,
	highlighted_file: Option<SharedString>,
	search_inside: Option<Read<SearchFilesResult>>,
	error: Option<SharedString>,
	boxes: bool,
	scroll: ScrollHandle,
}

/// Renders the Space Files tab.
pub(crate) fn files(model: &FilesModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let side = cx.look().tokens.space.page_side.at(room.width);

	let (record_read, snap) = {
		let state = model.page.read(cx);
		(
			state.record.clone(),
			PageSnapshot {
				view_mode: state.view_mode,
				find_query: state.find_query.clone(),
				collapsed: state.collapsed.clone(),
				show_all_new: state.show_all_new,
				new_leaving: state.new_leaving,
				show_all_recent: state.show_all_recent,
				highlighted_file: state.highlighted_file.clone(),
				search_inside: state.search_inside.clone(),
				error: state.error.clone(),
				boxes: state.boxes_shown(),
				scroll: state.scroll.clone(),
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

	let foot = record_read.ready().and_then(|record| picked_bar(&model.page, &record.files, window, cx));
	let max_w = cx.look().tokens.size.page_max_w;
	let scroll_col = v_flex()
		.id(reg(&format!("scroll:files:{}", room.width.name())))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.track_scroll(&snap.scroll)
		.px(side)
		.pt(px(24.))
		.pb(px(64.))
		// The side room is outside the widest line, as on every other page.
		.child(v_flex().w_full().max_w(max_w).mx_auto().gap(px(24.)).child(body))
		.child(corner_room::foot(cx))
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
	let timed = model.page.read(cx).cached_timed(model.now_ms);
	let summary = summary_card(model, record, &timed, snap, window, cx);
	let err_el = snap.error.as_ref().map(|msg| Words::new(msg.clone(), Role::Ui, cx.look().tokens.status.wrong).named(PAGE, "error").wraps());
	let searching = !snap.find_query.trim().is_empty();
	let row_ctx = RowContext {
		frame: &model.frame,
		page: &model.page,
		new_ids: &timed.new_ids,
		color_index: model.color_index,
		id_prefix: "",
		highlighted: snap.highlighted_file.as_ref(),
		show_topics: !matches!(room.width, Width::Narrow) && !record.file_topics.is_empty(),
	};
	let new_collapsed = snap.collapsed.contains(&SharedString::from("new-files"));
	let new_card = (!searching && !timed.new_files.is_empty()).then_some(()).and_then(|()| {
		let card = new_files_card(row_ctx, record, &timed.new_files, (new_collapsed, snap.show_all_new), window, cx);
		let full_h = window.use_keyed_state("files:new-card-h", cx, |_, _| Rc::new(Cell::new(None::<Pixels>))).read(cx).clone();
		let leaving = snap.new_leaving.is_some();
		let inner = div().w_full().child(card).when(!leaving, |el| {
			let measure = full_h.clone();
			el.on_prepaint(move |bounds, _, _| measure.set(Some(bounds.size.height)))
		});
		if let Some(at) = snap.new_leaving {
			let pop = cx.look().moves.pop;
			let tone = at.at(pop.leave, Duration::ZERO, Travel::Tone, window, cx);
			let place = at.at(pop.leave, Duration::ZERO, Travel::Place, window, cx);
			if tone >= 1. {
				return None;
			}
			let wrap = div().w_full().opacity(1. - tone).child(inner);
			if cx.reduce_motion() {
				Some(wrap.into_any_element())
			} else {
				let h = full_h.get().unwrap_or(px(160.)) * (1. - place);
				Some(wrap.h(h).overflow_hidden().into_any_element())
			}
		} else {
			Some(inner.into_any_element())
		}
	});
	let has_any = !record.files.is_empty() || record.linked_folder.is_some();

	let main_body: AnyElement = if snap.view_mode == FilesViewMode::Folders && has_any {
		folders_split(model, record, &timed, snap, room, window, cx)
	} else {
		groups_body(model, record, &timed, snap, room, window, cx)
	};

	v_flex()
		.w_full()
		.min_w_0()
		.gap(px(24.))
		.children(summary)
		.children(err_el)
		.children(new_card)
		.child(main_body)
		.into_any_element()
}

/// The count, the summary with the folder's live line, and the view, Show in Finder and Pick files to
/// study (`files-head`); Find, the linked folder and Add files are words in the top bar.
fn summary_card(model: &FilesModel, record: &SpaceFilesData, timed: &FilesTimedView, snap: &PageSnapshot, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if record.files.is_empty() && record.linked_folder.is_none() && record.shortcuts_dir.is_none() {
		return None;
	}
	let tokens = &cx.look().tokens;
	let count = record.files.len();
	let count_el = (count > 0).then(|| {
		let accent = tokens.spaces[model.color_index % tokens.spaces.len()].fill;
		let unit = if count == 1 { "file" } else { "files" };
		count_block(PAGE, ("count-num", "count-unit"), (count.to_string().into(), unit.into()), (accent, tokens.text.on_space, Some(SheetEdge::Left)), BlockSize::Card, cx)
	});

	let summary_el = (!timed.summary.is_empty()).then(|| Words::new(timed.summary.clone(), Role::Title, tokens.text.one).named(PAGE, "summary").wraps());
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
	let mode_toggle = (count > 0 || record.linked_folder.is_some()).then(|| {
		let p = model.page.clone();
		segmented_on_page(
			"files-view",
			PAGE,
			vec![ChoiceOption { id: "view-groups".into(), label: "Groups".into() }, ChoiceOption { id: "view-folders".into(), label: "Folders".into() }],
			usize::from(snap.view_mode == FilesViewMode::Folders),
			Rc::new(move |idx, _, cx| p.update(cx, |p, cx| p.set_view_mode(if idx == 1 { FilesViewMode::Folders } else { FilesViewMode::Groups }, cx))),
			window,
			cx,
		)
	});
	let pick_btn = (count > 0 && !snap.boxes).then(|| {
		let p = model.page.clone();
		keys::plain(PAGE, "pick-to-study", "Pick files to study", cx).on_click(move |_, _, cx| p.update(cx, FilesPage::start_picking))
	});

	Some(
		sheet(Some(model.color_index), cx)
			.id(reg("files:head"))
			.flex()
			.flex_row()
			.items_stretch()
			.w_full()
			.overflow_hidden()
			.children(count_el)
			.child(
				h_flex()
					.flex_1()
					.min_w_0()
					.flex_wrap()
					.items_center()
					.gap(px(16.))
					.px(px(24.))
					.py(px(16.))
					.child(v_flex().flex_1().min_w(px(200.)).gap(px(6.)).children(summary_el).children(status_el))
					.child(h_flex().flex_none().flex_wrap().items_center().gap(px(12.)).children(mode_toggle).children(shortcuts_btn).children(pick_btn)),
			)
			.test_support()
			.into_any_element(),
	)
}

fn groups_body(model: &FilesModel, record: &SpaceFilesData, timed: &FilesTimedView, snap: &PageSnapshot, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	if record.files.is_empty() {
		let tokens = &cx.look().tokens;
		return sheet(Some(model.color_index), cx)
			.id(reg("files:empty"))
			.flex()
			.flex_col()
			.w_full()
			.px(px(24.))
			.pt(px(20.))
			.pb(px(24.))
			.gap(px(6.))
			.child(Words::new("Add notes, readings, recordings or a syllabus, or drop them here.", Role::Section, tokens.text.one).named(PAGE, "empty-title").wraps())
			.child(Words::new("PDF, Markdown, text, VTT/SRT, audio, video", Role::Ui, tokens.text.two).named(PAGE, "empty-types").wraps())
			.test_support()
			.into_any_element();
	}

	let groups = model.page.read(cx).cached_groups();
	let searching = !snap.find_query.trim().is_empty();
	if searching && groups.is_empty() {
		return no_match_view(model, snap, cx);
	}

	let changes = &timed.recent;
	let show_recent = !searching && !changes.is_empty();
	let recent_collapsed = snap.collapsed.contains(&SharedString::from("recent-changes"));
	let recent_el = show_recent.then(|| recent_changes_card(&model.page, changes, recent_collapsed, snap.show_all_recent, window, cx));
	let row_ctx = RowContext {
		frame: &model.frame,
		page: &model.page,
		new_ids: &timed.new_ids,
		color_index: model.color_index,
		id_prefix: "",
		highlighted: snap.highlighted_file.as_ref(),
		show_topics: !matches!(room.width, Width::Narrow) && !record.file_topics.is_empty(),
	};
	let side_by_side = matches!(room.width, Width::Wide | Width::VeryWide) && show_recent;
	let uncollapsed_rows: usize = groups.iter().filter(|g| searching || !snap.collapsed.contains(&g.key)).map(|g| g.count).sum();
	let cull_window = (uncollapsed_rows > CULL_ROW_THRESHOLD).then(|| {
		let scrolled = (-f32::from(snap.scroll.offset().y)).max(0.0);
		let raw_h = f32::from(snap.scroll.bounds().size.height);
		let view_h = if raw_h > 1.0 { raw_h } else { 1000.0 };
		CullWindow { vis_top: (scrolled - CULL_OVERSCAN).max(0.0), vis_bot: scrolled + view_h + CULL_OVERSCAN }
	});
	// Estimate the y origin of `group_cards` inside `scroll:files` so culling tracks the viewport.
	let has_head = !record.files.is_empty() || record.linked_folder.is_some() || record.shortcuts_dir.is_some();
	let new_shown = (!searching && !timed.new_files.is_empty()).then(|| {
		let count = if snap.show_all_new { timed.new_files.len() } else { timed.new_files.len().min(FIRST_NEW_SHOWN) };
		(count, snap.collapsed.contains(&SharedString::from("new-files")))
	});
	let stacked_recent = (show_recent && !side_by_side).then(|| {
		let count = if snap.show_all_recent { changes.len() } else { changes.len().min(FIRST_RECENT_SHOWN) };
		(count, recent_collapsed)
	});
	let mut cursor_y = groups_top_y(has_head, snap.error.is_some(), new_shown, stacked_recent);
	let group_cards: Vec<AnyElement> = groups
		.iter()
		.map(|g| {
			let is_collapsed = !searching && snap.collapsed.contains(&g.key);
			let group_cull = cull_window.map(|win| (win, cursor_y + GROUP_HEAD_HEIGHT));
			cursor_y += group_card_height(g, is_collapsed) + GROUP_CARD_GAP;
			file_group_card(row_ctx, g, record, (is_collapsed, group_cull), window, cx)
		})
		.collect();

	if side_by_side {
		h_flex()
			.w_full()
			.items_start()
			.gap(px(24.))
			.child(v_flex().flex_1().min_w_0().gap(px(12.)).children(group_cards))
			.child(div().w(px(400.)).flex_none().children(recent_el))
			.into_any_element()
	} else {
		v_flex().w_full().gap(px(12.)).children(recent_el).children(group_cards).into_any_element()
	}
}

fn no_match_view(model: &FilesModel, snap: &PageSnapshot, cx: &App) -> AnyElement {
	let p_search = model.page.clone();
	let frame_ask = model.frame.clone();
	let ask_line = ask_inside_line(&snap.find_query);
	let tokens = &cx.look().tokens;
	let no_match_card = sheet(Some(model.color_index), cx)
		.id(reg("files:no-match"))
		.flex()
		.flex_row()
		.w_full()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.px(px(24.))
		.py(px(20.))
		.child(div().flex_1().min_w(px(180.)).child(Words::new(format!("No file names have \"{}\".", snap.find_query.trim()), Role::Body, tokens.text.two).named(PAGE, "no-match").wraps()))
		.child(
			h_flex()
				.flex_wrap()
				.gap(px(8.))
				.child(keys::plain(PAGE, "search-inside", "Search inside files", cx).on_click(move |_, _, cx| p_search.update(cx, FilesPage::search_inside_now)))
				.child(keys::quiet(PAGE, "ask-inside", format!("Ask {} to look inside", model.teacher), cx).on_click(move |_, _, cx| {
					frame_ask.update(cx, |frame, cx| frame.ask_teacher(SharedString::from(ask_line.clone()), cx));
				})),
		)
		.test_support();
	let results = snap.search_inside.as_ref().map(|res| search_inside_card(&model.page, res, cx));
	v_flex().w_full().gap(px(24.)).child(no_match_card).children(results).into_any_element()
}

fn folders_split(model: &FilesModel, record: &SpaceFilesData, timed: &FilesTimedView, snap: &PageSnapshot, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let tree_read = model.page.read(cx).tree.clone();
	match &tree_read {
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
			let (selected, expanded, filter_query, creating_in, renaming, edit_input, error, busy, flat, files_by_id) = {
				let state = model.page.read(cx);
				(
					state.browse.selected_node(state.tree.ready().map(Rc::as_ref)),
					state.browse.expanded.clone(),
					state.find_query.clone(),
					state.browse.creating_in.clone(),
					state.browse.renaming.clone(),
					state.tree_edit_input.clone(),
					state.error.clone(),
					state.busy,
					state.cached_flat_tree(),
					state.cached_files_by_id(),
				)
			};
			let selected_key = selected.as_ref().map(tree_node_key);
			let cb = page_tree_callbacks(&model.page);
			let spec = TreeViewSpec {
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
			};
			let tree_el = match &flat {
				Some(flat) => file_tree_cached(spec, flat, cb, window, cx),
				None => file_tree(spec, cb, window, cx),
			};
			let tree_card = sheet(Some(model.color_index), cx)
				.id(reg("files:tree-pane"))
				.flex()
				.flex_col()
				.w_full()
				.h(px(520.))
				.p(px(12.))
				.overflow_hidden()
				.child(tree_el)
				.test_support();
			let row_ctx = RowContext {
				frame: &model.frame,
				page: &model.page,
				new_ids: &timed.new_ids,
				color_index: model.color_index,
				id_prefix: "",
				highlighted: snap.highlighted_file.as_ref(),
				show_topics: matches!(room.width, Width::Wide | Width::VeryWide) && !record.file_topics.is_empty(),
			};
			let inspector = file_inspector(row_ctx, record, &files_by_id, tree, selected.as_ref(), window, cx);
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
				h_flex().w_full().items_start().gap(px(24.)).child(div().flex_1().min_w(px(240.)).child(tree_card)).child(right_panel).into_any_element()
			} else {
				v_flex().w_full().gap(px(14.)).child(tree_card).child(inspector).into_any_element()
			}
		}
	}
}
