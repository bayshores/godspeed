//! Shared controls and helpers for Settings sections (`General`, `Appearance`, `Teaching`,
//! `Plugins`, and `Teacher`) plus shared `.lh-tabs` and `.lh-page-title` helpers.

pub(crate) mod appearance;
pub(crate) mod background;
pub(crate) mod general;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Role as A11yRole, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::keys::{Key, KeyKind};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::derive_theme::DEFAULT_READING_FONT;
use crate::motion;
use gs_services::vault::{VaultFolder, VaultHealth, VaultStatus, VaultWaiting};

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
		.font_family(tokens.fonts.ui)
		.text_size(role.size)
		.line_height(role.line)
		.font_weight(role.weight)
		.text_color(tokens.text.one)
		.child(text.into())
		.test_support()
		.into_any_element()
}

/// One horizontal row of tab tiles. The lit glass glides (`220 ms`, `motion::fill::sliding_glass`) to the
/// picked tab, whose key draws nothing of its own.
pub(crate) fn tab_row_sliding(
	(id, motion_id): (gpui_kit::ElementId, &str),
	tabs: Vec<AnyElement>,
	picked: Option<usize>,
	window: &mut Window,
	cx: &mut App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
	let lit = cx.look().tokens.glass.lit;
	let list = h_flex().relative().w_full().gap(px(6.)).children(tabs);
	let strip = motion::fill::sliding_glass(motion_id, list, picked, lit, window, cx);
	div().id(id).role(A11yRole::TabList).relative().w_full().child(strip)
}

/// One tab tile for `tab_row_sliding`: a glass tile, lit by the row's gliding fill while picked. In a
/// tab let narrower than its name, the name fades at its end.
pub(crate) fn tab_key(page: &str, thing: &str, label: impl Into<SharedString>, picked: bool, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let fg = if picked { tokens.text.one } else { tokens.text.two };
	let text: SharedString = label.into();
	Key::new(ctl(page, thing), KeyKind::Tile)
		.role(A11yRole::Tab)
		.aria_label(text.clone())
		.selected(picked)
		.slid(picked)
		.h(tokens.size.key)
		.px(px(14.))
		.corner(tokens.radius.key)
		.lead(
			Words::new(text.clone(), Role::Section, fg).upright().named(page, thing).fades().publish_cut(),
			Words::new(text, Role::Section, tokens.text.one).upright().named(page, thing).fades().publish_cut(),
		)
}

/// One Settings group card on a rounded tonal sheet surface.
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
	crate::kit::sheet::sheet(cx)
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
				.min_w(px(tokens.widen(180.)))
				.gap(px(2.))
				.child(Words::new(label, Role::Section, tokens.text.one).named(PAGE, &format!("lbl-{thing}")))
				.children(hint_el),
		)
		.child(div().flex_none().max_w_full().child(control))
		.into_any_element()
}

/// Group heading for the Notes folder card: "Obsidian" when an Obsidian vault is linked or detected.
pub(crate) fn vault_head(status: &VaultStatus) -> &'static str {
	if status.obsidian || (status.state == VaultHealth::None && !status.vaults.is_empty()) {
		"Obsidian"
	} else {
		"Notes folder"
	}
}

pub(crate) fn pick_line(status: &VaultStatus) -> &'static str {
	if !status.vaults.is_empty() {
		"Pick the Obsidian folder godspeed writes notes in."
	} else {
		"Pick the folder godspeed writes notes in."
	}
}

pub(crate) fn folder_title(folder: &VaultFolder, obsidian: bool) -> SharedString {
	SharedString::from(if obsidian { folder.name.clone() } else { folder.short.clone() })
}

pub(crate) fn open_label(obsidian: bool, browser: &str) -> String {
	if obsidian { "Open in Obsidian".to_owned() } else { format!("Show in {browser}") }
}

pub(crate) fn folder_line(status: &VaultStatus, browser: &str) -> String {
	if let Some(msg) = &status.message {
		return msg.clone();
	}
	let notes = if status.notes == 1 { "1 note".to_owned() } else { format!("{} notes", status.notes) };
	let capped = if status.capped { " That is as many as godspeed reads, so the rest are not searched." } else { "" };
	if status.obsidian {
		// `~` stands for the home folder in a path, and alone it reads as nothing.
		let parent = match status.folder.as_ref().map_or("", |f| f.parent.as_str()) {
			"~" => "your home folder",
			parent => parent,
		};
		format!("In {parent}, {notes}.{capped} Each space gets a folder in it.")
	} else {
		format!("{notes}.{capped} It is not an Obsidian folder, so notes open in {browser}.")
	}
}

/// One-line summary of pending vault notes waiting on a missing or refusing folder.
pub(crate) fn waiting_line(waiting: &VaultWaiting, obsidian: bool) -> String {
	let names = &waiting.names;
	let named = if names.len() <= 2 {
		names.iter().map(String::as_str).collect::<Vec<_>>().join(" and ")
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
	fn a_vault_in_the_home_folder_is_said_in_words() {
		let status = |parent: &str| VaultStatus {
			folder: Some(VaultFolder { path: "/Users/learner/Notes".into(), name: "Notes".into(), short: "~/Notes".into(), parent: parent.into() }),
			words: "teacher".into(),
			obsidian: true,
			vaults: Vec::new(),
			notes: 12,
			capped: false,
			state: VaultHealth::Ok,
			message: None,
			waiting: None,
		};
		assert_eq!(folder_line(&status("~"), "Finder"), "In your home folder, 12 notes. Each space gets a folder in it.");
		assert_eq!(folder_line(&status("~/Documents"), "Finder"), "In ~/Documents, 12 notes. Each space gets a folder in it.");
	}

	#[test]
	fn waiting_line_formats_note_counts_and_destination() {
		let one = VaultWaiting { why: "Disk full.".into(), names: vec!["Bayes".into()] };
		assert_eq!(waiting_line(&one, true), "Couldn't save Bayes to Obsidian. Disk full.");
		let two = VaultWaiting { why: "Can't find this folder.".into(), names: vec!["A".into(), "B".into()] };
		assert_eq!(waiting_line(&two, false), "Couldn't save A and B to your notes folder. Can't find this folder.");
		let four = VaultWaiting { why: "Read-only.".into(), names: vec!["A".into(), "B".into(), "C".into(), "D".into()] };
		assert_eq!(waiting_line(&four, true), "Couldn't save A, B and 2 more to Obsidian. Read-only.");
	}
}
