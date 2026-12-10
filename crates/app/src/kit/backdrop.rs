//! The window's own background: the fog picture, the dark layer over it and the open space's tint.
//! It is painted once behind the whole window, and again inside a part that opens over words, lined
//! up with the window, so nothing beneath that part shows through it.

use std::sync::{Arc, LazyLock};

use gpui_kit::prelude::*;
use gpui_kit::{App, BorderStyle, Bounds, Corners, Hsla, Pixels, RenderImage, Window, canvas, point, px, quad, size, transparent_black};
use image::{Frame, RgbaImage};

use crate::look::ActiveLook as _;
use crate::look::tint::{self, DARK_LAYER};

/// The fog, already gray: the tint alone decides the window's color. A soft picture keeps its look
/// at 1920 pixels wide once dark and tinted, at a small part of the original's size.
const FOG_JPEG: &[u8] = include_bytes!("../../assets/fog.jpg");

static FOG: LazyLock<Option<Arc<RenderImage>>> = LazyLock::new(|| match decode(FOG_JPEG) {
	Ok(fog) => Some(fog),
	Err(err) => {
		eprintln!("[backdrop] the fog picture did not decode, so the window shows the dark layer and the tint alone: {err}");
		None
	}
});

/// A gray JPEG as the BGRA picture gpui draws.
fn decode(bytes: &[u8]) -> Result<Arc<RenderImage>, String> {
	let gray = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg).map_err(|err| err.to_string())?.into_luma8();
	let (w, h) = gray.dimensions();
	let bgra = gray.pixels().flat_map(|p| [p.0[0], p.0[0], p.0[0], 255]).collect();
	let picture = RgbaImage::from_raw(w, h, bgra).ok_or("the fog's pixels do not fill its size")?;
	Ok(Arc::new(RenderImage::new([Frame::new(picture)])))
}

/// Where the fog lies when it covers `window`: as small as covers it, centered.
fn cover(window: Bounds<Pixels>, fog: &RenderImage) -> Bounds<Pixels> {
	let natural = fog.size(0);
	let (w, h) = (natural.width.0 as f32, natural.height.0 as f32);
	let (room_w, room_h) = (f32::from(window.size.width), f32::from(window.size.height));
	let scale = (room_w / w).max(room_h / h);
	let (fit_w, fit_h) = (w * scale, h * scale);
	Bounds::new(point(window.origin.x + px((room_w - fit_w) / 2.), window.origin.y + px((room_h - fit_h) / 2.)), size(px(fit_w), px(fit_h)))
}

/// Paints the window's background inside `part` with `radius` corners, lined up with the window.
pub(crate) fn paint(part: Bounds<Pixels>, radius: Pixels, tint: Hsla, window: &mut Window) {
	let corners = Corners::all(radius);
	let whole = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
	if let Some(fog) = FOG.as_ref() {
		// A picture that cannot reach the atlas leaves the dark layer and the tint, which still read.
		if let Err(err) = window.paint_image(part, cover(whole, fog), corners, fog.clone(), 0, false) {
			eprintln!("[backdrop] the fog could not be drawn: {err}");
		}
	}
	for layer in [gpui_kit::black().opacity(DARK_LAYER), tint::layer(tint)] {
		window.paint_quad(quad(part, corners, layer, px(0.), transparent_black(), BorderStyle::Solid));
	}
}

/// The background as an element that fills its parent: the whole window's, or a part's own.
pub(crate) fn backdrop(radius: Pixels, cx: &App) -> impl IntoElement {
	let tint = cx.look().tokens.tint;
	canvas(|_, _, _| {}, move |bounds, _, window, _| paint(bounds, radius, tint, window)).absolute().inset_0()
}

/// How much of the window's background a dialog lays over the page below the top bar: 65%, which
/// draws the page at 35% of itself, since the page's glass lies over that same background.
pub(crate) const RECEDE: f32 = 0.65;

/// The window's background at `opacity` over whatever its parent covers: the page receding behind
/// a dialog, or nearly hidden behind a picture shown full size.
pub(crate) fn veil(opacity: f32) -> impl IntoElement {
	canvas(
		|_, _, _| {},
		move |bounds, _, window, cx| {
			let tint = cx.look().tokens.tint;
			window.with_element_opacity(Some(opacity), |window| paint(bounds, px(0.), tint, window));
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
