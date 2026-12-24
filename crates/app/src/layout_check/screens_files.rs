//! Layout checks of a file row's tools in the sidebar: the menu under its More key, the name's
//! field in the row while it is renamed, and the question before it moves to the Trash. The open
//! file follows a change to it on the disk, and keeps the learner's place.

use std::time::{Duration, UNIX_EPOCH};

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, HeadlessAppContext, px, size};
use gs_base::clock;
use gs_base::events::EventKind;
use gs_base::fsx::write_atomic;
use gs_json::{Json, json};
use gs_services::spaces::add_copied_file;

use super::reach::click_in_sight;
use super::rules::Found;
use super::screens_journey::{open_live, silent_scratch_app, wait_until};
use super::screens_ask::{sample_models, unhealthy_setup};
use super::screens_moves::new_space;
use super::screens_one_window::{PROB, one_window_snapshot};
use super::scroll_glides::{down, wheel};
use super::{HEIGHT, WIDTHS, check_dialog_rules, check_frame_rules, click_and_settle, label_of, max_channel_diff, open_in, overlay_breaches, sample_pixel, settle, show_sidebar, sidebar_shown};
use crate::derive::settings_agent::AgentHealthSummary;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::pages::ask::AskFixture;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::files::{FileOrigin, FilePreviewData};
use crate::records::files_ops::{link_first_folder_now, move_entry_now};

/// A file of the sample space that lives in its linked folder, and one copied into the space.
pub(super) const LINKED: &str = "f_l1";
const COPIED: &str = "f_l2";

/// The sample space, with `LINKED` in its linked folder.
pub(super) fn with_a_linked_file(now: i64) -> Snapshot {
	let mut data = one_window_snapshot(now, 0, false, false);
	let Some(Read::Ready(progress)) = data.progress.get_mut(PROB) else { panic!("the sample space has no files") };
	let file = progress.space_files.iter_mut().find(|file| file.id.as_ref() == LINKED).expect("the sample space lost its first lecture");
	file.origin = FileOrigin::Linked;
	file.path = "Lectures/Lecture 04.pdf".into();
	data
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, thing: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(thing).is_some()).unwrap()
}

/// Opens the menu under `file`'s More key, shown with the pointer on its row, and checks it as a
/// pop-up hanging from that key.
fn open_menu(cx: &mut HeadlessAppContext, window: AnyWindowHandle, file: &str, what: &str) {
	let row = cx.update_window(window, |_, window, _| window.find(ctl("sidebar", &format!("file-{file}"))).bounds()).unwrap();
	super::hover_contrast::hover_at(cx, window, row.center());
	click_in_sight(cx, window, ctl("sidebar", &format!("more-{file}")));
	settle(cx, window);
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let breaches = overlay_breaches(found, viewport, &format!("reg:menu:file-menu:{file}"));
	headless::save_picture(cx, window, &format!("file-menu-{file}-{}", f32::from(viewport.width)));
	assert!(breaches.is_empty(), "{what}:\n{}", breaches.join("\n"));
	let name = label_of(cx, window, ctl("sidebar", &format!("file-{file}"))).expect("the file's row has a name");
	let more = label_of(cx, window, ctl("sidebar", &format!("more-{file}")));
	assert_eq!(more, Some(format!("More for {}", name.trim_end_matches(", new"))), "{what}: the More key does not name its file");
}

fn item(thing: &str, file: &str) -> ElementId {
	ctl("menu", &format!("file-{thing}-{file}"))
}

/// Save and Cancel beside the name's field are keys of one kind: one size, on the same glass.
fn save_and_cancel_are_one_kind(cx: &mut HeadlessAppContext, window: AnyWindowHandle, width: f32) {
	let (save, cancel, field) = cx.update_window(window, |_, window, _| (window.find(ctl("sidebar", "rename-save")).bounds(), window.find(ctl("sidebar", "rename-cancel")).bounds(), window.find(ctl("sidebar", "rename")).bounds())).unwrap();
	assert_eq!(save.size, cancel.size, "Save and Cancel are not one size at {width}");
	// Off both keys, so neither is lit by the pointer.
	super::hover_contrast::hover_at(cx, window, field.center());
	let picture = headless::picture(cx, window, &format!("file-rename-keys-{width}"));
	// Between the sign and the rim, where only the key's own glass shows.
	let glass = |key: gpui_kit::Bounds<gpui_kit::Pixels>| sample_pixel(&picture, key.center().x, key.top() + px(6.));
	let (save, cancel) = (glass(save), glass(cancel));
	assert!(max_channel_diff(save, cancel) <= 6, "Save has no tile like Cancel's at {width}: {save:?} beside {cancel:?}");
}

#[test]
pub(super) fn a_file_rows_tools_pass_at_all_four_widths() {
	let now = clock::now_ms();
	for (width, class) in WIDTHS {
		let (mut cx, window, _) = open_in(size(px(width), px(HEIGHT)), move |_| with_a_linked_file(now), Place::Space { id: PROB.into(), page: SpacePage::Progress });
		show_sidebar(&mut cx, window);

		// A copied file is not renamed from here: a name is changed in a linked folder.
		open_menu(&mut cx, window, COPIED, &format!("a copied file's menu at {width}"));
		for thing in ["copy-name", "copy-path", "mention", "show", "trash"] {
			assert!(shows(&mut cx, window, item(thing, COPIED)), "a copied file's menu has no {thing} at {width}");
		}
		assert!(!shows(&mut cx, window, item("rename", COPIED)), "a copied file's menu offers rename at {width}");
		click_and_settle(&mut cx, window, item("copy-name", COPIED));
		assert!(sidebar_shown(&mut cx, window), "a pick in a file's menu closed the sidebar at {width}");

		// Rename puts the name's field in the row, and Cancel, Enter and Esc give the row back.
		for end in ["cancel", "enter", "escape"] {
			open_menu(&mut cx, window, LINKED, &format!("a linked file's menu at {width}"));
			click_and_settle(&mut cx, window, item("rename", LINKED));
			assert!(sidebar_shown(&mut cx, window) && shows(&mut cx, window, ctl("sidebar", "rename-save")), "Rename did not put the field in the row at {width}");
			assert!(!shows(&mut cx, window, ctl("sidebar", &format!("file-{LINKED}"))), "the row shows its name beside the field at {width}");
			let breaches = check_frame_rules(&mut cx, window, class);
			headless::save_picture(&mut cx, window, &format!("file-rename-{width}"));
			assert!(breaches.is_empty(), "the rename field at {width}:\n{}", breaches.join("\n"));
			save_and_cancel_are_one_kind(&mut cx, window, width);
			if end == "cancel" {
				click_and_settle(&mut cx, window, ctl("sidebar", "rename-cancel"));
			} else {
				cx.update_window(window, |_, window, cx| window.press(end, cx)).unwrap();
				settle(&mut cx, window);
			}
			assert!(shows(&mut cx, window, ctl("sidebar", &format!("file-{LINKED}"))), "{end} did not give the row back at {width}");
			assert!(sidebar_shown(&mut cx, window), "{end} closed the sidebar with the name's field at {width}");
		}

		// The Trash asks first, and Cancel leaves the file where it is.
		for file in [LINKED, COPIED] {
			open_menu(&mut cx, window, file, &format!("the menu of {file} at {width}"));
			click_and_settle(&mut cx, window, item("trash", file));
			check_dialog_rules(&mut cx, window, "reg:dialog:file-trash");
			headless::save_picture(&mut cx, window, &format!("file-trash-{file}-{width}"));
			click_and_settle(&mut cx, window, ctl("file-trash", "cancel"));
			assert!(!shows(&mut cx, window, reg("dialog:file-trash")), "Cancel left the Trash question up at {width}");
			assert!(shows(&mut cx, window, ctl("sidebar", &format!("file-{file}"))), "Cancel took the row of {file} at {width}");
		}
	}
}

/// Move to Trash on a file copied into the space takes it out of the space's record and out of the
/// list, and its name is free again. Its copy is deleted first, so the test puts nothing in the
/// computer's Trash.
#[test]
fn a_copied_file_moved_to_the_trash_leaves_the_space_and_frees_its_name() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let id_of = |file: &Json| file["id"].str_or_empty().to_owned();
	let wrong = id_of(&add_copied_file(&app, &space_id, "notes.md", b"# The wrong notes\n").unwrap());
	let kept = id_of(&add_copied_file(&app, &space_id, "week1.md", b"# Eigenvalues\n").unwrap());
	std::fs::remove_file(app.stores.spaces.files_dir(&space_id).unwrap().join(&wrong).join("notes.md")).unwrap();

	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::Space { id: space_id.clone().into(), page: SpacePage::Progress });
	let row = |file: &str| ctl("sidebar", &format!("file-{file}"));
	wait_until(&mut cx, window, "the space's files", |cx| {
		cx.update(|cx| {
			let data = frame.read(cx).feed().read(cx).data();
			data.spaces.ready().is_some() && data.progress.get(space_id.as_str()).and_then(|read| read.ready()).is_some_and(|progress| progress.space_files.len() == 2)
		})
	});
	show_sidebar(&mut cx, window);
	wait_until(&mut cx, window, "the files' rows", |cx| shows(cx, window, row(&wrong)) && shows(cx, window, row(&kept)));

	open_menu(&mut cx, window, &wrong, "a copied file's menu");
	click_and_settle(&mut cx, window, item("trash", &wrong));
	click_and_settle(&mut cx, window, ctl("file-trash", "confirm"));
	wait_until(&mut cx, window, "the file to leave the list", |cx| !shows(cx, window, row(&wrong)) && !shows(cx, window, reg("dialog:file-trash")));
	// The sidebar opens by itself only for two things, so it shut with the file.
	show_sidebar(&mut cx, window);
	assert!(shows(&mut cx, window, row(&kept)), "the other file left the list too");
	let record = app.stores.spaces.get_space(&space_id).unwrap();
	assert_eq!(record["files"].items().iter().map(id_of).collect::<Vec<_>>(), [kept]);
	add_copied_file(&app, &space_id, "notes.md", b"# The right notes\n").unwrap();
}

/// A name with a slash is refused in words, with the field left open and the file where it is. A
/// plain name renames the file inside the folder it is in.
#[test]
fn a_name_with_a_slash_does_not_move_the_file() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let course = app.paths.home.join("course");
	let lectures = course.join("Lectures");
	std::fs::create_dir_all(lectures.join("Old")).unwrap();
	for name in ["week1.md", "week2.md"] {
		write_atomic(&lectures.join(name), b"# Eigenvalues\n", None).unwrap();
	}
	link_first_folder_now(&app, &space_id, &course.to_string_lossy()).unwrap();

	let (mut cx, window, frame) = open_live(app, 1440., Place::Space { id: space_id.clone().into(), page: SpacePage::Progress });
	let id_of = |cx: &mut HeadlessAppContext, name: &str| {
		cx.update(|cx| {
			let progress = frame.read(cx).feed().read(cx).data().progress.get(space_id.as_str())?.ready()?;
			progress.space_files.iter().find(|file| file.name.as_ref() == name).map(|file| file.id.to_string())
		})
	};
	wait_until(&mut cx, window, "the linked files", |cx| id_of(cx, "week1.md").is_some() && id_of(cx, "week2.md").is_some());
	let file = id_of(&mut cx, "week1.md").unwrap();
	show_sidebar(&mut cx, window);
	wait_until(&mut cx, window, "the file's row", |cx| shows(cx, window, ctl("sidebar", &format!("file-{file}"))));
	open_menu(&mut cx, window, &file, "a linked file's menu");
	click_and_settle(&mut cx, window, item("rename", &file));
	let name_it = |cx: &mut HeadlessAppContext, name: &str| {
		cx.update_window(window, |_, window, cx| {
			window.press("secondary-a", cx);
			window.input(name, cx);
			window.press("enter", cx);
		})
		.unwrap();
		settle(cx, window);
	};

	for (name, why) in [("Old/week1.md", "can't have /"), (".week1.md", "start with a dot")] {
		name_it(&mut cx, name);
		assert!(shows(&mut cx, window, ctl("sidebar", "rename-save")), "{name}: the refused name's field closed");
		let said = cx.update(|cx| frame.read(cx).notice_words());
		assert!(said.iter().any(|words| words.contains(why)), "{name}: nothing said why it was refused: {said:?}");
	}
	assert!(lectures.join("week1.md").is_file() && !lectures.join("Old/week1.md").exists(), "the slash moved the file");

	name_it(&mut cx, "Week 1.md");
	wait_until(&mut cx, window, "the new name on the disk", |_| lectures.join("Week 1.md").is_file());
	assert!(!lectures.join("week1.md").exists() && !shows(&mut cx, window, ctl("sidebar", "rename-save")));
}

/// Notes that another program saves while they are read show their new words at the place the
/// learner had scrolled to, though a text this long is parsed in the background.
#[test]
fn an_open_file_rewritten_on_disk_keeps_the_place_it_is_read_at() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let notes = |title: &str| format!("# {title}\n\n{}", "Every eigenvalue is a root.\n\n".repeat(400)).into_bytes();
	let file = add_copied_file(&app, &space_id, "notes.md", &notes("Old title")).unwrap()["id"].str_or_empty().to_owned();
	let path = app.stores.spaces.files_dir(&space_id).unwrap().join(&file).join("notes.md");
	// Long ago, so the change below never shares its time on a coarse clock.
	std::fs::File::options().write(true).open(&path).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000)).unwrap();

	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::Space { id: space_id.clone().into(), page: SpacePage::Progress });
	wait_until(&mut cx, window, "the space's files", |cx| {
		cx.update(|cx| {
			let data = frame.read(cx).feed().read(cx).data();
			data.spaces.ready().is_some() && data.progress.get(space_id.as_str()).and_then(|read| read.ready()).is_some_and(|progress| progress.space_files.len() == 1)
		})
	});
	cx.update(|cx| frame.update(cx, |frame, cx| frame.open_right_file(space_id.clone().into(), file.clone().into(), 1, false, cx)));
	let reads = |cx: &mut HeadlessAppContext, title: &str| {
		cx.update(|cx| {
			let files = frame.read(cx).files().read(cx);
			let titled = matches!(&files.preview, Some(Read::Ready(FilePreviewData::Markdown { text, .. })) if text.contains(title));
			titled && files.preview_md_view.as_ref().is_some_and(|view| view.read(cx).is_parsed(cx))
		})
	};
	wait_until(&mut cx, window, "the old words", |cx| reads(cx, "Old title") && shows(cx, window, reg("ow-file:markdown")));

	let scroll = cx.update(|cx| frame.read(cx).progress().read(cx).file_place.scroll.clone());
	wheel(&mut cx, window, scroll.bounds().center(), -400.);
	settle(&mut cx, window);
	let read_at = down(&scroll);
	assert!(read_at > 100., "the file does not scroll ({read_at})");

	write_atomic(&path, &notes("New title"), None).unwrap();
	app.events.emit(EventKind::SpacesChanged, json!({}));
	wait_until(&mut cx, window, "the new words", |cx| reads(cx, "New title"));
	assert!((down(&scroll) - read_at).abs() < 0.5, "the file went from {read_at} to {} as its new words came", down(&scroll));
}

/// A chat about the open file names it as it is called now, also when it was renamed while open.
#[test]
fn a_chat_about_an_open_file_uses_the_name_it_has_now() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let course = app.paths.home.join("course");
	std::fs::create_dir_all(&course).unwrap();
	write_atomic(&course.join("week1.md"), b"# Eigenvalues\n", None).unwrap();
	link_first_folder_now(&app, &space_id, &course.to_string_lossy()).unwrap();
	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::Space { id: space_id.clone().into(), page: SpacePage::Progress });
	let id_of = |cx: &mut HeadlessAppContext, name: &str| {
		cx.update(|cx| {
			let progress = frame.read(cx).feed().read(cx).data().progress.get(space_id.as_str())?.ready()?;
			progress.space_files.iter().find(|file| file.name.as_ref() == name).map(|file| file.id.clone())
		})
	};
	wait_until(&mut cx, window, "the linked file", |cx| id_of(cx, "week1.md").is_some());
	let file = id_of(&mut cx, "week1.md").unwrap();
	cx.update(|cx| frame.update(cx, |frame, cx| frame.open_right_file(space_id.clone().into(), file.clone(), 1, false, cx)));
	settle(&mut cx, window);

	move_entry_now(&app, &space_id, "week1.md", "Eigenvalues.md").unwrap();
	wait_until(&mut cx, window, "the new name", |cx| id_of(cx, "Eigenvalues.md").is_some());
	assert_eq!(id_of(&mut cx, "Eigenvalues.md"), Some(file), "the rename changed which file it is, so the check saw nothing");
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	let ready = AgentHealthSummary { askable: true, title: None, detail: None, fix: None, ..unhealthy_setup() };
	cx.update(|cx| {
		ask.update(cx, |page, cx| page.set_fixture(AskFixture { models: sample_models(), health: ready }, cx));
		let writing = ask.read(cx).writing().clone();
		writing.update(cx, |box_, cx| box_.set_text("What is on page 2?".to_owned(), cx));
		ask.update(cx, |page, cx| page.submit_box(cx));
	});
	wait_until(&mut cx, window, "the chat", |_| !app.stores.chats.list_chats().is_empty());
	assert_eq!(app.stores.chats.list_chats()[0]["title"].as_str(), Some("What is on page 2? (about Eigenvalues.md)"));
}
