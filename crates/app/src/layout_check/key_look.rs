//! A key's glass is lit from above (`docs/ui-rules.md`, Shape): its fill lighter at its top than at
//! its bottom and a clear rim along its top edge, at rest, under the pointer and held, for a plain
//! key and a red danger key alike and over a dark or a bright ground, and a segmented pick's picked
//! part is the same glass. Filmed at 120 frames a second, the pointer's white and the press come in
//! one small step a frame, one way, while the key keeps its place, its size and its light.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, Context, HeadlessAppContext, MouseButton, Pixels, Render, Window, div, point, px, size};
use image::RgbaImage;

use super::hover_contrast::{hover_at, press_at, release_at};
use crate::headless::{self, Picture};
use crate::kit::choice::{ChoiceOption, segmented};
use crate::kit::glass::take_painted;
use crate::kit::{ctl, keys};
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;
use crate::look::tokens::hex;

/// An even fog gray under the keys, so every tone measured is the glass's own.
const GROUND: u32 = 0x3b4350;
/// A bright picture's ground, lighter than the danger key's red, which more red would darken.
const BRIGHT: u32 = 0xc9c2b0;
/// One frame at 120 frames a second.
const FRAME: Duration = Duration::from_micros(8_333);
/// Inside the key, past its corner's curve and before its words, in points from its left.
const SIDE: f32 = 13.;
/// Under the rim at the top and above it at the foot, in points.
const INSET: f32 = 2.5;

struct Keys;

impl Render for Keys {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let options = ["Short", "Longer"].map(|label| ChoiceOption { id: label.to_lowercase().into(), label: label.into() }).into();
		let pick = segmented("probe-pick", "probe", options, 1, Rc::new(|_, _, _| {}), window, cx);
		let row = |ground: u32| div().bg(hex(ground)).p(px(24.)).flex().gap(px(24.)).items_start();
		let dark = row(GROUND).child(keys::plain("probe", "key", "Pressable", cx)).child(keys::danger("probe", "danger", "Delete", cx)).child(pick);
		let bright = row(BRIGHT).child(keys::plain("probe", "key-bright", "Pressable", cx)).child(keys::danger("probe", "danger-bright", "Delete", cx));
		div().size_full().flex().flex_col().child(dark).child(bright)
	}
}

fn opened() -> (HeadlessAppContext, AnyWindowHandle) {
	let mut cx = headless::context();
	let (window, _) = headless::open(&mut cx, size(px(560.), px(200.)), |_, cx| cx.new(|_| Keys));
	draw(&mut cx, window, Duration::from_millis(400));
	(cx, window)
}

fn bounds(cx: &mut HeadlessAppContext, window: AnyWindowHandle, thing: &str) -> Bounds<Pixels> {
	cx.update_window(window, |_, window, _| window.find(ctl("probe", thing)).bounds()).unwrap()
}

fn draw(cx: &mut HeadlessAppContext, window: AnyWindowHandle, for_: Duration) {
	cx.background_executor.advance_clock(for_);
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
}

/// The sum of the three channels at `(x, y)` in points.
fn tone(picture: &Picture, x: f32, y: f32) -> i32 {
	let pixel = picture.image.get_pixel((x * picture.scale) as u32, (y * picture.scale) as u32);
	pixel.0[..3].iter().map(|&level| i32::from(level)).sum()
}

/// How the key reads in `picture`: its fill near its top, near its bottom, and its rim on its top
/// edge.
struct Lit {
	top: i32,
	bottom: i32,
	rim: i32,
}

fn lit(picture: &Picture, key: Bounds<Pixels>) -> Lit {
	let (left, top, bottom) = (f32::from(key.left()), f32::from(key.top()), f32::from(key.bottom()));
	let middle = f32::from(key.center().x);
	Lit { top: tone(picture, left + SIDE, top + INSET), bottom: tone(picture, left + SIDE, bottom - INSET), rim: tone(picture, middle, top + 0.5) }
}

/// Lit from above on the dark ground: the top of the fill clearly lighter than its bottom, and the
/// rim on the top edge clearly lighter than the fill under it. Both in the sum of three 0 to 255
/// channels.
fn assert_lit(look: &Lit, when: &str) {
	assert_lit_by(look, 24, when);
	assert!(look.rim - look.top >= 85, "{when}: the top edge does not read as lit ({} on the rim, {} under it)", look.rim, look.top);
}

/// The top of the fill lighter than its bottom by at least `least`.
fn assert_lit_by(look: &Lit, least: i32, when: &str) {
	assert!(look.top - look.bottom >= least, "{when}: the fill is not lit from above ({} at the top, {} at the bottom)", look.top, look.bottom);
}

#[test]
fn a_key_and_a_danger_key_are_lit_from_above_with_a_clear_top_edge_at_rest_under_the_pointer_and_held() {
	let (mut cx, window) = opened();
	for thing in ["key", "danger"] {
		let key = bounds(&mut cx, window, thing);
		let rest = lit(&headless::capture(&mut cx, window), key);
		assert_lit(&rest, &format!("{thing} at rest"));
		hover_at(&mut cx, window, key.center());
		let over = lit(&headless::capture(&mut cx, window), key);
		assert_lit(&over, &format!("{thing} under the pointer"));
		assert!(over.top > rest.top && over.rim > rest.rim, "{thing}: the pointer lifts the fill and the rim");
		press_at(&mut cx, window, key.center());
		let held = lit(&headless::capture(&mut cx, window), key);
		assert_lit(&held, &format!("{thing} held"));
		assert!(held.top > over.top, "{thing}: a press adds white over the pointer's");
		release_at(&mut cx, window, key.center());
	}
}

#[test]
fn a_key_and_a_danger_key_are_lit_from_above_over_a_bright_ground_too() {
	let (mut cx, window) = opened();
	for thing in ["key-bright", "danger-bright"] {
		let key = bounds(&mut cx, window, thing);
		assert_lit_by(&lit(&headless::capture(&mut cx, window), key), 8, &format!("{thing} at rest"));
		hover_at(&mut cx, window, key.center());
		assert_lit_by(&lit(&headless::capture(&mut cx, window), key), 8, &format!("{thing} under the pointer"));
	}
}

#[test]
fn a_segmented_picks_picked_part_is_a_keys_glass() {
	let (mut cx, window) = opened();
	take_painted();
	draw(&mut cx, window, FRAME);
	let painted = take_painted();
	let picked = cx.update_window(window, |_, window, _| window.find(ctl("probe", "longer")).bounds()).unwrap();
	let (tile, fill) = cx.update(|cx| (cx.look().tokens.glass.tile, cx.look().tokens.choice.picked));
	// The picked option's own key draws no glass of its own, so the one with a fill there is the pick's.
	let under = painted.iter().find(|(bounds, glass)| glass.fill.a > 0. && (bounds.left() - picked.left()).abs() < px(0.5) && (bounds.size.width - picked.size.width).abs() < px(0.5));
	let (_, glass): &(Bounds<Pixels>, Glass) = under.expect("the picked part is painted as glass under the picked option");
	assert_eq!((glass.fill, glass.light, glass.rim), (fill, tile.light, tile.rim), "the picked part wears the pick's white in a key's light and rim");
}

/// Films `frames` frames of the key from the moment `act` happens, at 120 a second: each frame's
/// look and the key's drawn left edge, with the strip kept as `<name>.png` for a person to look at.
fn film(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: Bounds<Pixels>, name: &str, frames: usize, act: impl FnOnce(&mut HeadlessAppContext)) -> Vec<(Lit, u32)> {
	let pad = 6.;
	let crop = Bounds::new(point(key.left() - px(pad), key.top() - px(pad)), size(key.size.width + px(2. * pad), key.size.height + px(2. * pad)));
	act(cx);
	let mut seen = Vec::new();
	let mut strip: Option<RgbaImage> = None;
	for at in 0..frames {
		draw(cx, window, FRAME);
		let picture = headless::capture(cx, window);
		let edge = drawn_left_edge(&picture, key);
		seen.push((lit(&picture, key), edge));
		let to = |at: Pixels| (f32::from(at) * picture.scale) as u32;
		let (w, h) = (to(crop.size.width), to(crop.size.height));
		let frame = image::imageops::crop_imm(&picture.image, to(crop.left()), to(crop.top()), w, h).to_image();
		let strip = strip.get_or_insert_with(|| RgbaImage::new(w * frames as u32, h));
		image::imageops::replace(strip, &frame, i64::from(w * at as u32), 0);
	}
	if let Some(strip) = strip {
		headless::keep(&strip, name);
	}
	seen
}

/// The first column, in device pixels, along the key's middle row whose tone stands off the ground:
/// where the drawn key starts, which a press moves in as it squeezes the key.
fn drawn_left_edge(picture: &Picture, key: Bounds<Pixels>) -> u32 {
	let y = (f32::from(key.center().y) * picture.scale) as u32;
	let ground = picture.image.get_pixel(((f32::from(key.left()) - 6.) * picture.scale) as u32, y).0;
	let from = ((f32::from(key.left()) - 4.) * picture.scale) as u32;
	(from..picture.image.width()).find(|&x| picture.image.get_pixel(x, y).0[..3].iter().zip(&ground[..3]).any(|(a, b)| a.abs_diff(*b) > 6)).unwrap_or(from)
}

/// One way, in small steps: no frame moves more than `most` of the whole change, and none goes back.
fn assert_smooth(name: &str, values: &[i32], most: f32) {
	let whole = (values[values.len() - 1] - values[0]).abs().max(1) as f32;
	let rising = values[values.len() - 1] >= values[0];
	for pair in values.windows(2) {
		let step = pair[1] - pair[0];
		assert!(if rising { step >= -1 } else { step <= 1 }, "{name} turns back: {values:?}");
		assert!(step.abs() as f32 <= most * whole + 1., "{name} jumps {step} of {whole} in one frame: {values:?}");
	}
}

#[test]
fn a_keys_hover_and_press_move_a_small_step_each_frame_at_120_a_second() {
	let (mut cx, window) = opened();
	let (key, danger) = (bounds(&mut cx, window, "key"), bounds(&mut cx, window, "danger"));
	let hover = film(&mut cx, window, key, "key-look-hover-120fps", 16, |cx| hover_at_once(cx, window, key));
	let press = film(&mut cx, window, key, "key-look-press-120fps", 16, |cx| down_at_once(cx, window, key));
	let back = film(&mut cx, window, key, "key-look-release-120fps", 16, |cx| up_at_once(cx, window, key));
	// A red key's light must not turn as the pointer's white comes over it.
	let danger_hover = film(&mut cx, window, danger, "key-look-danger-hover-120fps", 16, |cx| hover_at_once(cx, window, danger));
	for (name, frames) in [("hover", &hover), ("press", &press), ("release", &back), ("the danger key's hover", &danger_hover)] {
		for (at, (look, _)) in frames.iter().enumerate() {
			assert_lit(look, &format!("{name}, frame {at}"));
		}
		let tops: Vec<i32> = frames.iter().map(|(look, _)| look.top).collect();
		let rims: Vec<i32> = frames.iter().map(|(look, _)| look.rim).collect();
		assert_smooth(&format!("{name}'s fill"), &tops, 0.3);
		assert_smooth(&format!("{name}'s rim"), &rims, 0.3);
		let edges: Vec<i32> = frames.iter().map(|(_, edge)| *edge as i32).collect();
		let squeeze = edges.iter().max().unwrap() - edges.iter().min().unwrap();
		assert!(squeeze <= 2, "{name}: the key's drawn edge moves {squeeze} device pixels, more than the press's squeeze: {edges:?}");
	}
	assert_eq!(bounds(&mut cx, window, "key"), key, "the key keeps its place and size");
}

fn hover_at_once(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: Bounds<Pixels>) {
	cx.update_window(window, |_, window, cx| window.pointer_move(key.center(), None, cx)).unwrap();
}

fn down_at_once(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: Bounds<Pixels>) {
	cx.update_window(window, |_, window, cx| window.pointer_down(key.center(), MouseButton::Left, cx)).unwrap();
}

fn up_at_once(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: Bounds<Pixels>) {
	cx.update_window(window, |_, window, cx| window.pointer_up(key.center(), MouseButton::Left, cx)).unwrap();
}

/// Along the middle row of `part`, from four points before its left to `EDGE_ROOM` inside it: the
/// first column whose tone stands off the ground, and how many edges rise there, each run of
/// columns lighter than the one before by more than a few levels one edge.
fn left_edges(picture: &Picture, part: Bounds<Pixels>) -> (u32, usize) {
	let y = (f32::from(part.center().y) * picture.scale) as u32;
	let from = ((f32::from(part.left()) - 4.) * picture.scale) as u32;
	let to = ((f32::from(part.left()) + EDGE_ROOM) * picture.scale) as u32;
	let at = |x: u32| -> i32 { picture.image.get_pixel(x, y).0[..3].iter().map(|&level| i32::from(level)).sum() };
	let ground = at(from);
	let first = (from..to).find(|&x| (at(x) - ground).abs() > 18).unwrap_or(from);
	let (mut edges, mut rising) = (0, false);
	for x in from + 1..to {
		let now = at(x) - at(x - 1) > 18;
		edges += usize::from(now && !rising);
		rising = now;
	}
	(first, edges)
}

/// Inside a tab or a key from its left, past where a press moves its edge and before its words.
const EDGE_ROOM: f32 = 8.;

/// Pressing the open tab squeezes its lit glass and the tab's key as one, so the tab shows one edge
/// on every frame, and a press brings in a wide tab's edge as far as a small key's. Measured on the
/// frames the window asks for.
#[test]
fn a_press_on_the_lit_tab_shows_one_edge_and_moves_it_as_far_as_a_small_keys() {
	use gpui_kit::test::TestQueryExt as _;

	use super::screens_one_window::{PROB, one_window_snapshot};
	use super::screens_tab_row::found;
	use crate::pages::{Place, SpacePage};

	let now = gs_base::clock::now_ms();
	let (mut cx, window, _frame) = super::open(1440., move |_| one_window_snapshot(now, 4, false, false), Place::Space { id: PROB.into(), page: SpacePage::Progress });
	super::settle(&mut cx, window);
	let parts = found(&mut cx, window);
	let tiles: Vec<(String, Bounds<Pixels>)> = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.filter_map(|el| match el.path().last() {
					Some(gpui_kit::ElementId::Name(name)) if name.starts_with("tab-tile:") => Some((name.to_string(), el.bounds())),
					_ => None,
				})
				.collect()
		})
		.unwrap();
	let tab = tiles.iter().find(|(name, _)| name.ends_with(PROB)).map(|(_, bounds)| *bounds).unwrap_or_else(|| panic!("no open tab among {tiles:?}"));
	let small = parts
		.iter()
		.filter(|el| el.name.starts_with("ctl:") && f32::from(el.bounds.top()) < 48. && f32::from(el.bounds.size.width) <= 44. && f32::from(el.bounds.size.height) >= 28.)
		.map(|el| el.bounds)
		.next()
		.expect("a small square key in the top bar");
	let mut travels = Vec::new();
	for (name, part) in [("the lit tab", tab), ("a small key", small)] {
		let rest = left_edges(&headless::capture(&mut cx, window), part);
		cx.update_window(window, |_, window, cx| window.pointer_move(part.center(), None, cx)).unwrap();
		super::settle(&mut cx, window);
		cx.update_window(window, |_, window, cx| window.pointer_down(part.center(), MouseButton::Left, cx)).unwrap();
		let mut frames = Vec::new();
		for _ in 0..60 {
			if !super::step_asked(&mut cx, window) {
				break;
			}
			frames.push(left_edges(&headless::capture(&mut cx, window), part));
		}
		assert!(!frames.is_empty(), "pressing {name} asked no frames");
		for (at, (_, edges)) in frames.iter().enumerate() {
			assert!(*edges <= rest.1.max(1), "{name}, frame {at} of the press: {edges} edges rise at its left, {} at rest: {frames:?}", rest.1);
		}
		travels.push((name, frames[frames.len() - 1].0.abs_diff(rest.0)));
		cx.update_window(window, |_, window, cx| window.pointer_up(part.center(), MouseButton::Left, cx)).unwrap();
		cx.update_window(window, |_, window, cx| window.pointer_move(point(px(700.), px(600.)), None, cx)).unwrap();
		super::settle(&mut cx, window);
	}
	let (wide, small) = (travels[0].1, travels[1].1);
	assert!(wide >= 1 && small >= 1 && wide.abs_diff(small) <= 1, "a full press moves the lit tab's edge {wide} device pixels and a small key's {small}: {travels:?}");
}

/// Pressing a segmented pick's picked key squeezes its lit glass and the key as one, so the part
/// shows one edge on every frame and a press brings its edge in as far as a small key's. Measured
/// on the frames the window asks for.
#[test]
fn a_press_on_a_segmented_pick_moves_the_picked_glass_in_as_far_as_a_small_keys_and_shows_one_edge() {
	let (mut cx, window) = opened();
	let mut travels = Vec::new();
	for (name, thing) in [("the picked key", "longer"), ("a small key", "key")] {
		let part = bounds(&mut cx, window, thing);
		let rest = left_edges(&headless::capture(&mut cx, window), part);
		hover_at(&mut cx, window, part.center());
		super::settle(&mut cx, window);
		cx.update_window(window, |_, window, cx| window.pointer_down(part.center(), MouseButton::Left, cx)).unwrap();
		let mut frames = Vec::new();
		for _ in 0..60 {
			if !super::step_asked(&mut cx, window) {
				break;
			}
			frames.push(left_edges(&headless::capture(&mut cx, window), part));
		}
		assert!(!frames.is_empty(), "pressing {name} asked no frames");
		headless::keep(&headless::capture(&mut cx, window).image, &format!("seg-press-{thing}"));
		for (at, (_, edges)) in frames.iter().enumerate() {
			assert!(*edges <= rest.1.max(1), "{name}, frame {at} of the press: {edges} edges rise at its left, {} at rest: {frames:?}", rest.1);
		}
		travels.push((name, frames[frames.len() - 1].0.abs_diff(rest.0)));
		cx.update_window(window, |_, window, cx| window.pointer_up(part.center(), MouseButton::Left, cx)).unwrap();
		hover_at(&mut cx, window, point(px(500.), px(180.)));
		super::settle(&mut cx, window);
	}
	let (picked, small) = (travels[0].1, travels[1].1);
	assert!(picked >= 1 && small >= 1 && picked.abs_diff(small) <= 1, "a full press moves the picked glass's edge {picked} device pixels and a small key's {small}: {travels:?}");
}

/// The blocks of a bright busy picture as the window shows them at the least darkness: its yellow,
/// its teal and its white, softened and under 8% black.
const PICTURE_BLOCKS: [u32; 3] = [0x7f7210, 0x2a7f7c, 0x828282];

/// A plain key on each block of a bright picture, one on a panel, one that draws no glass, and one
/// just below a panel scrolled almost out of its box.
struct OnPicture;

impl Render for OnPicture {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		crate::kit::glass::new_frame();
		let block = |at: usize, color: u32| div().bg(hex(color)).p(px(24.)).child(keys::plain("probe", &format!("on-{at}"), "Pressable", cx));
		let panel = cx.look().tokens.glass.panel;
		let on_panel = div().relative().p(px(16.)).child(crate::kit::glass::backdrop(panel)).child(keys::plain("probe", "on-panel", "Pressable", cx));
		div()
			.size_full()
			.flex()
			.children(PICTURE_BLOCKS.iter().enumerate().map(|(at, &color)| block(at, color)))
			.child(div().bg(hex(PICTURE_BLOCKS[0])).p(px(8.)).child(on_panel))
			.child(div().bg(hex(PICTURE_BLOCKS[2])).p(px(24.)).child(keys::plain("probe", "on-slid", "Pressable", cx).slid(true)))
			.child(div().bg(hex(PICTURE_BLOCKS[2])).p(px(24.)).child(div().flex().flex_col().child(div().h(px(8.)).overflow_hidden().child(div().relative().h(px(96.)).w(px(120.)).child(crate::kit::glass::backdrop(panel)))).child(keys::plain("probe", "under-hidden", "Pressable", cx))))
	}
}

/// The pixel at `(x, y)` in points.
fn pixel(picture: &Picture, x: f32, y: f32) -> [i32; 3] {
	let pixel = picture.image.get_pixel((x * picture.scale) as u32, (y * picture.scale) as u32).0;
	[0, 1, 2].map(|channel| i32::from(pixel[channel]))
}

/// How steeply a key's light falls from near its top to near its foot, against the room its face
/// leaves below white: the light from above adds and takes white, so this is the same on any
/// ground for the same light.
fn light_fall(picture: &Picture, key: Bounds<Pixels>) -> f64 {
	let x = f32::from(key.left()) + SIDE;
	let (top, foot, middle) = (pixel(picture, x, f32::from(key.top()) + 4.), pixel(picture, x, f32::from(key.bottom()) - 4.), pixel(picture, x, f32::from(key.center().y)));
	f64::from((0..3).map(|channel| top[channel] - foot[channel]).sum::<i32>()) / f64::from((0..3).map(|channel| 255 - middle[channel]).sum::<i32>())
}

/// Over the learner's picture at the least darkness, a key holds the picture's colors back: the
/// same key over its yellow, teal and white blocks differs by at most half as much as the blocks
/// do, its face stands off each block, and it is no lighter than its glass without the frost, so
/// its words keep their floor. Its light from above falls from its top to its foot as it does
/// with no frost. On a panel it holds the colors back as much. A key that draws no glass of its own
/// takes no frost, and a panel's part hidden out of its box lies under no key.
#[test]
fn a_key_over_a_bright_picture_holds_its_colors_back_and_keeps_its_edge() {
	use std::sync::Arc;

	use gpui_kit::RenderImage;
	use gs_core::records::settings_look::{DARKNESS_LEAST, DARKNESS_START};

	use crate::look::derive_theme::luminance;
	use crate::look::ground::Backdrop;

	let mut cx = headless::context();
	let picture = Backdrop::Picture(Arc::new(RenderImage::new([image::Frame::new(RgbaImage::new(1, 1))])));
	cx.update(|cx| crate::look::show_backdrop(picture.clone(), DARKNESS_LEAST as f32, false, cx));
	let (window, _) = headless::open(&mut cx, size(px(960.), px(120.)), |_, cx| cx.new(|_| OnPicture));
	draw(&mut cx, window, Duration::from_millis(400));
	let drawn = headless::capture(&mut cx, window);
	let at = |x: f32, y: f32| pixel(&drawn, x, y);
	let lum = |color: [i32; 3]| luminance(color.map(|level| f64::from(level) / 255.));
	let (mut faces, mut grounds) = (Vec::new(), Vec::new());
	for (block, &color) in PICTURE_BLOCKS.iter().enumerate() {
		let key = bounds(&mut cx, window, &format!("on-{block}"));
		let (left, middle) = (f32::from(key.left()), f32::from(key.center().y));
		let (face, ground) = (at(left + SIDE, middle), at(left - 6., middle));
		let edge = (0..3).map(|channel| (face[channel] - ground[channel]).abs()).max().unwrap_or(0);
		assert!(edge >= 10, "over the block {color:06x} the key's face {face:?} stands only {edge} levels off the block {ground:?}");
		let plain = ground.map(|level| (f64::from(level) * 0.93 + 255. * 0.07).round() as i32);
		assert!(lum(face) <= lum(plain) + 0.005, "over the block {color:06x} the key's face {face:?} is lighter than its glass without the frost, {plain:?}");
		faces.push(face);
		grounds.push(ground);
	}
	// A panel's dark glass lets the picture through, so a key on it holds the picture's colors back
	// as much as a key beside it on the same block, and its frost, seen through the panel, makes it
	// no lighter than its glass without the frost.
	let key = bounds(&mut cx, window, "on-panel");
	let (left, middle) = (f32::from(key.left()), f32::from(key.center().y));
	let (face, ground) = (at(left + SIDE, middle), at(left - 6., middle));
	let passed = |face: [i32; 3], ground: [i32; 3]| f64::from(face[0] - face[2]) / f64::from(ground[0] - ground[2]);
	let beside = passed(faces[0], grounds[0]);
	assert!((passed(face, ground) - beside).abs() <= 0.08, "on a panel the key's face {face:?} passes on {:.2} of the panel's yellow {ground:?}, the key beside it {beside:.2}", passed(face, ground));
	let plain = ground.map(|level| (f64::from(level) * 0.93 + 255. * 0.07).round() as i32);
	assert!(lum(face) <= lum(plain) + 0.005, "on a panel the key's face {face:?} is lighter than its glass without the frost, {plain:?}");
	// A picked key whose fill a sliding fill draws, as the open tab on its lit glass, draws no glass
	// of its own, so no frost either.
	let key = bounds(&mut cx, window, "on-slid");
	let (face, ground) = (at(f32::from(key.left()) + SIDE, f32::from(key.center().y)), at(f32::from(key.left()) - 6., f32::from(key.center().y)));
	assert!((0..3).all(|channel| (face[channel] - ground[channel]).abs() <= 3), "a slid key's face {face:?} is not the ground {ground:?} it draws nothing over");
	// A panel scrolled almost out of its box holds back only the part it shows, so the key just
	// below that part stands on the picture, frosted as the key beside it on the same block.
	let key = bounds(&mut cx, window, "under-hidden");
	let face = at(f32::from(key.left()) + SIDE, f32::from(key.center().y));
	assert!((0..3).all(|channel| (face[channel] - faces[2][channel]).abs() <= 3), "below a panel's hidden part the key's face {face:?} is not frosted as the key beside it on the same block, {:?}", faces[2]);
	// The frost lies under the key's own lit fill, so its light falls as steeply as with no frost,
	// at the start darkness, over the same blocks.
	let frosted: Vec<f64> = (0..PICTURE_BLOCKS.len()).map(|block| light_fall(&drawn, bounds(&mut cx, window, &format!("on-{block}")))).collect();
	cx.update(|cx| crate::look::show_backdrop(picture, DARKNESS_START as f32, false, cx));
	draw(&mut cx, window, Duration::from_millis(400));
	let plain = headless::capture(&mut cx, window);
	for (block, &color) in PICTURE_BLOCKS.iter().enumerate() {
		let unfrosted = light_fall(&plain, bounds(&mut cx, window, &format!("on-{block}")));
		assert!((frosted[block] / unfrosted - 1.).abs() <= 0.25, "over the block {color:06x} the frosted key's light falls {:.3} of its room from top to foot, {unfrosted:.3} with no frost", frosted[block]);
	}
	let spread = |colors: &[[i32; 3]]| (0..3).map(|channel| colors.iter().map(|c| c[channel]).max().unwrap_or(0) - colors.iter().map(|c| c[channel]).min().unwrap_or(0)).max().unwrap_or(0);
	let (faces_spread, grounds_spread) = (spread(&faces), spread(&grounds));
	assert!(faces_spread * 2 <= grounds_spread, "the key's faces {faces:?} differ by {faces_spread} levels over blocks {grounds:?} that differ by {grounds_spread}");
}

/// A plain key over the window's own background, which follows the background's fade as the
/// window's frame does.
struct OnBackground;

impl Render for OnBackground {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		crate::kit::glass::new_frame();
		crate::look::follow_leaving(window, cx);
		div().size_full().relative().child(crate::kit::backdrop::backdrop(px(0.))).child(div().p(px(40.)).child(keys::plain("probe", "on-background", "Pressable", cx)))
	}
}

/// Changing from a plain gray to a picture at the least darkness, a key's frost comes in with the
/// picture as it fades in, never at once: on each frame the share of the picture's color the key
/// holds back is its frost's full share times the share of the picture shown.
#[test]
fn a_keys_frost_follows_the_background_as_it_fades() {
	use std::sync::Arc;

	use gpui_kit::RenderImage;
	use gs_core::records::settings_look::DARKNESS_LEAST;

	use crate::look::ground::{Backdrop, Ground};

	let darkness = DARKNESS_LEAST as f32;
	let mut cx = headless::context();
	cx.update(|cx| crate::look::show_backdrop(Backdrop::Color(hex(0x808080)), darkness, false, cx));
	let (window, _) = headless::open(&mut cx, size(px(320.), px(140.)), |_, cx| cx.new(|_| OnBackground));
	draw(&mut cx, window, Duration::from_millis(400));
	// A bright yellow picture, in the blue, green, red order gpui draws.
	let yellow = RgbaImage::from_fn(32, 32, |_, _| image::Rgba([0, 0xe6, 0xff, 255]));
	let picture = Backdrop::Picture(Arc::new(RenderImage::new([image::Frame::new(yellow)])));
	let full = Ground::of(&picture, darkness).frost();
	cx.update(|cx| crate::look::show_backdrop(picture, darkness, true, cx));
	let key = bounds(&mut cx, window, "on-background");
	let (x, y) = (f32::from(key.left()) + SIDE, f32::from(key.center().y));
	// The key's face passes on a share of its ground's red over blue: its own glass's share, less
	// the frost's.
	let mut frames = Vec::new();
	for _ in 0..120 {
		if !super::step_asked(&mut cx, window) {
			break;
		}
		let drawn = headless::capture(&mut cx, window);
		let shown = cx.update(|cx| cx.look().leaving.as_ref().map_or(1., |leaving| leaving.share));
		let (face, ground) = (pixel(&drawn, x, y), pixel(&drawn, f32::from(key.left()) - 6., y));
		frames.push((shown, face[0] - face[2], ground[0] - ground[2]));
	}
	let &(shown, face, ground) = frames.last().expect("the fade asked for frames");
	assert!(shown >= 1. && ground > 100, "the fade did not end on the picture: {frames:?}");
	let glass = f64::from(face) / f64::from(ground) / f64::from(1. - full);
	let colored: Vec<_> = frames.iter().filter(|(_, _, ground)| *ground >= 24).collect();
	assert!(colored.len() >= 10, "too few frames show the picture's color to judge the frost: {frames:?}");
	for &&(shown, face, ground) in &colored {
		let frost = 1. - f64::from(face) / f64::from(ground) / glass;
		let due = f64::from(full * shown);
		assert!((frost - due).abs() <= 0.1, "with {shown:.2} of the picture shown the key holds back {frost:.2} of its color, not {due:.2}: {frames:?}");
	}
}
