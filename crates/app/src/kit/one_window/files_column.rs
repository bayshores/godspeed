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

use super::chats_rail::{CHAT_ROW, ChatsRailSpec, HEAD_ROOM, ROW_SIDE, chats_section, find_well, head_plus};
use super::file_row::{FileRow, file_row};
use super::made_list::{made_head, made_list};
use crate::derive::leaving_rows::with_leaving;
use crate::derive::one_window::{LeftChatRow, LeftFileGroup, LeftFileRow, LeftFilesView, MadeItem};
use crate::frame::Frame;
use crate::kit::cull::{ViewportBand, ViewportSlot, plan_viewport};
use crate::kit::fold::chevron_degrees;
use crate::kit::files_in::{DropSpec, OnPaths, drop_zone_fill};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::scroll_edges::under_panel_fades;
use crate::kit::words::{Role, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::changing::{Named, changing, changing_box, newest, with_the_words};
use crate::kit::{ROW_GAP, ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::motion::fill::sliding;
use crate::motion::moment::Moment;
use crate::motion::redraw_next_frame;
use crate::motion::room::Room;
use crate::motion::words::Layer;
use crate::pages::space_files::SpaceFileTools;

pub(crate) type KeyCallback = Rc<dyn Fn(SharedString, &mut Window, &mut App)>;

pub(crate) const PAGE: &str = "sidebar";
/// What a space's sidebar lists in its rows, which slide to another space's on a tab switch.
#[derive(Clone)]
pub(crate) struct SpaceRows<'a> {
	pub(crate) space: &'a SharedString,
	pub(crate) space_color: usize,
	pub(crate) active_chat_id: Option<&'a SharedString>,
	pub(crate) chats: &'a [LeftChatRow],
	pub(crate) total_chats: usize,
	pub(crate) chats_expanded: bool,
	pub(crate) chats_expanded_at: Option<Moment>,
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
	/// The one Find field, which finds the chats and the files.
	/// How far down the lists still are as a switch scrolls them to their top: they stay that much
	/// taller than their sight, so their scroll is never cut short as their rows close up.
	pub(crate) down: Pixels,
	pub(crate) find_input: &'a Entity<InputState>,
	pub(crate) find_query: &'a str,
	/// The tools under each file's More key.
	pub(crate) file_tools: &'a Entity<SpaceFileTools>,
	/// What scrolls the lists; the files list draws only the rows in its sight.
	pub(crate) scroll: &'a ScrollHandle,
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
	let find = find_well(PAGE, spec.find_input, !spec.find_query.is_empty(), spec.on_clear_find.clone(), cx);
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
	let lists = v_flex().w_full().min_h_full().when(spec.down > px(0.), |lists| lists.min_h(spec.scroll.bounds().size.height + spec.down)).gap(px(14.)).pb(px(12.)).child(chats).child(files_drop);
	let scroller = div().id(reg("scroll:sidebar")).flex_1().min_h_0().w_full().overflow_y_scroll().track_scroll(spec.scroll).child(lists).test_support();
	let body = under_panel_fades(scroller, spec.scroll).flex_1().min_h_0();
	v_flex().w_full().h_full().min_h_0().min_w_0().gap(px(8.)).child(find).child(body).into_any_element()
}

/// Where the files list starts in the scroll when it follows `chats` chat rows, near enough for
/// drawing only the rows in sight.
fn below_chats(chats: usize) -> f32 {
	80. + chats as f32 * 38.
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

	let listed = |rows: &SpaceRows<'_>| filtering || !rows.files_view.is_empty();
	// Each keystroke of Find shows the space's files at once, and none of the space left.
	let layers = if filtering { newest(&spec.rows) } else { &spec.rows };
	let moving = Cell::new(false);
	let rows = changing(PAGE, layers, |rows, named| listed(rows).then(|| files_list(spec, rows, named, (filtering, &moving), window, cx)));
	let rows = if filtering { rows.into_any_element() } else { changing_box(PAGE, "files-list", layers, moving.get(), rows, window, cx) };
	v_flex().id(reg("sidebar:files")).w_full().flex_none().child(header).child(rows).test_support().into_any_element()
}

/// One space's files under the head, and "No matching files." when Find finds none.
fn files_list(spec: &SidebarListsSpec<'_>, rows: &SpaceRows<'_>, named: &Named, (filtering, moving): (bool, &Cell<bool>), window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let spot = tokens.spaces[rows.space_color % tokens.spaces.len()].spot;
	let (picked_tone, radius) = (tokens.choice.picked, tokens.radius.key);
	let empty_msg = (rows.files_view.is_empty() && filtering).then(|| {
		div()
			.px(px(ROW_SIDE))
			.py(px(8.))
			.child(Words::new("No matching files.", Role::Ui, tokens.text.three).named(&named.page, "empty-filter"))
	});
	let (listed, picked) = build_file_rows(spec, rows, named, (spot, filtering, moving), window, cx);
	let list = v_flex().w_full().gap(px(ROW_GAP)).children(listed).children(empty_msg);
	div().w_full().pt(px(6.)).child(sliding(&format!("{}-files", named.page), list, picked, picked_tone, radius, window, cx)).into_any_element()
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
	let head = div().w_full().h(px(CHAT_ROW * share)).overflow_hidden().opacity(share).child(made_head(PAGE, cx));
	// The rows of a space left whose top was in sight, each one line under a gap.
	let in_sight = ((f32::from(seen) - ROW_GAP) / (CHAT_ROW + ROW_GAP)).ceil().max(0.) as usize;
	let rows = changing(PAGE, layers, |rows, named| {
		made(rows).then(|| {
			let shown = if named.live { rows.made } else { &rows.made[..in_sight.min(rows.made.len())] };
			let list = div().w_full().pt(px(ROW_GAP)).child(made_list(named, shown, &spec.on_open_file, spec.frame, window, cx));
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

/// A file the Files list draws, whether it is shown (not leaving or arriving or in a shut group),
/// and the room it comes and goes by.
struct FileSlot {
	file: LeftFileRow,
	shown: bool,
	room: Room,
}

/// The files the Files list drew last frame, with the space they were in and each one's group
/// (none for a file at the root): what tells the files that leave and the files that arrive.
type DrawnFiles = (SharedString, Vec<(Option<SharedString>, LeftFileRow)>);

/// The files drawn last frame, or none while the list has no earlier frame to come from: not the
/// live layer, or another space's.
fn files_drawn(space: &SharedString, live: bool, window: &mut Window, cx: &mut App) -> Option<Vec<(Option<SharedString>, LeftFileRow)>> {
	if !live {
		return None;
	}
	let last = window.use_keyed_state(ElementId::Name(format!("{PAGE}:files-drawn").into()), cx, |_, _| DrawnFiles::default());
	let last = last.read(cx);
	(&last.0 == space).then(|| last.1.clone())
}

/// One group's files (or the root's) as they come and go, each with its room. A file gone from
/// `now` stays, not shown, until it has faded and its room has closed; a file new to a list that
/// was already drawn is first drawn with no room, so it comes in rather than appearing. Every file
/// not gone is added to `kept`, for the next frame to tell by.
fn file_slots(
	(group, now, open): (Option<&SharedString>, &[LeftFileRow], bool),
	was: Option<&[(Option<SharedString>, LeftFileRow)]>,
	kept: &mut Vec<(Option<SharedString>, LeftFileRow)>,
	room_id: &dyn Fn(&str) -> ElementId,
	moving: &Cell<bool>,
	window: &mut Window,
	cx: &mut App,
) -> Vec<FileSlot> {
	let before: Vec<LeftFileRow> = was.map(|was| was.iter().filter(|(of, _)| of.as_ref() == group).map(|(_, file)| file.clone()).collect()).unwrap_or_default();
	let mut slots = Vec::new();
	for (file, here) in with_leaving(&before, now, |one, other| one.id == other.id) {
		let arriving = here && was.is_some() && !before.iter().any(|earlier| earlier.id == file.id);
		if arriving {
			redraw_next_frame(window);
		}
		let shown = here && open && !arriving;
		let room = Room::of(&room_id(&format!("file-{}", file.id)), shown, window, cx);
		moving.set(moving.get() || room.moving());
		if here || room.drawn() {
			kept.push((group.cloned(), file.clone()));
		}
		if room.drawn() {
			slots.push(FileSlot { file, shown, room });
		}
	}
	slots
}

/// The Files list's rows, taking no press while they leave, and where among them the picked file's
/// row is. A file comes and goes with its room (`Room`): a group shut, a file removed, stays in the
/// list while it fades and its room closes.
fn build_file_rows(
	spec: &SidebarListsSpec<'_>,
	rows: &SpaceRows<'_>,
	named: &Named,
	(spot, filtering, moving): (Hsla, bool, &Cell<bool>),
	window: &mut Window,
	cx: &mut App,
) -> (Vec<AnyElement>, Option<usize>) {
	const CULL_MIN: usize = 24;
	const GROUP_ROW_H: f32 = 34.;
	const FILE_ROW_H: f32 = CHAT_ROW;
	const OVERSCAN_PX: f32 = 360.;

	enum FlatItem<'a> {
		Group(&'a LeftFileGroup, bool, bool),
		/// A file, and whether it is in a group.
		File(FileSlot, bool),
	}
	let (page, live) = (named.page.as_str(), named.live);
	let room_id = |thing: &str| ElementId::Name(format!("room:{page}:{}:{thing}", rows.space).into());
	let was = files_drawn(rows.space, live, window, cx);
	let mut kept = Vec::new();
	let mut flat: Vec<FlatItem<'_>> = Vec::new();
	for slot in file_slots((None, &rows.files_view.root_files, true), was.as_deref(), &mut kept, &room_id, moving, window, cx) {
		flat.push(FlatItem::File(slot, false));
	}
	for (g_idx, group) in rows.files_view.groups.iter().enumerate() {
		let expanded = filtering || !rows.collapsed.contains(&group.key);
		flat.push(FlatItem::Group(group, expanded, g_idx == 0 && !rows.files_view.root_files.is_empty()));
		for slot in file_slots((Some(&group.key), &group.files, expanded), was.as_deref(), &mut kept, &room_id, moving, window, cx) {
			flat.push(FlatItem::File(slot, true));
		}
	}
	if live {
		let last = window.use_keyed_state(ElementId::Name(format!("{PAGE}:files-drawn").into()), cx, |_, _| DrawnFiles::default());
		last.update(cx, |last, _| *last = (rows.space.clone(), kept));
	}

	let reading_id = rows.reading_file_id.map(SharedString::as_ref);
	let picked = |item: &FlatItem<'_>| matches!(item, FlatItem::File(slot, _) if slot.shown && rows.selected_file_id == Some(slot.file.id.as_ref()));
	let render_flat = |item: &FlatItem<'_>, window: &mut Window, cx: &mut App| match item {
		FlatItem::Group(group, expanded, extra_top) => {
			let head = group_header(page, rows.space, group, *expanded, &spec.on_toggle_group, window, cx).leaving(!live).into_any_element();
			Some(if *extra_top { div().w_full().pt(px(8.)).child(head).into_any_element() } else { head })
		}
		FlatItem::File(slot, in_group) => {
			let file = &slot.file;
			let row = file_row(
				FileRow {
					page,
					live,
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
			);
			slot.room.row(&room_id(&format!("file-{}", file.id)), px(ROW_GAP), row, window, cx)
		}
	};

	// Each row with whether it is the picked one, so a row that has gone never shifts the fill's place.
	let drawn: Vec<(bool, AnyElement)> = if flat.len() > CULL_MIN {
		let raw = ViewportBand::from_scroll(spec.scroll, OVERSCAN_PX).unwrap_or(ViewportBand { top: 0., bottom: 1200. });
		let files_from = below_chats(rows.chats.len());
		let band = ViewportBand { top: (raw.top - files_from).max(0.), bottom: (raw.bottom - files_from).max(600.) };
		let slots = plan_viewport(flat.len(), ROW_GAP, band, |idx| match &flat[idx] {
			FlatItem::Group(_, _, _) => (GROUP_ROW_H, idx == 0),
			FlatItem::File(slot, _) => (
				FILE_ROW_H,
				idx <= 1 || rows.selected_file_id == Some(slot.file.id.as_ref()) || reading_id == Some(slot.file.id.as_ref()),
			),
		});
		slots
			.into_iter()
			.filter_map(|slot| match slot {
				ViewportSlot::Gap(h) => Some((false, div().w_full().flex_none().h(px(h)).into_any_element())),
				ViewportSlot::Item(idx) => render_flat(&flat[idx], window, cx).map(|row| (picked(&flat[idx]), row)),
			})
			.collect()
	} else {
		flat.iter().filter_map(|item| render_flat(item, window, cx).map(|row| (picked(item), row))).collect()
	};
	let at = drawn.iter().position(|(picked, _)| *picked);
	(drawn.into_iter().map(|(_, row)| row).collect(), at)
}

/// A group's chevron and the gap to its name: a file in the group starts under that name.
const CHEVRON: f32 = 12.;
const AFTER_CHEVRON: f32 = 8.;

fn group_header(page: &str, space: &SharedString, group: &LeftFileGroup, expanded: bool, on_toggle: &KeyCallback, window: &mut Window, cx: &mut App) -> Key {
	let degrees = chevron_degrees(&format!("{page}:{space}:{}", group.key), expanded, window, cx);
	let tokens = &cx.look().tokens;
	let key = group.key.clone();
	let toggle = on_toggle.clone();
	let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(degrees).size(px(CHEVRON)).color(tokens.text.three);
	Key::new(ctl(page, &format!("group-{}", group.key)), KeyKind::Row)
		.list_row()
		.w_full()
		.min_h(px(CHAT_ROW))
		.px(px(ROW_SIDE))
		.py(px(5.))
		.gap(px(AFTER_CHEVRON))
		.aria_expanded(expanded)
		.child(chevron)
		.child(div().flex_1().min_w_0().child(Words::new(group.label.clone(), Role::Ui, tokens.text.two).named(page, &format!("group-{}", group.key)).cut()))
		.on_click(move |_, window, cx| toggle(key.clone(), window, cx))
}
