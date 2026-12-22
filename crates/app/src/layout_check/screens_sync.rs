//! Headless Mac layout, interaction, theme, and live-service checks for global multi-space file
//! sync (no `Sync` word in the top bar, and the Sync files dialog).

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, Bounds, ElementId, Entity, ExternalPaths, FileDropEvent, HeadlessAppContext, Keystroke, PlatformInput, point, px, size};
use gs_base::clock;
use gs_base::config::Paths;
use gs_base::ids;
use gs_base::locks::LockKey;
use gs_core::spaces::sync_overview::{ManualReminder, SpaceSyncMode, SpaceSyncStatus, SyncFileItem, SyncItemKind};
use gs_json::json;

use super::hover_contrast::MARKS_FLOOR;
use super::pixels::contrast_span;
use super::rules::{self, Found};
use super::{HEIGHT, click_and_settle, frames_asked_at_rest, open_in, settle, ticked, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};
use crate::records::feed::tests::RUNTIME;

pub(super) fn mixed_sync_overview() -> Vec<SpaceSyncStatus> {
	vec![
		SpaceSyncStatus {
			space_id: "spc_cse29".into(),
			space_name: "CSE 29".into(),
			color_index: 2,
			mode: SpaceSyncMode::LinkedFolder,
			linked_folder: Some("/Users/student/Library/CloudStorage/GoogleDrive-student@ucsd.edu/My Drive/CSE 29".into()),
			folder_problem: None,
			items: vec![
				SyncFileItem {
					file_id: "f_lec8".into(),
					name: "lecture-08-pointers-and-memory.pdf".into(),
					kind: SyncItemKind::WaitingApproval,
					error: None,
					estimated_tokens: 2_400,
					size_label: "14 pages (~2.4k)".into(),
				},
				SyncFileItem {
					file_id: "f_lab3".into(),
					name: "lab-03-allocator-notes.pdf".into(),
					kind: SyncItemKind::WaitingApproval,
					error: None,
					estimated_tokens: 1_800,
					size_label: "9 pages (~1.8k)".into(),
				},
				SyncFileItem {
					file_id: "f_mid".into(),
					name: "midterm-review-outline.txt".into(),
					kind: SyncItemKind::FailedRead,
					error: Some("Operation timed out".into()),
					estimated_tokens: 0,
					size_label: String::new(),
				},
			],
			unreadable_line: None,
			reading: 0,
			manual_reminder: None,
			muted: false,
			snoozed: false,
		},
		SpaceSyncStatus {
			space_id: "spc_bio".into(),
			space_name: "BIO 101".into(),
			color_index: 4,
			mode: SpaceSyncMode::ManualUploads,
			linked_folder: None,
			folder_problem: None,
			items: Vec::new(),
			unreadable_line: None,
			reading: 0,
			manual_reminder: Some(ManualReminder::BeforeDeadline {
				deadline_name: "Final exam".into(),
				days_until: 3,
				days_since_upload: 14,
			}),
			muted: false,
			snoozed: false,
		},
		SpaceSyncStatus {
			space_id: "spc_math".into(),
			space_name: "MATH 18".into(),
			color_index: 0,
			mode: SpaceSyncMode::LinkedFolder,
			linked_folder: Some("/Users/student/Dropbox/MATH 18".into()),
			folder_problem: None,
			items: Vec::new(),
			unreadable_line: None,
			reading: 0,
			manual_reminder: None,
			muted: false,
			snoozed: false,
		},
		SpaceSyncStatus {
			space_id: "spc_sys".into(),
			space_name: "System Design Prep".into(),
			color_index: 5,
			mode: SpaceSyncMode::NoFiles,
			linked_folder: None,
			folder_problem: None,
			items: Vec::new(),
			unreadable_line: None,
			reading: 0,
			manual_reminder: None,
			muted: false,
			snoozed: false,
		},
	]
}

fn check_overlay(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: &str, label: &str) {
	let (found, silent, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), rules::silent_ticks(&window.elements()), window.viewport_size())).unwrap();
	let part = rules::within(found, region);
	assert!(!part.is_empty(), "{label}: region {region} not drawn");
	let breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part), silent].concat();
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
}

pub(super) fn seed_overview(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, overview: Vec<SpaceSyncStatus>) {
	cx.update(|cx| {
		let feed = frame.read(cx).feed().clone();
		feed.update(cx, |feed, cx| feed.set_sync_overview(overview, cx));
	});
	settle(cx, window);
}

fn press_escape(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	let stroke = Keystroke::parse("escape").unwrap();
	cx.update_window(window, |_, window, cx| window.dispatch_keystroke(stroke, cx)).unwrap();
	settle(cx, window);
}

#[test]
pub(super) fn global_file_sync_home_and_dialog_pass_at_all_widths_and_themes() {
	LazyLock::force(&RUNTIME);
	check_no_sync_word_in_the_bar();
	check_sync_dialog_widths_themes_and_selection();
	check_unread_files_say_why();
	check_unreadable_folder_files_are_named();
	check_live_sync_service_round_trip();
}

pub(super) fn open_sync_from_space_menu(cx: &mut HeadlessAppContext, window: AnyWindowHandle, space_id: &str) {
	click_and_settle(cx, window, ctl("nav", &format!("space-more-{space_id}")));
	cx.update_window(window, |_, window, cx| window.click(ctl("menu", "sync-space-files"), cx)).unwrap();
}

fn check_no_sync_word_in_the_bar() {
	let now = clock::now_ms();

	// The top bar has no Sync word; Sync is reached from the active space tab's `...` menu
	// (`Sync files now`).
	let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("head", "sync-files")).is_none()).unwrap());
}

fn check_sync_dialog_widths_themes_and_selection() {
	let now = clock::now_ms();
	let prob_place = Place::Space { id: "spc_prob".into(), page: crate::pages::SpacePage::Progress };

	// Verify smooth mid-transition reveal of the Sync files dialog (and instant placement under reduced motion).
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), prob_place.clone());
		seed_overview(&mut cx, window, &frame, mixed_sync_overview());
		open_sync_from_space_menu(&mut cx, window, "spc_prob");
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		cx.background_executor.advance_clock(Duration::from_millis(120));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let mid_h = cx.update_window(window, |_, window, _| window.find(reg("dialog:sync-files")).bounds().size.height).unwrap();
		headless::save_picture(&mut cx, window, "sync-dialog-mid-open-1440");
		settle(&mut cx, window);
		let full_h = cx.update_window(window, |_, window, _| window.find(reg("dialog:sync-files")).bounds().size.height).unwrap();
		assert!(mid_h > px(20.) && mid_h < full_h - px(20.), "expected mid-open height strictly between 0 and settled ({mid_h:?} vs {full_h:?})");
	}
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), prob_place.clone());
		cx.update(|cx| cx.set_reduce_motion(true));
		seed_overview(&mut cx, window, &frame, mixed_sync_overview());
		open_sync_from_space_menu(&mut cx, window, "spc_prob");
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let reduced_h = cx.update_window(window, |_, window, _| window.find(reg("dialog:sync-files")).bounds().size.height).unwrap();
		assert!(reduced_h > px(360.), "reduced-motion Sync files dialog should open at full height immediately ({reduced_h:?})");
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "reduced-motion Sync files dialog asks frames at rest");
	}

	// All four standard widths and an 800 px narrow check, with pictures at 1440 and 800.
	for (width, tag) in [(1440., Some("sync-dialog-1440")), (800., Some("sync-dialog-narrow-800")), (720., None), (1100., None), (2200., None)] {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now), prob_place.clone());
		seed_overview(&mut cx, window, &frame, mixed_sync_overview());
		open_sync_from_space_menu(&mut cx, window, "spc_prob");
		settle(&mut cx, window);

		check_overlay(&mut cx, window, "reg:dialog:sync-files", &format!("Sync files dialog at {width}"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Sync files dialog asks frames at rest ({width})");
		if let Some(name) = tag {
			headless::save_picture(&mut cx, window, name);
		}
		check_second_lines_and_ticks(&mut cx, window, width);
		press_escape(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("dialog:sync-files")).is_none()).unwrap(), "Esc did not close Sync files dialog at {width}");
	}

	// Interactive selection toggling inside the dialog opened from Space `...` -> `Sync files now`.
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), prob_place);
	seed_overview(&mut cx, window, &frame, mixed_sync_overview());

	open_sync_from_space_menu(&mut cx, window, "spc_prob");
	settle(&mut cx, window);
	check_overlay(&mut cx, window, "reg:dialog:sync-files", "Sync dialog opened from Space menu");

	// The space's box has no words in it, so it says which files it ticks.
	let (space_box, file_box) = (ctl("sync-dialog", "space-cb-spc_cse29"), ctl("sync-dialog", "file-cb-spc_cse29-f_lec8"));
	let space_box_name = cx.update_window(window, |_, window, _| window.find(space_box.clone()).label().map(str::to_owned)).unwrap();
	assert_eq!(space_box_name.as_deref(), Some("All files in CSE 29"));
	assert_eq!((ticked(&mut cx, window, space_box.clone()), ticked(&mut cx, window, file_box.clone())), (Some(true), Some(true)), "every file starts ticked");

	// Uncheck one file (partial), advance mid-transition to exercise checkbox/row tone animation,
	// settle to 0 frames at rest, then toggle whole space on/off/on.
	cx.update_window(window, |_, window, cx| window.click(file_box.clone(), cx)).unwrap();
	cx.background_executor.advance_clock(Duration::from_millis(40));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "checkbox toggle asks frames at rest after settling");
	assert_eq!((ticked(&mut cx, window, space_box.clone()), ticked(&mut cx, window, file_box.clone())), (Some(false), Some(false)), "with one file left out, neither its box nor the space's says ticked");
	click_and_settle(&mut cx, window, space_box.clone());
	assert_eq!((ticked(&mut cx, window, space_box), ticked(&mut cx, window, file_box)), (Some(true), Some(true)), "the space's box ticks every file");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("sync-dialog", "keep-searchable")).is_some()).unwrap());
	click_and_settle(&mut cx, window, ctl("sync-dialog", "space-cb-spc_cse29"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("sync-dialog", "keep-searchable")).is_none()).unwrap());
	click_and_settle(&mut cx, window, ctl("sync-dialog", "space-cb-spc_cse29"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("sync-dialog", "keep-searchable")).is_some()).unwrap());
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "space checkbox toggle asks frames at rest after settling");

	// Clicking Sync selected on a fixed frame closes the dialog cleanly.
	click_and_settle(&mut cx, window, ctl("sync-dialog", "sync-selected"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("dialog:sync-files")).is_none()).unwrap());
}

/// Each space's second line starts under its name, with a check box before the name or without one,
/// and the check in a ticked box shows on the box's fill.
fn check_second_lines_and_ticks(cx: &mut HeadlessAppContext, window: AnyWindowHandle, width: f32) {
	let mut bounds = |id: ElementId| cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap();
	for space in ["spc_cse29", "spc_bio"] {
		let name = bounds(ElementId::Name(format!("cut:sync-dialog:name-{space}").into()));
		let line = bounds(ElementId::Name(format!("txt:sync-dialog:mode-{space}").into()));
		assert!((name.left() - line.left()).abs() <= px(0.5), "{space}'s name starts at {:?} and the line under it at {:?} at {width}", name.left(), line.left());
	}
	let middle = bounds(ctl("sync-dialog", "space-cb-spc_cse29")).center();
	let in_the_box = Bounds::new(point(middle.x - px(6.), middle.y - px(6.)), size(px(12.), px(12.)));
	let (ratio, _, _) = contrast_span(&headless::capture(cx, window), in_the_box).expect("the box is drawn");
	assert!(ratio >= MARKS_FLOOR, "the check in a ticked box stands at {ratio:.2} on its fill at {width}");
}

/// A file that could not be read says why under its name at every width, so the learner knows what to
/// do before a retry. A read that timed out says so in its tag and has no second line.
fn check_unread_files_say_why() {
	let now = clock::now_ms();
	let unread = |id: &str, name: &str, error: &str| SyncFileItem {
		file_id: id.into(),
		name: name.into(),
		kind: SyncItemKind::FailedRead,
		error: Some(error.into()),
		estimated_tokens: 0,
		size_label: String::new(),
	};
	for width in [720., 1100., 1440.] {
		let mut overview = mixed_sync_overview();
		overview[0].items.extend([
			unread("f_locked", "midterm-solutions.pdf", "This file is password-protected. Save a copy without a password."),
			unread("f_talk", "lecture-09-recording.mp3", "Recordings need whisper.cpp and ffmpeg. Install both so that `whisper-cli` and `ffmpeg` are on your PATH, restart godspeed, then retry the file."),
		]);
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		seed_overview(&mut cx, window, &frame, overview);
		open_sync_from_space_menu(&mut cx, window, "spc_prob");
		settle(&mut cx, window);
		check_overlay(&mut cx, window, "reg:dialog:sync-files", &format!("Sync files dialog with unread files at {width}"));
		let drawn = |cx: &mut HeadlessAppContext, name: &'static str| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(name.into())).is_some()).unwrap();
		for why in ["cut:sync-dialog:why-f_locked", "cut:sync-dialog:why-f_talk"] {
			assert!(drawn(&mut cx, why), "{why} is not drawn at {width}");
		}
		assert!(!drawn(&mut cx, "cut:sync-dialog:why-f_mid"), "a timed-out read says so twice at {width}");
	}
}

/// A linked folder's files that can't be read are named on its row, from the space's name down, on a
/// row that is up to date and on one that lists files. They are not work for the learner.
fn check_unreadable_folder_files_are_named() {
	let now = clock::now_ms();
	for width in [720., 1440.] {
		let mut overview = mixed_sync_overview();
		let attention: usize = overview.iter().map(SpaceSyncStatus::attention_count).sum();
		for space in overview.iter_mut().filter(|space| space.mode == SpaceSyncMode::LinkedFolder) {
			space.unreadable_line = Some("2 files can't be read: Lecture 3.gdoc, photo.heic. Google Docs need saving as PDF or Word first.".into());
		}
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		seed_overview(&mut cx, window, &frame, overview);
		assert_eq!(cx.update(|cx| frame.read(cx).feed().read(cx).sync_attention()), attention, "files that can't be read count as work");
		open_sync_from_space_menu(&mut cx, window, "spc_prob");
		settle(&mut cx, window);
		check_overlay(&mut cx, window, "reg:dialog:sync-files", &format!("Sync files dialog with files that can't be read at {width}"));
		for space in ["spc_cse29", "spc_math"] {
			let mut bounds = |what: &str| cx.update_window(window, |_, window, _| window.find(ElementId::Name(format!("cut:sync-dialog:{what}-{space}").into())).bounds()).unwrap();
			let (name, line) = (bounds("name"), bounds("unreadable"));
			assert!((name.left() - line.left()).abs() <= px(0.5) && line.top() >= name.bottom(), "{space}'s line is at {line:?} and its name at {name:?} at {width}");
		}
	}
}

struct LiveEnv {
	root: PathBuf,
	app: Arc<gs_services::App>,
	cx: HeadlessAppContext,
	window: AnyWindowHandle,
	frame: Entity<Frame>,
}

impl Drop for LiveEnv {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.root);
	}
}

impl LiveEnv {
	/// A window on the services with the spaces `seed` makes in their own data folder.
	fn open<T>(seed: impl FnOnce(&gs_services::App, &Path) -> T) -> (LiveEnv, T) {
		let made = std::env::temp_dir().join(format!("gs-live-sync-{}", ids::uuid()));
		for folder in ["data", "home", "tmp"] {
			std::fs::create_dir_all(made.join(folder)).unwrap();
		}
		let root = std::fs::canonicalize(&made).unwrap();
		let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		let _ = app.stores.settings.write_settings(&json!({ "general": { "sounds": false, "startupSound": false } }));
		let seeded = seed(&app, &root);

		let mut cx = headless::context();
		cx.allow_parking();
		let app_for_frame = app.clone();
		let (window, frame) = headless::open(&mut cx, size(px(1440.), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::new(app_for_frame, window, cx)));
		settle(&mut cx, window);
		(LiveEnv { root, app, cx, window, frame }, seeded)
	}

	fn until(&mut self, what: &str, check: impl Fn(&mut HeadlessAppContext, &Entity<Frame>) -> bool) {
		for _ in 0..300 {
			self.cx.background_executor.advance_clock(Duration::from_millis(20));
			self.cx.run_until_parked();
			let _ = self.cx.update_window(self.window, |_, window, cx| window.render_frame(cx));
			if check(&mut self.cx, &self.frame) {
				settle(&mut self.cx, self.window);
				return;
			}
			std::thread::sleep(Duration::from_millis(10));
		}
		panic!("waited for {what}");
	}
}

fn check_live_sync_service_round_trip() {
	let (mut env, (sp_wait, sp_manual)) = LiveEnv::open(|app, _| {
		let sp_wait = app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores
			.spaces
			.save_files(
				&sp_wait,
				vec![json!({
					"id": "f_wait", "origin": "copied", "name": "lec1.pdf", "path": "f_wait/lec1.pdf",
					"kind": "study", "contentFp": "fp1", "status": "waiting-approval",
					"estimatedTokens": 2_000, "addedAt": "2026-12-01T00:00:00Z"
				})],
				&[],
			)
			.unwrap();

		let sp_manual = app.stores.spaces.create_space(&json!({ "name": "BIO 101" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores
			.spaces
			.save_files(
				&sp_manual,
				vec![
					json!({ "id": "m1", "origin": "copied", "name": "c1.pdf", "path": "m1/c1.pdf", "kind": "study", "contentFp": "fp2", "status": "ready", "addedAt": "2020-01-01T00:00:00Z" }),
					json!({ "id": "m2", "origin": "copied", "name": "c2.pdf", "path": "m2/c2.pdf", "kind": "study", "contentFp": "fp3", "status": "ready", "addedAt": "2020-01-01T00:00:00Z" }),
					json!({ "id": "m3", "origin": "copied", "name": "c3.pdf", "path": "m3/c3.pdf", "kind": "study", "contentFp": "fp4", "status": "ready", "addedAt": "2020-01-01T00:00:00Z" }),
				],
				&[],
			)
			.unwrap();
		(sp_wait, sp_manual)
	});

	env.until("sync overview to load", |cx, frame| cx.update(|cx| frame.read(cx).feed().read(cx).sync_attention() == 2));

	// Open Sync dialog from the active space's `...` menu (`Sync files now`).
	click_and_settle(&mut env.cx, env.window, ctl("nav", &format!("space-{sp_wait}")));
	open_sync_from_space_menu(&mut env.cx, env.window, &sp_wait);
	settle(&mut env.cx, env.window);
	check_overlay(&mut env.cx, env.window, "reg:dialog:sync-files", "Live Sync files dialog");

	// Snooze the stale manual space via "Up to date".
	click_and_settle(&mut env.cx, env.window, ctl("sync-dialog", &format!("snooze-{sp_manual}")));
	let manual_id = sp_manual.clone();
	env.until("manual space to snooze", |cx, frame| {
		cx.update(|cx| frame.read(cx).feed().read(cx).sync_overview().iter().any(|s| s.space_id == manual_id && s.snoozed))
	});

	// Mute the manual space via "Mute".
	click_and_settle(&mut env.cx, env.window, ctl("sync-dialog", &format!("mute-{sp_manual}")));
	let manual_id2 = sp_manual.clone();
	env.until("manual space to mute", |cx, frame| {
		cx.update(|cx| frame.read(cx).feed().read(cx).sync_overview().iter().any(|s| s.space_id == manual_id2 && s.muted))
	});

	// Keep the waiting file searchable: applies through gs_services and smoothly closes the dialog.
	click_and_settle(&mut env.cx, env.window, ctl("sync-dialog", "keep-searchable"));
	env.until("waiting file synced and dialog closed", |cx, frame| {
		cx.update(|cx| frame.read(cx).feed().read(cx).sync_attention() == 0 && !frame.read(cx).sync_dialog_open())
	});
	assert_eq!(gs_services::spaces::sync_all::global_sync_overview(&env.app).iter().map(SpaceSyncStatus::attention_count).sum::<usize>(), 0);
}

/// While the folders are scanned a space's card takes no drop and does not invite one, and files
/// that come from the file picker meanwhile are refused with a reason. After the scan it takes them.
#[test]
fn a_spaces_card_takes_dropped_files_only_while_no_scan_runs() {
	LazyLock::force(&RUNTIME);
	let (mut env, (linked, manual, empty)) = LiveEnv::open(|app, root| {
		let space = |name: &str| app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].str_or_empty().to_owned();
		let (linked, manual, empty) = (space("CSE 29"), space("BIO 101"), space("MATH 18"));
		let folder = root.join("notes");
		std::fs::create_dir_all(&folder).unwrap();
		app.stores.spaces.update_space(&linked, &json!({ "linkedFolder": folder.to_string_lossy() })).unwrap();
		app.stores
			.spaces
			.save_files(
				&manual,
				vec![json!({ "id": "m1", "origin": "copied", "name": "c1.pdf", "path": "m1/c1.pdf", "kind": "study", "contentFp": "fp", "status": "ready", "addedAt": "2020-01-01T00:00:00Z" })],
				&[],
			)
			.unwrap();
		gs_base::fsx::write_text_atomic(&root.join("week1.md"), "# Week 1\n").unwrap();
		(linked, manual, empty)
	});
	let (window, app) = (env.window, env.app.clone());
	let dropped = env.root.join("week1.md");
	env.until("sync overview to load", |cx, frame| cx.update(|cx| frame.read(cx).feed().read(cx).sync_overview().len() == 3));
	click_and_settle(&mut env.cx, window, ctl("nav", &format!("space-{linked}")));
	open_sync_from_space_menu(&mut env.cx, window, &linked);
	settle(&mut env.cx, window);

	let drag_over = |cx: &mut HeadlessAppContext, space: &str| {
		cx.update_window(window, |_, window, cx| {
			let position = window.find(ElementId::Name(format!("sync-drop:{space}").into())).bounds().center();
			window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Entered { position, paths: ExternalPaths(vec![dropped.clone()].into()) }), cx);
			window.render_frame(cx);
		})
		.unwrap();
	};
	let let_go = |cx: &mut HeadlessAppContext, space: &str| {
		cx.update_window(window, |_, window, cx| {
			let position = window.find(ElementId::Name(format!("sync-drop:{space}").into())).bounds().center();
			window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Submit { position }), cx);
			window.render_frame(cx);
		})
		.unwrap();
	};
	let shows = |cx: &mut HeadlessAppContext, name: String| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(name.into())).is_some()).unwrap();
	let invites = |cx: &mut HeadlessAppContext, space: &str| shows(cx, format!("txt:sync-dialog:drop-{space}-drop"));
	let refused = |cx: &mut HeadlessAppContext| shows(cx, "txt:sync-dialog:error".to_owned());

	// The scan waits for the space, so it runs for as long as this holds it.
	let held = app.locks.lock(LockKey::Space(&linked));
	click_and_settle(&mut env.cx, window, ctl("sync-dialog", "scan-all"));
	for space in [&manual, &empty] {
		drag_over(&mut env.cx, space);
		assert!(!invites(&mut env.cx, space), "a card invites a drop it would refuse");
		let_go(&mut env.cx, space);
		assert!(!refused(&mut env.cx), "the shut card took the drop");
	}
	env.cx.update(|cx| env.frame.update(cx, |frame, cx| frame.sync_copy_paths(&empty, vec![dropped.clone()], cx)));
	settle(&mut env.cx, window);
	assert!(refused(&mut env.cx), "files from the picker were left out without a word");
	assert!(app.stores.spaces.get_space(&empty).unwrap()["files"].items().is_empty());

	drop(held);
	drag_over(&mut env.cx, &empty);
	env.until("the card to invite a drop again", |cx, _| invites(cx, &empty));
	let_go(&mut env.cx, &empty);
	env.until("the dropped file to be copied in", |_, _| app.stores.spaces.get_space(&empty).unwrap()["files"].items().iter().any(|f| f["name"].as_str() == Some("week1.md")));
}
