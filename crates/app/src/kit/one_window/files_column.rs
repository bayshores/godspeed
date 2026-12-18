//! The lists of a space's sidebar: the Find well and the `Space overview` row pinned at the top,
//! then in one scroll the `Chats` list, the `Files` list (collapsible groups, 2-line wrapped
//! names, a quiet `Add files` empty state, a stepped `reading_file_id` pulse via `wake_at`) and
//! the `Made` list.

use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::InputState;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Hsla, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use super::chats_rail::{CHAT_ROW, ChatsRailSpec, HEAD_ROOM, ROW_SIDE, chats_section, find_well, space_overview_row};
use super::file_row::{FileRow, file_row};
use super::made_list::made_list;
use crate::derive::one_window::{LeftChatRow, LeftFileGroup, LeftFileRow, LeftFilesView, MadeItem};
use crate::frame::Frame;
use crate::kit::cull::{ViewportBand, ViewportSlot, plan_viewport};
use crate::kit::files_in::{DropSpec, OnPaths, drop_zone_fill};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pencil::wake_at;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::scroll_edges::under_panel_fades;
use crate::kit::words::{Role, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::{ROW_GAP, ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::motion::fill::sliding;
use crate::motion::glide::glide_open;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};
use crate::pages::space_files::SpaceFileTools;

pub(crate) type KeyCallback = Rc<dyn Fn(SharedString, &mut Window, &mut App)>;

pub(crate) const PAGE: &str = "sidebar";
/// Milliseconds per discrete opacity step for the calm `reading_file_id` pulse (`4 * 300 = 1200 ms`).
const READING_PULSE_STEP_MS: u64 = 300;
const READING_PULSE_ALPHAS: [f32; 4] = [0.10, 0.18, 0.26, 0.18];

/// Computes the discrete pulse tint opacity and milliseconds until the next step (`0` when reduced).
pub(crate) fn reading_pulse_alpha(elapsed_ms: u64, reduced: bool) -> (f32, u64) {
	if reduced {
		return (0.18, 0);
	}
	let step = ((elapsed_ms / READING_PULSE_STEP_MS) as usize) % READING_PULSE_ALPHAS.len();
	let wait_ms = (READING_PULSE_STEP_MS - (elapsed_ms % READING_PULSE_STEP_MS)).max(1);
	(READING_PULSE_ALPHAS[step], wait_ms)
}

/// Inputs for the lists of a space's sidebar.
pub(crate) struct SidebarListsSpec<'a> {
	pub(crate) space: &'a SharedString,
	pub(crate) space_color: usize,
	pub(crate) active_chat_id: Option<&'a SharedString>,
	pub(crate) chats: &'a [LeftChatRow],
	pub(crate) total_chats: usize,
	pub(crate) chats_expanded: bool,
	pub(crate) chats_expanded_at: Option<Moment>,
	/// The one Find field, which finds the chats and the files.
	pub(crate) find_input: &'a Entity<InputState>,
	pub(crate) find_query: &'a str,
	pub(crate) files_view: &'a LeftFilesView,
	pub(crate) selected_file_id: Option<&'a str>,
	pub(crate) reading_file_id: Option<&'a SharedString>,
	pub(crate) collapsed: &'a HashSet<SharedString>,
	/// The tools under each file's More key.
	pub(crate) file_tools: &'a Entity<SpaceFileTools>,
	pub(crate) made: &'a [MadeItem],
	/// What scrolls the lists; the files list draws only the rows in its sight.
	pub(crate) scroll: &'a ScrollHandle,
	pub(crate) frame: &'a Entity<Frame>,
	pub(crate) on_overview: OnPress,
	pub(crate) on_new_chat: OnPress,
	pub(crate) on_clear_find: OnPress,
	pub(crate) on_open_chat: KeyCallback,
	pub(crate) on_toggle_all_chats: OnPress,
	pub(crate) on_add_files: OnPress,
	pub(crate) on_drop_paths: OnPaths,
	pub(crate) on_toggle_group: KeyCallback,
	pub(crate) on_open_file: KeyCallback,
}

/// The lists of a space's sidebar: the Find well and `Space overview` stay put, and the chats,
/// the files and what was made scroll under them.
pub(crate) fn sidebar_lists(spec: SidebarListsSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let finding = !spec.find_query.trim().is_empty();
	let find = find_well(PAGE, spec.find_input, !spec.find_query.is_empty(), spec.on_clear_find.clone(), cx);
	let overview = space_overview_row(spec.space_color, spec.active_chat_id.is_none(), spec.on_overview.clone(), cx);
	let chats = chats_section(
		ChatsRailSpec {
			page: PAGE,
			spot: cx.look().tokens.spaces[spec.space_color % cx.look().tokens.spaces.len()].spot,
			active_chat_id: spec.active_chat_id,
			chats: spec.chats,
			total_chats: spec.total_chats,
			chats_expanded: spec.chats_expanded,
			chats_expanded_at: spec.chats_expanded_at,
			finding,
			on_new_chat: spec.on_new_chat.clone(),
			on_open_chat: spec.on_open_chat.clone(),
			on_toggle_all_chats: spec.on_toggle_all_chats.clone(),
		},
		window,
		cx,
	);
	let files = files_section(&spec, finding, window, cx);
	let made = (!spec.made.is_empty()).then(|| made_list(PAGE, spec.made, &spec.on_open_file, spec.frame, window, cx));
	let files_and_below = v_flex().w_full().flex_1().gap(px(14.)).child(files).children(made);
	let files_drop = drop_zone_fill(
		DropSpec {
			id: reg_fills("sidebar:drop", "fills the Files section to the bottom of the sidebar so files can be dropped there"),
			page: PAGE,
			thing: "files".into(),
			label: "Drop files or a folder here".into(),
		},
		files_and_below,
		spec.on_drop_paths,
		cx,
	);
	let lists = v_flex().w_full().min_h_full().gap(px(14.)).pb(px(12.)).child(chats).child(files_drop);
	let scroller = div().id(reg("scroll:sidebar")).flex_1().min_h_0().w_full().overflow_y_scroll().track_scroll(spec.scroll).child(lists).test_support();
	let body = under_panel_fades(scroller, spec.scroll).flex_1().min_h_0();
	v_flex().w_full().h_full().min_h_0().min_w_0().gap(px(8.)).child(find).child(overview).child(body).into_any_element()
}

/// Where the files list starts in the scroll when it follows `chats` chat rows, near enough for
/// drawing only the rows in sight.
fn below_chats(chats: usize) -> f32 {
	80. + chats as f32 * 38.
}

/// The files list, under a head whose key adds files.
fn files_section(spec: &SidebarListsSpec<'_>, filtering: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let pulse_alpha = reading_pulse_for(spec.reading_file_id, window, cx);

	let tokens = &cx.look().tokens;
	let spot = tokens.spaces[spec.space_color % tokens.spaces.len()].spot;
	let empty_space = spec.files_view.is_empty() && !filtering;

	// Adding files is the word tile the empty page uses, never a bare "+".
	let on_add = spec.on_add_files.clone();
	let add_btn = keys::plain_plus(PAGE, "add", "Add files", cx).on_click(move |_, window, cx| on_add(window, cx));

	if empty_space {
		return v_flex()
			.id(reg("sidebar:files"))
			.w_full()
			.flex_none()
			.gap(px(8.))
			.child(
				h_flex()
					.id(reg("sidebar:head"))
					.w_full()
					.py(px(HEAD_ROOM))
					.pl(px(ROW_SIDE))
					.items_center()
					.justify_between()
					.gap(px(8.))
					.child(Words::new("Files", Role::Body, tokens.text.one).named(PAGE, "heading"))
					.child(add_btn)
					.test_support(),
			)
			.test_support()
			.into_any_element();
	}

	let header = h_flex()
		.id(reg("sidebar:head"))
		.w_full()
		.flex_none()
		.py(px(HEAD_ROOM))
		.pl(px(ROW_SIDE))
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(Words::new("Files", Role::Body, tokens.text.one).named(PAGE, "heading"))
		.child(add_btn)
		.test_support();

	let empty_msg = (spec.files_view.is_empty() && filtering).then(|| {
		div()
			.px(px(ROW_SIDE))
			.py(px(8.))
			.child(Words::new("No matching files.", Role::Ui, tokens.text.three).named(PAGE, "empty-filter"))
	});

	let items = build_file_items(spec, spot, filtering, pulse_alpha, window, cx);
	v_flex()
		.id(reg("sidebar:files"))
		.w_full()
		.gap(px(6.))
		.child(header)
		.child(v_flex().w_full().gap(px(ROW_GAP)).children(items).children(empty_msg))
		.test_support()
		.into_any_element()
}

/// Schedules a stepped `wake_at` timer ONLY while `reading_file_id` is `Some` and motion is not
/// reduced, ensuring zero idle redraws at rest.
fn reading_pulse_for(reading_file_id: Option<&SharedString>, window: &mut Window, cx: &mut App) -> Option<f32> {
	let id = reading_file_id?;
	let now = cx.background_executor().now();
	let started = window.use_keyed_state(gpui_kit::ElementId::Name("sidebar:reading-pulse".into()), cx, |_, _| (id.clone(), now));
	let existing = {
		let cur = started.read(cx);
		(&cur.0 == id).then_some(cur.1)
	};
	let start_time: Instant = match existing {
		Some(t) => t,
		None => {
			started.update(cx, |slot, _| *slot = (id.clone(), now));
			now
		}
	};
	let reduced = cx.reduce_motion();
	let elapsed_ms = now.saturating_duration_since(start_time).as_millis() as u64;
	let (alpha, wait_ms) = reading_pulse_alpha(elapsed_ms, reduced);
	if !reduced && wait_ms > 0 {
		wake_at(now + Duration::from_millis(wait_ms), window, cx);
	}
	Some(alpha)
}

/// Builds the root files block and collapsible folder blocks, each with smooth open/close glide
/// and a subtle vertical indent guide line beside files inside a folder.
fn build_file_items(
	spec: &SidebarListsSpec<'_>,
	spot: Hsla,
	filtering: bool,
	pulse_alpha: Option<f32>,
	window: &mut Window,
	cx: &mut App,
) -> Vec<AnyElement> {
	const CULL_MIN: usize = 24;
	const GROUP_ROW_H: f32 = 34.;
	const FILE_ROW_H: f32 = 58.;
	const OVERSCAN_PX: f32 = 360.;

	let reading_id = spec.reading_file_id.map(SharedString::as_ref);
	let (picked_tone, radius, guide_tone) = {
		let tokens = &cx.look().tokens;
		(tokens.choice.picked, tokens.radius.key, tokens.surface.placeholder)
	};
	let total_visible: usize = spec.files_view.root_files.len()
		+ spec
			.files_view
			.groups
			.iter()
			.map(|g| {
				let expanded = filtering || !spec.collapsed.contains(&g.key);
				1 + if expanded { g.files.len() } else { 0 }
			})
			.sum::<usize>();
	let cull = total_visible > CULL_MIN;
	let raw = cull.then(|| ViewportBand::from_scroll(spec.scroll, OVERSCAN_PX).unwrap_or(ViewportBand { top: 0., bottom: 1200. }));
	let files_from = below_chats(spec.chats.len());

	let render_file = |file: &LeftFileRow, indented: bool, window: &mut Window, cx: &mut App| {
		file_row(
			FileRow {
				file,
				space: spec.space,
				tools: spec.file_tools,
				spot,
				left: if indented { ROW_SIDE + CHEVRON + AFTER_CHEVRON } else { ROW_SIDE },
				selected: spec.selected_file_id == Some(file.id.as_ref()),
				reading_wash: if reading_id == Some(file.id.as_ref()) { pulse_alpha } else { None },
				on_open: &spec.on_open_file,
			},
			window,
			cx,
		)
	};

	let render_slice = |files: &[LeftFileRow], indented: bool, y_offset: f32, slide_id: &str, window: &mut Window, cx: &mut App| -> AnyElement {
		let is_picked = |file: &LeftFileRow| spec.selected_file_id == Some(file.id.as_ref());
		let (rows, picked): (Vec<AnyElement>, Option<usize>) = if let Some(raw) = raw {
			let band = ViewportBand { top: (raw.top - y_offset).max(0.), bottom: (raw.bottom - y_offset).max(600.) };
			let slots = plan_viewport(files.len(), ROW_GAP, band, |idx| {
				let file = &files[idx];
				(FILE_ROW_H, idx <= 1 || is_picked(file) || reading_id == Some(file.id.as_ref()))
			});
			let at = slots.iter().position(|slot| matches!(slot, ViewportSlot::Item(idx) if is_picked(&files[*idx])));
			let rows = slots
				.into_iter()
				.map(|slot| match slot {
					ViewportSlot::Gap(h) => div().w_full().flex_none().h(px(h)).into_any_element(),
					ViewportSlot::Item(idx) => render_file(&files[idx], indented, window, cx),
				})
				.collect();
			(rows, at)
		} else {
			let rows = files.iter().map(|file| render_file(file, indented, window, cx)).collect();
			let at = files.iter().position(is_picked);
			(rows, at)
		};
		sliding(slide_id, v_flex().w_full().gap(px(ROW_GAP)).children(rows), picked, picked_tone, radius, window, cx)
	};

	let mut items: Vec<AnyElement> = Vec::new();
	let mut cursor_y = files_from;
	if !spec.files_view.root_files.is_empty() {
		items.push(render_slice(&spec.files_view.root_files, false, cursor_y, "sidebar-files-root", window, cx));
		cursor_y += spec.files_view.root_files.len() as f32 * (FILE_ROW_H + ROW_GAP);
	}

	for (g_idx, group) in spec.files_view.groups.iter().enumerate() {
		let expanded = filtering || !spec.collapsed.contains(&group.key);
		let extra_top = g_idx == 0 && !spec.files_view.root_files.is_empty();
		let head = group_header(spec.space, group, expanded, &spec.on_toggle_group, window, cx);
		let head = if extra_top { div().w_full().pt(px(8.)).child(head).into_any_element() } else { head };
		cursor_y += GROUP_ROW_H + ROW_GAP + if extra_top { 8. } else { 0. };

		let files_list = render_slice(&group.files, true, cursor_y, &format!("sidebar-files-group:{}", group.key), window, cx);
		let guide = div()
			.absolute()
			.left(px(GUIDE_LEFT))
			.top(px(4.))
			.bottom(px(4.))
			.w(px(GUIDE_W))
			.rounded(px(1.))
			.bg(guide_tone);
		let folder_body = div().w_full().pt(px(ROW_GAP)).child(div().relative().w_full().child(guide).child(files_list));

		// Suppress height glide while filtering so each keystroke responds immediately.
		let body = if filtering {
			folder_body.into_any_element()
		} else {
			glide_open(&format!("sidebar-folder:{}:{}", spec.space, group.key), expanded, folder_body, window, cx)
		};
		if expanded {
			cursor_y += group.files.len() as f32 * (FILE_ROW_H + ROW_GAP);
		}
		items.push(v_flex().w_full().child(head).child(body).into_any_element());
	}
	items
}

/// A group's chevron and the gap to its name: a file in the group starts under that name.
const CHEVRON: f32 = 12.;
const AFTER_CHEVRON: f32 = 8.;
/// Folder icon size and gap inside a folder header row.
const FOLDER_ICON: f32 = 14.;
const FOLDER_GAP: f32 = 6.;
/// Subtle 2 px vertical guide line aligned with the center of the folder's chevron.
const GUIDE_W: f32 = 2.;
const GUIDE_LEFT: f32 = ROW_SIDE + (CHEVRON - GUIDE_W) / 2.;

fn group_header(space: &SharedString, group: &LeftFileGroup, expanded: bool, on_toggle: &KeyCallback, window: &mut Window, cx: &mut App) -> AnyElement {
	let turn_move = cx.look().moves.turn;
	let degrees = window.with_element_namespace(ElementId::Name(format!("sidebar-folder-chevron:{space}:{}", group.key).into()), |window| {
		motion::to("chevron", if expanded { 90. } else { 0. }, turn_move, Travel::Place, window, cx)
	});
	let tokens = &cx.look().tokens;
	let key = group.key.clone();
	let toggle = on_toggle.clone();
	let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(degrees.round() as i32).size(px(CHEVRON)).color(tokens.text.three);
	let folder_icon = PixelIcon::new(PixelGlyph::Folder).size(px(FOLDER_ICON)).color(tokens.text.three);
	Key::new(ctl(PAGE, &format!("group-{}", group.key)), KeyKind::Row)
		.list_row()
		.w_full()
		.min_h(px(CHAT_ROW))
		.px(px(ROW_SIDE))
		.py(px(5.))
		.gap(px(FOLDER_GAP))
		.aria_expanded(expanded)
		.child(chevron)
		.child(folder_icon)
		.child(div().flex_1().min_w_0().child(Words::new(group.label.clone(), Role::Ui, tokens.text.two).medium().named(PAGE, &format!("group-{}", group.key)).cut()))
		.on_click(move |_, window, cx| toggle(key.clone(), window, cx))
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn reading_pulse_steps_calmly_over_1200ms_and_stays_static_under_reduced_motion() {
		assert_eq!(reading_pulse_alpha(0, false), (0.10, 300));
		assert_eq!(reading_pulse_alpha(150, false), (0.10, 150));
		assert_eq!(reading_pulse_alpha(300, false), (0.18, 300));
		assert_eq!(reading_pulse_alpha(600, false), (0.26, 300));
		assert_eq!(reading_pulse_alpha(900, false), (0.18, 300));
		assert_eq!(reading_pulse_alpha(1200, false), (0.10, 300));
		assert_eq!(reading_pulse_alpha(500, true), (0.18, 0));
	}
}
