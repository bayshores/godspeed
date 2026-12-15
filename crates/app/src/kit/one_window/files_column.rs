//! Space left column (`296 px` wide, shared by Space overview and active Space chats):
//! pinned `Space overview` row, `Chats` rail (`+ New chat`, `Find chats`, recent chats with
//! `220 ms` active pill), and `Files` section with collapsible groups, 2-line wrapped names,
//! quiet `Add files` empty state, and stepped `reading_file_id` pulse via `wake_at`.

use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::InputState;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use super::chats_rail::{CHAT_ROW, ChatsRailSpec, HEAD_ROOM, ROW_SIDE, SPACE_LISTS, chats_section, space_overview_row};
use crate::derive::one_window::{LeftChatRow, LeftFileGroup, LeftFileRow, LeftFilesView};
use crate::kit::cull::{ViewportBand, ViewportSlot, plan_viewport};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pencil::wake_at;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::scroll_edges::{EndRoom, with_edge_fades_past};
use crate::kit::words::{Role, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::{ROW_GAP, ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::fill::sliding;
use crate::motion::moment::Moment;

pub(crate) type KeyCallback = Rc<dyn Fn(SharedString, &mut Window, &mut App)>;

pub(crate) const PAGE: &str = "ow-files";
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

/// Inputs for the reusable Space left column (`Space overview` + `Chats` + `Files`).
pub(crate) struct SpaceLeftColumnSpec<'a> {
	pub(crate) space_color: usize,
	pub(crate) active_chat_id: Option<&'a SharedString>,
	pub(crate) chats: &'a [LeftChatRow],
	pub(crate) total_chats: usize,
	pub(crate) chats_expanded: bool,
	pub(crate) chats_expanded_at: Option<Moment>,
	pub(crate) chat_filter_input: &'a Entity<InputState>,
	pub(crate) chat_filter_query: &'a str,
	pub(crate) files_view: &'a LeftFilesView,
	pub(crate) selected_file_id: Option<&'a str>,
	pub(crate) reading_file_id: Option<&'a SharedString>,
	pub(crate) collapsed: &'a HashSet<SharedString>,
	/// What the sheet's Find field holds, which narrows the files too; empty beside a chat.
	pub(crate) files_query: &'a str,
	/// What scrolls the files list, which draws only the rows in its sight.
	pub(crate) scroll: &'a ScrollHandle,
	/// Where the files list starts in what `scroll` holds: below the chats, or at the top beside them.
	pub(crate) files_from: f32,
	pub(crate) on_overview: OnPress,
	pub(crate) on_new_chat: OnPress,
	pub(crate) on_clear_chat_filter: OnPress,
	pub(crate) on_open_chat: KeyCallback,
	pub(crate) on_toggle_all_chats: OnPress,
	pub(crate) on_add_files: OnPress,
	pub(crate) on_toggle_group: KeyCallback,
	pub(crate) on_open_file: KeyCallback,
}

/// Renders the Space left column (`Space overview` + `Chats` + `Files`) for both Space overview
/// and active Space chats.
pub(crate) fn space_left_column(spec: SpaceLeftColumnSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let overview = space_overview_row(spec.space_color, spec.active_chat_id.is_none(), spec.on_overview.clone(), cx);
	let chats = chats_of(&spec, false, window, cx);
	let files = files_section(&spec, false, window, cx);
	left_column(&spec, overview, chats, files, cx)
}

/// The space's chats and its files for the Chats and files sheet, whose head holds the one Find
/// field both are found by.
pub(crate) fn sheet_lists(spec: &SpaceLeftColumnSpec<'_>, window: &mut Window, cx: &mut App) -> (AnyElement, AnyElement) {
	(chats_of(spec, true, window, cx), files_section(spec, true, window, cx))
}

/// The chats list: in the sheet with full-size keys, beside a chat with its own `Find chats` field.
fn chats_of(spec: &SpaceLeftColumnSpec<'_>, in_sheet: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	chats_section(
		ChatsRailSpec {
			page: SPACE_LISTS,
			spot: cx.look().tokens.spaces[spec.space_color % cx.look().tokens.spaces.len()].spot,
			active_chat_id: spec.active_chat_id,
			chats: spec.chats,
			total_chats: spec.total_chats,
			chats_expanded: spec.chats_expanded,
			chats_expanded_at: spec.chats_expanded_at,
			chat_filter_input: (!in_sheet).then_some(spec.chat_filter_input),
			chat_filter_query: spec.chat_filter_query,
			on_new_chat: spec.on_new_chat.clone(),
			on_clear_chat_filter: spec.on_clear_chat_filter.clone(),
			on_open_chat: spec.on_open_chat.clone(),
			on_toggle_all_chats: spec.on_toggle_all_chats.clone(),
			in_sheet,
		},
		window,
		cx,
	)
}

fn left_column(spec: &SpaceLeftColumnSpec<'_>, overview: AnyElement, chats: AnyElement, files: AnyElement, cx: &App) -> AnyElement {
	let scroll_inner = v_flex().w_full().gap(px(14.)).pb(px(24.)).child(chats).child(files);
	let page_bg = cx.look().tokens.surface.page;
	let scroller = div()
		.id(reg("scroll:ow-files"))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.track_scroll(spec.scroll)
		.child(scroll_inner)
		.test_support();
	let body = with_edge_fades_past(scroller, spec.scroll, page_bg, EndRoom { top: px(0.), bottom: px(24.) }).flex_1().min_h_0();
	v_flex().w_full().h_full().min_h_0().min_w_0().pt(px(4.)).gap(px(10.)).child(overview).child(body).into_any_element()
}

/// Where the files list starts when it follows `chats` chat rows in the same scroll, near enough
/// for drawing only the rows in sight.
pub(crate) fn below_chats(chats: usize) -> f32 {
	120. + chats as f32 * 38.
}

/// The files list, under a head whose key adds files: in the sheet the word tile, a key high.
fn files_section(spec: &SpaceLeftColumnSpec<'_>, in_sheet: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let filtering = !spec.files_query.trim().is_empty();
	let pulse_alpha = reading_pulse_for(spec.reading_file_id, window, cx);

	let tokens = &cx.look().tokens;
	let spot = tokens.spaces[spec.space_color % tokens.spaces.len()].spot;
	let empty_space = spec.files_view.is_empty() && !filtering;

	if empty_space {
		let on_add = spec.on_add_files.clone();
		let add_btn = if in_sheet {
			keys::plain_plus(PAGE, "add", "Add files", cx)
		} else {
			Key::new(ctl(PAGE, "add"), KeyKind::Tile)
				.snug()
				.aria_label("Add files")
				.child(PixelIcon::new(PixelGlyph::Plus).size(px(12.)).color(tokens.text.two))
				.child(Words::new("Add files", Role::Key, tokens.text.one).named(PAGE, "add"))
		}
		.on_click(move |_, window, cx| on_add(window, cx));
		return v_flex()
			.id(reg("ow-files:files"))
			.w_full()
			.flex_none()
			.gap(px(8.))
			.child(
				h_flex()
					.id(reg("ow-files:head"))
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

	let on_add = spec.on_add_files.clone();
	let add_btn = if in_sheet {
		keys::plain_plus(PAGE, "add", "Add files", cx)
	} else {
		Key::new(ctl(PAGE, "add"), KeyKind::Tile).size(tokens.size.key).justify_center().tip("Add files").child(PixelIcon::new(PixelGlyph::Plus).color(tokens.text.two))
	}
	.on_click(move |_, window, cx| on_add(window, cx));

	let header = h_flex()
		.id(reg("ow-files:head"))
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

	let (rows, picked) = build_file_rows(spec, spot, filtering, pulse_alpha, cx);
	let (picked_tone, radius) = (tokens.choice.picked, tokens.radius.key);
	let empty_msg = (spec.files_view.is_empty() && filtering).then(|| {
		div()
			.px(px(ROW_SIDE))
			.py(px(8.))
			.child(Words::new("No matching files.", Role::Ui, tokens.text.three).named(PAGE, "empty-filter"))
	});

	v_flex()
		.id(reg("ow-files:files"))
		.w_full()
		.gap(px(6.))
		.child(header)
		.child(sliding("ow-files-files", v_flex().w_full().gap(px(ROW_GAP)).children(rows).children(empty_msg), picked, picked_tone, radius, window, cx))
		.test_support()
		.into_any_element()
}

/// Schedules a stepped `wake_at` timer ONLY while `reading_file_id` is `Some` and motion is not
/// reduced, ensuring zero idle redraws at rest.
fn reading_pulse_for(reading_file_id: Option<&SharedString>, window: &mut Window, cx: &mut App) -> Option<f32> {
	let id = reading_file_id?;
	let now = cx.background_executor().now();
	let started = window.use_keyed_state(gpui_kit::ElementId::Name("ow-files:reading-pulse".into()), cx, |_, _| (id.clone(), now));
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

/// The Files list's rows, and where among them the picked file's row is.
fn build_file_rows(
	spec: &SpaceLeftColumnSpec<'_>,
	spot: Hsla,
	filtering: bool,
	pulse_alpha: Option<f32>,
	cx: &App,
) -> (Vec<AnyElement>, Option<usize>) {
	const CULL_MIN: usize = 24;
	const GROUP_ROW_H: f32 = 34.;
	const FILE_ROW_H: f32 = 58.;
	const OVERSCAN_PX: f32 = 360.;

	enum FlatItem<'a> {
		Group(&'a LeftFileGroup, bool, bool),
		File(&'a LeftFileRow, bool),
	}
	let mut flat: Vec<FlatItem<'_>> = Vec::new();
	for file in &spec.files_view.root_files {
		flat.push(FlatItem::File(file, false));
	}
	for (g_idx, group) in spec.files_view.groups.iter().enumerate() {
		let expanded = filtering || !spec.collapsed.contains(&group.key);
		flat.push(FlatItem::Group(group, expanded, g_idx == 0 && !spec.files_view.root_files.is_empty()));
		if expanded {
			for file in &group.files {
				flat.push(FlatItem::File(file, true));
			}
		}
	}

	let reading_id = spec.reading_file_id.map(SharedString::as_ref);
	let picked = |item: &FlatItem<'_>| matches!(item, FlatItem::File(file, _) if spec.selected_file_id == Some(file.id.as_ref()));
	let render_flat = |item: &FlatItem<'_>| match item {
		FlatItem::Group(group, expanded, extra_top) => {
			let head = group_header(group, *expanded, &spec.on_toggle_group, cx);
			if *extra_top { div().w_full().pt(px(8.)).child(head).into_any_element() } else { head }
		}
		FlatItem::File(file, indented) => {
			let selected = spec.selected_file_id == Some(file.id.as_ref());
			let reading_wash = if reading_id == Some(file.id.as_ref()) { pulse_alpha } else { None };
			file_row(file, spot, *indented, selected, reading_wash, &spec.on_open_file, cx)
		}
	};

	if flat.len() > CULL_MIN {
		let raw = ViewportBand::from_scroll(spec.scroll, OVERSCAN_PX).unwrap_or(ViewportBand { top: 0., bottom: 1200. });
		let band = ViewportBand { top: (raw.top - spec.files_from).max(0.), bottom: (raw.bottom - spec.files_from).max(600.) };
		let slots = plan_viewport(flat.len(), ROW_GAP, band, |idx| match &flat[idx] {
			FlatItem::Group(_, _, _) => (GROUP_ROW_H, idx == 0),
			FlatItem::File(file, _) => (
				FILE_ROW_H,
				idx <= 1 || spec.selected_file_id == Some(file.id.as_ref()) || reading_id == Some(file.id.as_ref()),
			),
		});
		let at = slots.iter().position(|slot| matches!(slot, ViewportSlot::Item(idx) if picked(&flat[*idx])));
		let rows = slots
			.into_iter()
			.map(|slot| match slot {
				ViewportSlot::Gap(h) => div().w_full().flex_none().h(px(h)).into_any_element(),
				ViewportSlot::Item(idx) => render_flat(&flat[idx]),
			})
			.collect();
		(rows, at)
	} else {
		(flat.iter().map(render_flat).collect(), flat.iter().position(picked))
	}
}

/// A group's chevron and the gap to its name: a file in the group starts under that name.
const CHEVRON: f32 = 12.;
const AFTER_CHEVRON: f32 = 8.;

fn group_header(group: &LeftFileGroup, expanded: bool, on_toggle: &KeyCallback, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let key = group.key.clone();
	let toggle = on_toggle.clone();
	let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(if expanded { 90 } else { 0 }).size(px(CHEVRON)).color(tokens.text.three);
	Key::new(ctl(PAGE, &format!("group-{}", group.key)), KeyKind::Row)
		.list_row()
		.w_full()
		.min_h(px(CHAT_ROW))
		.px(px(ROW_SIDE))
		.py(px(5.))
		.gap(px(AFTER_CHEVRON))
		.aria_expanded(expanded)
		.child(chevron)
		.child(div().flex_1().min_w_0().child(Words::new(group.label.clone(), Role::Ui, tokens.text.two).named(PAGE, &format!("group-{}", group.key)).cut()))
		.on_click(move |_, window, cx| toggle(key.clone(), window, cx))
		.into_any_element()
}

fn file_row(
	file: &LeftFileRow,
	spot: Hsla,
	indented: bool,
	selected: bool,
	reading_wash: Option<f32>,
	on_open_file: &KeyCallback,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let file_id = file.id.clone();
	let open = on_open_file.clone();
	let new_badge = file.is_new.then(|| {
		div()
			.flex_none()
			.h(px(22.))
			.px(px(6.))
			.rounded(tokens.radius.mark_key)
			.bg(tokens.surface.highlight)
			.flex()
			.items_center()
			.child(Words::new("New", Role::Small, tokens.text.max).named(PAGE, &format!("new-{}", file.id)))
	});

	let key = Key::new(ctl(PAGE, &format!("file-{}", file.id)), KeyKind::Row)
		.list_row()
		.slid(selected)
		.w_full()
		.min_w_0()
		.items_start()
		.min_h(px(CHAT_ROW))
		.pl(px(if indented { ROW_SIDE + CHEVRON + AFTER_CHEVRON } else { ROW_SIDE }))
		.pr(px(ROW_SIDE))
		.py(px(5.))
		.gap(px(8.))
		.child(div().flex_1().min_w_0().child(Words::new(file.name.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("file-{}", file.id)).clamped(2)))
		.children(new_badge)
		.on_click(move |_, window, cx| open(file_id.clone(), window, cx));

	if let Some(alpha) = reading_wash {
		div()
			.id(reg(&format!("ow-files:reading-{}", file.id)))
			.w_full()
			.rounded(tokens.radius.row)
			.bg(spot.opacity(alpha))
			.child(key)
			.test_support()
			.into_any_element()
	} else {
		key.into_any_element()
	}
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
