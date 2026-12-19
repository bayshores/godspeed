//! The trackpad's tap on a snap (`os::haptic::snap`, counted in tests): a slider's knob coming
//! onto a marked stop, a dragged graph cluster let go away from where it began, and the sidebar's
//! edge dragged onto its first, least or greatest width. Also the edge's pull toward its first width
//! and the glide of a double-click back to it.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Point, Pixels, point, px, size};
use gs_base::clock;
use gs_core::records::settings_look::FOG_COLOR_START;

use super::screens_appearance::show;
use super::screens_graph::large_space_graph_fixture;
use super::screens_settings::prepare_settings;
use super::progress_views::{FULL, progress_full};
use super::{HEIGHT, WIDE, frames_asked_at_rest, open, open_in, settle, step_frame, tab_to, views};
use crate::kit::{ctl, reg};
use crate::kit::settings::background::{DARK_START_STOP, DARK_STOPS};
use crate::kit::slider::THUMB_SIZE;
use crate::kit::space_sidebar::{WIDTH_KEY, bounds};
use crate::frame::Frame;
use crate::headless;
use crate::os::haptic::taps;
use crate::pages::{Place, SpacePage};
use crate::records::settings_page::Background;

const SPACE_ID: &str = "spc_prob";

pub(super) fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() }), cx)).unwrap();
	settle(cx, window);
}

pub(super) fn drag_to(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: Some(MouseButton::Left), ..Default::default() }), cx)).unwrap();
	settle(cx, window);
}

pub(super) fn let_go(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() }), cx)).unwrap();
	settle(cx, window);
}

/// The darkness slider marks its least and its start. A knob dragged onto the least taps once, one
/// dragged within that stop or onto an unmarked stop is silent, and letting go taps nothing more.
#[test]
fn a_slider_taps_once_when_its_knob_comes_onto_a_marked_stop() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now), Place::Settings);
	prepare_settings(&mut cx, window, &frame);
	show(&mut cx, window, &frame, &Background::Fog(FOG_COLOR_START), false);
	let track = cx.update_window(window, |_, window, _| window.find(reg("settings:darkness-slider")).bounds()).unwrap();
	let along = |share: f32| point(track.left() + track.size.width * share, track.center().y);

	let before = taps::so_far();
	press(&mut cx, window, along(0.97));
	drag_to(&mut cx, window, along(0.6));
	assert_eq!(taps::so_far(), before, "an unmarked stop tapped");
	drag_to(&mut cx, window, along(0.));
	assert_eq!(taps::so_far(), before + 1, "the knob coming onto the least stop did not tap once");
	drag_to(&mut cx, window, along(0.) + point(px(1.), px(0.)));
	let_go(&mut cx, window, along(0.));
	assert_eq!(taps::so_far(), before + 1, "staying on the stop, then letting go, tapped again");
}

/// The slider on a page whose knob rests on an unmarked stop, with the point over any stop of it.
fn rested_slider() -> (HeadlessAppContext, AnyWindowHandle, impl Fn(usize) -> Point<Pixels>) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now), Place::Settings);
	prepare_settings(&mut cx, window, &frame);
	show(&mut cx, window, &frame, &Background::Fog(FOG_COLOR_START), false);
	let track = cx.update_window(window, |_, window, _| window.find(reg("settings:darkness-slider")).bounds()).unwrap();
	let over = move |stop: usize| {
		let ratio = stop as f32 / (DARK_STOPS - 1) as f32;
		point(track.left() + px(THUMB_SIZE * 0.5 + (f32::from(track.size.width) - THUMB_SIZE) * ratio), track.center().y)
	};
	press(&mut cx, window, over(60));
	let_go(&mut cx, window, over(60));
	(cx, window, over)
}

/// A press on the track, off the knob, at a marked stop moves the knob there and taps once; letting
/// go on it taps nothing more.
#[test]
fn a_press_on_the_slider_track_at_a_marked_stop_taps_once() {
	let (mut cx, window, over) = rested_slider();
	let before = taps::so_far();
	press(&mut cx, window, over(40));
	assert_eq!(taps::so_far(), before, "a press on an unmarked stop tapped");
	let_go(&mut cx, window, over(40));
	press(&mut cx, window, over(DARK_START_STOP));
	assert_eq!(taps::so_far(), before + 1, "a press on the track at a marked stop did not tap once");
	let_go(&mut cx, window, over(DARK_START_STOP));
	assert_eq!(taps::so_far(), before + 1, "letting go on the stop the press showed tapped again");
}

/// A drag shown on an unmarked stop and let go over a marked one taps once as the button is let go.
#[test]
fn letting_go_of_the_slider_over_a_different_marked_stop_taps_once() {
	let (mut cx, window, over) = rested_slider();
	press(&mut cx, window, over(40));
	drag_to(&mut cx, window, over(50));
	let before = taps::so_far();
	let_go(&mut cx, window, over(DARK_START_STOP));
	assert_eq!(taps::so_far(), before + 1, "letting go over a marked stop other than the one shown did not tap once");
}

/// A graph cluster dragged and let go away from where it began taps once; one dragged out and let
/// go back where it began, or only pressed, taps nothing.
#[test]
fn a_graph_cluster_taps_once_when_it_settles_away_from_where_it_began() {
	let now = clock::now_ms();
	let fixture = large_space_graph_fixture();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph });
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), fixture, cx));
	});
	settle(&mut cx, window);
	let (bounds, start, away) = cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let scene = g.last_scene.borrow().as_ref().unwrap().clone();
		let cam = g.cam.unwrap_or_else(|| crate::derive::graph::home_cam(scene.frame));
		let proj = crate::derive::graph::project(cam, scene.frame);
		let (dragged, neighbor) = (&scene.sky.clusters[0], &scene.sky.clusters[1]);
		(g.last_canvas_bounds.get(), proj.screen(dragged.cx, dragged.cy), proj.screen(neighbor.cx + 24., neighbor.cy + 6.))
	});
	let at = |(sx, sy): (f32, f32)| point(bounds.origin.x + px(sx), bounds.origin.y + px(sy));

	let before = taps::so_far();
	press(&mut cx, window, at(start));
	drag_to(&mut cx, window, at(away));
	drag_to(&mut cx, window, at(start));
	let_go(&mut cx, window, at(start));
	assert_eq!(taps::so_far(), before, "a cluster let go back where it began tapped");

	press(&mut cx, window, at(start));
	drag_to(&mut cx, window, at(away));
	let_go(&mut cx, window, at(away));
	assert_eq!(taps::so_far(), before + 1, "a cluster let go away from where it began did not tap once");

	// A press that moved nothing is a click, which opens the topic's panel, so it comes last.
	press(&mut cx, window, at(start));
	let_go(&mut cx, window, at(start));
	assert_eq!(taps::so_far(), before + 1, "a press that moved nothing tapped");
}

fn sidebar_page() -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (mut cx, window, frame) = open(WIDE, |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	(cx, window, frame)
}

/// The width the sidebar's panel is drawn at.
fn drawn_width(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> f32 {
	cx.update_window(window, |_, window, _| {
		let panel = window.elements().into_iter().find(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with("reg:sidebar|")));
		panel.map_or(0., |el| f32::from(el.bounds().size.width))
	})
	.unwrap()
}

fn saved_width(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Option<f32> {
	let stops = cx.update(|cx| bounds(cx));
	cx.update(|cx| frame.read(cx).view_state().pane_width(WIDTH_KEY, stops.min, stops.max))
}

/// The sidebar's edge dragged out to its least width and back across its first: the width is held
/// on 296 while the pointer is near it, never changes by more than the pointer's own step twice
/// over (so the pull lets go without a jump), and taps once for each landing on a stop, never while
/// it stays on one.
#[test]
fn the_sidebar_edge_is_pulled_to_its_first_width_and_taps_once_on_each_landing() {
	let (mut cx, window, frame) = sidebar_page();
	let stops = cx.update(|cx| bounds(cx));
	let stop_widths = [stops.initial, stops.min, stops.max];
	let edge = cx.update_window(window, |_, window, _| window.find(ctl("sidebar", "resize")).bounds().center()).unwrap();
	let at = |dx: f32| point(edge.x + px(dx), edge.y);
	let mut shown = vec![drawn_width(&mut cx, window)];
	let before = taps::so_far();
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at(0.), click_count: 1, ..Default::default() }), cx)).unwrap();
	// The drag begins on the first move; the edge is drawn from that move's place on.
	let mut moves: Vec<f32> = vec![3.];
	moves.extend((1..=24).map(|i| 3. - i as f32 * 4.));
	moves.extend((1..=50).map(|i| 3. - 96. + i as f32 * 4.));
	let sent = moves.last().copied().unwrap_or(0.);
	for (step, dx) in moves.into_iter().enumerate() {
		drag_to(&mut cx, window, at(dx));
		shown.push(drawn_width(&mut cx, window));
		if step % 6 == 0 {
			headless::save_picture(&mut cx, window, &format!("sidebar-drag-{step:02}"));
		}
	}
	let_go(&mut cx, window, at(sent));
	let landings = shown.windows(2).filter(|pair| pair[0] != pair[1] && stop_widths.iter().any(|stop| stop.round() == pair[1])).count();
	assert!(landings >= 2, "the drag did not land on the least width and cross the first: {shown:?}");
	assert_eq!(taps::so_far() - before, landings, "taps did not match landings on a stop: {shown:?}");
	let first = stops.initial.round();
	assert!(shown.windows(3).any(|run| run.iter().all(|width| *width == first)), "the edge was never held on its first width: {shown:?}");
	assert!(shown.windows(2).all(|pair| (pair[1] - pair[0]).abs() <= 8.5), "the width jumped by more than the pull allows: {shown:?}");
	assert_eq!(saved_width(&mut cx, &frame), shown.last().copied(), "the width let go at was not saved");
}

/// A double-click on the edge glides the width back to 296 on the Zen spring without a jump, taps
/// once as it lands and not before, and saves it.
#[test]
fn a_double_click_on_the_sidebar_edge_glides_it_back_and_taps_as_it_lands() {
	let (mut cx, window, frame) = sidebar_page();
	let first = cx.update(|cx| bounds(cx)).initial.round();
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_sidebar_width(first + 120., cx)));
	settle(&mut cx, window);
	assert_eq!(drawn_width(&mut cx, window), first + 120.);
	let edge = cx.update_window(window, |_, window, _| window.find(ctl("sidebar", "resize")).bounds().center()).unwrap();
	let before = taps::so_far();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: edge, click_count: 2, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: edge, click_count: 2, ..Default::default() }), cx);
	})
	.unwrap();
	assert_eq!(saved_width(&mut cx, &frame), Some(first), "the width was not saved as the glide began");
	let mut widths = vec![first + 120.];
	let mut tapped_at = None;
	for frame_no in 0..120 {
		step_frame(&mut cx, window);
		widths.push(drawn_width(&mut cx, window));
		if frame_no % 6 == 0 && frame_no < 48 {
			headless::save_picture(&mut cx, window, &format!("sidebar-glide-{frame_no:02}"));
		}
		if tapped_at.is_none() && taps::so_far() > before {
			tapped_at = Some(frame_no);
		}
	}
	assert_eq!(*widths.last().unwrap(), first, "the width did not come back to 296");
	assert!(widths.windows(2).all(|pair| pair[1] <= pair[0]), "the width went both ways: {widths:?}");
	assert!(widths.windows(2).all(|pair| pair[0] - pair[1] <= 120. * 0.07), "the width jumped more than the spring allows in a frame: {widths:?}");
	assert!(widths.iter().filter(|width| **width != first && **width != first + 120.).count() >= 10, "the width did not glide: {widths:?}");
	assert_eq!(taps::so_far() - before, 1, "the glide did not tap exactly once");
	assert!(tapped_at.is_some_and(|frame_no| widths[frame_no + 1] <= first + 1.), "the tap came before the width landed: {widths:?}");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the edge at rest asked for frames");
	// Already at its first width, a double-click moves nothing and taps nothing.
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: edge, click_count: 2, ..Default::default() }), cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: edge, click_count: 2, ..Default::default() }), cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(taps::so_far() - before, 1, "a double-click at the first width tapped");
}

/// Under Reduce Motion the double-click is there at once, with its one tap.
#[test]
fn under_reduce_motion_a_double_click_on_the_sidebar_edge_is_there_at_once() {
	let (mut cx, window, frame) = sidebar_page();
	cx.update(|cx| cx.set_reduce_motion(true));
	let first = cx.update(|cx| bounds(cx)).initial.round();
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_sidebar_width(first + 120., cx)));
	settle(&mut cx, window);
	let edge = cx.update_window(window, |_, window, _| window.find(ctl("sidebar", "resize")).bounds().center()).unwrap();
	let before = taps::so_far();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: edge, click_count: 2, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: edge, click_count: 2, ..Default::default() }), cx);
	})
	.unwrap();
	step_frame(&mut cx, window);
	assert_eq!(drawn_width(&mut cx, window), first);
	assert_eq!(taps::so_far() - before, 1);
}

/// A drag that starts a few points from the first width, as a width let go in the pull's release
/// leaves it, starts from where the pointer is: no jump toward 296, and no tap.
#[test]
fn a_sidebar_drag_that_starts_near_the_first_width_does_not_jump_or_tap() {
	let (mut cx, window, frame) = sidebar_page();
	let first = cx.update(|cx| bounds(cx)).initial.round();
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_sidebar_width(first + 4., cx)));
	settle(&mut cx, window);
	let edge = cx.update_window(window, |_, window, _| window.find(ctl("sidebar", "resize")).bounds().center()).unwrap();
	let before = taps::so_far();
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: edge, click_count: 1, ..Default::default() }), cx)).unwrap();
	let mut widths = vec![drawn_width(&mut cx, window)];
	for dx in [3., 4., 5., 6.] {
		drag_to(&mut cx, window, point(edge.x + px(dx), edge.y));
		widths.push(drawn_width(&mut cx, window));
	}
	let_go(&mut cx, window, point(edge.x + px(6.), edge.y));
	assert_eq!(widths[..2], [first + 4., first + 4.], "the drag moved the edge before the pointer did: {widths:?}");
	assert!(widths.windows(2).all(|pair| (0. ..=2.).contains(&(pair[1] - pair[0]))), "the width jumped or went against the pointer: {widths:?}");
	assert_eq!(taps::so_far(), before, "the drag tapped: {widths:?}");
}

/// A drag that takes the edge while a double-click's glide runs keeps the width drawn at that
/// moment, never the width before the glide or the glide's end.
#[test]
fn a_sidebar_drag_takes_the_edge_where_a_glide_has_drawn_it() {
	let (mut cx, window, frame) = sidebar_page();
	let first = cx.update(|cx| bounds(cx)).initial.round();
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_sidebar_width(first + 120., cx)));
	settle(&mut cx, window);
	let edge = cx.update_window(window, |_, window, _| window.find(ctl("sidebar", "resize")).bounds().center()).unwrap();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: edge, click_count: 2, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: edge, click_count: 2, ..Default::default() }), cx);
	})
	.unwrap();
	for _ in 0..8 {
		step_frame(&mut cx, window);
	}
	let drawn = drawn_width(&mut cx, window);
	assert!(drawn > first + 20. && drawn < first + 120., "the glide was not on its way: {drawn}");
	let edge = cx.update_window(window, |_, window, _| window.find(ctl("sidebar", "resize")).bounds().center()).unwrap();
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: edge, click_count: 1, ..Default::default() }), cx)).unwrap();
	for _ in 0..2 {
		cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: point(edge.x + px(3.), edge.y), pressed_button: Some(MouseButton::Left), ..Default::default() }), cx)).unwrap();
	}
	// The glide, were it still running, would carry the edge on over these frames.
	for _ in 0..8 {
		step_frame(&mut cx, window);
	}
	let held = drawn_width(&mut cx, window);
	assert!((held - drawn).abs() <= 8., "the drag took the edge at {held}, not where it was drawn, {drawn}");
	let_go(&mut cx, window, point(edge.x + px(3.), edge.y));
}

/// An arrow key pressed while a double-click's glide runs takes the edge where the glide has drawn
/// it and moves it from there: the width never goes back to the glide's end, and does not jump
/// when the glide would have landed.
#[test]
fn a_key_on_the_sidebar_edge_during_a_glide_takes_the_edge_where_it_is_drawn() {
	let (mut cx, window, frame) = sidebar_page();
	let first = cx.update(|cx| bounds(cx)).initial.round();
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_sidebar_width(first + 120., cx)));
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.take_keys(window, cx))).unwrap();
	tab_to(&mut cx, window, &ctl("sidebar", "resize"));
	let edge = cx.update_window(window, |_, window, _| window.find(ctl("sidebar", "resize")).bounds().center()).unwrap();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: edge, click_count: 2, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: edge, click_count: 2, ..Default::default() }), cx);
	})
	.unwrap();
	for _ in 0..8 {
		step_frame(&mut cx, window);
	}
	let drawn = drawn_width(&mut cx, window);
	assert!(drawn > first + 20. && drawn < first + 120., "the glide was not on its way: {drawn}");
	cx.update_window(window, |_, window, cx| window.press("right", cx)).unwrap();
	step_frame(&mut cx, window);
	let keyed = drawn_width(&mut cx, window);
	assert!((keyed - (drawn + 16.)).abs() <= 8., "the key did not move the edge on from {drawn}: {keyed}");
	for _ in 0..60 {
		step_frame(&mut cx, window);
	}
	assert_eq!(drawn_width(&mut cx, window), keyed, "the width moved again after the key, as the glide landed");
}
