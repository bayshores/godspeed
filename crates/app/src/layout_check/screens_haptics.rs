//! The trackpad's tap on a snap (`os::haptic::snap`, counted in tests): a slider's knob coming
//! onto a marked stop, and a dragged graph cluster let go away from where it began.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Point, Pixels, point, px, size};
use gs_base::clock;
use gs_core::records::settings_look::FOG_COLOR_START;

use super::screens_appearance::show;
use super::screens_graph::large_space_graph_fixture;
use super::screens_settings::prepare_settings;
use super::{HEIGHT, open_in, settle, views};
use crate::kit::reg;
use crate::os::haptic::taps;
use crate::pages::{Place, SpacePage};
use crate::records::settings_page::Background;

const SPACE_ID: &str = "spc_prob";

fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() }), cx)).unwrap();
	settle(cx, window);
}

fn drag_to(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: Some(MouseButton::Left), ..Default::default() }), cx)).unwrap();
	settle(cx, window);
}

fn let_go(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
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
