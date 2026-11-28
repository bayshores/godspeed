//! The trial's layout check: each look's frames, drawn off screen by the Mac's text system in four
//! windows whose pages land in the four width classes, with the rules of `rules` checked on each
//! frame. The 720 and 1500 wide frames are kept as pictures in the tests' temporary folder, and
//! with Activity open every width's. Rule 7, every place reached from a control, is walked in `reach`,
//! and Home's keys are pressed in `home_keys`.

mod home_keys;
mod reach;
mod rules;
mod views;

use std::time::{Duration, Instant};

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, App, AppContext as _, ElementId, Entity, HeadlessAppContext, Pixels, Size, px, size};
use gs_base::clock;

use self::rules::Found;
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::look::tokens::ByWidth;
use crate::look::{self, ActiveLook as _, LookKind};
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
	/// A space's Files tab, which the trial leaves out.
	SpaceFiles,
	Ask,
	/// Home with data, and Activity opened by the teacher's key.
	HomeActivity,
	/// No space yet.
	HomeNewLearner,
	/// Spaces with no deadline in any of them.
	HomeNoDeadlines,
}

impl Shows {
	/// Its records, with `now` on the test's clock.
	fn data(self, now: Instant) -> Snapshot {
		match self {
			Shows::HomeWaiting => Snapshot::waiting(now - Duration::from_secs(1)),
			Shows::HomeFailed => views::failed(),
			Shows::HomeWithData | Shows::SpaceFiles | Shows::Ask | Shows::HomeActivity => views::with_data(clock::now_ms()),
			Shows::HomeNewLearner => views::new_learner(),
			Shows::HomeNoDeadlines => views::no_deadlines(clock::now_ms()),
		}
	}

	fn place(self) -> Place {
		match self {
			Shows::HomeWithData | Shows::HomeWaiting | Shows::HomeFailed | Shows::HomeActivity | Shows::HomeNewLearner | Shows::HomeNoDeadlines => Place::Home,
			Shows::SpaceFiles => Place::Space { id: "spc_prob".into(), page: SpacePage::Files },
			Shows::Ask => Place::Ask,
		}
	}

	fn picture(self) -> &'static str {
		match self {
			Shows::HomeWithData => "home",
			Shows::HomeWaiting => "home-waiting",
			Shows::HomeFailed => "home-failed",
			Shows::SpaceFiles => "space-files",
			Shows::Ask => "ask",
			Shows::HomeActivity => "home-activity",
			Shows::HomeNewLearner => "home-new-learner",
			Shows::HomeNoDeadlines => "home-no-deadlines",
		}
	}
}

/// The page area the frame leaves in a window of `window` with the navigation `nav` wide at each
/// width: less the navigation when it shows, and the inset on each side it is not.
fn predicted_page(window: Size<Pixels>, nav: &ByWidth<Option<Pixels>>, cx: &App) -> Pixels {
	let class = Width::of(window.width);
	let inset = cx.look().tokens.space.inset.at(class);
	match nav.at(class) {
		Some(nav) => window.width - nav - inset,
		None => window.width - inset * 2.,
	}
}

/// A frame `width` wide in `kind` drawing `data` at `place`, with no change of page in motion. The
/// records are made with the time on the test's clock, which moves only when the test moves it.
fn open(kind: LookKind, width: f32, data: impl FnOnce(Instant) -> Snapshot, place: Place) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let mut cx = headless::context();
	let data = data(cx.background_executor.now());
	let (window, frame) = headless::open(&mut cx, size(px(width), px(HEIGHT)), |window, cx| {
		cx.new(|cx| {
			let mut frame = Frame::fixed(data, window, cx);
			frame.open_at(place);
			frame
		})
	});
	cx.update_window(window, |_, window, cx| {
		look::switch(kind, window, cx);
		window.render_frame(cx);
	})
	.unwrap();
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

/// The teacher's key: in Quiet its row in the sidebar, or its dot in the head where the sidebar is
/// hidden; in Tool its item in the status row; in Command its key in the foot bar.
fn teacher_key(kind: LookKind, width: f32) -> ElementId {
	match kind {
		LookKind::Tool => ctl("status", "teacher"),
		LookKind::Command => ctl("foot", "teacher"),
		LookKind::Quiet if Width::of(px(width)) == Width::Narrow => ctl("head", "teacher"),
		LookKind::Quiet => ctl("nav", "teacher"),
	}
}

fn check(kind: LookKind, shows: Shows) {
	for (width, class) in WIDTHS {
		let (mut cx, window, _frame) = open(kind, width, |now| shows.data(now), shows.place());
		let activity = matches!(shows, Shows::HomeActivity);
		if activity {
			click_and_settle(&mut cx, window, teacher_key(kind, width));
		} else {
			settle(&mut cx, window);
		}
		let (found, viewport, (without, with), beside, inset, closes) = cx
			.update_window(window, |_, window, cx| {
				let (tokens, viewport) = (&cx.look().tokens, window.viewport_size());
				let pages = (predicted_page(viewport, &tokens.size.nav, cx), predicted_page(viewport, &tokens.size.nav_with_activity, cx));
				(Found::all(&window.elements()), viewport, pages, tokens.size.activity, tokens.space.inset.at(class), cx.look().compose().activity_closes())
			})
			.unwrap();
		let room = activity.then(|| ActivityRoom::of(with, beside, inset));
		// With Activity beside, the page is what it leaves; where it takes the page, no page is drawn.
		let page = match room {
			None => Some((without, class)),
			Some(ActivityRoom::Beside { page }) => Some((page, Width::of(page))),
			Some(ActivityRoom::TakesPage) => None,
		};
		let mut breaches = [rules::inside_the_window(&found, viewport), rules::not_covered(&found), rules::no_text_cut_off(&found), rules::activity(&found, room, (beside, with), closes), rules::lane_name(&found)].concat();
		if let Some((predicted, class)) = page {
			breaches.extend(rules::room(&found, predicted, class));
		}
		assert!(breaches.is_empty(), "{} {shows:?} in a window {width} by {HEIGHT}:\n{}", kind.name(), breaches.join("\n"));
		if width == 1500. || width == 720. || activity {
			headless::picture(&mut cx, window, &format!("{}-{width}-{}", shows.picture(), kind.name().to_lowercase()));
		}
	}
}

#[test]
fn quiet_home() {
	check(LookKind::Quiet, Shows::HomeWithData);
}

#[test]
fn quiet_home_waiting() {
	check(LookKind::Quiet, Shows::HomeWaiting);
}

#[test]
fn quiet_home_failed() {
	check(LookKind::Quiet, Shows::HomeFailed);
}

#[test]
fn quiet_space_files() {
	check(LookKind::Quiet, Shows::SpaceFiles);
}

#[test]
fn quiet_ask() {
	check(LookKind::Quiet, Shows::Ask);
}

#[test]
fn quiet_home_with_activity() {
	check(LookKind::Quiet, Shows::HomeActivity);
}

#[test]
fn quiet_home_new_learner() {
	check(LookKind::Quiet, Shows::HomeNewLearner);
}

#[test]
fn quiet_home_no_deadlines() {
	check(LookKind::Quiet, Shows::HomeNoDeadlines);
}

#[test]
fn tool_home_new_learner() {
	check(LookKind::Tool, Shows::HomeNewLearner);
}

#[test]
fn tool_home_no_deadlines() {
	check(LookKind::Tool, Shows::HomeNoDeadlines);
}

#[test]
fn tool_home() {
	check(LookKind::Tool, Shows::HomeWithData);
}

#[test]
fn tool_home_waiting() {
	check(LookKind::Tool, Shows::HomeWaiting);
}

#[test]
fn tool_home_failed() {
	check(LookKind::Tool, Shows::HomeFailed);
}

#[test]
fn tool_space_files() {
	check(LookKind::Tool, Shows::SpaceFiles);
}

#[test]
fn tool_ask() {
	check(LookKind::Tool, Shows::Ask);
}

#[test]
fn tool_home_with_activity() {
	check(LookKind::Tool, Shows::HomeActivity);
}

#[test]
fn command_home() {
	check(LookKind::Command, Shows::HomeWithData);
}

#[test]
fn command_home_waiting() {
	check(LookKind::Command, Shows::HomeWaiting);
}

#[test]
fn command_home_failed() {
	check(LookKind::Command, Shows::HomeFailed);
}

#[test]
fn command_space_files() {
	check(LookKind::Command, Shows::SpaceFiles);
}

#[test]
fn command_ask() {
	check(LookKind::Command, Shows::Ask);
}

#[test]
fn command_home_with_activity() {
	check(LookKind::Command, Shows::HomeActivity);
}

#[test]
fn command_home_new_learner() {
	check(LookKind::Command, Shows::HomeNewLearner);
}

#[test]
fn command_home_no_deadlines() {
	check(LookKind::Command, Shows::HomeNoDeadlines);
}

#[test]
fn try_again_reads_again() {
	let (mut cx, window, frame) = open(LookKind::Quiet, 1100., |_| views::failed(), Place::Home);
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
		let (mut cx, window, _frame) = open(LookKind::Quiet, 1500., |now| Snapshot::waiting(now - waited), Place::Home);
		let (part, page) = cx.update_window(window, |_, window, cx| (window.find(reg("home:starters")).bounds(), cx.look().tokens.surface.page)).unwrap();
		let picture = headless::picture(&mut cx, window, if shown { "placeholders-shown" } else { "placeholders-unseen" });
		let marked = headless::differing(&picture, part, headless::pixel_of(page), 4);
		assert_eq!(marked > 0, shown, "{marked} pixels of the starter's part differ from the page");
	}
}
