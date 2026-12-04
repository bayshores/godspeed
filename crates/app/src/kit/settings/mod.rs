//! Shared controls and helpers for Settings sections (`General`, `Appearance`, `Teaching`,
//! `Plugins`, and `Teacher`) plus shared `.lh-tabs` and `.lh-page-title` helpers.

pub(crate) mod appearance;
pub(crate) mod general;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Global, Hsla, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::keys::{Key, KeyKind};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::derive_theme::DEFAULT_READING_FONT;
use crate::motion::{self, Travel};
use crate::records::settings_page::{VaultFolderRecord, VaultState, VaultStatusRecord, VaultWaitingRecord};
use crate::look::fonts::display_face;

pub(crate) const PAGE: &str = "settings";

/// Curated reading fonts offered alongside the default (`Literata`).
pub(crate) const CURATED_FONTS: [&str; 10] = [
	"Arial",
	"CMU Serif",
	"Courier New",
	"Georgia",
	"Helvetica",
	"Helvetica Neue",
	"Menlo",
	"Times New Roman",
	"Trebuchet MS",
	"Verdana",
];

/// Filters the default reading font (`None`) and `CURATED_FONTS` by case-insensitive substring.
pub(crate) fn filter_fonts(query: &str) -> Vec<Option<&'static str>> {
	let q = query.trim().to_lowercase();
	let mut out = Vec::new();
	if q.is_empty() || DEFAULT_READING_FONT.to_lowercase().contains(&q) || "default".contains(&q) {
		out.push(None);
	}
	for &name in &CURATED_FONTS {
		if q.is_empty() || name.to_lowercase().contains(&q) {
			out.push(Some(name));
		}
	}
	out
}

/// `64 px` (`44 px` below `900 px`) Literata Light page heading matching `.lh-page-title`.
pub(crate) fn page_title(page: &str, thing: &str, text: impl Into<SharedString>, narrow: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let role = if narrow { tokens.type_.page_title_narrow } else { tokens.type_.page_title };
	div()
		.id(gpui_kit::ElementId::Name(format!("txt:{page}:{thing}").into()))
		.font_family(display_face(role.size))
		.text_size(role.size)
		.line_height(role.line)
		.font_weight(role.weight)
		.text_color(tokens.text.one)
		.child(text.into())
		.test_support()
		.into_any_element()
}

/// Stored picked-tab horizontal geometry `(origin.x, width, color)` so vertical scrolling never
/// mutates tab marks or requests redundant refreshes.
#[derive(Default)]
struct PickedTabMarks(RefCell<HashMap<SharedString, (Pixels, Pixels, Hsla)>>);

impl Global for PickedTabMarks {}

fn tab_group_key(page: &str, thing: &str) -> SharedString {
	if thing.starts_with("part-tab-") {
		SharedString::from("settings-teaching:parts")
	} else if page == PAGE {
		SharedString::from("settings:nav")
	} else {
		SharedString::from(format!("{page}:tabs"))
	}
}

fn record_picked_tab(group: &SharedString, bounds: Bounds<Pixels>, color: Hsla, window: &mut Window, cx: &App) {
	let Some(marks) = cx.try_global::<PickedTabMarks>() else { return };
	let mark = (bounds.origin.x, bounds.size.width, color);
	let mut map = marks.0.borrow_mut();
	if map.get(group) != Some(&mark) {
		map.insert(group.clone(), mark);
		window.refresh();
	}
}

fn picked_tab_mark(group: &str, cx: &App) -> Option<(Pixels, Pixels, Hsla)> {
	cx.try_global::<PickedTabMarks>()?.0.borrow().get(group).copied()
}

#[derive(IntoElement)]
struct SlidingTabRule {
	group: SharedString,
	bar_h: Pixels,
	tabs: Vec<AnyElement>,
}

impl RenderOnce for SlidingTabRule {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		if !cx.has_global::<PickedTabMarks>() {
			cx.set_global(PickedTabMarks::default());
		}
		let border = cx.look().tokens.surface.border;
		let mv = cx.look().moves.fill;
		let row_x = window
			.use_keyed_state(gpui_kit::ElementId::Name(format!("tab-row-origin:{}", self.group).into()), cx, |_, _| Rc::new(Cell::new(None::<Pixels>)))
			.read(cx)
			.clone();
		let origin_x = row_x.get();
		let bar = origin_x.zip(picked_tab_mark(&self.group, cx)).map(|(origin_x, (tab_x, tab_w, color))| {
			let rel_x = tab_x - origin_x;
			window.with_element_namespace(gpui_kit::ElementId::Name(format!("tab-underline:{}", self.group).into()), |window| {
				let left = motion::to("x", rel_x, mv, Travel::Place, window, cx);
				let width = motion::to("w", tab_w, mv, Travel::Place, window, cx);
				let tone = motion::to("tone", color, mv, Travel::Tone, window, cx);
				div().absolute().left(left).bottom_0().w(width).h(self.bar_h).bg(tone)
			})
		});
		let origin_slot = row_x;
		div()
			.relative()
			.w_full()
			.on_prepaint(move |bounds, window, _| {
				if origin_slot.get() != Some(bounds.origin.x) {
					origin_slot.set(Some(bounds.origin.x));
					window.refresh();
				}
			})
			.child(div().absolute().left_0().right_0().bottom_0().h(px(2.)).bg(border))
			.child(h_flex().relative().w_full().gap(px(6.)).children(self.tabs))
			.children(bar)
	}
}

/// One horizontal `.lh-tabs` bar on its `2 px` bottom rule (`tokens.surface.border`) with a
/// `220 ms` sliding underline (`2 px` in `--foreground` on Settings tabs).
pub(crate) fn tab_row(id: gpui_kit::ElementId, tabs: Vec<AnyElement>, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
	let _ = cx;
	let group = match &id {
		gpui_kit::ElementId::Name(name) => SharedString::from(name.strip_prefix("reg:").unwrap_or(name).to_owned()),
		_ => SharedString::from("tabs"),
	};
	div().id(id).relative().w_full().child(SlidingTabRule { group, bar_h: px(2.), tabs })
}

/// One horizontal `.lh-tabs` bar with an explicit `220 ms` sliding underline via
/// `motion::fill::sliding_underline` (`4 px` `--lh-spot` on Space tabs).
pub(crate) fn tab_row_sliding(
	(id, motion_id): (gpui_kit::ElementId, &str),
	tabs: Vec<AnyElement>,
	picked: Option<usize>,
	(tone, bar_h): (Hsla, Pixels),
	window: &mut Window,
	cx: &mut App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
	let border = cx.look().tokens.surface.border;
	let list = h_flex().relative().w_full().gap(px(6.)).children(tabs);
	let strip = motion::fill::sliding_underline(motion_id, list, picked, tone, bar_h, window, cx);
	div()
		.id(id)
		.relative()
		.w_full()
		.child(div().absolute().left_0().right_0().bottom_0().h(px(2.)).bg(border))
		.child(strip)
}

/// One `.lh-tab` button (`17 px` Literata, `44 px` tall, `14 px` side padding, zero rectangular
/// hover fill — hovering brightens text only). Reports its prepaint bounds when `picked` so
/// `tab_row` slides its bottom underline smoothly.
pub(crate) fn tab_key(page: &str, thing: &str, label: impl Into<SharedString>, picked: bool, spot: Hsla, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let fg = if picked { tokens.text.one } else { tokens.text.two };
	let text: SharedString = label.into();
	let group = tab_group_key(page, thing);
	let has_sliding = picked_tab_mark(&group, cx).is_some();
	let mut key = Key::new(ctl(page, thing), KeyKind::Flat)
		.fill_share(0.)
		.h(px(44.))
		.px(px(14.))
		.corner(px(0.))
		.lead(
			Words::new(text.clone(), Role::Section, fg).upright().named(page, thing),
			Words::new(text, Role::Section, tokens.text.one).upright().named(page, thing),
		);
	if picked {
		let g = group.clone();
		key = key.child(div().absolute().inset_0().on_prepaint(move |bounds, window, cx| record_picked_tab(&g, bounds, spot, window, cx)));
		if !has_sliding {
			key = key.border_b_2().border_color(spot);
		}
	}
	key
}

/// One `.lh-tab` button for `tab_row_sliding` (zero rectangular hover fill, text brightens on
/// hover, underline owned exclusively by `motion::fill::sliding_underline`).
pub(crate) fn tab_key_bare(page: &str, thing: &str, label: impl Into<SharedString>, picked: bool, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let fg = if picked { tokens.text.one } else { tokens.text.two };
	let text: SharedString = label.into();
	Key::new(ctl(page, thing), KeyKind::Flat)
		.fill_share(0.)
		.h(px(44.))
		.px(px(14.))
		.corner(px(0.))
		.lead(
			Words::new(text.clone(), Role::Section, fg).upright().named(page, thing),
			Words::new(text, Role::Section, tokens.text.one).upright().named(page, thing),
		)
}

/// One Settings group card (`.lh-sheet`): flat sheet surface with crisp 1 px border and 2 px lip.
pub(crate) fn settings_group(id: &str, title: impl Into<SharedString>, rows: Vec<AnyElement>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	// Each row keeps its own room above and below, so the rows stack close.
	let inner = v_flex()
		.id(reg(&format!("settings:group-{id}")))
		.w_full()
		.gap(px(12.))
		.child(h_flex().w_full().min_h(px(48.)).items_center().child(Words::new(title, Role::Display, tokens.text.one).named(PAGE, &format!("grp-{id}"))))
		.child(v_flex().w_full().children(rows))
		.test_support();
	crate::kit::sheet::sheet(None, cx)
		.id(reg_fills(&format!("settings:card-{id}"), "settings cards stretch to match the tallest card in their row"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.child(inner)
		.test_support()
		.into_any_element()
}

/// One horizontal row inside a Settings group: label + optional hint on the left, control on the right.
pub(crate) fn settings_row(thing: &str, label: impl Into<SharedString>, hint: Option<SharedString>, control: AnyElement, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let hint_el = hint.map(|h| Words::new(h, Role::Ui, tokens.text.two).named(PAGE, &format!("hint-{thing}")).wraps());
	h_flex()
		.w_full()
		.min_w_0()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap_x(px(24.))
		.gap_y(px(12.))
		.py(px(14.))
		.child(
			v_flex()
				.flex_1()
				.min_w(px(180.))
				.gap(px(2.))
				.child(Words::new(label, Role::Section, tokens.text.one).named(PAGE, &format!("lbl-{thing}")))
				.children(hint_el),
		)
		.child(div().flex_none().max_w_full().child(control))
		.into_any_element()
}

/// Group heading for the Notes folder card: "Obsidian" when an Obsidian vault is linked or detected.
pub(crate) fn vault_head(status: &VaultStatusRecord) -> &'static str {
	if status.obsidian || (status.state == VaultState::None && !status.vaults.is_empty()) {
		"Obsidian"
	} else {
		"Notes folder"
	}
}

pub(crate) fn pick_line(status: &VaultStatusRecord) -> &'static str {
	if !status.vaults.is_empty() {
		"Pick the vault godspeed writes notes in."
	} else {
		"Pick the folder godspeed writes notes in."
	}
}

pub(crate) fn folder_title(folder: &VaultFolderRecord, obsidian: bool) -> SharedString {
	if obsidian { folder.name.clone() } else { folder.short.clone() }
}

pub(crate) fn open_label(obsidian: bool, browser: &str) -> String {
	if obsidian { "Open in Obsidian".to_owned() } else { format!("Show in {browser}") }
}

pub(crate) fn folder_line(status: &VaultStatusRecord, browser: &str) -> String {
	if let Some(msg) = &status.message {
		return msg.to_string();
	}
	let notes = if status.notes == 1 { "1 note".to_owned() } else { format!("{} notes", status.notes) };
	let capped = if status.capped { " That is as many as godspeed reads, so the rest are not searched." } else { "" };
	if status.obsidian {
		let parent = status.folder.as_ref().map_or("", |f| f.parent.as_ref());
		format!("In {parent}, {notes}.{capped} Each space gets a folder in it.")
	} else {
		format!("{notes}.{capped} It is not an Obsidian vault, so notes open in {browser}.")
	}
}

/// One-line summary of pending vault notes waiting on a missing or refusing folder.
pub(crate) fn waiting_line(waiting: &VaultWaitingRecord, obsidian: bool) -> String {
	let names = &waiting.names;
	let named = if names.len() <= 2 {
		names.iter().map(AsRef::as_ref).collect::<Vec<_>>().join(" and ")
	} else {
		format!("{}, {} and {} more", names[0], names[1], names.len() - 2)
	};
	let dest = if obsidian { "Obsidian" } else { "your notes folder" };
	format!("Couldn't save {named} to {dest}. {}", waiting.why)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn font_filter_matches_default_and_curated_families() {
		assert_eq!(filter_fonts("").len(), CURATED_FONTS.len() + 1);
		assert_eq!(filter_fonts("default"), vec![None]);
		assert_eq!(filter_fonts("georgia"), vec![Some("Georgia")]);
		assert!(filter_fonts("nonexistent-font").is_empty());
	}

	#[test]
	fn waiting_line_formats_note_counts_and_destination() {
		let one = VaultWaitingRecord { why: "Disk full.".into(), names: vec!["Bayes".into()] };
		assert_eq!(waiting_line(&one, true), "Couldn't save Bayes to Obsidian. Disk full.");
		let two = VaultWaitingRecord { why: "Can't find this folder.".into(), names: vec!["A".into(), "B".into()] };
		assert_eq!(waiting_line(&two, false), "Couldn't save A and B to your notes folder. Can't find this folder.");
		let four = VaultWaitingRecord { why: "Read-only.".into(), names: vec!["A".into(), "B".into(), "C".into(), "D".into()] };
		assert_eq!(waiting_line(&four, true), "Couldn't save A, B and 2 more to Obsidian. Read-only.");
	}
}
