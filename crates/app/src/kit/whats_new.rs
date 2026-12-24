//! Quiet "What's new" dialog and changelog entry helpers reading from
//! `gs_core::records::changelog::changelog` (`crates/core/src/records/changelog.json`).

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::records::changelog::{changelog, compare_versions};
use gs_json::Json;

use crate::kit::deadlines::model::month_day;
use crate::kit::dialog::{self, Card, Open};
use crate::kit::keys;
use crate::kit::reg;
use crate::kit::scroll_edges::{SCROLL_GUTTER, with_panel_fades};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;

const DIALOG_NAME: &str = "whats-new";
const WHATS_NEW_WIDTH: f32 = 520.;

/// One parsed release note entry from `crates/core/src/records/changelog.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChangelogEntryRecord {
	pub(crate) version: SharedString,
	pub(crate) date: String,
	pub(crate) changes: Vec<SharedString>,
}

fn parse_entry(raw: &Json) -> Option<ChangelogEntryRecord> {
	let version = raw["version"].as_str()?.to_owned();
	let date = raw["date"].str_or_empty().to_owned();
	let changes = raw["changes"].items().iter().filter_map(|c| c.as_str().map(|s| SharedString::from(s.to_owned()))).collect();
	Some(ChangelogEntryRecord { version: version.into(), date, changes })
}

/// Returns the changelog entry for `version`, or falls back to the newest entry when `version` is
/// absent (e.g., dev builds).
pub(crate) fn entry_for(version: &str) -> Option<ChangelogEntryRecord> {
	changelog().iter().filter_map(parse_entry).find(|e| e.version.as_ref() == version)
}

/// Returns all entries strictly newer than `since` and at most `current`, newest first.
pub(crate) fn entries_since(since: &str, current: &str) -> Vec<ChangelogEntryRecord> {
	changelog()
		.iter()
		.filter_map(parse_entry)
		.filter(|e| compare_versions(&e.version, since) > 0.0 && compare_versions(&e.version, current) <= 0.0)
		.collect()
}

/// Returns the entries to open for "Release notes": `current`'s own entry if present, else the
/// latest recorded changelog entry so the dialog always has notes to show.
pub(crate) fn release_notes_for(version: &str) -> Vec<ChangelogEntryRecord> {
	if let Some(entry) = entry_for(version) {
		return vec![entry];
	}
	changelog().first().and_then(parse_entry).into_iter().collect()
}

/// `"2026-10-27"` -> `"Oct 27, 2026"` (passes through unrecognized strings unchanged).
pub(crate) fn format_changelog_date(date: &str) -> String {
	let Some((year, _)) = date.split_once('-') else {
		return date.to_owned();
	};
	let md = month_day(date);
	if md == date || year.len() != 4 {
		return date.to_owned();
	}
	format!("{md}, {year}")
}

/// Open modal state held on `Frame` for the "What's new" dialog.
pub(crate) struct WhatsNewModal {
	pub(crate) open: Option<Open>,
	pub(crate) entries: Vec<ChangelogEntryRecord>,
}

/// Draws the Quiet "What's new" dialog when open, returning `None` once its leave finishes.
pub(crate) fn whats_new_overlay(
	slot: &mut Option<WhatsNewModal>,
	on_close: impl Fn(&mut Window, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> Option<AnyElement> {
	if slot.as_ref().is_some_and(|m| m.open.as_ref().is_none_or(|o| o.gone(window, cx))) {
		*slot = None;
		return None;
	}
	let entries = slot.as_ref()?.entries.clone();
	let single = entries.len() == 1;
	let title: SharedString = match entries.first() {
		Some(e) if single => format!("What's new in {}", e.version).into(),
		_ => "What's new".into(),
	};
	let width = dialog::width(px(WHATS_NEW_WIDTH), window, cx);
	let close_cb = std::rc::Rc::new(on_close);
	let foot_close = close_cb.clone();
	let sections: Vec<AnyElement> = entries
		.iter()
		.enumerate()
		.map(|(idx, entry)| entry_section(entry, idx, single, cx))
		.collect();
	let scroll = window.use_keyed_state("whats-new:scroll", cx, |_, _| ScrollHandle::new()).read(cx).clone();
	let body_scroll = v_flex()
		.id(reg("scroll:whats-new:list"))
		.w_full()
		.max_h(px(460.))
		.flex_shrink(1.)
		.min_h_0()
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.gap(px(18.))
		.children(sections)
		.test_support();
	let body_scroll = with_panel_fades(body_scroll, &scroll).mr(px(-SCROLL_GUTTER));
	let got_it = keys::main(DIALOG_NAME, "done", "Got it", cx).on_click(move |_, window, cx| foot_close(window, cx));
	let foot = h_flex().w_full().flex_none().justify_end().pt(px(8.)).child(got_it);
	// The notes shrink to scroll once the card meets the window's foot, so Got it stays in reach.
	let body = v_flex().w_full().max_h(dialog::body_room(window, cx)).gap(px(14.)).child(body_scroll).child(foot).into_any_element();
	let open = slot.as_mut()?.open.take()?;
	let rendered = dialog::draw(
		&open,
		Card { name: DIALOG_NAME, title, width, body, has_cancel: false },
		move |window, cx| close_cb(window, cx),
		window,
		cx,
	);
	if let Some(modal) = slot.as_mut() {
		modal.open = Some(open);
	}
	Some(rendered)
}

fn entry_section(entry: &ChangelogEntryRecord, idx: usize, single: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let head = if single {
		format_changelog_date(&entry.date)
	} else {
		format!("{}, {}", entry.version, format_changelog_date(&entry.date))
	};
	let items: Vec<AnyElement> = entry
		.changes
		.iter()
		.enumerate()
		.map(|(i, change)| {
			h_flex()
				.w_full()
				.items_start()
				.gap(px(10.))
				.child(div().mt(px(8.)).size(px(5.)).flex_none().rounded(tokens.radius.square).bg(bar.ink))
				.child(div().flex_1().min_w_0().child(Words::new(change.clone(), Role::Body, bar.ink).named(DIALOG_NAME, &format!("chg-{idx}-{i}")).wraps()))
				.into_any_element()
		})
		.collect();
	v_flex()
		.w_full()
		.gap(px(10.))
		.child(Words::new(head, Role::Count, bar.muted).named(DIALOG_NAME, &format!("date-{idx}")))
		.children(items)
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn changelog_dates_and_ranges_format_cleanly() {
		assert_eq!(format_changelog_date("2026-10-27"), "Oct 27, 2026");
		assert_eq!(format_changelog_date("2026-01-05"), "Jan 5, 2026");
		assert_eq!(format_changelog_date("invalid"), "invalid");
		assert!(!release_notes_for("0.0.0").is_empty(), "fallback always returns latest entry");
	}
}
