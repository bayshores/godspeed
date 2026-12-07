//! One Window Space landing (`SpacePage::Progress`) keys, pressed as a learner would:
//! Continue hero, Quick check due button, All N sessions toggle, earlier session rows,
//! featured & later deadlines, Add a deadline, Graph ⌘G, Files ⌘B collapse, no-folder Path keys,
//! and live `try_again_reads_the_space_again`.

use std::sync::LazyLock;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, HeadlessAppContext, SharedString, px, size};
use gs_base::config::Paths;
use gs_base::{clock, fsx, ids};
use gs_json::json;

use super::progress_views::{FULL, ON_A_PATH, SPARSE, new_space, no_facts_studied, no_topics, progress_full};
use super::reach::click_in_sight;
use super::{HEIGHT, open, settle, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::ctl;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::feed::tests::RUNTIME;

const WIDE: f32 = 1500.;

type Data = fn(i64) -> Snapshot;

fn progress(id: &str) -> Place {
	Place::Space { id: id.into(), page: SpacePage::Progress }
}

fn place(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Place {
	cx.update(|cx| frame.read(cx).place())
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, thing: &str) {
	click_in_sight(cx, window, ctl("progress", thing));
	settle(cx, window);
}

fn lands(data: Data, space: &str, keys: &[(&str, Place)]) {
	for (thing, wanted) in keys {
		let (mut cx, window, frame) = open(WIDE, |_| data(clock::now_ms()), progress(space));
		settle(&mut cx, window);
		press(&mut cx, window, thing);
		assert_eq!(&place(&mut cx, &frame), wanted, "{thing} on {space}'s Space landing");
	}
}

#[test]
fn every_key_of_the_full_space_page_goes_where_it_says() {
	let space = |page| Place::Space { id: FULL.into(), page };
	lands(
		progress_full,
		FULL,
		&[
			("continue", Place::SavedLesson("chat_trees".into())),
			("featured-deadline", Place::Deadline("dl_mid".into())),
			("deadline-dl_quiz4", Place::Deadline("dl_quiz4".into())),
			("add-deadline", space(SpacePage::Progress)),
			("quick-check", space(SpacePage::Progress)),
		],
	);
	let (mut cx, window, frame) = open(WIDE, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	press(&mut cx, window, "cheat-sheet");
	assert_eq!(place(&mut cx, &frame), space(SpacePage::Progress), "cheat-sheet on {FULL}'s Space landing must stay on Space");
	assert!(
		matches!(
			cx.update(|cx| frame.read(cx).progress().read(cx).inline_shown().clone()),
			crate::pages::progress::MiddleInline::CheatSheet { ref deadline_id, .. }
				if deadline_id.as_ref() == gs_core::study::cheat_sheet::space_sheet_key(FULL)
		),
		"cheat-sheet on {FULL}'s Space landing did not open inline in the middle sheet"
	);
}

#[test]
fn the_sparse_and_no_folder_space_keys_go_where_they_say() {
	let space = |id: &str, page| Place::Space { id: id.into(), page };
	let lesson = Place::SavedLesson("chat_new".into());
	lands(no_facts_studied, SPARSE, &[("add-deadline", space(SPARSE, SpacePage::Progress))]);
	lands(no_topics, SPARSE, &[("add-deadline", space(SPARSE, SpacePage::Progress))]);
	lands(new_space, SPARSE, &[("add-deadline", space(SPARSE, SpacePage::Progress))]);
	lands(views::no_deadlines, ON_A_PATH, &[("continue", lesson), ("add-deadline", space(ON_A_PATH, SpacePage::Progress))]);
}

#[test]
fn asking_the_teacher_on_no_folder_space_opens_activity() {
	let asks: [(Data, &str, &str); 2] = [(new_space, SPARSE, "plan-path"), (views::no_deadlines, ON_A_PATH, "change-path")];
	for (data, space, thing) in asks {
		let (mut cx, window, frame) = open(WIDE, |_| data(clock::now_ms()), progress(space));
		settle(&mut cx, window);
		press(&mut cx, window, thing);
		assert!(cx.update(|cx| frame.read(cx).activity().is_open()), "{thing} on {space} did not open Activity");
	}
}

#[test]
fn earlier_sessions_preview_shows_three_and_all_sessions_expands_and_opens_lesson() {
	let (mut cx, window, frame) = open(WIDE, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	// At rest, Space's left Chats rail caps at 5 chats and offers "All N chats".
	assert!(shows(&mut cx, window, ctl("ow-files", "all-sessions")), "All N chats button missing");
	assert!(!shows(&mut cx, window, ctl("ow-files", "chat-chat_old10")), "older chat should be collapsed at rest");
	click_in_sight(&mut cx, window, ctl("ow-files", "all-sessions"));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("ow-files", "chat-chat_old10")), "All N chats did not expand left rail chats");
	click_in_sight(&mut cx, window, ctl("ow-files", "chat-chat_a"));
	settle(&mut cx, window);
	assert_eq!(place(&mut cx, &frame), Place::SavedLesson("chat_a".into()), "clicking a left-rail chat did not open it");
}

#[test]
fn quick_check_button_opens_inline_quick_check_in_space() {
	let (mut cx, window, frame) = open(WIDE, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("progress", "quick-check")), "Quick check button missing when due_reviews > 0");
	press(&mut cx, window, "quick-check");
	assert_eq!(place(&mut cx, &frame), progress(FULL), "Quick check button should keep Space open");
	assert!(cx.update(|cx| frame.read(cx).ask_page().read(cx).quick_check.open), "Quick check card did not open");
}

/// Runs the app until `done` holds for the feed, which the services answer from their own threads.
fn until(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, what: &str, done: impl Fn(&Snapshot) -> bool) {
	for _ in 0..500 {
		cx.run_until_parked();
		if cx.update(|cx| done(frame.read(cx).feed().read(cx).data())) {
			return;
		}
		std::thread::sleep(Duration::from_millis(10));
	}
	panic!("waited 5 s for {what}");
}

#[test]
fn try_again_reads_the_space_again() {
	let made = std::env::temp_dir().join(format!("gs-app-{}", ids::uuid()));
	for folder in ["data", "home", "tmp"] {
		std::fs::create_dir_all(made.join(folder)).unwrap();
	}
	let root = std::fs::canonicalize(&made).unwrap();
	LazyLock::force(&RUNTIME);
	let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
	let space = app.stores.spaces.create_space(&json!({ "name": "Calculus" })).unwrap();
	let id = SharedString::from(space["id"].str_or_empty().to_owned());
	// A graph stamped by a newer build refuses every read, until the stamp goes.
	let stamp = root.join("data/spaces").join(&*id).join("graph/format.json");
	fsx::write_text_atomic(&stamp, r#"{ "version": 9999 }"#).unwrap();
	let mut cx = headless::context();
	cx.allow_parking();
	let place = progress(&id);
	let (window, frame) = headless::open(&mut cx, size(px(WIDE), px(HEIGHT)), |window, cx| {
		cx.new(|cx| {
			let mut frame = Frame::new(app, window, cx);
			frame.open_at(place, cx);
			frame
		})
	});
	until(&mut cx, &frame, "the space's progress to fail", |data| matches!(data.progress.get(&id), Some(Read::Failed(_))));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("progress", "page-failed-retry")), "the failed page offers Try again");
	std::fs::remove_file(&stamp).unwrap();
	press(&mut cx, window, "page-failed-retry");
	until(&mut cx, &frame, "the space's progress to be read again", |data| data.progress.get(&id).is_some_and(|read| read.ready().is_some()));
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, ctl("progress", "page-failed-retry")), "the failed line is gone");
	assert!(shows(&mut cx, window, ctl("progress", "plan-path")), "the space's page is drawn");
	std::fs::remove_dir_all(&root).unwrap();
}
