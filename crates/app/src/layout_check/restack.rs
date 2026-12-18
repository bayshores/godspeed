//! A tab switch between a new, empty space and a full one, filmed at 120 frames a second: the
//! large words and the panel go straight to their places as the sidebar comes or goes, at a width
//! where the full space rests in one column and at one where it rests side by side (`restack`).

use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, ElementId, HeadlessAppContext};
use gs_json::json;
use gs_services::App;

use super::reach::{click_in_sight, sized_up};
use super::screens_journey::{open_live, silent_scratch_app, wait_until};
use super::settle;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};

/// The widths filmed: where the full space rests in one column, and where it rests side by side,
/// so the switch carries its layout across.
const WIDTHS: [(f32, bool); 2] = [(1440., false), (1800., true)];

/// Leaving an untouched new space for a full one: the new space's tab, gone with its space, is
/// covered by the "+" key sliding over it, never gone in one frame, and the page goes straight.
#[test]
fn leaving_a_new_space_carries_the_words_and_panel_straight_to_their_places() {
	for (width, crosses) in WIDTHS {
		let (_scratch, app) = silent_scratch_app();
		let algebra = full_space(&app);
		let fresh = gs_services::spaces::add_new_space(&app).unwrap()["id"].as_str().unwrap().to_owned();
		let (mut cx, window, _frame) = open_live(app.clone(), width, Place::Space { id: fresh.clone().into(), page: SpacePage::Progress });
		let fresh_shown = ElementId::Name(format!("tab-shown:space:{fresh}").into());
		let tab = ctl("nav", &format!("space-{algebra}"));
		wait_until(&mut cx, window, "the tabs", |cx| cx.update_window(window, |_, window, _| window.try_find(tab.clone()).is_some()).unwrap());
		settle(&mut cx, window);
		let mut film = vec![parts(&mut cx, window)];
		click_in_sight(&mut cx, window, tab);
		let mut fresh_tab: Vec<f32> = Vec::new();
		for _ in 0..70 {
			film.push(next_frame(&mut cx, window));
			fresh_tab.push(cx.update_window(window, |_, window, _| window.try_find(fresh_shown.clone()).map_or(0., |shown| f32::from(shown.bounds().size.width))).unwrap());
		}
		eprintln!("{width} new space's tab: {:?}", fresh_tab.iter().map(|v| v.round() as i32).collect::<Vec<_>>());
		assert_eq!(fresh_tab.last(), Some(&0.), "{width} wide, the new space's tab is still drawn once the row rests");
		for (at, pair) in fresh_tab.windows(2).enumerate() {
			assert!(pair[0] - pair[1] <= 16., "{width} wide, the new space's tab loses {:.0} points of its {:.0} on frame {}", pair[0] - pair[1], pair[0], at + 1);
		}
		went_straight(width, crosses, &film);
	}
}

/// The way back: the "+" key on a full space makes a new one, and the page goes straight into its
/// one column as the sidebar leaves.
#[test]
fn a_new_space_from_a_full_one_carries_the_words_and_panel_straight_to_their_places() {
	for (width, crosses) in WIDTHS {
		let (_scratch, app) = silent_scratch_app();
		let algebra = full_space(&app);
		let full = Place::Space { id: algebra.into(), page: SpacePage::Progress };
		let (mut cx, window, frame) = open_live(app.clone(), width, full.clone());
		let plus = ctl("nav", "add-space");
		wait_until(&mut cx, window, "the tabs", |cx| cx.update_window(window, |_, window, _| window.try_find(plus.clone()).is_some()).unwrap());
		settle(&mut cx, window);
		let mut film = vec![parts(&mut cx, window)];
		click_in_sight(&mut cx, window, plus);
		// The window waits for the new space's page: the full one rests until then.
		for step in 0.. {
			assert!(step < 5000, "{width} wide, the new space's page never came");
			if !cx.background_executor.tick() {
				cx.background_executor.advance_clock(Duration::from_micros(8333));
			}
			if cx.update(|cx| frame.read(cx).place()) != full {
				break;
			}
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
			film[0] = parts(&mut cx, window);
		}
		for _ in 0..70 {
			film.push(next_frame(&mut cx, window));
		}
		went_straight(width, crosses, &film);
	}
}

/// A space with a deadline and a chat, which rests in one column under 1600 points and side by
/// side over it.
fn full_space(app: &App) -> String {
	let algebra = app.stores.spaces.create_space(&json!({ "name": "Linear Algebra" })).unwrap()["id"].as_str().unwrap().to_owned();
	app.stores.spaces.add_deadline(&algebra, &json!({ "name": "Midterm 1", "kind": "exam", "date": "2099-05-01" })).unwrap();
	gs_services::turns::lessons::create_chat(app, "What is a vector space?", Some(&algebra)).unwrap().unwrap();
	algebra
}

/// The next frame, 120 a second, and where the parts are drawn on it.
fn next_frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> [f32; 6] {
	cx.background_executor.advance_clock(Duration::from_micros(8333));
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	parts(cx, window)
}

/// The large words' and the panel's left, top and width, as drawn, the page's size up and all.
fn parts(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> [f32; 6] {
	cx.update_window(window, |_, window, _| {
		let spot = |id: ElementId| {
			let at = sized_up(window, &id).or_else(|| window.try_find(id).map(|found| found.bounds())).expect("the part is drawn");
			[f32::from(at.left()), f32::from(at.top()), f32::from(at.size.width)]
		};
		let ([wx, wy, ww], [px, py, pw]) = (spot(reg("progress:words")), spot(reg("progress:panel")));
		[wx, wy, ww, px, py, pw]
	})
	.unwrap()
}

/// The parts in `film`, from the frame before the press, go straight to their places: no frame
/// jumps (moves 12 points more than the frames beside it), no part goes more than 4 points back
/// against its way or 1.5 in a frame (a gentle arc, never a turn), none sets out at over half its
/// most speed (or 4 points a frame), and unless the switch `crosses` between one column and side by
/// side none goes on two curves, across and up. So the page never heads for a layout the sidebar's
/// room will not allow, the sidebar's own pace never pushes or bends a part's way, and words that
/// wrap anew on the way never move the page with them.
fn went_straight(width: f32, crosses: bool, film: &[[f32; 6]]) {
	let names = ["words left", "words top", "words width", "panel left", "panel top", "panel width"];
	let paths: Vec<Vec<f32>> = (0..names.len()).map(|at| film.iter().map(|frame| frame[at]).collect()).collect();
	for (name, path) in names.iter().zip(&paths) {
		eprintln!("{width} {name}: {:?}", path.iter().map(|v| v.round() as i32).collect::<Vec<_>>());
	}
	for (name, path) in names.iter().zip(&paths) {
		let steps: Vec<f32> = path.windows(2).map(|pair| pair[1] - pair[0]).collect();
		for (n, three) in steps.windows(3).enumerate() {
			let jump = three[1] - (three[0] + three[2]) / 2.;
			assert!(jump.abs() <= 12., "{width} wide, the {name} jumps {jump:.1} points on frame {}", n + 2);
		}
		// A width that gives a little as the page narrows under the sidebar is seen only when its
		// words wrap anew, which moves the parts' tops.
		if name.ends_with("width") {
			continue;
		}
		let way = (path[path.len() - 1] - path[0]).signum();
		let back: Vec<f32> = steps.iter().filter(|step| step.signum() == -way).map(|step| step.abs()).collect();
		let (all, most_back) = (back.iter().sum::<f32>(), back.iter().fold(0f32, |most, step| most.max(*step)));
		assert!(all <= 4. && most_back <= 1.5, "{width} wide, the {name} goes {all:.1} points back against its way, {most_back:.1} in a frame: {path:?}");
		let (first, most) = (steps.iter().find(|step| step.abs() > 0.5).map_or(0., |step| step.abs()), steps.iter().fold(0f32, |most, step| most.max(step.abs())));
		assert!(first <= (most / 2.).max(4.), "{width} wide, the {name} sets out at {first:.1} points a frame, over half its most, {most:.1}");
	}
	if crosses {
		return;
	}
	let share = |path: &[f32], at: usize| {
		let whole = path[path.len() - 1] - path[0];
		if whole.abs() < 8. { None } else { Some((path[at] - path[0]) / whole) }
	};
	for (name, across, up) in [("words", &paths[0], &paths[1]), ("panel", &paths[3], &paths[4])] {
		let bent = (0..across.len()).filter_map(|at| Some((share(across, at)? - share(up, at)?).abs())).fold(0f32, f32::max);
		assert!(bent <= 0.15, "{width} wide, the {name} go on two curves: the shares of their ways across and up part by {bent:.2}");
	}
}
