//! The lists of a space's sidebar: the Find well pinned at the top, then in one scroll the `Chats`
//! list, the `Files` list (collapsible groups, one-line names, a breathing wash on the file the
//! teacher reads) and the `Made` list.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::component::input::InputState;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::base::ElementExt as _;
use gpui_kit::{AnyElement, App, ElementId, Entity, Hsla, Pixels, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use super::chats_rail::{CHAT_ROW, ChatsRailSpec, HEAD_ROOM, ROW_SIDE, UNDER_HEAD, chats_section, find_well, head_height, head_plus};
use super::file_row::{FileRow, file_row};
use super::made_list::{made_head, made_list};
use crate::derive::one_window::{LeftChatRow, LeftFileRow, LeftFilesView, MadeItem};
use crate::frame::Frame;
use crate::kit::cull::{ViewportBand, ViewportSlot, plan_viewport};
use crate::kit::fold::chevron_degrees;
use crate::kit::files_in::{DropSpec, OnPaths, drop_zone_fill};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::scroll_edges::{under_panel_fades, under_sheet_fades};
use crate::kit::words::{Role, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::changing::{Named, changing, changing_box, newest, with_the_words};
use crate::kit::{ROW_GAP, ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::tokens::Tokens;
use crate::motion::fill::sliding_pick;
use crate::motion::rows::{Slot, listed, room_line};
use crate::motion::{Travel, to};
use crate::motion::words::Layer;
use crate::pages::space_files::SpaceFileTools;

pub(crate) type KeyCallback = Rc<dyn Fn(SharedString, &mut Window, &mut App)>;

pub(crate) const PAGE: &str = "sidebar";
/// What the Files list keeps its rows by, apart from the chats' (`listed`).
const FILES_LIST: &str = "sidebar-files";
/// What a space's sidebar lists in its rows, which slide to another space's on a tab switch.
#[derive(Clone)]
pub(crate) struct SpaceRows<'a> {
	pub(crate) space: &'a SharedString,
	pub(crate) space_color: usize,
	pub(crate) active_chat_id: Option<&'a SharedString>,
	pub(crate) chats: &'a [LeftChatRow],
	pub(crate) total_chats: usize,
	pub(crate) chats_expanded: bool,
	pub(crate) files_view: &'a LeftFilesView,
	pub(crate) selected_file_id: Option<&'a str>,
	pub(crate) reading_file_id: Option<&'a SharedString>,
	pub(crate) collapsed: &'a HashSet<SharedString>,
	pub(crate) made: &'a [MadeItem],
}

/// Inputs for the lists of a space's sidebar.
pub(crate) struct SidebarListsSpec<'a> {
	/// The rows of the space shown, last, and over them those of the spaces it replaces while they
	/// leave.
	pub(crate) rows: Vec<Layer<SpaceRows<'a>>>,
	/// How far down the lists still are as a switch scrolls them to their top: they stay that much
	/// taller than their sight, so their scroll is never cut short as their rows close up.
	pub(crate) down: Pixels,
	/// The one Find field, which finds the chats and the files.
	pub(crate) find_input: &'a Entity<InputState>,
	pub(crate) find_query: &'a str,
	/// The tools under each file's More key.
	pub(crate) file_tools: &'a Entity<SpaceFileTools>,
	/// What scrolls the lists; the files list draws only the rows in its sight.
	pub(crate) scroll: &'a ScrollHandle,
	/// Whether the sidebar is laid over the page (`Slide::covers_page`).
	pub(crate) over_page: bool,
	pub(crate) frame: &'a Entity<Frame>,
	pub(crate) on_new_chat: OnPress,
	pub(crate) on_clear_find: OnPress,
	pub(crate) on_open_chat: KeyCallback,
	pub(crate) on_toggle_all_chats: OnPress,
	pub(crate) on_add_files: OnPress,
	pub(crate) on_drop_paths: OnPaths,
	pub(crate) on_toggle_group: KeyCallback,
	pub(crate) on_open_file: KeyCallback,
}

/// The lists of a space's sidebar: the Find well stays put, and the chats,
/// the files and what was made scroll under them. On a tab switch the heads hold still and the
/// rows slide with the page's words.
pub(crate) fn sidebar_lists(spec: SidebarListsSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	if spec.rows.is_empty() {
		return div().into_any_element();
	}
	let finding = !spec.find_query.trim().is_empty();
	let find = find_well(PAGE, spec.find_input, !spec.find_query.is_empty(), spec.on_clear_find.clone(), window, cx);
	let chats = chats_section(
		ChatsRailSpec { rows: &spec.rows, finding, on_new_chat: spec.on_new_chat.clone(), on_open_chat: spec.on_open_chat.clone(), on_toggle_all_chats: spec.on_toggle_all_chats.clone() },
		window,
		cx,
	);
	let files = files_section(&spec, finding, window, cx);
	let made = made_section(&spec, finding, window, cx);
	let files_and_below = v_flex().w_full().flex_1().child(files).children(made);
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
	let lists = v_flex().w_full().min_h_full().when(spec.down > px(0.), |lists| lists.min_h(spec.scroll.bounds().size.height + spec.down)).gap(px(LISTS_GAP)).pb(px(12.)).child(chats).child(files_drop);
	let scroller = div().id(reg("scroll:sidebar")).flex_1().min_h_0().w_full().overflow_y_scroll().track_scroll(spec.scroll).child(lists).test_support();
	let faded = if spec.over_page { under_panel_fades(scroller, spec.scroll) } else { under_sheet_fades(scroller, spec.scroll) };
	let body = faded.flex_1().min_h_0();
	v_flex().w_full().h_full().min_h_0().min_w_0().gap(px(8.)).child(find).child(body).into_any_element()
}

/// Between the Chats list and the Files list.
const LISTS_GAP: f32 = 14.;

/// Above and below the words of a list row.
pub(super) const ROW_PAD: f32 = 5.;

/// How high a row of the Files list comes out at the text size in use. The hidden rows are counted
/// with it, so the list never moves as rows come into sight.
fn row_height(tokens: &Tokens) -> f32 {
	CHAT_ROW.max(f32::from(tokens.type_.ui.line) + 2. * ROW_PAD)
}

/// Where the files list starts in the scroll when it follows `chats` chat rows and their Show all
/// row, near enough for drawing only the rows in sight. A chat's row is as high as a file's.
fn below_chats(chats: usize, tokens: &Tokens) -> f32 {
	2. * head_height(tokens) + 3. * UNDER_HEAD + LISTS_GAP + (chats + 1) as f32 * (row_height(tokens) + ROW_GAP)
}

/// The files list, under a head whose key adds files. The list is as tall as the rows it shows
/// (`changing_box`), so on a tab switch the rows leaving are cut as they fade and never lie over
/// what is under it.
fn files_section(spec: &SidebarListsSpec<'_>, filtering: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let on_add = spec.on_add_files.clone();
	let add_btn = head_plus("add", "Add files", cx).on_click(move |_, window, cx| on_add(window, cx));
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

	// Each keystroke of Find shows the space's files at once, and none of the space left.
	let layers = if filtering { newest(&spec.rows) } else { &spec.rows };
	let moving = Cell::new(false);
	let rows = changing(PAGE, layers, |rows, named| Some(files_list(spec, rows, named, (filtering, &moving), window, cx)));
	let rows = if filtering { rows.into_any_element() } else { changing_box(PAGE, "files-list", layers, moving.get(), rows, window, cx) };
	v_flex().id(reg("sidebar:files")).w_full().flex_none().child(header).child(rows).test_support().into_any_element()
}

/// One space's files under the head, and "No matching files." when Find finds none. A list with
/// nothing to show draws nothing, and the gap above its rows comes and goes with them.
fn files_list(spec: &SidebarListsSpec<'_>, rows: &SpaceRows<'_>, named: &Named, (filtering, moving): (bool, &Cell<bool>), window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let spot = tokens.spaces[rows.space_color % tokens.spaces.len()].spot;
	let (radius, ink) = (tokens.radius.row, tokens.text.three);
	let (listed, picked) = build_file_rows(spec, rows, named, (spot, filtering, moving), window, cx);
	let none_found = no_matching_files(&named.page, rows.space, rows.files_view.is_empty() && filtering, ink, moving, window, cx);
	let gap = to(format!("files-gap:{}", rows.space), if listed.is_empty() && none_found.is_none() { 0. } else { UNDER_HEAD }, cx.look().moves.glide, Travel::Place, window, cx);
	let list = v_flex().w_full().gap(px(ROW_GAP)).children(listed).children(none_found);
	div().w_full().pt(px(gap)).child(sliding_pick(&format!("{}-files:{}", named.page, rows.space), list, picked, radius, window, cx)).into_any_element()
}

/// "No matching files." in a room of its own, so it fades in and out and the rows around it glide.
fn no_matching_files(page: &str, space: &SharedString, none_found: bool, ink: Hsla, moving: &Cell<bool>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let id = ElementId::Name(format!("room:{page}:{space}:no-files").into());
	let words = Words::new("No matching files.", Role::Ui, ink).named(page, "empty-filter");
	room_line(&id, none_found, px(ROW_GAP), moving, |_, _| Some(div().w_full().px(px(ROW_SIDE)).py(px(8.)).child(words).into_any_element()), window, cx)
}

/// What was made, under its head. On a tab switch the head holds still, as open as the share of
/// spaces shown that made something (`with_the_words`), and the rows slide in a box as tall as
/// them. What a space left made holds where it stood while it fades and the box closes over it,
/// rather than rising with the lists above it as they close up, and only what was in the lists'
/// sight as the switch began shows; all of it leaves unseen once Find is typed.
fn made_section(spec: &SidebarListsSpec<'_>, finding: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let made = |rows: &SpaceRows<'_>| !rows.made.is_empty();
	let top = window.use_keyed_state(ElementId::Name(format!("{PAGE}:made-top").into()), cx, |_, _| Rc::new(Cell::new(px(f32::MAX)))).read(cx).clone();
	let began = as_the_switch_began(&spec.rows, (top.get(), spec.scroll.bounds().bottom()), window, cx);
	let unseen = began.is_some_and(|(from, sight)| from >= sight) || finding;
	// Where the rows' box stood as the switch began, and how much of it was in sight.
	let (held, seen) = began.map_or((px(0.), px(0.)), |(from, sight)| (from - top.get(), sight - from));
	let has = spec.rows.last().is_some_and(|layer| made(&layer.words));
	if unseen && !has {
		return None;
	}
	let layers = if unseen { newest(&spec.rows) } else { &spec.rows };
	let share = with_the_words(PAGE, "made", if has { 1. } else { 0. }, layers, window, cx);
	if share <= 0. && !layers.iter().any(|layer| made(&layer.words)) {
		return None;
	}
	let head = div().w_full().h(px(head_height(&cx.look().tokens) * share)).overflow_hidden().opacity(share).child(made_head(PAGE, cx));
	// The rows of a space left whose top was in sight, each one line, under the gap below the head.
	let in_sight = ((f32::from(seen) - UNDER_HEAD) / (CHAT_ROW + ROW_GAP)).ceil().max(0.) as usize;
	let rows = changing(PAGE, layers, |rows, named| {
		made(rows).then(|| {
			let shown = if named.live { rows.made } else { &rows.made[..in_sight.min(rows.made.len())] };
			let list = div().w_full().pt(px(UNDER_HEAD)).child(made_list(named, shown, &spec.on_open_file, spec.frame, window, cx));
			if named.live { list.into_any_element() } else { div().relative().top(held).h(seen).overflow_hidden().child(list).into_any_element() }
		})
	});
	let rows = div().w_full().child(changing_box(PAGE, "made-list", layers, false, rows, window, cx)).on_prepaint(move |bounds, _, _| top.set(bounds.top()));
	Some(v_flex().w_full().pt(px(MADE_ABOVE * share)).child(head).child(rows).into_any_element())
}

/// For the switch `layers` show, where the Made rows' box stood and where the lists' sight ended
/// (`now`), as on the switch's first frame; none while no switch plays.
fn as_the_switch_began(layers: &[Layer<SpaceRows<'_>>], now: (Pixels, Pixels), window: &mut Window, cx: &mut App) -> Option<(Pixels, Pixels)> {
	let began = window.use_keyed_state(ElementId::Name(format!("{PAGE}:made-began").into()), cx, |_, _| None::<(u32, Pixels, Pixels)>);
	let (newest, leaving) = layers.split_last()?;
	if leaving.is_empty() {
		return None;
	}
	match *began.read(cx) {
		Some((change, from, sight)) if change == newest.change => Some((from, sight)),
		_ => {
			began.update(cx, |began, _| *began = Some((newest.change, now.0, now.1)));
			Some(now)
		}
	}
}

/// Between the Files list and the Made head.
const MADE_ABOVE: f32 = 14.;

/// One row of the Files list: a group's head or a file. Rows are told apart by `id` across the
/// whole list, so a file that changes group is the same row.
#[derive(Clone)]
struct FileEntry {
	id: SharedString,
	what: FileEntryOf,
}

#[derive(Clone)]
enum FileEntryOf {
	/// A group's head, as open as it was.
	Head { key: SharedString, label: SharedString, expanded: bool },
	/// A file, and whether it is in a group.
	File { file: LeftFileRow, in_group: bool },
}

/// The Files list's rows, taking no press while they leave, and where among them the picked file's
/// row is. A group head or a file comes and goes with its room (`listed`): a group shut, a file
/// removed or Find narrowing the list leaves it in place while it fades and its room closes.
fn build_file_rows(
	spec: &SidebarListsSpec<'_>,
	rows: &SpaceRows<'_>,
	named: &Named,
	(spot, filtering, moving): (Hsla, bool, &Cell<bool>),
	window: &mut Window,
	cx: &mut App,
) -> (Vec<AnyElement>, Option<usize>) {
	const CULL_MIN: usize = 24;
	const OVERSCAN_PX: f32 = 360.;

	let (page, live) = (named.page.as_str(), named.live);
	let room_id = |id: &SharedString| ElementId::Name(format!("room:{page}:{}:{id}", rows.space).into());
	let mut entries: Vec<(FileEntry, bool)> = Vec::new();
	for file in &rows.files_view.root_files {
		entries.push((FileEntry { id: format!("file-{}", file.id).into(), what: FileEntryOf::File { file: file.clone(), in_group: false } }, true));
	}
	for group in &rows.files_view.groups {
		let expanded = filtering || !rows.collapsed.contains(&group.key);
		let head = FileEntryOf::Head { key: group.key.clone(), label: group.label.clone(), expanded };
		entries.push((FileEntry { id: format!("group-{}", group.key).into(), what: head }, true));
		for file in &group.files {
			entries.push((FileEntry { id: format!("file-{}", file.id).into(), what: FileEntryOf::File { file: file.clone(), in_group: true } }, expanded));
		}
	}
	let now: Vec<(&FileEntry, bool)> = entries.iter().map(|(entry, wanted)| (entry, *wanted)).collect();
	let slots = listed((FILES_LIST, rows.space, live, true), &now, |entry| entry.id.clone(), room_id, moving, window, cx);

	let reading_id = rows.reading_file_id.map(SharedString::as_ref);
	let selected = |slot: &Slot<FileEntry>| matches!(&slot.row.what, FileEntryOf::File { file, .. } if slot.shown && rows.selected_file_id == Some(file.id.as_ref()));
	// The first group's head stands 8 points under the files above it, as long as any are drawn.
	// Each head glides its own gap, so one that comes to be the first as the first goes takes it
	// on gradually instead of in one frame.
	let root_drawn = slots.iter().take_while(|slot| matches!(slot.row.what, FileEntryOf::File { in_group: false, .. })).count() > 0;
	let first_head = slots.iter().position(|slot| matches!(slot.row.what, FileEntryOf::Head { .. }));
	let head_pad = |at: usize| if first_head == Some(at) && root_drawn { 8. } else { 0. };
	let glide = cx.look().moves.glide;
	let render = |at: usize, slot: &Slot<FileEntry>, window: &mut Window, cx: &mut App| {
		let id = room_id(&slot.row.id);
		let row = match &slot.row.what {
			FileEntryOf::Head { key, label, expanded } => {
				// Find opens every group it lists, so a press then would only show once Find is cleared.
				let still = !live || !slot.shown || filtering;
				let head = group_header(page, rows.space, (key, label), *expanded, &spec.on_toggle_group, window, cx).leaving(still).into_any_element();
				let pad = to(format!("files-head-pad:{}:{}", rows.space, slot.row.id), head_pad(at), glide, Travel::Place, window, cx);
				div().w_full().pt(px(pad)).child(head).into_any_element()
			}
			FileEntryOf::File { file, in_group } => file_row(
				FileRow {
					page,
					live: live && slot.shown,
					file,
					space: rows.space,
					tools: spec.file_tools,
					spot,
					left: if *in_group { ROW_SIDE + CHEVRON + AFTER_CHEVRON } else { ROW_SIDE },
					selected: rows.selected_file_id == Some(file.id.as_ref()),
					reading: reading_id == Some(file.id.as_ref()),
					on_open: &spec.on_open_file,
				},
				window,
				cx,
			),
		};
		// A head's box follows its gap as it glides, so the gap is the only move.
		let room = if matches!(slot.row.what, FileEntryOf::Head { .. }) { slot.room.following() } else { slot.room };
		room.row(&id, px(ROW_GAP), row, window, cx)
	};

	// Each row with whether it is the picked one, so a row that has gone never shifts the fill's place.
	let drawn: Vec<(bool, AnyElement)> = if slots.len() > CULL_MIN {
		let raw = ViewportBand::from_scroll(spec.scroll, OVERSCAN_PX).unwrap_or(ViewportBand { top: 0., bottom: 1200. });
		let tokens = &cx.look().tokens;
		let (row_h, files_from) = (row_height(tokens), below_chats(rows.chats.len(), tokens));
		// The name's field is taller than a row, so the row being renamed is always drawn.
		let renaming = spec.file_tools.read(cx).renaming();
		let band = ViewportBand { top: (raw.top - files_from).max(0.), bottom: (raw.bottom - files_from).max(600.) };
		// A row leaving takes only the room it has left, so one above the view closing never moves
		// the rows in it.
		let planned = plan_viewport(slots.len(), 0., band, |idx| {
			let slot = &slots[idx];
			let (pad, pinned) = match &slot.row.what {
				FileEntryOf::Head { .. } => (head_pad(idx), idx == 0),
				FileEntryOf::File { file, .. } => (
					0.,
					idx <= 1 || rows.selected_file_id == Some(file.id.as_ref()) || reading_id == Some(file.id.as_ref()) || renaming == Some(&file.id),
				),
			};
			((pad + row_h + ROW_GAP) * slot.share, pinned)
		});
		planned
			.into_iter()
			.filter_map(|slot| match slot {
				// The spacer takes the place of the rows and the gaps between them.
				ViewportSlot::Gap(h) => Some((false, div().w_full().flex_none().h(px((h - ROW_GAP).max(0.))).into_any_element())),
				ViewportSlot::Item(idx) => render(idx, &slots[idx], window, cx).map(|row| (selected(&slots[idx]), row)),
			})
			.collect()
	} else {
		slots.iter().enumerate().filter_map(|(idx, slot)| render(idx, slot, window, cx).map(|row| (selected(slot), row))).collect()
	};
	let at = drawn.iter().position(|(picked, _)| *picked);
	(drawn.into_iter().map(|(_, row)| row).collect(), at)
}

/// A group's chevron and the gap to its name: a file in the group starts under that name.
const CHEVRON: f32 = 12.;
const AFTER_CHEVRON: f32 = 8.;

fn group_header(page: &str, space: &SharedString, (key, label): (&SharedString, &SharedString), expanded: bool, on_toggle: &KeyCallback, window: &mut Window, cx: &mut App) -> Key {
	let degrees = chevron_degrees(&format!("{page}:{space}:{key}"), expanded, window, cx);
	let tokens = &cx.look().tokens;
	let toggled = key.clone();
	let toggle = on_toggle.clone();
	let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(degrees).size(px(CHEVRON)).color(tokens.text.three);
	Key::new(ctl(page, &format!("group-{key}")), KeyKind::Row)
		.list_row()
		.w_full()
		.min_h(px(CHAT_ROW))
		.px(px(ROW_SIDE))
		.py(px(ROW_PAD))
		.gap(px(AFTER_CHEVRON))
		.aria_expanded(expanded)
		.child(chevron)
		.child(div().flex_1().min_w_0().child(Words::new(label.clone(), Role::Ui, tokens.text.two).named(page, &format!("group-{key}")).cut()))
		.on_click(move |_, window, cx| toggle(toggled.clone(), window, cx))
}
