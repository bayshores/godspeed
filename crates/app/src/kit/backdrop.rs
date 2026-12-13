//! The window's own background: the fog, the learner's picture, a plain color or nothing (the Mac
//! blurs the desktop behind a see-through window), the darkness over it and, on the fog, the wash
//! of the fog's own color. It is painted once behind the whole window, and again
//! inside a part that opens over words, lined up with the window, so nothing beneath that part
//! shows through it.

use std::path::Path;
use std::sync::{Arc, LazyLock};

use gpui_kit::prelude::*;
use gpui_kit::{App, BorderStyle, Bounds, Corners, Hsla, Pixels, RenderImage, Window, canvas, point, px, quad, size, transparent_black};
use image::{Frame, RgbaImage};

use crate::look::ActiveLook as _;
use crate::look::ground::{Backdrop, Ground};

/// The fog, already gray: its wash alone decides the window's color. A soft picture keeps its look
/// at 1920 pixels wide once dark and washed, at a small part of the original's size.
const FOG_JPEG: &[u8] = include_bytes!("../../assets/fog.jpg");

static FOG: LazyLock<Option<Arc<RenderImage>>> = LazyLock::new(|| match decode(FOG_JPEG) {
	Ok(fog) => Some(fog),
	Err(err) => {
		eprintln!("[backdrop] the fog picture did not decode, so the window shows the darkness and the wash alone: {err}");
		None
	}
});

/// A JPEG as the BGRA picture gpui draws.
pub(crate) fn decode(bytes: &[u8]) -> Result<Arc<RenderImage>, String> {
	let rgb = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg).map_err(|err| err.to_string())?.into_rgb8();
	let (w, h) = rgb.dimensions();
	let bgra = rgb.pixels().flat_map(|p| [p.0[2], p.0[1], p.0[0], 255]).collect();
	let picture = RgbaImage::from_raw(w, h, bgra).ok_or("the picture's pixels do not fill its size")?;
	Ok(Arc::new(RenderImage::new([Frame::new(picture)])))
}

/// The learner's softened picture at `path` (a JPEG the services made), decoded to draw. It reads
/// a file, so it runs off the window's thread.
pub(crate) fn load_picture(path: &Path) -> Result<Arc<RenderImage>, String> {
	let bytes = std::fs::read(path).map_err(|err| format!("could not read {}: {err}", path.display()))?;
	decode(&bytes).map_err(|err| format!("{} did not decode: {err}", path.display()))
}

/// Where a picture lies when it covers `window`: as small as covers it, centered.
fn cover(window: Bounds<Pixels>, picture: &RenderImage) -> Bounds<Pixels> {
	let natural = picture.size(0);
	let (w, h) = (natural.width.0 as f32, natural.height.0 as f32);
	let (room_w, room_h) = (f32::from(window.size.width), f32::from(window.size.height));
	let scale = (room_w / w).max(room_h / h);
	let (fit_w, fit_h) = (w * scale, h * scale);
	Bounds::new(point(window.origin.x + px((room_w - fit_w) / 2.), window.origin.y + px((room_h - fit_h) / 2.)), size(px(fit_w), px(fit_h)))
}

/// The window's background as this frame draws it.
#[derive(Clone)]
pub(crate) struct Drawn {
	backdrop: Backdrop,
	darkness: f32,
	/// The fog's wash, where the background is the fog.
	wash: Option<Hsla>,
	/// Whether this is the window's own background, which alone lets the desktop show through.
	/// A part over words draws the fog in its place, so the page never shows through it.
	window: bool,
}

/// The background the look holds now.
pub(crate) fn drawn(cx: &App) -> Drawn {
	let look = cx.look();
	Drawn { backdrop: look.backdrop.clone(), darkness: look.tokens.ground.darkness, wash: look.tokens.ground.wash(), window: false }
}

/// Paints the window's background inside `part` with `radius` corners, lined up with the window.
pub(crate) fn paint(part: Bounds<Pixels>, radius: Pixels, drawn: &Drawn, window: &mut Window) {
	let whole = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
	#[cfg(all(test, target_os = "macos"))]
	if drawn.window
		&& matches!(drawn.backdrop, Backdrop::SeeThrough)
		&& let Some(desktop) = DESKTOP.get()
	{
		window.paint_quad(quad(part, Corners::all(radius), desktop, px(0.), transparent_black(), BorderStyle::Solid));
	}
	paint_over(part, whole, radius, drawn, window);
}

/// Paints the background inside `part`, its picture laid to cover `room`.
fn paint_over(part: Bounds<Pixels>, room: Bounds<Pixels>, radius: Pixels, drawn: &Drawn, window: &mut Window) {
	let corners = Corners::all(radius);
	let picture = match &drawn.backdrop {
		Backdrop::SeeThrough if drawn.window => None,
		// Contrast on see-through is judged on the fog, so a part over words draws the fog.
		Backdrop::Fog(_) | Backdrop::SeeThrough => FOG.as_ref(),
		Backdrop::Picture(picture) => Some(picture),
		Backdrop::Color(color) => {
			window.paint_quad(quad(part, corners, *color, px(0.), transparent_black(), BorderStyle::Solid));
			None
		}
	};
	if let Some(picture) = picture {
		// A picture that cannot reach the atlas leaves the darkness and the wash, which still read.
		if let Err(err) = window.paint_image(part, cover(room, picture), corners, picture.clone(), 0, false) {
			eprintln!("[backdrop] the background picture could not be drawn: {err}");
		}
	}
	for layer in std::iter::once(gpui_kit::black().opacity(drawn.darkness)).chain(drawn.wash) {
		window.paint_quad(quad(part, corners, layer, px(0.), transparent_black(), BorderStyle::Solid));
	}
}

#[cfg(all(test, target_os = "macos"))]
thread_local! {
	/// A test's stand-in for the desktop a see-through window shows, which a test window lacks:
	/// the looks sweep judges words over the lightest desktop the floors allow.
	pub(crate) static DESKTOP: std::cell::Cell<Option<Hsla>> = const { std::cell::Cell::new(None) };
}

/// The window's own background as an element that fills its parent. While one background fades
/// into another both are drawn, the one that covers the window on top: the old one fading out over
/// the new, or, leaving the see-through window, the new one fading in over the desktop.
pub(crate) fn backdrop(radius: Pixels) -> impl IntoElement {
	canvas(
		|_, _, _| {},
		move |bounds, _, window, cx| {
			let next = Drawn { window: true, ..drawn(cx) };
			let Some(leaving) = cx.look().leaving.clone() else { return paint(bounds, radius, &next, window) };
			let share = leaving.share;
			let last = Drawn { darkness: leaving.ground.darkness, wash: leaving.ground.wash(), backdrop: leaving.backdrop, window: true };
			let (under, over, opacity) = if matches!(last.backdrop, Backdrop::SeeThrough) { (last, next, share) } else { (next, last, 1. - share) };
			paint(bounds, radius, &under, window);
			window.with_element_opacity(Some(opacity), |window| paint(bounds, radius, &over, window));
		},
	)
	.absolute()
	.inset_0()
}

/// What the See-through tile shows in place of the desktop, which a tile cannot show: two soft
/// colors blended across it, as a blurred desktop looks.
const DESKTOP_STAND_IN: [u32; 2] = [0x7f9cc0, 0xc9a58c];

/// A small picture of `backdrop` as the window draws it now, for a tile that offers it: the whole
/// picture fitted to the tile under the darkness, and for the fog under its wash.
pub(crate) fn small(backdrop: Backdrop, radius: Pixels) -> impl IntoElement {
	canvas(
		|_, _, _| {},
		move |bounds, _, window, cx| {
			let look = cx.look();
			let ground = Ground::of(&backdrop, look.tokens.ground.darkness);
			let (darkness, wash) = (ground.darkness, ground.wash());
			// The desktop's stand-in lies under the darkness alone, as the desktop does.
			let stand_in = matches!(backdrop, Backdrop::SeeThrough);
			if stand_in {
				let [from, to] = DESKTOP_STAND_IN.map(|color| Hsla::from(gpui_kit::rgb(color)));
				let blend = gpui_kit::linear_gradient(115., gpui_kit::linear_color_stop(from, 0.), gpui_kit::linear_color_stop(to, 1.));
				window.paint_quad(gpui_kit::fill(bounds, blend).corner_radii(radius));
			}
			paint_over(bounds, bounds, radius, &Drawn { backdrop: backdrop.clone(), darkness, wash, window: stand_in }, window);
		},
	)
	.size_full()
}

/// How much of the window's background a dialog lays over the page below the top bar: 65%, which
/// draws the page at 35% of itself, since the page's glass lies over that same background.
pub(crate) const RECEDE: f32 = 0.65;

/// The window's background at `opacity` over whatever its parent covers: the page receding behind
/// a dialog, nearly hidden behind a picture shown full size, or fully covered (`1.0`) under a
/// rising or falling page sheet.
pub(crate) fn veil(opacity: f32) -> impl IntoElement {
	canvas(
		|_, _, _| {},
		move |bounds, _, window, cx| {
			if opacity <= 0. {
				return;
			}
			let drawn = drawn(cx);
			if opacity >= 1. {
				paint(bounds, px(0.), &drawn, window);
			} else {
				window.with_element_opacity(Some(opacity), |window| paint(bounds, px(0.), &drawn, window));
			}
		},
	)
	.absolute()
	.inset_0()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_fog_decodes_gray_and_covers_a_wide_and_a_tall_window() {
		let fog = decode(FOG_JPEG).expect("the bundled fog decodes");
		let natural = fog.size(0);
		assert_eq!((natural.width.0, natural.height.0), (1920, 1200));
		for (w, h) in [(2200., 900.), (720., 1000.)] {
			let room = Bounds::new(point(px(0.), px(0.)), size(px(w), px(h)));
			let laid = cover(room, &fog);
			assert!(laid.size.width >= room.size.width && laid.size.height >= room.size.height);
			assert!((f32::from(laid.center().x) - w / 2.).abs() < 0.01 && (f32::from(laid.center().y) - h / 2.).abs() < 0.01);
		}
	}
}
