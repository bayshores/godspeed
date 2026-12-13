//! A chat in no space, from before every chat had one: the update leaves every chat and space file
//! as it was, the chat opens to read, its foot moves it into a space, and then the writing row is
//! back.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, ElementId, HeadlessAppContext};
use gs_base::clock;
use gs_json::json;

use super::reach::click_in_sight;
use super::screens_journey::{open_live, silent_scratch_app, wait_until};
use super::{check_frame_rules, click_and_settle, open, settle, views};
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::pages::Place;

/// Every file under `dir`, with what it holds.
fn files_in(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
	let mut files = BTreeMap::new();
	let mut folders = vec![dir.to_path_buf()];
	while let Some(folder) = folders.pop() {
		for entry in std::fs::read_dir(&folder).unwrap() {
			let path = entry.unwrap().path();
			if path.is_dir() {
				folders.push(path);
			} else {
				files.insert(path.clone(), std::fs::read(&path).unwrap());
			}
		}
	}
	files
}

/// Copies every file under `from` to the same place under `to`.
fn copy_into(from: &Path, to: &Path) {
	for (path, bytes) in files_in(from) {
		let copy = to.join(path.strip_prefix(from).unwrap());
		std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
		gs_base::fsx::write_atomic(&copy, &bytes, None).unwrap();
	}
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

/// The screens a learner meets after the update, at 720 and 1440 wide: the first screen with
/// spaces, the Menu with its Unsorted chats row, the Unsorted chats list, and the "+" page with no
/// space. The unsorted chat itself is drawn by `screens_chat_first_shots`.
#[test]
fn the_first_screens_after_the_update_at_720_and_1440() {
	let now = clock::now_ms();
	for width in [720., 1440.] {
		let class = Width::of(gpui_kit::px(width));
		let (mut cx, window, frame) = open(width, |_| views::with_data(now), Place::NewSpace);
		settle(&mut cx, window);
		assert!(cx.update(|cx| matches!(frame.read(cx).place(), Place::Space { .. })), "with spaces the window did not open on one at {width}");
		let breaches = check_frame_rules(&mut cx, window, class);
		assert!(breaches.is_empty(), "the first screen at {width}: {breaches:?}");
		headless::save_picture(&mut cx, window, &format!("after-update-first-screen-{width}"));

		click_and_settle(&mut cx, window, ctl("nav", "app"));
		assert!(shows(&mut cx, window, ctl("menu", "unsorted-chats")), "the Menu has no Unsorted chats row at {width}");
		headless::save_picture(&mut cx, window, &format!("after-update-menu-{width}"));
		click_and_settle(&mut cx, window, ctl("menu", "unsorted-chats"));
		assert!(shows(&mut cx, window, reg("sheet:search")) && shows(&mut cx, window, ctl("search", "lesson-chat_loose")), "the Unsorted chats list did not open at {width}");
		headless::save_picture(&mut cx, window, &format!("after-update-unsorted-list-{width}"));

		let (mut cx, window, _) = open(width, |_| views::new_learner(), Place::NewSpace);
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, ctl("new-space", "add-space")), "the \"+\" page has no Add a space key at {width}");
		let breaches = check_frame_rules(&mut cx, window, class);
		assert!(breaches.is_empty(), "the \"+\" page at {width}: {breaches:?}");
		headless::save_picture(&mut cx, window, &format!("after-update-plus-page-{width}"));
		click_and_settle(&mut cx, window, ctl("new-space", "add-space"));
		assert!(shows(&mut cx, window, reg("dialog:space-dialog")), "Add a space on the \"+\" page did not open the Add a space dialog at {width}");
	}
}

/// A learner's chats and space as the last release saved them, two chats in no space and one in a
/// space (`tests/fixtures/released-chats`): opening the window on them, listing the unsorted ones
/// and reading one changes, moves and deletes no chat or space file.
#[test]
fn the_update_rewrites_and_deletes_no_chat_or_space_file() {
	let (_scratch, app) = silent_scratch_app();
	let released = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/released-chats");
	copy_into(&released.join("chats"), &app.paths.chats);
	copy_into(&released.join("spaces"), &app.paths.spaces);
	let loose = app.stores.chats.list_chats().into_iter().find(|chat| chat["title"].as_str() == Some("Logarithms")).expect("the released chat in no space")["id"].as_str().unwrap().to_owned();
	let before = (files_in(&app.paths.chats), files_in(&app.paths.spaces));
	assert!(before.0.len() >= 3 && !before.1.is_empty(), "the released chats and space were not copied: {before:?}");

	let (mut cx, window, frame) = open_live(app.clone(), 1500., Place::NewSpace);
	wait_until(&mut cx, window, "the window on the space", |cx| cx.update(|cx| matches!(frame.read(cx).place(), Place::Space { .. })));
	click_in_sight(&mut cx, window, ctl("nav", "app"));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("menu", "unsorted-chats"));
	let row = ctl("search", &format!("lesson-{loose}"));
	wait_until(&mut cx, window, "the unsorted chat listed", |cx| shows(cx, window, row.clone()));
	click_in_sight(&mut cx, window, row);
	wait_until(&mut cx, window, "the unsorted chat open to read", |cx| shows(cx, window, ctl("lesson", "move-to-space")));
	settle(&mut cx, window);
	assert_eq!((files_in(&app.paths.chats), files_in(&app.paths.spaces)), before, "the update changed, moved or deleted a chat or space file");
}

/// A chat in no space opens read-only, and its foot says so beside the key that moves it into a
/// space. The Menu's Unsorted chats row, built while the Menu shows, follows the chat list: there
/// before the move, gone after.
#[test]
fn an_unsorted_chat_reads_and_its_foot_moves_it_into_a_space() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = app.stores.spaces.create_space(&json!({ "name": "Linear Algebra" })).unwrap()["id"].as_str().unwrap().to_owned();
	let chat_id = app.stores.chats.create_chat("Logarithms", Some("study"), None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	let (mut cx, window, _) = open_live(app.clone(), 1500., Place::SavedLesson(chat_id.clone().into()));
	let move_key = ctl("lesson", "move-to-space");
	wait_until(&mut cx, window, "the unsorted chat's foot", |cx| shows(cx, window, move_key.clone()));
	assert!(!shows(&mut cx, window, ctl("lesson", "send")), "a chat in no space shows Send");
	assert!(!shows(&mut cx, window, ctl("head", "file-tree")), "a chat in no space shows the left column toggle");
	assert!(shows(&mut cx, window, ElementId::Name("txt:lesson:read-only-line".into())), "the foot does not say the chat is read-only");
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "the unsorted chat breaks the layout rules: {breaches:?}");
	headless::save_picture(&mut cx, window, "lesson-unsorted-1500");
	let (menu_key, menu_open, unsorted_row) = (ctl("nav", "app"), ctl("menu", "settings"), ctl("menu", "unsorted-chats"));
	click_in_sight(&mut cx, window, menu_key.clone());
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, menu_open.clone()) && shows(&mut cx, window, unsorted_row.clone()), "the Menu has no Unsorted chats row while a chat is in no space");
	click_in_sight(&mut cx, window, menu_key.clone());
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, menu_open.clone()), "the Menu stayed open");

	click_in_sight(&mut cx, window, move_key);
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, ctl("move-lesson", "space-1")), "the dialog offers more than the one space");
	assert!(
		cx.update_window(window, |_, window, _| window.find(ctl("move-lesson", "confirm")).disabled()).unwrap() == Some(true),
		"Move is pressable before a space is picked"
	);
	click_in_sight(&mut cx, window, ctl("move-lesson", "space-0"));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("move-lesson", "confirm"));
	wait_until(&mut cx, window, "the writing row after the move", |cx| shows(cx, window, ctl("lesson", "send")));
	assert!(!shows(&mut cx, window, ctl("lesson", "move-to-space")), "the moved chat still asks for a space");
	assert_eq!(app.stores.chats.get_chat(&chat_id).unwrap()["spaceId"].as_str(), Some(space_id.as_str()));
	click_in_sight(&mut cx, window, menu_key);
	wait_until(&mut cx, window, "the Menu without Unsorted chats once no chat is in no space", |cx| shows(cx, window, menu_open.clone()) && !shows(cx, window, unsorted_row.clone()));
}
