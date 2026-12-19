//! The lesson's document panel edge behaves as the sidebar's does (`kit::pane`): dragged across its
//! first width it is pulled to it, it taps on landing there and at its limits, and a double-click
//! glides it back to its first width, saving that at once.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Point, Pixels, point, px, size};
use gs_base::clock;

use super::lesson_fixture::CHAT_ID;
use super::reach::click_in_sight;
use super::screens_haptics::{drag_to, let_go, press};
use super::screens_lesson_panels::seed_panels;
use super::{HEIGHT, frames_asked_at_rest, open_whole_in, settle, step_frame, tab_to, views};
use crate::derive::lesson_dock::{DOCK_MIN_W, DOCK_WIDTH_KEY, dock_first_width, dock_max_width};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg_fills};
use crate::os::haptic::taps;
use crate::pages::Place;

/// Wide enough that the first width (520) sits between the least (320) and the greatest (700).
const WINDOW_W: f32 = 1700.;

fn first_width() -> f32 {
	dock_first_width(WINDOW_W)
}

/// A chat in no space, so the document panel docks at this width, opened with its saved width at
/// `start`.
fn dock_page(start: f32) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (mut cx, window, frame) = open_whole_in(size(px(WINDOW_W), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = seed_panels(&mut cx, &frame);
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.space = None;
			cx.notify();
		});
		frame.update(cx, |frame, cx| frame.set_pane_width(DOCK_WIDTH_KEY, start, cx));
	});
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("head", "document"));
	settle(&mut cx, window);
	assert_eq!(drawn_width(&mut cx, window), start, "the dock was not drawn at its saved width");
	(cx, window, frame)
}

/// The width the panel is drawn at.
fn drawn_width(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> f32 {
	cx.update_window(window, |_, window, _| f32::from(window.find(reg_fills("lesson:doc-panel", "docked document panel fills the lesson height")).bounds().size.width)).unwrap()
}

fn saved_width(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Option<f32> {
	cx.update(|cx| frame.read(cx).view_state().pane_width(DOCK_WIDTH_KEY, DOCK_MIN_W, dock_max_width(WINDOW_W)))
}

fn edge_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Point<Pixels> {
	cx.update_window(window, |_, window, _| window.find(ctl("doc-panel", "resize")).bounds().center()).unwrap()
}

fn double_click(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, click_count: 2, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, click_count: 2, ..Default::default() }), cx);
	})
	.unwrap();
}

/// The edge dragged right (narrower) to its least width and back left across its first width to its
/// greatest: held on 520 near it, no jump past the pull, and one tap for each landing on a stop.
#[test]
fn the_document_panel_edge_is_pulled_to_its_first_width_and_taps_once_on_each_landing() {
	let (mut cx, window, frame) = dock_page(600.);
	let stop_widths = [first_width(), DOCK_MIN_W, dock_max_width(WINDOW_W)];
	let edge = edge_at(&mut cx, window);
	let at = |dx: f32| point(edge.x + px(dx), edge.y);
	let mut shown = vec![drawn_width(&mut cx, window)];
	let before = taps::so_far();
	press(&mut cx, window, at(0.));
	let mut moves: Vec<f32> = vec![3.];
	moves.extend((1..=75).map(|i| 3. + i as f32 * 4.));
	moves.extend((1..=150).map(|i| 3. + 300. - i as f32 * 4.));
	let sent = moves.last().copied().unwrap_or(0.);
	for (step, dx) in moves.into_iter().enumerate() {
		drag_to(&mut cx, window, at(dx));
		shown.push(drawn_width(&mut cx, window));
		if step % 24 == 0 {
			headless::save_picture(&mut cx, window, &format!("dock-drag-{step:02}"));
		}
	}
	let_go(&mut cx, window, at(sent));
	let landings = shown.windows(2).filter(|pair| pair[0] != pair[1] && stop_widths.contains(&pair[1])).count();
	assert!(landings >= 3, "the drag did not land on the least width, the first and the greatest: {shown:?}");
	assert_eq!(taps::so_far() - before, landings, "taps did not match landings on a stop: {shown:?}");
	assert!(shown.windows(3).any(|run| run.iter().all(|width| *width == first_width())), "the edge was never held on its first width: {shown:?}");
	assert!(shown.windows(2).all(|pair| (pair[1] - pair[0]).abs() <= 8.5), "the width jumped by more than the pull allows: {shown:?}");
	assert_eq!(saved_width(&mut cx, &frame), shown.last().copied(), "the width let go at was not saved");
}

/// A double-click glides the width back to its first on the Zen spring without a jump, taps once as it
/// lands and not before, and saves it as the glide begins.
#[test]
fn a_double_click_on_the_document_panel_edge_glides_it_back_and_taps_as_it_lands() {
	let (mut cx, window, frame) = dock_page(640.);
	let edge = edge_at(&mut cx, window);
	let before = taps::so_far();
	double_click(&mut cx, window, edge);
	assert_eq!(saved_width(&mut cx, &frame), Some(first_width()), "the width was not saved as the glide began");
	let mut widths = vec![640.];
	let mut tapped_at = None;
	for frame_no in 0..120 {
		step_frame(&mut cx, window);
		widths.push(drawn_width(&mut cx, window));
		if frame_no % 6 == 0 && frame_no < 48 {
			headless::save_picture(&mut cx, window, &format!("dock-glide-{frame_no:02}"));
		}
		if tapped_at.is_none() && taps::so_far() > before {
			tapped_at = Some(frame_no);
		}
	}
	assert_eq!(*widths.last().unwrap(), first_width(), "the width did not come back to its first width");
	assert!(widths.windows(2).all(|pair| pair[1] <= pair[0]), "the width went both ways: {widths:?}");
	assert!(widths.windows(2).all(|pair| pair[0] - pair[1] <= 120. * 0.07), "the width jumped more than the spring allows in a frame: {widths:?}");
	assert!(widths.iter().filter(|width| **width != first_width() && **width != 640.).count() >= 10, "the width did not glide: {widths:?}");
	assert_eq!(taps::so_far() - before, 1, "the glide did not tap exactly once");
	assert!(tapped_at.is_some_and(|frame_no| widths[frame_no + 1] <= first_width() + 1.), "the tap came before the width landed: {widths:?}");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the panel at rest asked for frames");
	// Already at its first width, a double-click moves nothing and taps nothing.
	let edge = edge_at(&mut cx, window);
	double_click(&mut cx, window, edge);
	settle(&mut cx, window);
	assert_eq!(taps::so_far() - before, 1, "a double-click at the first width tapped");
}

/// Under Reduce Motion the double-click is there at once, with its one tap.
#[test]
fn under_reduce_motion_a_double_click_on_the_document_panel_edge_is_there_at_once() {
	let (mut cx, window, _frame) = dock_page(640.);
	cx.update(|cx| cx.set_reduce_motion(true));
	let edge = edge_at(&mut cx, window);
	let before = taps::so_far();
	double_click(&mut cx, window, edge);
	step_frame(&mut cx, window);
	assert_eq!(drawn_width(&mut cx, window), first_width());
	assert_eq!(taps::so_far() - before, 1);
}

/// A drag that starts a few points from the first width starts from where the pointer is: no jump
/// toward its first width, and no tap.
#[test]
fn a_document_panel_drag_that_starts_near_the_first_width_does_not_jump_or_tap() {
	let (mut cx, window, _frame) = dock_page(first_width() + 4.);
	let edge = edge_at(&mut cx, window);
	let before = taps::so_far();
	press(&mut cx, window, edge);
	let mut widths = vec![drawn_width(&mut cx, window)];
	// Widening, away from the first width: the pointer moves left.
	for dx in [-3., -4., -5., -6.] {
		drag_to(&mut cx, window, point(edge.x + px(dx), edge.y));
		widths.push(drawn_width(&mut cx, window));
	}
	let_go(&mut cx, window, point(edge.x - px(6.), edge.y));
	assert_eq!(widths[..2], [first_width() + 4., first_width() + 4.], "the drag moved the edge before the pointer did: {widths:?}");
	assert!(widths.windows(2).all(|pair| (0. ..=2.).contains(&(pair[1] - pair[0]))), "the width jumped or went against the pointer: {widths:?}");
	assert_eq!(taps::so_far(), before, "the drag tapped: {widths:?}");
}

/// A drag that takes the edge while a double-click's glide runs keeps the width drawn at that
/// moment, never the width before the glide or the glide's end.
#[test]
fn a_document_panel_drag_takes_the_edge_where_a_glide_has_drawn_it() {
	let (mut cx, window, frame) = dock_page(680.);
	let edge = edge_at(&mut cx, window);
	double_click(&mut cx, window, edge);
	for _ in 0..8 {
		step_frame(&mut cx, window);
	}
	let drawn = drawn_width(&mut cx, window);
	assert!(drawn > first_width() + 20. && drawn < 680., "the glide was not on its way: {drawn}");
	let edge = edge_at(&mut cx, window);
	// Pressed and moved without settling, which would run the glide out.
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: edge, click_count: 1, ..Default::default() }), cx);
		for _ in 0..2 {
			window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: point(edge.x + px(3.), edge.y), pressed_button: Some(MouseButton::Left), ..Default::default() }), cx);
		}
	})
	.unwrap();
	assert_eq!(saved_width(&mut cx, &frame), Some(drawn), "taking the edge did not keep the width as drawn");
	// The glide, were it still running, would carry the edge on over these frames.
	for _ in 0..8 {
		step_frame(&mut cx, window);
	}
	let held = drawn_width(&mut cx, window);
	assert!((held - drawn).abs() <= 1., "the glide carried the edge on after it was taken: {held} against {drawn}");
	let_go(&mut cx, window, point(edge.x + px(3.), edge.y));
}

/// An arrow key pressed while a double-click's glide runs takes the edge where the glide has drawn
/// it and moves it from there, as a drag does.
#[test]
fn a_key_on_the_document_panel_edge_during_a_glide_takes_the_edge_where_it_is_drawn() {
	let (mut cx, window, frame) = dock_page(680.);
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.take_keys(window, cx))).unwrap();
	tab_to(&mut cx, window, &ctl("doc-panel", "resize"));
	let edge = edge_at(&mut cx, window);
	double_click(&mut cx, window, edge);
	for _ in 0..8 {
		step_frame(&mut cx, window);
	}
	let drawn = drawn_width(&mut cx, window);
	assert!(drawn > first_width() + 20. && drawn < 680., "the glide was not on its way: {drawn}");
	// The panel's edge is its left one: Left widens it.
	cx.update_window(window, |_, window, cx| window.press("left", cx)).unwrap();
	step_frame(&mut cx, window);
	let keyed = drawn_width(&mut cx, window);
	assert!((keyed - (drawn + 16.)).abs() <= 8., "the key did not move the edge on from {drawn}: {keyed}");
	for _ in 0..60 {
		step_frame(&mut cx, window);
	}
	assert_eq!(drawn_width(&mut cx, window), keyed, "the width moved again after the key, as the glide landed");
}
