//! Space left `Files` column (`296 px` wide): `[space square] Files` + `+` add-files plate,
//! collapsible inline filter bar (`⌘F`), collapsible file groups
//! (`Lectures`, `Assignments`, `Notes`, `Recordings`) + root files, 2-line wrapping names with
//! `new` chip.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::one_window::{LeftFileGroup, LeftFileRow, LeftFilesView};
use crate::kit::cull::{ViewportBand, ViewportSlot, plan_viewport};
use crate::kit::keys::{HoverTones, Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::scroll_edges::with_edge_fades;
use crate::kit::words::{Role, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide_open;

pub(crate) type KeyCallback = Rc<dyn Fn(SharedString, &mut Window, &mut App)>;

pub(crate) struct FilesColumnSpec<'a> {
	pub(crate) space_color: usize,
	pub(crate) view: &'a LeftFilesView,
	pub(crate) selected_file_id: Option<&'a str>,
	pub(crate) collapsed: &'a HashSet<SharedString>,
	pub(crate) filter_open: bool,
	pub(crate) filter_query: &'a str,
	pub(crate) filter_input: &'a Entity<InputState>,
	pub(crate) scroll: &'a ScrollHandle,
	pub(crate) scrollable: bool,
	pub(crate) on_add_files: OnPress,
	pub(crate) on_clear_filter: OnPress,
	pub(crate) on_toggle_group: KeyCallback,
	pub(crate) on_open_file: KeyCallback,
}

const PAGE: &str = "ow-files";
/// Vertical gap between rows in the left `Files` list (shared with viewport culling).
const LIST_GAP: f32 = 3.;

/// Renders the Space left `Files` column with header, animated inline filter field, and grouped
/// files list.
pub(crate) fn files_column(spec: FilesColumnSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let spot = tokens.spaces[spec.space_color % tokens.spaces.len()].spot;

	let on_add = spec.on_add_files.clone();
	let add_btn = Key::new(ctl(PAGE, "add"), KeyKind::Plain)
		.size(tokens.size.small_key)
		.justify_center()
		.tip("Add files")
		.child(PixelIcon::new(PixelGlyph::Plus).color(tokens.text.two))
		.on_click(move |_, window, cx| on_add(window, cx));

	let header = h_flex()
		.w_full()
		.flex_none()
		.h(px(36.))
		.px(px(6.))
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(
			h_flex()
				.items_center()
				.gap(px(10.))
				.child(square(spec.space_color, cx))
				.child(Words::new("Files", Role::Ui, tokens.text.one).named(PAGE, "heading")),
		)
		.child(add_btn);

	let filter_bar = filter_well(spec.filter_input, spec.on_clear_filter.clone(), cx);
	let animated_filter = glide_open("ow-files-filter", spec.filter_open, filter_bar, window, cx);
	let tokens = &cx.look().tokens;

	let filtering = !spec.filter_query.trim().is_empty();
	let rows = build_file_rows(&spec, spot, filtering, cx);

	let empty_msg = (spec.view.is_empty() && filtering).then(|| {
		div()
			.px(px(10.))
			.py(px(12.))
			.child(Words::new("No matching files.", Role::Ui, tokens.text.three).named(PAGE, "empty-filter"))
	});

	let list_body = v_flex().w_full().gap(px(LIST_GAP)).pb(px(24.)).children(rows).children(empty_msg);
	let list: AnyElement = if spec.scrollable {
		let page_bg = cx.look().tokens.surface.page;
		let scroller = div()
			.id(reg("scroll:ow-files"))
			.flex_1()
			.min_h_0()
			.w_full()
			.overflow_y_scroll()
			.track_scroll(spec.scroll)
			.child(list_body)
			.test_support();
		with_edge_fades(scroller, spec.scroll, page_bg).flex_1().min_h_0().into_any_element()
	} else {
		list_body.into_any_element()
	};

	let col = v_flex()
		.w_full()
		.min_w_0()
		.px(px(4.))
		.pt(px(2.))
		.gap(px(8.))
		.child(header)
		.child(div().w_full().flex_none().child(animated_filter))
		.child(list);
	if spec.scrollable {
		col.h_full().min_h_0().into_any_element()
	} else {
		col.into_any_element()
	}
}

fn build_file_rows(spec: &FilesColumnSpec<'_>, spot: gpui_kit::Hsla, filtering: bool, cx: &App) -> Vec<AnyElement> {
	const CULL_MIN: usize = 24;
	const GROUP_ROW_H: f32 = 34.;
	const FILE_ROW_H: f32 = 58.;
	const OVERSCAN_PX: f32 = 240.;

	enum FlatItem<'a> {
		Group(&'a LeftFileGroup, bool, bool),
		File(&'a LeftFileRow, bool),
	}
	let mut flat: Vec<FlatItem<'_>> = Vec::new();
	// Render ungrouped root files flush-left above collapsible groups so they never appear nested
	// inside the last folder group.
	for file in &spec.view.root_files {
		flat.push(FlatItem::File(file, false));
	}
	for (g_idx, group) in spec.view.groups.iter().enumerate() {
		let expanded = filtering || !spec.collapsed.contains(&group.key);
		flat.push(FlatItem::Group(group, expanded, g_idx == 0 && !spec.view.root_files.is_empty()));
		if expanded {
			for file in &group.files {
				flat.push(FlatItem::File(file, true));
			}
		}
	}

	let render_flat = |item: &FlatItem<'_>| match item {
		FlatItem::Group(group, expanded, extra_top) => {
			let head = group_header(group, *expanded, &spec.on_toggle_group, cx);
			if *extra_top { div().w_full().pt(px(8.)).child(head).into_any_element() } else { head }
		}
		FlatItem::File(file, indented) => {
			let selected = spec.selected_file_id == Some(file.id.as_ref());
			file_row(file, spot, *indented, selected, &spec.on_open_file, cx)
		}
	};

	if spec.scrollable && flat.len() > CULL_MIN {
		let band = ViewportBand::from_scroll(spec.scroll, OVERSCAN_PX).unwrap_or(ViewportBand { top: 0., bottom: 1000. });
		let slots = plan_viewport(flat.len(), LIST_GAP, band, |idx| match &flat[idx] {
			FlatItem::Group(_, _, _) => (GROUP_ROW_H, idx == 0),
			FlatItem::File(file, _) => (FILE_ROW_H, idx <= 1 || spec.selected_file_id == Some(file.id.as_ref())),
		});
		slots
			.into_iter()
			.map(|slot| match slot {
				ViewportSlot::Gap(h) => div().w_full().flex_none().h(px(h)).into_any_element(),
				ViewportSlot::Item(idx) => render_flat(&flat[idx]),
			})
			.collect()
	} else {
		flat.iter().map(render_flat).collect()
	}
}

fn filter_well(input: &Entity<InputState>, on_clear: OnPress, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let clear_tones = HoverTones {
		rest: tokens.text.one.opacity(0.),
		hover: tokens.text.one.opacity(0.12),
		picked: tokens.text.one.opacity(0.16),
		pressed: tokens.text.one.opacity(0.18),
	};
	let clear_btn = Key::new(ctl(PAGE, "filter-clear"), KeyKind::Flat)
		.tones(clear_tones)
		.size(px(24.))
		.justify_center()
		.tip("Clear filter")
		.child(PixelIcon::new(PixelGlyph::Close).size(px(12.)).color(tokens.text.two))
		.on_click(move |_, window, cx| on_clear(window, cx));

	h_flex()
		.id(reg("ow-files:filter"))
		.relative()
		.w_full()
		.h(px(38.))
		.px(px(10.))
		.gap(px(8.))
		.items_center()
		.child(pixel::notched_backdrop(tokens.surface.hover, None))
		.child(Icon::new(IconName::Search).size(px(14.)).flex_none().text_color(tokens.text.three))
		.child(
			div().id(ctl(PAGE, "filter-input")).flex_1().min_w_0().test_support().child(
				Input::new(input)
					.appearance(false)
					.text_size(tokens.type_.ui.size)
					.line_height(tokens.type_.ui.line)
					.text_color(tokens.text.one),
			),
		)
		.child(clear_btn)
		.test_support()
		.into_any_element()
}

fn group_header(group: &LeftFileGroup, expanded: bool, on_toggle: &KeyCallback, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let key = group.key.clone();
	let toggle = on_toggle.clone();
	let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(if expanded { 90 } else { 0 }).size(px(12.)).color(tokens.text.three);
	Key::new(ctl(PAGE, &format!("group-{}", group.key)), KeyKind::Flat)
		.w_full()
		.min_h(px(32.))
		.px(px(6.))
		.py(px(4.))
		.gap(px(8.))
		.aria_expanded(expanded)
		.child(chevron)
		.child(div().flex_1().min_w_0().child(Words::new(group.label.clone(), Role::Ui, tokens.text.two).named(PAGE, &format!("group-{}", group.key)).cut()))
		.on_click(move |_, window, cx| toggle(key.clone(), window, cx))
		.into_any_element()
}

fn file_row(
	file: &LeftFileRow,
	spot: gpui_kit::Hsla,
	indented: bool,
	selected: bool,
	on_open_file: &KeyCallback,
	cx: &App,
) -> AnyElement {
	use gpui_kit::base::Selectable as _;

	let tokens = &cx.look().tokens;
	let file_id = file.id.clone();
	let open = on_open_file.clone();
	let new_badge = file.is_new.then(|| {
		div()
			.flex_none()
			.h(px(22.))
			.px(px(6.))
			.rounded(px(4.))
			.bg(tokens.surface.highlight)
			.flex()
			.items_center()
			.child(Words::new("New", Role::Small, tokens.text.one).named(PAGE, &format!("new-{}", file.id)))
	});

	Key::new(ctl(PAGE, &format!("file-{}", file.id)), KeyKind::Flat)
		.selected(selected)
		.row_accent(spot)
		.w_full()
		.min_w_0()
		.items_start()
		.pl(if indented { px(24.) } else { px(10.) })
		.pr(px(8.))
		.py(px(4.))
		.gap(px(8.))
		.child(div().flex_1().min_w_0().child(Words::new(file.name.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("file-{}", file.id)).clamped(2)))
		.children(new_badge)
		.on_click(move |_, window, cx| open(file_id.clone(), window, cx))
		.into_any_element()
}
