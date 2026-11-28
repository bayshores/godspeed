//! The trial's layout check: each look's frames, drawn off screen by the Mac's text system in four
//! windows whose pages land in the four width classes, with the rules of `rules` checked on each
//! frame. The 1500 wide frames are kept as pictures in the tests' temporary folder. Rule 7, every
//! place reached from a control, is walked once in Quiet.

mod rules;
mod views;

use std::time::{Duration, Instant};

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, App, AppContext as _, Entity, HeadlessAppContext, Pixels, Size, px, size};
use gs_base::clock;

use self::rules::Found;
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::look::{self, ActiveLook as _, LookKind};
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
}

impl Shows {
	/// Its records, with `now` on the test's clock.
	fn data(self, now: Instant) -> Snapshot {
		match self {
			Shows::HomeWaiting => Snapshot::waiting(now - Duration::from_secs(1)),
			Shows::HomeFailed => views::failed(),
			Shows::HomeWithData | Shows::SpaceFiles | Shows::Ask => views::with_data(clock::now_ms()),
		}
	}

	fn place(self) -> Place {
		match self {
			Shows::HomeWithData | Shows::HomeWaiting | Shows::HomeFailed => Place::Home,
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
		}
	}
}

/// The page area the frame leaves in a window of `window`: less the sidebar when it shows, and the
/// inset on each side it is not.
fn predicted_page(window: Size<Pixels>, cx: &App) -> Pixels {
	let tokens = &cx.look().tokens;
	let class = Width::of(window.width);
	let inset = tokens.space.inset.at(class);
	match tokens.size.nav.at(class) {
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

fn check(kind: LookKind, shows: Shows) {
	for (width, class) in WIDTHS {
		let (mut cx, window, _frame) = open(kind, width, |now| shows.data(now), shows.place());
		let (found, viewport, predicted) = cx.update_window(window, |_, window, cx| (Found::all(&window.elements()), window.viewport_size(), predicted_page(window.viewport_size(), cx))).unwrap();
		let breaches = [rules::inside_the_window(&found, viewport), rules::not_covered(&found), rules::no_text_cut_off(&found), rules::room(&found, predicted, class)].concat();
		assert!(breaches.is_empty(), "{} {shows:?} in a window {width} by {HEIGHT}:\n{}", kind.name(), breaches.join("\n"));
		if width == 1500. {
			headless::picture(&mut cx, window, &format!("{}-{}", shows.picture(), kind.name().to_lowercase()));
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

/// Rule 7: every place of the trial is reached from a control on screen, in Quiet at a medium
/// window, where the sidebar shows. Each step clicks its controls in turn and lands at its place.
#[test]
fn every_place_is_reachable_in_quiet() {
	let (mut cx, window, frame) = open(LookKind::Quiet, 1100., |_| views::with_data(clock::now_ms()), Place::Home);
	let space = |id: &str, page| Place::Space { id: id.into(), page };
	let mut walk = vec![
		(vec![ctl("nav", "ask")], Place::Ask),
		(vec![ctl("nav", "home"), ctl("home", "starter")], Place::Lesson),
		(vec![ctl("nav", "space-spc_span")], space("spc_span", SpacePage::Progress)),
		(vec![ctl("head", "tab-files")], space("spc_span", SpacePage::Files)),
		(vec![ctl("head", "tab-deadlines")], space("spc_span", SpacePage::Deadlines)),
		(vec![ctl("head", "tab-graph")], space("spc_span", SpacePage::Graph)),
		(vec![ctl("head", "tab-progress")], space("spc_span", SpacePage::Progress)),
		(vec![ctl("head", "edit-space")], Place::Outside("Edit space")),
		(vec![ctl("nav", "add-space")], Place::Outside("New space")),
		(vec![ctl("nav", "search")], Place::Outside("Search")),
		(vec![ctl("nav", "home"), ctl("home", "space-spc_lin")], space("spc_lin", SpacePage::Progress)),
	];
	for (thing, name) in [("settings", "Settings"), ("search-lessons", "Search lessons"), ("keyboard-shortcuts", "Keyboard shortcuts"), ("release-notes", "Release notes"), ("report-a-bug", "Report a bug")] {
		walk.push((vec![ctl("nav", "home"), ctl("nav", "app"), ctl("menu", thing)], Place::Outside(name)));
	}
	for (clicks, place) in walk {
		let at = cx
			.update_window(window, |_, window, cx| {
				for control in &clicks {
					window.click(control.clone(), cx);
					// The page change is ended at once, so the next control is on the new page.
					frame.update(cx, |frame, _| frame.open_at(frame.place()));
					window.render_frame(cx);
				}
				frame.read(cx).place()
			})
			.unwrap();
		assert_eq!(at, place, "after clicking {clicks:?}");
	}
	cx.update_window(window, |_, window, cx| window.click(ctl("nav", "app"), cx)).unwrap();
	// The picture waits for the menu's entry and the keys' fades and springs to end.
	cx.background_executor.advance_clock(Duration::from_millis(400));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	headless::picture(&mut cx, window, "app-menu-quiet");
}

#[test]
fn try_again_reads_again() {
	let (mut cx, window, frame) = open(LookKind::Quiet, 1100., |_| views::failed(), Place::Home);
	cx.update_window(window, |_, window, cx| window.click(ctl("home", "starter-failed-retry"), cx)).unwrap();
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
		let (part, page) = cx.update_window(window, |_, window, cx| (window.find(reg("home:starter")).bounds(), cx.look().tokens.surface.page)).unwrap();
		let picture = headless::picture(&mut cx, window, if shown { "placeholders-shown" } else { "placeholders-unseen" });
		let marked = headless::differing(&picture, part, headless::pixel_of(page), 4);
		assert_eq!(marked > 0, shown, "{marked} pixels of the starter's part differ from the page");
	}
}
