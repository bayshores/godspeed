//! The layout check: the frames, drawn off screen by the Mac's text system in four
//! windows whose pages land in the four width classes, with and without Activity open, with the
//! rules of `rules` checked on each frame. Every frame is kept as a picture in the tests' temporary
//! folder. Rule 7, every place reached from a control, is walked in `reach`; Home's keys are
//! pressed in `home_keys`, Progress's in `progress_keys` and the lesson's in `lesson_keys`.
//! `reduced_motion` walks the pages with Reduce motion on.

mod home_keys;
mod lesson_keys;
mod lesson_views;
mod progress_keys;
mod progress_views;
mod reach;
mod reduced_motion;
mod rules;
mod screens_popups;
mod shortcuts;
mod tab_order;
mod views;

use std::time::{Duration, Instant};

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, App, AppContext as _, ElementId, Entity, HeadlessAppContext, Pixels, Size, px, size};
use gs_base::clock;

use self::lesson_views::LessonShows;
use self::rules::Found;
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::look::ActiveLook as _;
use crate::pages::activity::ActivityRoom;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;

const HEIGHT: f32 = 900.;
const WIDTHS: [(f32, Width); 4] = [(720., Width::Narrow), (1100., Width::Medium), (1500., Width::Wide), (2200., Width::VeryWide)];

/// What a frame of the check shows.
#[derive(Clone, Copy, Debug)]
enum Shows {
	HomeWithData,
	/// Every read out for a second, so the placeholders show.
	HomeWaiting,
	/// The spaces and the deadlines failed.
	HomeFailed,
	/// A space's Files tab, which is not built yet.
	SpaceFiles,
	Ask,
	/// No space yet.
	HomeNewLearner,
	/// Spaces with no deadline in any of them.
	HomeNoDeadlines,
	/// A space's Progress with everything it shows.
	ProgressFull,
	/// A space on a path with no deadline and no files.
	ProgressPath,
	/// Topics and facts, and not one fact studied.
	ProgressNoFactsStudied,
	/// Files still being read into topics.
	ProgressNoTopics,
	ProgressNewSpace,
	/// The space's progress could not be read.
	ProgressFailed,
	/// Every read out for a second.
	ProgressWaiting,
	/// The recorded lesson, played to a state.
	Lesson(LessonShows),
}

impl Shows {
	/// Its records, with `now` on the test's clock.
	fn data(self, now: Instant) -> Snapshot {
		let ms = clock::now_ms();
		match self {
			Shows::HomeWaiting | Shows::ProgressWaiting => Snapshot::waiting(now - Duration::from_secs(1)),
			Shows::HomeFailed => views::failed(),
			Shows::HomeWithData | Shows::SpaceFiles | Shows::Ask | Shows::ProgressFailed | Shows::Lesson(_) => views::with_data(ms),
			Shows::HomeNewLearner => views::new_learner(),
			Shows::HomeNoDeadlines | Shows::ProgressPath => views::no_deadlines(ms),
			Shows::ProgressFull => progress_views::progress_full(ms),
			Shows::ProgressNoFactsStudied => progress_views::no_facts_studied(ms),
			Shows::ProgressNoTopics => progress_views::no_topics(ms),
			Shows::ProgressNewSpace => progress_views::new_space(ms),
		}
	}

	fn place(self) -> Place {
		let progress = |id: &str| Place::Space { id: id.into(), page: SpacePage::Progress };
		match self {
			Shows::HomeWithData | Shows::HomeWaiting | Shows::HomeFailed | Shows::HomeNewLearner | Shows::HomeNoDeadlines => Place::Home,
			Shows::SpaceFiles => Place::Space { id: "spc_prob".into(), page: SpacePage::Files },
			Shows::Ask => Place::Ask,
			Shows::ProgressFull | Shows::ProgressWaiting => progress(progress_views::FULL),
			Shows::ProgressPath => progress(progress_views::ON_A_PATH),
			Shows::ProgressNoFactsStudied | Shows::ProgressNoTopics | Shows::ProgressNewSpace | Shows::ProgressFailed => progress(progress_views::SPARSE),
			Shows::Lesson(_) => Place::Lesson(Some(lesson_views::SPACE.into())),
		}
	}

	fn picture(self) -> &'static str {
		match self {
			Shows::HomeWithData => "home",
			Shows::HomeWaiting => "home-waiting",
			Shows::HomeFailed => "home-failed",
			Shows::SpaceFiles => "space-files",
			Shows::Ask => "ask",
			Shows::HomeNewLearner => "home-new-learner",
			Shows::HomeNoDeadlines => "home-no-deadlines",
			Shows::ProgressFull => "progress",
			Shows::ProgressPath => "progress-path",
			Shows::ProgressNoFactsStudied => "progress-no-facts-studied",
			Shows::ProgressNoTopics => "progress-no-topics",
			Shows::ProgressNewSpace => "progress-new-space",
			Shows::ProgressFailed => "progress-failed",
			Shows::ProgressWaiting => "progress-waiting",
			Shows::Lesson(state) => state.picture(),
		}
	}
}

/// The page area the frame leaves in a window of `window` with the navigation `nav` wide at each
/// width: less the navigation when it shows, and the inset on each side it is not.
fn predicted_page(window: Size<Pixels>, cx: &App) -> Pixels {
	let tokens = &cx.look().tokens;
	let class = Width::of(window.width);
	let inset = tokens.space.inset.at(class);
	match tokens.size.nav.at(class) {
		Some(nav) => window.width - nav - inset,
		None => window.width - inset * 2.,
	}
}

/// A frame `width` wide drawing `data` at `place`, with no change of page in motion. The records are
/// made with the time on the test's clock, which moves only when the test moves it.
fn open(width: f32, data: impl FnOnce(Instant) -> Snapshot, place: Place) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	open_in(size(px(width), px(HEIGHT)), data, place)
}

/// As `open`, in a window of `window`.
fn open_in(window: Size<Pixels>, data: impl FnOnce(Instant) -> Snapshot, place: Place) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let mut cx = headless::context();
	let data = data(cx.background_executor.now());
	let (window, frame) = headless::open(&mut cx, window, |window, cx| {
		cx.new(|cx| {
			let mut frame = Frame::fixed(data, window, cx);
			frame.open_at(place, cx);
			frame
		})
	});
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	(cx, window, frame)
}

/// Clicks `control` and lets every move it starts end.
fn click_and_settle(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: ElementId) {
	cx.update_window(window, |_, window, cx| window.click(control, cx)).unwrap();
	settle(cx, window);
}

/// Lets every move end: the test clock moves past the longest, and the frame is drawn twice, since
/// a sliding fill is measured on one frame and drawn on the next. That is done twice, since a
/// height glide starts only once its content has been laid out at its new height.
fn settle(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	for _ in 0..2 {
		cx.background_executor.advance_clock(Duration::from_millis(500));
		cx.update_window(window, |_, window, cx| {
			window.render_frame(cx);
			window.render_frame(cx);
		})
		.unwrap();
	}
}

/// The teacher's key: its row in the sidebar, or its dot in the head where the sidebar is hidden.
fn teacher_key(width: f32) -> ElementId {
	if Width::of(px(width)) == Width::Narrow { ctl("head", "teacher") } else { ctl("nav", "teacher") }
}

/// `shows` at the four widths, with Activity opened by the teacher's key when `activity`.
fn check(shows: Shows, activity: bool) {
	check_at(shows, activity, HEIGHT);
}

/// As `check`, in windows `height` tall.
fn check_at(shows: Shows, activity: bool, height: f32) {
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(height)), |now| shows.data(now), shows.place());
		// A lesson plays its turn with Activity already open beside it, as a learner watching it
		// would. Where Activity takes the page, the lesson cannot be answered under it, so Activity
		// opens once the lesson has got there.
		let takes_page = cx.update_window(window, |_, window, cx| ActivityRoom::of(predicted_page(window.viewport_size(), cx), cx.look().tokens.size.activity, cx.look().tokens.space.inset.at(class)) == ActivityRoom::TakesPage).unwrap();
		let open_first = activity && !(matches!(shows, Shows::Lesson(_)) && takes_page);
		if open_first {
			click_and_settle(&mut cx, window, teacher_key(width));
		}
		match shows {
			Shows::Lesson(state) => lesson_views::prepare(state, &mut cx, window, &frame),
			_ if !activity => settle(&mut cx, window),
			_ => {}
		}
		if activity && !open_first {
			click_and_settle(&mut cx, window, teacher_key(width));
		}
		let (found, viewport, without, beside, inset) = cx
			.update_window(window, |_, window, cx| {
				let tokens = &cx.look().tokens;
				(Found::all(&window.elements()), window.viewport_size(), predicted_page(window.viewport_size(), cx), tokens.size.activity, tokens.space.inset.at(class))
			})
			.unwrap();
		let room = activity.then(|| ActivityRoom::of(without, beside, inset));
		// With Activity beside, the page is what it leaves; where it takes the page, no page is drawn.
		let page = match room {
			None => Some((without, class)),
			Some(ActivityRoom::Beside { page }) => Some((page, Width::of(page))),
			Some(ActivityRoom::TakesPage) => None,
		};
		let mut breaches = [rules::inside_the_window(&found, viewport), rules::not_covered(&found), rules::no_text_cut_off(&found), rules::activity(&found, room, beside, without), rules::choice_tiles_level(&found)].concat();
		if let Some((predicted, class)) = page {
			breaches.extend(rules::room(&found, predicted, class));
		}
		assert!(breaches.is_empty(), "{shows:?} in a window {width} by {height}:\n{}", breaches.join("\n"));
		let short = if height < HEIGHT { "-short" } else { "" };
		headless::picture(&mut cx, window, &format!("{}{}{short}-{width}", shows.picture(), if activity { "-activity" } else { "" }));
	}
}

#[test]
fn home() {
	check(Shows::HomeWithData, false);
}

#[test]
fn home_waiting() {
	check(Shows::HomeWaiting, false);
}

#[test]
fn home_failed() {
	check(Shows::HomeFailed, false);
}

#[test]
fn space_files() {
	check(Shows::SpaceFiles, false);
}

#[test]
fn ask() {
	check(Shows::Ask, false);
}

#[test]
fn home_with_activity() {
	check(Shows::HomeWithData, true);
}

#[test]
fn home_new_learner() {
	check(Shows::HomeNewLearner, false);
}

#[test]
fn home_no_deadlines() {
	check(Shows::HomeNoDeadlines, false);
}

/// A form of Progress without and with Activity beside it.
fn progress_both(shows: Shows) {
	check(shows, false);
	check(shows, true);
}

#[test]
fn progress_full() {
	progress_both(Shows::ProgressFull);
}

#[test]
fn progress_path() {
	progress_both(Shows::ProgressPath);
}

#[test]
fn progress_no_facts_studied() {
	progress_both(Shows::ProgressNoFactsStudied);
}

#[test]
fn progress_no_topics() {
	progress_both(Shows::ProgressNoTopics);
}

#[test]
fn progress_new_space() {
	progress_both(Shows::ProgressNewSpace);
}

#[test]
fn progress_failed() {
	progress_both(Shows::ProgressFailed);
}

#[test]
fn progress_waiting() {
	progress_both(Shows::ProgressWaiting);
}

/// The key reaches the feed: both failed reads wait again. That the feed then reads and lands is
/// shown on a real folder by `try_again_reads_the_space_again`, since a folder cannot make Home's
/// reads fail.
#[test]
fn try_again_on_home_asks_for_the_failed_reads_again() {
	let (mut cx, window, frame) = open(1100., |_| views::failed(), Place::Home);
	cx.update_window(window, |_, window, cx| window.click(ctl("home", "starters-failed-retry"), cx)).unwrap();
	let waiting = cx.update(|cx| {
		let data = frame.read(cx).feed().read(cx).data();
		(matches!(data.spaces, Read::Waiting { .. }), matches!(data.deadlines, Read::Waiting { .. }))
	});
	assert_eq!(waiting, (true, true), "Try again did not read the spaces and the deadlines again");
}

/// A read out for less than 150 ms leaves its part as bare page; one out for longer shows blocks.
#[test]
fn placeholders_show_only_once_a_read_has_waited_150_ms() {
	for (waited, shown) in [(Duration::from_millis(100), false), (Duration::from_millis(200), true)] {
		let (mut cx, window, _frame) = open(1500., |now| Snapshot::waiting(now - waited), Place::Home);
		let (part, page) = cx.update_window(window, |_, window, cx| (window.find(reg("home:starters")).bounds(), cx.look().tokens.surface.page)).unwrap();
		let picture = headless::picture(&mut cx, window, if shown { "placeholders-shown" } else { "placeholders-unseen" });
		let marked = headless::differing(&picture, part, headless::pixel_of(page), 4);
		assert_eq!(marked > 0, shown, "{marked} pixels of the starter's part differ from the page");
	}
}

/// A state of the lesson without and with Activity beside it.
fn lesson_both(state: LessonShows) {
	check(Shows::Lesson(state), false);
	check(Shows::Lesson(state), true);
}

#[test]
fn lesson_first_moment() {
	lesson_both(LessonShows::First);
}

#[test]
fn lesson_arrival() {
	lesson_both(LessonShows::Arrival);
}

#[test]
fn lesson_picked() {
	lesson_both(LessonShows::Picked);
}

#[test]
fn lesson_wait() {
	lesson_both(LessonShows::Wait);
}

#[test]
fn lesson_writing() {
	lesson_both(LessonShows::Writing);
}

#[test]
fn lesson_right() {
	lesson_both(LessonShows::Right);
}

#[test]
fn lesson_wrong() {
	lesson_both(LessonShows::Wrong);
}

#[test]
fn lesson_didnt_know() {
	lesson_both(LessonShows::DidntKnow);
}

#[test]
fn lesson_typed_band() {
	lesson_both(LessonShows::TypedBand);
}

#[test]
fn lesson_allow() {
	lesson_both(LessonShows::Allow);
}

#[test]
fn lesson_typed_wrong() {
	lesson_both(LessonShows::TypedWrong);
}

#[test]
fn lesson_continue() {
	lesson_both(LessonShows::Continue);
}

#[test]
fn lesson_end() {
	lesson_both(LessonShows::End);
}

/// A window 560 tall: Your turn keeps its well in sight, and what waits scrolls above it.
#[test]
fn lesson_in_a_short_window() {
	for state in [LessonShows::Arrival, LessonShows::Wrong] {
		check_at(Shows::Lesson(state), false, 560.);
	}
}
