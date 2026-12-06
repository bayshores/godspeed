//! Progress's keys, pressed as a learner would: each one goes where it says, opens Activity to
//! watch the teacher, or changes the page in place ("Next", "Mark done" and "Undo", "Show all", a
//! lesson's detail). A More key opens its menu and leaves the window where it is.

use std::sync::LazyLock;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, HeadlessAppContext, ScrollDelta, SharedString, point, px, size};
use gs_base::config::Paths;
use gs_base::{clock, fsx, ids};
use gs_json::json;

use super::progress_views::{FULL, ON_A_PATH, SPARSE, new_space, no_facts_studied, no_topics, progress_full, two_full};
use super::reach::click_in_sight;
use super::{HEIGHT, open, settle, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::feed::tests::RUNTIME;

const WIDE: f32 = 1500.;

/// A feed to draw a page from, made at a given time.
type Data = fn(i64) -> Snapshot;

/// The scrolling page of Progress in a wide window.
fn page_scroll() -> ElementId {
	reg(&format!("scroll:progress:{}", Width::of(px(WIDE)).name()))
}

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

/// Each key of `data`'s page at `space` lands at its place, from a fresh page every time.
fn lands(data: Data, space: &str, keys: &[(&str, Place)]) {
	for (thing, wanted) in keys {
		let (mut cx, window, frame) = open(WIDE, |_| data(clock::now_ms()), progress(space));
		settle(&mut cx, window);
		press(&mut cx, window, thing);
		assert_eq!(&place(&mut cx, &frame), wanted, "{thing} on {space}'s Progress");
	}
}

#[test]
fn every_key_of_the_full_page_goes_where_it_says() {
	let space = |page| Place::Space { id: FULL.into(), page };
	let lesson = Place::SavedLesson("chat_new".into());
	lands(
		progress_full,
		FULL,
		&[
			("now-open-dl_mid", Place::Deadline("dl_mid".into())),
			("now-main", lesson.clone()),
			("see-all-study", Place::Study(None)),
			("fact-0", space(SpacePage::Graph)),
			("needed", lesson.clone()),
			("path-study", lesson.clone()),
			("sure-wrong-0", lesson.clone()),
			("note-page-0", space(SpacePage::Progress)),
			("continue-key", Place::SavedLesson("chat_trees".into())),
			("continue-chat_ps4", Place::SavedLesson("chat_ps4".into())),
		],
	);
}

#[test]
fn the_sparse_pages_keys_go_where_they_say() {
	let space = |id: &str, page| Place::Space { id: id.into(), page };
	let lesson = Place::SavedLesson("chat_new".into());
	lands(no_facts_studied, SPARSE, &[("now-add-deadline", space(SPARSE, SpacePage::Deadlines)), ("now-main", lesson.clone()), ("fact-0", space(SPARSE, SpacePage::Graph))]);
	lands(no_topics, SPARSE, &[("now-main", space(SPARSE, SpacePage::Deadlines))]);
	lands(new_space, SPARSE, &[("start-files", space(SPARSE, SpacePage::Files)), ("start-deadline", space(SPARSE, SpacePage::Deadlines)), ("start-study", Place::Study(None))]);
	lands(views::no_deadlines, ON_A_PATH, &[("now-main", lesson), ("facts-add-files", space(ON_A_PATH, SpacePage::Files))]);
}

/// The keys that ask the teacher open Activity, where the teacher's work rows land.
#[test]
fn asking_the_teacher_opens_activity() {
	let asks: [(Data, &str, &str); 5] = [(progress_full, FULL, "path-change"), (no_facts_studied, SPARSE, "now-ask-path"), (no_topics, SPARSE, "now-ask-path"), (new_space, SPARSE, "start-path"), (views::no_deadlines, ON_A_PATH, "now-change-path")];
	for (data, space, thing) in asks {
		let (mut cx, window, frame) = open(WIDE, |_| data(clock::now_ms()), progress(space));
		settle(&mut cx, window);
		press(&mut cx, window, thing);
		assert!(cx.update(|cx| frame.read(cx).activity().is_open()), "{thing} on {space} did not open Activity");
	}
}

/// "See all in Study" opens Study pre-filtered to this space and scoped to this space in the
/// composer: the chip shows the Spanish space's color, though the first space is probability.
#[test]
fn see_all_in_study_opens_study_filtered_to_this_space() {
	let (mut cx, window, frame) = open(WIDE, |_| views::with_data(clock::now_ms()), progress(ON_A_PATH));
	settle(&mut cx, window);
	press(&mut cx, window, "see-all-study");
	assert_eq!(place(&mut cx, &frame), Place::Study(None));
	let filter = cx.update(|cx| frame.read(cx).ask_page().read(cx).filter().clone());
	assert_eq!(filter, crate::pages::ask_actions::SessionFilter::Space(ON_A_PATH.into()), "See all in Study did not pre-filter the Sessions sidebar");
	let (chip, teal) = cx.update_window(window, |_, window, cx| (window.find(ctl("study", "space")).bounds(), headless::pixel_of(cx.look().tokens.spaces[5].fill))).unwrap();
	let picture = headless::picture(&mut cx, window, "progress-see-all-study");
	// Every drawn pixel is opaque, so none is the clear tone: that count is all of the chip's.
	let all = headless::differing(&picture, chip, image::Rgba([0, 0, 0, 0]), 0);
	assert!(all - headless::differing(&picture, chip, teal, 6) > 20, "Study's chip is not on the Spanish space");
}

#[test]
fn next_turns_now_and_mark_done_keeps_it_for_undo() {
	let (mut cx, window, frame) = open(WIDE, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	let holds = |cx: &mut HeadlessAppContext, id: &str| shows(cx, window, ctl("progress", &format!("now-open-{id}")));
	assert!(holds(&mut cx, "dl_mid"), "Now does not hold the soonest deadline");
	press(&mut cx, window, "now-next");
	assert!(holds(&mut cx, "dl_quiz4"), "Next did not turn Now to the quiz");
	press(&mut cx, window, "now-next");
	assert!(holds(&mut cx, "dl_mid"), "Next from the last did not come round to the soonest");
	press(&mut cx, window, "now-done");
	let open_ids = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).feed().read(cx).data().deadlines.ready().map(|lists| lists.open.iter().map(|deadline| deadline.id.to_string()).collect::<Vec<_>>()).unwrap_or_default());
	assert!(!open_ids(&mut cx).contains(&"dl_mid".to_owned()), "Mark done did not tick the midterm");
	assert!(holds(&mut cx, "dl_mid") && shows(&mut cx, window, ctl("progress", "now-undo")) && !shows(&mut cx, window, ctl("progress", "now-main")), "the done form keeps only Undo");
	headless::picture(&mut cx, window, "progress-ticked");
	press(&mut cx, window, "now-undo");
	assert!(open_ids(&mut cx).contains(&"dl_mid".to_owned()), "Undo did not put the midterm back");
	assert!(shows(&mut cx, window, ctl("progress", "now-main")), "Undo did not bring the main key back");
}

#[test]
fn compact_lessons_preview_shows_five_and_clicking_a_row_opens_it_in_study() {
	let (mut cx, window, frame) = open(WIDE, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	// Fifteen finished lessons show a compact preview of five, with "See all in Study" for the rest.
	assert!(shows(&mut cx, window, ctl("progress", "lesson-chat_a")));
	assert!(shows(&mut cx, window, ctl("progress", "lesson-chat_c")));
	assert!(!shows(&mut cx, window, ctl("progress", "lesson-chat_old10")));
	assert!(shows(&mut cx, window, ctl("progress", "see-all-study")));
	press(&mut cx, window, "lesson-chat_c");
	assert_eq!(place(&mut cx, &frame), Place::SavedLesson("chat_c".into()), "clicking a finished lesson did not open it in Study");
}

/// A row's More key shows under the pointer, and leaves the window where it is.
#[test]
fn a_rows_more_key_shows_under_the_pointer() {
	let (mut cx, window, frame) = open(WIDE, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, ctl("progress", "more-chat_a")), "More shows at rest");
	cx.update_window(window, |_, window, cx| {
		window.hover(ctl("progress", "lesson-chat_a"), cx);
		window.render_frame(cx);
	})
	.unwrap();
	press(&mut cx, window, "more-chat_a");
	assert_eq!(place(&mut cx, &frame), progress(FULL), "More left Progress");
	assert!(shows(&mut cx, window, reg("menu:progress-more:chat_a")), "More did not open the lesson's menu");
}

/// The notes' "All" grows the row into a grid; the path's "Show all" shows every topic.
#[test]
fn all_notes_and_the_whole_path() {
	let (mut cx, window, _frame) = open(WIDE, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, ctl("progress", "note-page-7")), "the notes' row holds more pages than fit");
	press(&mut cx, window, "notes-all");
	assert!(shows(&mut cx, window, ctl("progress", "note-page-7")), "All did not grow the notes into a grid");
	press(&mut cx, window, "path-show-all");
	assert!(shows(&mut cx, window, ElementId::Name("cut:progress:path-row-5".into())), "Show all did not show every topic of the path");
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
	assert!(shows(&mut cx, window, reg("progress:start")), "the space's page is drawn");
	std::fs::remove_dir_all(&root).unwrap();
}

/// The top of what `id` names, and the height of each confidence bar's fill.
fn tops_and_fills(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Option<(f32, Vec<f32>)> {
	cx.update_window(window, |_, window, _| {
		let top = window.try_find(id)?.bounds().top();
		let fills = (1..=5).filter_map(|level| window.try_find(ElementId::Name(format!("bar-fill:progress:{level}").into()))).map(|fill| f32::from(fill.bounds().size.height)).collect();
		Some((f32::from(top), fills))
	})
	.unwrap()
}

#[test]
fn another_spaces_progress_opens_at_its_top_and_fills_its_bars_from_empty() {
	let (mut cx, window, frame) = open(WIDE, |_| two_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	let (mid, final_) = (ctl("progress", "now-open-dl_mid"), ctl("progress", "now-open-dl_final"));
	let (at_top, filled) = tops_and_fills(&mut cx, window, mid.clone()).expect("the probability space's Now is drawn");
	let record_at_top = cx.update_window(window, |_, window, _| f32::from(window.try_find(reg("progress:lessons")).unwrap().bounds().top())).unwrap();
	assert!(filled.len() == 5 && filled.iter().any(|height| *height > 10.), "its bars are filled: {filled:?}");
	let record_region = page_scroll();
	let side_region = reg("scroll:progress-side");
	cx.update_window(window, |_, window, cx| {
		window.scroll(record_region, ScrollDelta::Pixels(point(px(0.), px(-600.))), cx);
		window.scroll(side_region, ScrollDelta::Pixels(point(px(0.), px(-300.))), cx);
		window.render_frame(cx);
		window.render_frame(cx);
	})
	.unwrap();
	let record_scrolled = cx.update_window(window, |_, window, _| f32::from(window.try_find(reg("progress:lessons")).unwrap().bounds().top())).unwrap();
	let (side_scrolled, _) = tops_and_fills(&mut cx, window, mid.clone()).expect("still drawn");
	assert!(record_scrolled < record_at_top - 150., "the record column scrolled: {record_scrolled} from {record_at_top}");
	assert!(side_scrolled < at_top - 50., "the side column scrolled: {side_scrolled} from {at_top}");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(progress(SPARSE), cx)));
	let mut first = None;
	for _ in 0..60 {
		cx.background_executor.advance_clock(Duration::from_millis(5));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		if !shows(&mut cx, window, mid.clone()) {
			first = tops_and_fills(&mut cx, window, final_.clone());
			if first.is_some() {
				break;
			}
		}
	}
	let (top, fills) = first.expect("the linear algebra space's Now is drawn");
	// Its first frame is still rising in from a few points below.
	assert!(top >= at_top && top < at_top + 12., "it opens at its top: {top}, where the first space's page began at {at_top}");
	assert!(fills.len() == 5 && fills.iter().all(|height| *height < 1.), "its bars start empty: {fills:?}");
	settle(&mut cx, window);
	let (top, settled) = tops_and_fills(&mut cx, window, final_).expect("still drawn");
	let record_reset = cx.update_window(window, |_, window, _| f32::from(window.try_find(reg("progress:lessons")).unwrap().bounds().top())).unwrap();
	assert!((top - at_top).abs() < 1., "side column rests at its top: {top}, where the first space's page began at {at_top}");
	assert!((record_reset - record_at_top).abs() < 1., "record column rests at its top: {record_reset}, where the first space's page began at {record_at_top}");
	assert!(settled.iter().any(|height| *height > 10.), "and fill: {settled:?}");
}

/// Side-by-side Progress pins the side column even when its cards are taller than the window:
/// scrolling the record never moves the side column, scrolling the side column moves it on its
/// own without moving the record, and opening/closing a lesson detail stays cleanly at the top.
#[test]
fn a_tall_side_column_stays_pinned_while_the_record_scrolls_and_scrolls_independently() {
	let (mut cx, window, _frame) = open(WIDE, |_| progress_full(clock::now_ms()), progress(FULL));
	let resize = |cx: &mut HeadlessAppContext, height: f32| {
		let scale = cx
			.update_window(window, |_, window, _| {
				window.resize(size(px(WIDE), px(height)));
				window.scale_factor()
			})
			.unwrap();
		cx.simulate_window_scale_factor_change(window, scale);
		settle(cx, window);
	};
	// First check a typical laptop window height (820 px): Continue + Deadline alone fit cleanly.
	resize(&mut cx, 820.);
	let (continue_h, now_h) = cx
		.update_window(window, |_, window, _| {
			let c = window.try_find(reg("progress:continue")).unwrap().bounds().size.height;
			let n = window.try_find(reg("progress:now")).unwrap().bounds().size.height;
			(f32::from(c), f32::from(n))
		})
		.unwrap();
	assert!(
		continue_h + 24. + now_h + 48. <= 728.,
		"Continue ({continue_h:.1}) + gap + Deadline ({now_h:.1}) + padding should fit a normal laptop viewport without clipping"
	);

	// Now shrink to a short window where the side column genuinely overflows.
	resize(&mut cx, 420.);
	let columns = |cx: &mut HeadlessAppContext| {
		cx.update_window(window, |_, window, _| Some((window.try_find(reg("progress:side"))?.bounds(), window.try_find(reg("progress:lessons"))?.bounds()))).unwrap().expect("both columns are drawn")
	};
	let (side, record) = columns(&mut cx);
	assert!(side.size.height > px(420.), "the side column is taller than the window: {:?}", side.size.height);
	let record_region = page_scroll();
	let side_region = reg("scroll:progress-side");
	let mut moved = px(0.);
	for step in 1..=25 {
		cx.update_window(window, |_, window, cx| {
			window.scroll(record_region.clone(), ScrollDelta::Pixels(point(px(0.), px(-40.))), cx);
			window.render_frame(cx);
			window.render_frame(cx);
		})
		.unwrap();
		let (side_now, record_now) = columns(&mut cx);
		moved = record.top() - record_now.top();
		let side_drift = f32::from(side.top() - side_now.top()).abs();
		assert!(side_drift < 0.5, "step {step}: scrolling the record moved the side column by {side_drift} px");
	}
	assert!(moved > px(300.), "the record scrolled independently: {moved:?}");

	// Scrolling over the side column moves the side column down to its foot without moving the record.
	let record_before_side = columns(&mut cx).1.top();
	for _ in 0..10 {
		cx.update_window(window, |_, window, cx| {
			window.scroll(side_region.clone(), ScrollDelta::Pixels(point(px(0.), px(-40.))), cx);
			window.render_frame(cx);
			window.render_frame(cx);
		})
		.unwrap();
	}
	let (side_after, record_after) = columns(&mut cx);
	assert!(side.top() - side_after.top() > px(100.), "the tall side column scrolls independently when hovered");
	assert!(f32::from(record_before_side - record_after.top()).abs() < 0.5, "scrolling the side column must not move the record");
}

#[test]
fn progress_exposes_space_level_mock_cheat_sheet_and_quick_check_and_captures_wave1b_screens() {
	let now = clock::now_ms();
	// 1. Home with no deadlines: leads with Continue/Work on next + Your spaces + quiet Add a deadline.
	let (mut cx, window, _) = open(1440., move |_| views::no_deadlines(now), Place::Home);
	settle(&mut cx, window);
	headless::picture(&mut cx, window, "w1b-home-no-deadlines-1440");

	// 2. New space Progress: 4 balanced ways to start for all learner types.
	let (mut cx, window, _) = open(1440., move |_| new_space(now), progress(SPARSE));
	settle(&mut cx, window);
	headless::picture(&mut cx, window, "w1b-new-space-1440");

	// 3. Space Progress with studied topics + due reviews (Quick check, Take a mock, Cheat sheet).
	let (mut cx, window, frame) = open(1440., move |_| progress_full(now), progress(FULL));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("progress", "quick-check")), "Quick check chip should appear when reviews are due");
	assert!(shows(&mut cx, window, ctl("progress", "take-mock")), "Take a mock key should appear once the space has studied topics");
	assert!(shows(&mut cx, window, ctl("progress", "cheat-sheet")), "Cheat sheet key should appear once the space has studied topics");
	headless::picture(&mut cx, window, "w1b-progress-practice-1440");

	// Clicking Cheat sheet goes straight to the space-level cheat sheet.
	press(&mut cx, window, "cheat-sheet");
	assert_eq!(place(&mut cx, &frame), Place::CheatSheet(gs_core::study::cheat_sheet::space_sheet_key(FULL).into()));

	// Clicking Take a mock opens the format dialog, and confirming opens a space-level mock.
	let (mut cx, window, frame) = open(1440., move |_| progress_full(now), progress(FULL));
	settle(&mut cx, window);
	press(&mut cx, window, "take-mock");
	assert!(shows(&mut cx, window, reg("dialog:new-mock")), "Take a mock should open the space mock picker dialog");
	press(&mut cx, window, "mock-start");
	assert!(matches!(place(&mut cx, &frame), Place::Mock { space, .. } if space.as_ref() == FULL));

	// Clicking Quick check opens Study scoped to this space.
	let (mut cx, window, frame) = open(1440., move |_| progress_full(now), progress(FULL));
	settle(&mut cx, window);
	press(&mut cx, window, "quick-check");
	assert_eq!(place(&mut cx, &frame), Place::Study(None));
}
