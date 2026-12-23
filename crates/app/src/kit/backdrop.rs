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
use crate::look::ground::{Backdrop, Ground, plate};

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
	/// A part over words draws an even plate in its place, so the page never shows through it.
	window: bool,
}

/// The background the look holds now.
pub(crate) fn drawn(cx: &App) -> Drawn {
	let look = cx.look();
	Drawn { backdrop: look.backdrop.clone(), darkness: look.tokens.ground.darkness, wash: look.tokens.ground.wash(), window: false }
}

impl Drawn {
	/// Whether a part over words draws the even plate in place of this background.
	pub(crate) fn is_plate(&self) -> bool {
		!self.window && matches!(self.backdrop, Backdrop::SeeThrough)
	}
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
	paint_layers(part, room, radius, drawn, (1., drawn.darkness, drawn.wash.map_or(0., |w| w.a)), window);
}

/// Paints the background's base, darkness, and wash layers with `(base_a, dark_a, wash_a)` alphas.
fn paint_layers(part: Bounds<Pixels>, room: Bounds<Pixels>, radius: Pixels, drawn: &Drawn, (base_a, dark_a, wash_a): (f32, f32, f32), window: &mut Window) {
	let corners = Corners::all(radius);
	if base_a > 0. {
		let picture = match &drawn.backdrop {
			Backdrop::Fog(_) => FOG.as_ref(),
			Backdrop::Picture(picture) => Some(picture),
			// The desktop cannot be drawn inside a part over words, and the fog's picture there is
			// a gray box that fades to black: it is an even plate.
			Backdrop::SeeThrough if drawn.is_plate() => {
				window.paint_quad(quad(part, corners, Hsla { a: base_a, ..plate() }, px(0.), transparent_black(), BorderStyle::Solid));
				None
			}
			Backdrop::SeeThrough => None,
			Backdrop::Color(color) => {
				window.paint_quad(quad(part, corners, Hsla { a: base_a, ..*color }, px(0.), transparent_black(), BorderStyle::Solid));
				None
			}
		};
		if let Some(picture) = picture {
			let draw = |window: &mut Window| {
				// A picture that cannot reach the atlas leaves the darkness and the wash, which still read.
				if let Err(err) = window.paint_image(part, cover(room, picture), corners, picture.clone(), 0, false) {
					eprintln!("[backdrop] the background picture could not be drawn: {err}");
				}
			};
			if base_a >= 1. {
				draw(window);
			} else {
				window.with_element_opacity(Some(base_a), draw);
			}
		}
	}
	if dark_a > 0. {
		window.paint_quad(quad(part, corners, gpui_kit::black().opacity(dark_a), px(0.), transparent_black(), BorderStyle::Solid));
	}
	if let Some(wash) = drawn.wash
		&& wash_a > 0.
	{
		window.paint_quad(quad(part, corners, Hsla { a: wash_a, ..wash }, px(0.), transparent_black(), BorderStyle::Solid));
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

/// How dark a full veil sits over a see-through window: dark enough to dim the page behind a
/// dialog or a full-screen picture without painting the fog picture over the blurred desktop.
const SEE_THROUGH_VEIL: f32 = 0.80;

/// Layer alphas `(base, darkness, wash)` that mix the three background layers onto an already
/// painted surface by `opacity`, so bare background pixels stay identical while foreground items
/// recede evenly toward the background.
fn veil_alphas(opacity: f32, darkness: f32, wash: f32) -> (f32, f32, f32) {
	let t = opacity.clamp(0., 1.);
	let d = darkness.clamp(0., 1.);
	let w = wash.clamp(0., 1.);
	let k = (1. - w) * (1. - d);
	let wash_a = t * w;
	let dark_a = if 1. - wash_a > 0. { (t * d * (1. - w)) / (1. - wash_a) } else { 0. };
	let base_denom = (1. - t) + t * k;
	let base_a = if base_denom > 0. { (t * k) / base_denom } else { 0. };
	(base_a, dark_a, wash_a)
}

/// Paints the veil at `opacity` (`0..=1`) inside `part`, aligned to the window.
fn paint_veil(part: Bounds<Pixels>, drawn: &Drawn, opacity: f32, window: &mut Window) {
	let t = opacity.clamp(0., 1.);
	if matches!(drawn.backdrop, Backdrop::SeeThrough) {
		window.paint_quad(quad(part, Corners::all(px(0.)), gpui_kit::black().opacity(t * SEE_THROUGH_VEIL), px(0.), transparent_black(), BorderStyle::Solid));
		return;
	}
	if t >= 1. {
		paint(part, px(0.), drawn, window);
		return;
	}
	let whole = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
	let alphas = veil_alphas(t, drawn.darkness, drawn.wash.map_or(0., |w| w.a));
	paint_layers(part, whole, px(0.), drawn, alphas, window);
}

/// Paints the panel as a part over words shows it, the window's background under `black` as seen,
/// at `opacity` inside `part` with `radius` corners. The panel's black is folded into the darkness
/// and the wash, so the layers mix as one surface without stacking darker during a fade.
pub(crate) fn paint_panel_seen(part: Bounds<Pixels>, radius: Pixels, drawn: &Drawn, black: f32, opacity: f32, window: &mut Window) {
	let whole = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
	let black = black.clamp(0., 1.);
	let washed = drawn.wash.map_or(0., |w| w.a);
	let wash = washed * (1. - black);
	let darkness = if 1. - wash > 0. { 1. - (1. - drawn.darkness) * (1. - washed) * (1. - black) / (1. - wash) } else { 0. };
	paint_layers(part, whole, radius, drawn, veil_alphas(opacity, darkness, wash), window);
}

/// The window's background at `opacity` over whatever its parent covers: the page receding behind
/// a dialog, or nearly hidden behind a picture shown full size.
pub(crate) fn veil(opacity: f32) -> impl IntoElement {
	canvas(
		|_, _, _| {},
		move |bounds, _, window, cx| {
			if opacity <= 0. {
				return;
			}
			let drawn = drawn(cx);
			paint_veil(bounds, &drawn, opacity, window);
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

	#[test]
	fn veil_alphas_leave_bare_background_unchanged_and_recede_foreground_linearly() {
		let over = |src: f32, alpha: f32, dst: f32| src * alpha + dst * (1. - alpha);
		for darkness in [0., 0.35, 0.72, 0.92] {
			for wash_a in [0., 0.18, 0.42] {
				let (base_c, wash_c) = (0.62_f32, 0.28_f32);
				let background = over(wash_c, wash_a, over(0., darkness, base_c));
				for t in [0., 0.25, RECEDE, 0.95, 1.] {
					let (a1, a2, a3) = veil_alphas(t, darkness, wash_a);
					for pixel in [background, 0.95_f32, 0.08_f32] {
						let p1 = over(base_c, a1, pixel);
						let p2 = over(0., a2, p1);
						let got = over(wash_c, a3, p2);
						let expected = pixel * (1. - t) + background * t;
						assert!((got - expected).abs() < 1e-5, "t={t} d={darkness} w={wash_a} pixel={pixel}: got {got}, expected {expected}");
					}
				}
			}
		}
	}
}
