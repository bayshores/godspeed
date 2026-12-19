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
