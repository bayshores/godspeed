//! A space as the pages show it.

use gpui_kit::SharedString;
use gs_core::contracts::oklch::Oklch;
use gs_core::contracts::space::{SPACE_ICONS, clean_space_tint, is_space_color};
use gs_json::{Json, json, lone};

use super::JsonExt;

/// A space as the pages show it, from one summary of `list_spaces`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Space {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	/// The space's subject icon from `SPACE_ICONS`, when one is set.
	pub(crate) icon: Option<&'static str>,
	/// Which of the eight space colors, 0 to 7 (stored 1 to 8; anything else is the first).
	pub(crate) color_index: usize,
	/// The free color the learner picked, which the tab, the tint and the words take; None draws
	/// the space color at `color_index`.
	pub(crate) tint: Option<Oklch>,
	pub(crate) closed: bool,
	/// When each file a scan of its linked folder found lately was added: read only while the
	/// summary says a scan found some in the last few days.
	pub(crate) found: Vec<String>,
	/// How many files the space holds, counted beside its Files tab.
	pub(crate) file_count: usize,
	/// The linked folder path on disk when the space is linked to a folder.
	pub(crate) linked_folder: Option<SharedString>,
	/// The other space the teacher said this new space's chat belongs in.
	pub(crate) fits: Option<SharedString>,
}

impl Space {
	pub(crate) fn from_summary(summary: &Json) -> Space {
		let stored = is_space_color(&summary["color"]).then(|| summary["color"].as_f64()).flatten();
		Space {
			id: summary["id"].shared(),
			// A lone UTF-16 half is drawn as U+FFFD, as every UTF-8 output writes it.
			name: lone::to_well_formed(summary["name"].str_or_empty()).into_owned().into(),
			icon: summary["icon"].as_str().and_then(|name| SPACE_ICONS.iter().find_map(|&(id, _)| (id == name).then_some(id))),
			color_index: stored.map_or(0, |n| n as usize - 1),
			tint: clean_space_tint(&summary["tint"]).map(|t| Oklch { lightness: t["lightness"].as_f64().unwrap_or_default(), chroma: t["chroma"].as_f64().unwrap_or_default(), hue: t["hue"].as_f64().unwrap_or_default() }),
			closed: summary["closed"].as_bool() == Some(true),
			found: Vec::new(),
			file_count: summary["fileCount"].as_f64().map_or(0, |n| n as usize),
			linked_folder: summary["linkedFolder"].opt_shared(),
			fits: summary["fits"].opt_shared(),
		}
	}

	/// The added times of the record's files that a scan of its linked folder found.
	pub(crate) fn found_in(record: &Json) -> Vec<String> {
		record["files"].items().iter().filter(|file| file["foundByScan"].as_bool() == Some(true)).filter_map(|file| file["addedAt"].as_str().map(str::to_owned)).collect()
	}
}

/// A color picked for a space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SpaceColorPick {
	/// Any color, saved as the space's `tint`.
	Free(Oklch),
	/// One of the eight, 0 to 7, saved as its `color` alone, which takes a free color away.
	Quick(usize),
}

/// Saves the color picked for the space `id`.
pub(crate) fn save_space_color(app: &gs_services::App, id: &str, pick: SpaceColorPick) -> Result<(), String> {
	let patch = match pick {
		SpaceColorPick::Free(pick) => json!({ "tint": { "hue": pick.hue, "chroma": pick.chroma, "lightness": pick.lightness } }),
		SpaceColorPick::Quick(index) => json!({ "color": index + 1 }),
	};
	gs_services::spaces::update_space(app, id, &patch).map(|_| ()).map_err(|failure| failure.error)
}

/// A space's id, name and color, as a list of spaces names it.
#[derive(Clone)]
pub(crate) struct SpaceRef {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) color_index: usize,
}

impl SpaceRef {
	pub(crate) fn of(space: &Space) -> SpaceRef {
		SpaceRef { id: space.id.clone(), name: space.name.clone(), color_index: space.color_index }
	}
}

/// The open spaces, in the order the learner keeps them.
pub(crate) fn open_refs(data: &super::feed::Snapshot) -> Vec<SpaceRef> {
	data.spaces.ready().into_iter().flatten().filter(|space| !space.closed).map(SpaceRef::of).collect()
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn a_summary_keeps_its_id_name_color_and_closed_and_missing_fields_are_empty() {
		let space = Space::from_summary(&json!({ "id": "spc_1", "name": "Calculus", "icon": "sigma", "closed": true, "color": 3, "fileCount": 3, "linkedFolder": "/Users/test/Calc" }));
		assert_eq!(space, Space { id: "spc_1".into(), name: "Calculus".into(), icon: Some("sigma"), color_index: 2, tint: None, closed: true, found: vec![], file_count: 3, linked_folder: Some("/Users/test/Calc".into()), fits: None });
		let bare = Space::from_summary(&json!({ "id": "spc_2" }));
		assert_eq!((bare.name.as_ref(), bare.icon, bare.color_index, bare.closed), ("", None, 0, false));
		assert_eq!(Space::from_summary(&json!({ "id": "spc_3", "color": 9, "icon": "unknown" })).icon, None, "an unknown icon is dropped");
		assert_eq!(Space::from_summary(&json!({ "id": "spc_3", "color": 9 })).color_index, 0, "a color outside 1 to 8 is the first");
	}

	#[test]
	fn a_free_color_is_read_and_a_bad_one_dropped() {
		let free = Space::from_summary(&json!({ "id": "spc_1", "color": 4, "tint": { "hue": 30.5, "chroma": 0.14, "lightness": 0.722 } }));
		assert_eq!(free.tint, Some(Oklch { lightness: 0.722, chroma: 0.14, hue: 30.5 }));
		assert_eq!(free.color_index, 3, "the nearest of the eight stays for the small details");
		assert_eq!(Space::from_summary(&json!({ "id": "spc_1", "tint": { "hue": 30, "chroma": 2 } })).tint, None);
	}

	/// A free color is saved, read back after the app opens again, and taken away by a quick pick.
	#[test]
	fn a_free_color_survives_a_restart_and_a_quick_pick_takes_it_away() {
		use gs_base::config::Paths;
		let root = std::env::temp_dir().join(format!("gs-space-color-{}-{}", std::process::id(), gs_base::clock::now_ms()));
		let open = || gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		let read = |app: &gs_services::App| Space::from_summary(&app.stores.spaces.list_spaces()[0]);
		let app = open();
		let id = app.stores.spaces.create_space(&json!({ "name": "Calculus" })).unwrap()["id"].str_or_empty().to_owned();
		let free = Oklch { lightness: 0.722, chroma: 0.12, hue: 200. };
		save_space_color(&app, &id, SpaceColorPick::Free(free)).unwrap();
		drop(app);
		let app = open();
		let tint = read(&app).tint.expect("the free color is read after a restart");
		assert!((tint.hue - 200.).abs() < 0.01 && (tint.chroma - 0.12).abs() < 0.001, "{tint:?}");
		save_space_color(&app, &id, SpaceColorPick::Quick(4)).unwrap();
		let space = read(&app);
		assert_eq!((space.tint, space.color_index), (None, 4), "a quick pick takes the free color away");
		let _ = std::fs::remove_dir_all(&root);
	}

	#[test]
	fn only_files_a_scan_found_count_as_found() {
		let record = json!({ "files": [{ "addedAt": "2026-11-26T10:00:00.000Z", "foundByScan": true }, { "addedAt": "2026-11-26T11:00:00.000Z" }, { "foundByScan": true }] });
		assert_eq!(Space::found_in(&record), ["2026-11-26T10:00:00.000Z"]);
	}

	#[test]
	fn a_lone_surrogate_in_a_name_shows_as_the_replacement_character() {
		let name = lone::from_utf16(&[u16::from(b'a'), 0xD800, u16::from(b'b')]);
		assert_eq!(Space::from_summary(&json!({ "id": "spc_1", "name": name })).name, "a\u{FFFD}b");
	}
}
