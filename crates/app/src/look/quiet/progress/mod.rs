//! One Window Space landing (`Place::Space { id, page: SpacePage::Progress }`):
//! renders both foldered and folderless Spaces inside `three_column_shell` (`296 px` left column
//! with `Space overview` + `Chats` + `Find chats` + `Files`, `668 px` middle overview sheet with
//! inline cheat sheet swap, and `368 px` right column with `Plan / File / Deadlines` mode
//! switcher). Also exports reusable Space left-column and right-column helpers for active Space chats.

mod folderless;

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::study::cheat_sheet::space_sheet_key;

use self::folderless::{draw_new_mock_dialog, folderless_middle_contents};
use crate::derive::one_window::MadeKind;
use crate::kit::keys;
use crate::kit::one_window::chats_rail::clear_chat_filter;
use crate::kit::one_window::files_column::{SpaceLeftColumnSpec, space_left_column};
use crate::kit::one_window::inline_sheet::{InlineSheetSpec, inline_sheet_contents};
use crate::kit::one_window::middle_sheet::{MiddleSheetSpec, middle_sheet_default_contents, middle_sheet_frame};
use crate::kit::one_window::right_column::{MadeFooterAction, RightColumnSpec, right_deadlines_body};
use crate::kit::one_window::right_file::RightFileData;
use crate::kit::one_window::right_switcher::{RightWorkspaceModel, right_workspace_column};
use crate::kit::one_window::{ThreeColSpec, fits_three_columns, fits_two_columns, middle_inner_width, three_column_shell};
use crate::kit::placeholder::{block, part};
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::look::moves::SwapMoves;
use crate::motion;
use crate::pages::progress::{MiddleInline, ProgressModel, Shown};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::files::FilePreviewData;
use crate::view_state::RightTab;

pub(in crate::look::quiet) const PAGE: &str = "progress";

pub(crate) fn progress(model: &ProgressModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	model.page.update(cx, |p, cx| p.flush_pending_filter_clears(window, cx));
	if !matches!(model.shown, Read::Ready(_)) {
		let body = part(
			(PAGE, "page"),
			&model.shown,
			|cx| {
				v_flex()
					.w_full()
					.p(px(24.))
					.gap(px(20.))
					.child(block(px(460.), px(40.), cx))
					.child(block(px(640.), px(140.), cx))
			},
			|_, _, _| None,
			("Couldn't load this space's progress.", &model.frame),
			window,
			cx,
		);
		return div()
			.id(reg(&format!("{PAGE}:{}", room.width.name())))
			.w_full()
			.relative()
			.children(body)
			.test_support()
			.into_any_element();
	}

	let body = model.shown.ready().map(|shown| space_workspace(model, shown, room, window, cx));
	let overlays = progress_overlays(model, room.size.height, window, cx);

	div().size_full().relative().children(body).children(overlays).into_any_element()
}

/// Renders Space-owned modal overlays (`Take a mock` dialog and enlarged right-column file viewer)
/// for both Space overview and active Space chats.
pub(crate) fn progress_overlays(model: &ProgressModel, room_h: gpui_kit::Pixels, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	model.page.update(cx, |p, cx| p.prune_mock_dialog(window, cx));
	let mock_dialog = model.mock_dialog.as_ref().filter(|d| !d.open.gone(window, cx)).map(|d| draw_new_mock_dialog(model, d, window, cx));
	let enlarged = model.page.update(cx, |p, cx| p.enlarged_over(room_h, window, cx));
	[mock_dialog, enlarged].into_iter().flatten().collect()
}

/// Reusable Space left column (`Space overview` + `Chats` + `Find chats` + `Files`) shared by
/// Space overview (`active_chat_id: None`) and active Space chats (`active_chat_id: Some(id)`).
pub(crate) fn space_left_from_progress(
	model: &ProgressModel,
	shown: &Shown,
	active_chat_id: Option<&SharedString>,
	reading_file_id: Option<&SharedString>,
	scrollable: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	model.page.update(cx, |p, cx| p.flush_pending_filter_clears(window, cx));
	let sp_id = model.space.id.clone();
	let ov_frame = model.frame.clone();
	let ov_space = sp_id.clone();
	let on_overview = Rc::new(move |_: &mut Window, cx: &mut App| {
		ov_frame.update(cx, |f, cx| f.go(Place::Space { id: ov_space.clone(), page: SpacePage::Progress }, cx));
	});

	let new_frame = model.frame.clone();
	let new_space = sp_id.clone();
	let on_new_chat = Rc::new(move |window: &mut Window, cx: &mut App| {
		new_frame.update(cx, |f, cx| f.go_new_chat(Some(new_space.clone()), true, window, cx));
	});

	let page_clear_chats = model.page.clone();
	let on_clear_chat_filter = Rc::new(move |window: &mut Window, cx: &mut App| {
		page_clear_chats.update(cx, |p, cx| {
			clear_chat_filter(&mut p.chat_filter_query, &p.chat_filter, window, cx);
			cx.notify();
		});
	});

	let chat_frame = model.frame.clone();
	let on_open_chat = Rc::new(move |chat_id: SharedString, _: &mut Window, cx: &mut App| {
		chat_frame.update(cx, |f, cx| f.go(Place::SavedLesson(chat_id), cx));
	});

	let page_all_chats = model.page.clone();
	let on_toggle_all_chats = Rc::new(move |_: &mut Window, cx: &mut App| {
		page_all_chats.update(cx, |p, cx| {
			p.earlier.toggle(cx);
			cx.notify();
		});
	});

	let add_frame = model.frame.clone();
	let add_space = sp_id.clone();
	let on_add_files = Rc::new(move |_: &mut Window, cx: &mut App| {
		add_frame.update(cx, |f, cx| f.add_files_to_space(add_space.clone(), cx));
	});

	let page_clear_files = model.page.clone();
	let on_clear_files_filter = Rc::new(move |window: &mut Window, cx: &mut App| {
		page_clear_files.update(cx, |p, cx| p.clear_files_filter(window, cx));
	});

	let page_group = model.page.clone();
	let on_toggle_group = Rc::new(move |key: SharedString, _: &mut Window, cx: &mut App| {
		page_group.update(cx, |p, cx| p.toggle_file_group(key, cx));
	});

	let file_page = model.page.clone();
	let file_space = sp_id;
	let from_chat = active_chat_id.is_some();
	let on_open_file = Rc::new(move |file_id: SharedString, _: &mut Window, cx: &mut App| {
		file_page.update(cx, |p, cx| p.open_right_file(file_space.clone(), file_id, 1, from_chat, cx));
	});

	let selected_file_id = model.open_right_file.as_ref().map(|f| f.file_id.as_ref());

	space_left_column(
		SpaceLeftColumnSpec {
			space_color: model.space.color_index,
			active_chat_id,
			chats: &shown.left_chats,
			total_chats: shown.total_space_chats,
			chats_expanded: model.earlier_expanded,
			chats_expanded_at: model.earlier_expanded_at,
			chat_filter_input: &model.chat_filter_input,
			chat_filter_query: &model.chat_filter_query,
			files_view: &shown.left_files,
			selected_file_id,
			reading_file_id,
			collapsed: &model.files_collapsed,
			files_filter_open: model.files_filter_open,
			files_filter_query: &model.files_filter_query,
			files_filter_input: &model.files_filter_input,
			scroll: &model.files_scroll,
			scrollable,
			on_overview,
			on_new_chat,
			on_clear_chat_filter,
			on_open_chat,
			on_toggle_all_chats,
			on_add_files,
			on_clear_files_filter,
			on_toggle_group,
			on_open_file,
		},
		window,
		cx,
	)
}

/// Reusable Space right `Deadlines + Made` hug-content body for plugging into `right_workspace_column`
/// on both Space overview and active Space chats.
pub(crate) fn space_right_deadlines_body(
	model: &ProgressModel,
	shown: &Shown,
	horizontal_featured: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let add_frame = model.frame.clone();
	let add_space = model.space.id.clone();
	let add_btn = keys::plain_plus(PAGE, "add-deadline", "Add a deadline", cx)
		.small()
		.on_click(move |_, window, cx| add_frame.update(cx, |frame, cx| frame.open_add_deadline(add_space.clone(), None, window, cx)))
		.into_any_element();

	let selected_sheet_id = match &model.inline_shown {
		MiddleInline::CheatSheet { deadline_id, .. } => Some(deadline_id.as_ref()),
		MiddleInline::None => None,
	};
	let made_actions = space_made_actions(model, shown, selected_sheet_id);

	right_deadlines_body(
		RightColumnSpec {
			page: PAGE,
			space_color: Some(model.space.color_index),
			gap: model.right_gap.as_ref(),
			featured_deadline: shown.featured_deadline.as_ref(),
			later_deadlines: &shown.later_deadlines,
			add_deadline_btn: Some(add_btn),
			made: &shown.made,
			selected_sheet_id,
			made_actions,
			frame: &model.frame,
			horizontal_featured,
		},
		window,
		cx,
	)
}

/// Builds `RightFileData` for the currently open right-column file in this Space, when one is open.
pub(crate) fn space_right_file_data<'a>(
	model: &'a ProgressModel,
	shown: &'a Shown,
	has_active_plan: bool,
	hovered_citation_page: Option<usize>,
) -> Option<RightFileData<'a>> {
	let open = model.open_right_file.as_ref()?;
	let name = shown
		.open_file_meta
		.as_ref()
		.map(|(n, _)| n.clone())
		.unwrap_or_else(|| open.file_id.clone());
	let sp_id = model.space.id.clone();
	let close_page = model.page.clone();
	let close_sp = sp_id.clone();
	let on_close = Rc::new(move |_: &mut Window, cx: &mut App| {
		close_page.update(cx, |p, cx| p.close_right_file(close_sp.clone(), has_active_plan, cx));
	});

	let page_ctrl = model.page.clone();
	let page_sp = sp_id;
	let on_page = Rc::new(move |next: usize, _: &mut Window, cx: &mut App| {
		page_ctrl.update(cx, |p, cx| p.set_right_file_page(page_sp.clone(), next, cx));
	});

	let enlarge_files = model.files_page.clone();
	let enlarge_page = model.page.clone();
	let enlarge_fid = open.file_id.clone();
	let enlarge_pg = open.page.max(1);
	let on_enlarge = Some(Rc::new(move |window: &mut Window, cx: &mut App| {
		let bytes = {
			let fp = enlarge_files.read(cx);
			match fp.preview.as_ref().and_then(Read::ready) {
				Some(FilePreviewData::Pdf { .. }) => fp.preview_pdf_pages.get(&(enlarge_fid.clone(), enlarge_pg)).cloned(),
				Some(FilePreviewData::Image { bytes, .. }) => Some(bytes.clone()),
				_ => None,
			}
		};
		if let Some(bytes) = bytes {
			enlarge_page.update(cx, |p, cx| p.enlarge_file(bytes, window, cx));
		}
	}) as Rc<dyn Fn(&mut Window, &mut App)>);

	let reveal_files = model.files_page.clone();
	let reveal_fid = open.file_id.clone();
	let on_reveal = Rc::new(move |_: &mut Window, cx: &mut App| {
		reveal_files.update(cx, |p, cx| p.reveal_space_file(&reveal_fid, cx));
	});

	Some(RightFileData {
		file_id: open.file_id.clone(),
		name,
		page: open.page.max(1),
		files_page: &model.files_page,
		hovered_citation_page,
		body_scroll: &model.file_body_scroll,
		on_close,
		on_page,
		on_enlarge,
		on_reveal,
	})
}

fn space_workspace(model: &ProgressModel, shown: &Shown, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let three_col = fits_three_columns(room.size.width);
	let two_col = fits_two_columns(room.size.width);
	let left = three_col.then(|| space_left_from_progress(model, shown, None, None, true, window, cx));
	let middle = space_middle_sheet(model, shown, room, two_col, window, cx);

	let tab_page = model.page.clone();
	let tab_space = model.space.id.clone();
	let on_select_tab = Rc::new(move |tab: RightTab, _: &mut Window, cx: &mut App| {
		tab_page.update(cx, |p, cx| p.select_right_tab(tab_space.clone(), tab, cx));
	});
	let deadlines_body = space_right_deadlines_body(model, shown, !two_col, window, cx);
	let open_file = space_right_file_data(model, shown, false, None);
	let right = right_workspace_column(
		RightWorkspaceModel {
			workspace_key: model.space.id.clone(),
			space_color: Some(model.space.color_index),
			active_tab: model.right_tab,
			plan: None,
			kept: &[],
			open_file,
			deadlines_body,
			urgent_deadline_badge: shown.urgent_deadline_badge.clone(),
			on_select_tab,
			scroll: &model.side_scroll,
			scrollable: two_col,
		},
		window,
		cx,
	);

	let shell = three_column_shell(
		ThreeColSpec {
			id: PAGE,
			room,
			max_w: None,
			left_open: model.left_open,
			right_open: model.right_open,
			left,
			middle,
			right: Some(right),
		},
		window,
		cx,
	);
	div()
		.id(reg_fills(&format!("{PAGE}:{}", room.width.name()), "Space workspace fills page area under top bar"))
		.size_full()
		.child(shell)
		.test_support()
		.into_any_element()
}

fn space_middle_sheet(model: &ProgressModel, shown: &Shown, room: Room, wide: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let inner_w = middle_inner_width(room, model.left_open, model.right_open);
	let page_toggle = model.page.clone();
	let on_toggle_earlier = Rc::new(move |_: &mut Window, cx: &mut App| {
		page_toggle.update(cx, |p, cx| {
			p.earlier.toggle(cx);
			cx.notify();
		});
	});
	let qc_frame = model.frame.clone();
	let qc_space = model.space.id.clone();
	let on_quick_check = Some(Rc::new(move |_: &mut Window, cx: &mut App| {
		qc_frame.update(cx, |f, cx| f.open_quick_check(qc_space.clone(), cx));
	}) as Rc<dyn Fn(&mut Window, &mut App)>);

	let swap_moves = SwapMoves { from: (px(0.), px(0.)), ..cx.look().moves.page };
	let drawn = model.page.update(cx, |p, cx| p.draw_inline_swap(swap_moves, window, cx));
	let middle_contents = match (&drawn.content, model.cheat_sheet_model.as_deref()) {
		(MiddleInline::CheatSheet { title, .. }, Some(sheet_model)) => inline_sheet_contents(
			InlineSheetSpec {
				title,
				space_color: model.space.color_index,
				model: sheet_model,
				ask_model: &model.ask_model,
				frame: &model.frame,
				scroll: &model.inline_scroll,
				fill_height: wide,
				inner_w,
			},
			window,
			cx,
		),
		_ if !model.has_folder_or_files => folderless_middle_contents(model, shown, room, wide, on_toggle_earlier, window, cx),
		_ => middle_sheet_default_contents(
			MiddleSheetSpec {
				page: PAGE,
				space_color: Some(model.space.color_index),
				headline: shown.headline.clone(),
				continue_hero: shown.continue_hero.as_ref(),
				due_reviews: shown.due_reviews,
				on_quick_check,
				ask_model: &model.ask_model,
				show_space_picker: false,
				show_earlier: !wide,
				earlier: &shown.earlier,
				total_sessions: shown.total_sessions,
				earlier_expanded: model.earlier_expanded,
				earlier_expanded_at: model.earlier_expanded_at,
				show_row_space_square: false,
				on_toggle_earlier,
				frame: &model.frame,
				scroll: &model.scroll,
				fill_height: wide,
			},
			window,
			cx,
		),
	};
	let guarded = if drawn.leaving { motion::inert(div().size_full().flex().flex_col().child(middle_contents)).into_any_element() } else { middle_contents };
	middle_sheet_frame(PAGE, Some(model.space.color_index), wide, guarded, drawn.opacity, cx)
}

fn space_made_actions(model: &ProgressModel, shown: &Shown, selected_sheet_id: Option<&str>) -> Vec<MadeFooterAction> {
	let mock_page = model.page.clone();
	let mut actions = vec![MadeFooterAction {
		thing: "take-mock",
		icon: IconName::CalendarClock,
		label: "Take a mock",
		selected: false,
		on_click: Rc::new(move |window, cx| mock_page.update(cx, |p, cx| p.open_take_mock(window, cx))),
	}];
	let space_key = space_sheet_key(&model.space.id);
	let has_space_sheet = shown
		.made
		.iter()
		.any(|item| matches!(&item.kind, MadeKind::CheatSheet { deadline_id, .. } if deadline_id.as_ref() == space_key));
	if !has_space_sheet {
		let sheet_frame = model.frame.clone();
		let space_id = model.space.id.clone();
		let target: SharedString = space_key.into();
		let selected = selected_sheet_id == Some(target.as_ref());
		actions.push(MadeFooterAction {
			thing: "cheat-sheet",
			icon: IconName::FileText,
			label: "New cheat sheet",
			selected,
			on_click: Rc::new(move |_, cx| {
				sheet_frame.update(cx, |f, cx| f.open_cheat_sheet_inline(Some(space_id.clone()), target.clone(), None, cx));
			}),
		});
	}
	actions
}
