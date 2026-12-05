//! Headless Mac layout, interaction, theme, and live-service checks for global multi-space file
//! sync (Top Bar `Sync` word, Home sync band, and the Sync files dialog).

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, HeadlessAppContext, Keystroke, px, size};
use gs_base::clock;
use gs_base::config::Paths;
use gs_base::ids;
use gs_core::spaces::sync_overview::{ManualReminder, SpaceSyncMode, SpaceSyncStatus, SyncFileItem, SyncItemKind};
use gs_json::json;

use super::rules::{self, Found};
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, tab_order, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX};
use crate::pages::Place;
use crate::records::feed::tests::RUNTIME;

fn mixed_sync_overview() -> Vec<SpaceSyncStatus> {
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
			manual_reminder: None,
			muted: false,
			snoozed: false,
		},
	]
}

fn check_overlay(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: &str, label: &str) {
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let part = rules::within(found, region);
	assert!(!part.is_empty(), "{label}: region {region} not drawn");
	let breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part)].concat();
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
}

fn seed_overview(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, overview: Vec<SpaceSyncStatus>) {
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
	check_home_sync_band_and_dismissal();
	check_sync_dialog_widths_themes_and_selection();
	check_live_sync_service_round_trip();
}

fn check_home_sync_band_and_dismissal() {
	let now = clock::now_ms();

	// Up-to-date spaces render zero sync band on Home.
	let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Home);
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("home:sync-band")).is_none()).unwrap());
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("head", "sync-files")).is_some()).unwrap());

	// Mixed attention items show the Home sync band cleanly at every width and under reduced motion.
	for reduce_motion in [false, true] {
		for (width, class) in WIDTHS {
			let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now), Place::Home);
			cx.update(|cx| cx.set_reduce_motion(reduce_motion));
			seed_overview(&mut cx, window, &frame, mixed_sync_overview());

			assert!(cx.update_window(window, |_, window, _| window.try_find(reg("home:sync-band")).is_some()).unwrap(), "sync band missing at {width}");
			assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("home", "sync-review")).is_some()).unwrap(), "Review key missing at {width}");
			let mut breaches = check_frame_rules(&mut cx, window, class, false);
			breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
			assert!(breaches.is_empty(), "Home sync band breaches at {width} (reduce={reduce_motion}):\n{}", breaches.join("\n"));
			cx.background_executor.advance_clock(Duration::from_secs(2));
			cx.run_until_parked();
			settle(&mut cx, window);
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Home sync band asks frames at rest ({width})");
		}
	}

	// Render 1440px Ink dark screenshot of Home with the sync band, then verify smooth height-collapsing Later dismissal.
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Home);
	seed_overview(&mut cx, window, &frame, mixed_sync_overview());
	headless::picture(&mut cx, window, "sync-home-ink-1440");

	let (full_h, band_top_before) = cx
		.update_window(window, |_, window, _| (window.find(reg("home:sync-band")).bounds().size.height, window.find(reg("home:band")).bounds().top()))
		.unwrap();
	cx.update_window(window, |_, window, cx| window.click(ctl("home", "sync-later"), cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	cx.background_executor.advance_clock(Duration::from_millis(55));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let (mid_h, band_top_mid) = cx
		.update_window(window, |_, window, _| (window.find(reg("home:sync-band")).bounds().size.height, window.find(reg("home:band")).bounds().top()))
		.unwrap();
	headless::picture(&mut cx, window, "sync-home-dismiss-mid-1440");
	assert!(mid_h > px(10.) && mid_h < full_h - px(10.), "expected mid-dismissal height strictly between 10 and full ({mid_h:?} vs {full_h:?})");
	assert!(band_top_mid < band_top_before - px(10.), "expected Home cards below sync band to glide upward during dismissal ({band_top_mid:?} vs {band_top_before:?})");
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("home:sync-band")).is_none()).unwrap(), "Later did not dismiss Home sync band");
	let band_top_after = cx.update_window(window, |_, window, _| window.find(reg("home:band")).bounds().top()).unwrap();
	assert!((f32::from(band_top_after) - f32::from(band_top_before - full_h)).abs() <= 2., "Home cards jumped unexpectedly after collapse ({band_top_after:?} vs {:?})", band_top_before - full_h);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Home asks frames at rest after sync band collapse");

	// Under reduced motion, Later collapses the Home sync band immediately without sliding cards.
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Home);
	cx.update(|cx| cx.set_reduce_motion(true));
	seed_overview(&mut cx, window, &frame, mixed_sync_overview());
	cx.update_window(window, |_, window, cx| window.click(ctl("home", "sync-later"), cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("home:sync-band")).is_none()).unwrap(), "reduced-motion Later should collapse immediately");
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "reduced-motion Home asks frames at rest after collapse");
}

fn check_sync_dialog_widths_themes_and_selection() {
	let now = clock::now_ms();

	// Verify smooth mid-transition reveal of the Sync files dialog (and instant placement under reduced motion).
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Home);
		seed_overview(&mut cx, window, &frame, mixed_sync_overview());
		cx.update_window(window, |_, window, cx| window.click(ctl("head", "sync-files"), cx)).unwrap();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		cx.background_executor.advance_clock(Duration::from_millis(120));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let mid_h = cx.update_window(window, |_, window, _| window.find(reg("dialog:sync-files")).bounds().size.height).unwrap();
		headless::picture(&mut cx, window, "sync-dialog-mid-open-1440");
		settle(&mut cx, window);
		let full_h = cx.update_window(window, |_, window, _| window.find(reg("dialog:sync-files")).bounds().size.height).unwrap();
		assert!(mid_h > px(20.) && mid_h < full_h - px(20.), "expected mid-open height strictly between 0 and settled ({mid_h:?} vs {full_h:?})");
	}
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Home);
		cx.update(|cx| cx.set_reduce_motion(true));
		seed_overview(&mut cx, window, &frame, mixed_sync_overview());
		cx.update_window(window, |_, window, cx| window.click(ctl("head", "sync-files"), cx)).unwrap();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let reduced_h = cx.update_window(window, |_, window, _| window.find(reg("dialog:sync-files")).bounds().size.height).unwrap();
		assert!(reduced_h > px(360.), "reduced-motion Sync files dialog should open at full height immediately ({reduced_h:?})");
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "reduced-motion Sync files dialog asks frames at rest");
	}

	// All four standard widths + 800px narrow check + Ink dark / Paper light screenshots.
	for (width, tag, paper) in [
		(1440., Some("sync-dialog-ink-1440"), false),
		(1440., Some("sync-dialog-paper-1440"), true),
		(800., Some("sync-dialog-narrow-800"), false),
		(720., None, false),
		(1100., None, false),
		(2200., None, false),
	] {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now), Place::Home);
		if paper {
			cx.update(|cx| crate::look::apply_appearance(&AppearanceSpec { background: Some(PAPER_HEX.into()), ..Default::default() }, cx));
		}
		seed_overview(&mut cx, window, &frame, mixed_sync_overview());
		click_and_settle(&mut cx, window, ctl("head", "sync-files"));

		check_overlay(&mut cx, window, "reg:dialog:sync-files", &format!("Sync files dialog at {width} (paper={paper})"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Sync files dialog asks frames at rest ({width})");
		if let Some(name) = tag {
			headless::picture(&mut cx, window, name);
		}
		press_escape(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("dialog:sync-files")).is_none()).unwrap(), "Esc did not close Sync files dialog at {width}");
	}

	// Interactive selection toggling inside the dialog: uncheck single file, toggle whole space, and
	// toggle open/close from Home's Review button and Top Bar Sync button.
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Home);
	seed_overview(&mut cx, window, &frame, mixed_sync_overview());

	click_and_settle(&mut cx, window, ctl("home", "sync-review"));
	check_overlay(&mut cx, window, "reg:dialog:sync-files", "Sync dialog opened from Home Review");

	// Uncheck one file (partial), advance mid-transition to exercise checkbox/row tone animation,
	// settle to 0 frames at rest, then toggle whole space on/off/on.
	cx.update_window(window, |_, window, cx| window.click(ctl("sync-dialog", "file-cb-spc_cse29-f_lec8"), cx)).unwrap();
	cx.background_executor.advance_clock(Duration::from_millis(40));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "checkbox toggle asks frames at rest after settling");
	click_and_settle(&mut cx, window, ctl("sync-dialog", "space-cb-spc_cse29"));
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
	let made = std::env::temp_dir().join(format!("gs-live-sync-{}", ids::uuid()));
	for folder in ["data", "home", "tmp"] {
		std::fs::create_dir_all(made.join(folder)).unwrap();
	}
	let root = std::fs::canonicalize(&made).unwrap();
	let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
	let _ = app.stores.settings.write_settings(&json!({ "general": { "sounds": false, "startupSound": false } }));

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

	let mut cx = headless::context();
	cx.allow_parking();
	let app_for_frame = app.clone();
	let (window, frame) = headless::open(&mut cx, size(px(1440.), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::new(app_for_frame, window, cx)));
	settle(&mut cx, window);
	let mut env = LiveEnv { root, app, cx, window, frame };

	env.until("sync overview to load", |cx, frame| cx.update(|cx| frame.read(cx).feed().read(cx).sync_attention() == 2));

	// Open Sync dialog from the top bar.
	click_and_settle(&mut env.cx, env.window, ctl("head", "sync-files"));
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
