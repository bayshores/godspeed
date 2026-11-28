//! Progress's keys, pressed as a learner would: each one goes where it says, opens Activity to
//! watch the teacher, or changes the page in place ("Next", "Mark done" and "Undo", a group's
//! fold, "Show all", a lesson's detail). A key that leads out of the trial lands on "Not part of
//! this trial".

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext};
use gs_base::clock;

use super::progress_views::{FULL, ON_A_PATH, SPARSE, new_space, no_facts_studied, no_topics, progress_full};
use super::reach::scroll_to;
use super::{click_and_settle, open, settle, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::{Place, SpacePage};
use crate::records::feed::Snapshot;

const WIDE: f32 = 1500.;

/// A feed to draw a page from, made at a given time.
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
	let control = ctl("progress", thing);
	scroll_to(cx, window, &control);
	click_and_settle(cx, window, control);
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
	let lesson = Place::Lesson(Some(FULL.into()));
	lands(
		progress_full,
		FULL,
		&[
			("now-open-dl_mid", space(SpacePage::Deadlines)),
			("now-main", lesson.clone()),
			("study-new", Place::Home),
			("fact-0", space(SpacePage::Graph)),
			("needed", lesson.clone()),
			("path-study", lesson.clone()),
			("sure-wrong-0", lesson.clone()),
			("note-page-0", Place::Outside("Notes".into())),
			("lesson-chat_trees", lesson.clone()),
		],
	);
}

#[test]
fn the_sparse_pages_keys_go_where_they_say() {
	let space = |id: &str, page| Place::Space { id: id.into(), page };
	lands(no_facts_studied, SPARSE, &[("now-add-deadline", space(SPARSE, SpacePage::Deadlines)), ("now-main", Place::Lesson(Some(SPARSE.into()))), ("fact-0", space(SPARSE, SpacePage::Graph))]);
	lands(no_topics, SPARSE, &[("now-main", space(SPARSE, SpacePage::Deadlines))]);
	lands(new_space, SPARSE, &[("start-files", space(SPARSE, SpacePage::Files)), ("start-deadline", space(SPARSE, SpacePage::Deadlines)), ("start-study", Place::Home)]);
	lands(views::no_deadlines, ON_A_PATH, &[("now-main", Place::Lesson(Some(ON_A_PATH.into()))), ("facts-add-files", space(ON_A_PATH, SpacePage::Files))]);
}

/// The keys that ask the teacher open Activity, where the scripted teacher's rows land.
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

/// "Study something new" opens Home's box on this space, ready for the topic: the chip shows the
/// Spanish space's colour, though the first space is the probability one.
#[test]
fn study_something_new_opens_home_on_this_space() {
	let (mut cx, window, frame) = open(WIDE, |_| views::with_data(clock::now_ms()), progress(ON_A_PATH));
	settle(&mut cx, window);
	press(&mut cx, window, "study-new");
	assert_eq!(place(&mut cx, &frame), Place::Home);
	let (chip, teal) = cx.update_window(window, |_, window, cx| (window.find(ctl("home", "space")).bounds(), headless::pixel_of(cx.look().tokens.spaces[5].fill))).unwrap();
	let picture = headless::picture(&mut cx, window, "progress-study-new");
	// Every drawn pixel is opaque, so none is the clear tone: that count is all of the chip's.
	let all = headless::differing(&picture, chip, image::Rgba([0, 0, 0, 0]), 0);
	assert!(all - headless::differing(&picture, chip, teal, 6) > 20, "Home's chip is not on the Spanish space");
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
fn groups_fold_show_all_and_a_finished_lesson_opens_its_detail() {
	let (mut cx, window, frame) = open(WIDE, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	// Unfinished, Today and Yesterday start open; the older groups start folded.
	assert!(shows(&mut cx, window, ctl("progress", "lesson-chat_a")) && !shows(&mut cx, window, ctl("progress", "lesson-chat_d")));
	press(&mut cx, window, "group-today");
	assert!(!shows(&mut cx, window, ctl("progress", "lesson-chat_a")), "Today's head did not fold it");
	press(&mut cx, window, "group-earlier");
	assert!(shows(&mut cx, window, ctl("progress", "show-all-earlier")), "eleven lessons show eight and Show all");
	press(&mut cx, window, "show-all-earlier");
	assert!(shows(&mut cx, window, ctl("progress", "lesson-chat_old10")), "Show all did not show every lesson");
	press(&mut cx, window, "lesson-chat_c");
	assert!(shows(&mut cx, window, reg("progress:detail")), "a finished lesson did not open its detail");
	headless::picture(&mut cx, window, "progress-detail");
	press(&mut cx, window, "detail-close");
	assert!(!shows(&mut cx, window, reg("progress:detail")), "the close key did not close the detail");
	press(&mut cx, window, "lesson-chat_c");
	press(&mut cx, window, "detail-open");
	assert!(matches!(place(&mut cx, &frame), Place::Lesson(Some(_))), "Open lesson did not open the lesson in its space");
}

#[test]
fn a_narrow_detail_takes_the_column_and_back_returns() {
	let (mut cx, window, _frame) = open(720., |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	press(&mut cx, window, "lesson-chat_c");
	assert!(shows(&mut cx, window, ctl("progress", "detail-back")) && !shows(&mut cx, window, reg("progress:now")), "the narrow detail did not take the column");
	headless::picture(&mut cx, window, "progress-detail-narrow");
	press(&mut cx, window, "detail-back");
	assert!(shows(&mut cx, window, reg("progress:now")), "Back did not return to the page");
}

/// A row's More key shows under the pointer and leads out of the trial.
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
	assert_eq!(place(&mut cx, &frame), Place::Outside("More".into()));
}

/// The notes' "All" grows the row into a grid; the path's "Show all" shows every topic.
#[test]
fn all_notes_and_the_whole_path() {
	let (mut cx, window, _frame) = open(WIDE, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, ctl("progress", "note-page-4")), "the notes' row holds more pages than fit");
	press(&mut cx, window, "notes-all");
	assert!(shows(&mut cx, window, ctl("progress", "note-page-4")), "All did not grow the notes into a grid");
	press(&mut cx, window, "path-show-all");
	assert!(shows(&mut cx, window, ElementId::Name("cut:progress:path-row-5".into())), "Show all did not show every topic of the path");
}

#[test]
fn try_again_reads_the_space_again() {
	let (mut cx, window, frame) = open(WIDE, |_| views::with_data(clock::now_ms()), progress(SPARSE));
	settle(&mut cx, window);
	press(&mut cx, window, "page-failed-retry");
	let waiting = cx.update(|cx| frame.read(cx).feed().read(cx).data().progress.get(SPARSE).is_some_and(|read| matches!(read, crate::records::Read::Waiting { .. })));
	assert!(waiting, "Try again did not read the space's progress again");
}
