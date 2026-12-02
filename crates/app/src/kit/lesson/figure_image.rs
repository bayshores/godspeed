//! The pictures behind the lesson's figures: printed pages decoded and drawn in the look's ink,
//! and the teacher's SVG figures recolored and rasterized, each kept in a cache so a frame never
//! decodes again.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use gpui_kit::{App, Global, Hsla, RenderImage, SharedString};
use image::{Frame, RgbaImage};
use resvg::{tiny_skia, usvg};

use crate::derive::lesson_layout::themed_figure;
use crate::look::ActiveLook as _;

/// One color as 0 to 255 for red, green and blue.
pub(super) type Rgb = [u8; 3];

/// The ink and the paper a picture is drawn in; none for the page as printed.
type Ink = Option<(Rgb, Rgb)>;

fn rgb(color: Hsla) -> Rgb {
	let color = color.to_rgb();
	[color.r, color.g, color.b].map(|part| (part.clamp(0., 1.) * 255.).round() as u8)
}

/// The RGBA pixels `pixels` with each one's lightness taken from `ink` (black) to `paper` (white),
/// in the blue, green, red, alpha order gpui draws.
fn ink_in(pixels: &[u8], ink: Rgb, paper: Rgb) -> Vec<u8> {
	pixels
		.as_chunks::<4>()
		.0
		.iter()
		.flat_map(|pixel| {
			let light = (u16::from(pixel[0]) * 3 + u16::from(pixel[1]) * 6 + u16::from(pixel[2])) / 10;
			let mix = |at: usize| {
				let (from, to) = (i32::from(ink[at]), i32::from(paper[at]));
				u8::try_from(from + (to - from) * i32::from(light) / 255).unwrap_or(u8::MAX)
			};
			[mix(2), mix(1), mix(0), pixel[3]]
		})
		.collect()
}

/// The page piece decoded (PNG, JPEG, WebP, etc.), as printed or in `ink` on `paper`.
fn drawn(bytes: &[u8], ink: Ink) -> Result<Arc<RenderImage>, String> {
	let page = image::load_from_memory(bytes).map_err(|err| err.to_string())?.to_rgba8();
	let (width, height) = page.dimensions();
	let pixels = match ink {
		Some((ink, paper)) => ink_in(page.as_raw(), ink, paper),
		None => page.as_raw().as_chunks::<4>().0.iter().flat_map(|pixel| [pixel[2], pixel[1], pixel[0], pixel[3]]).collect(),
	};
	let page = RgbaImage::from_raw(width, height, pixels).ok_or("the page piece's pixels do not fill it")?;
	Ok(Arc::new(RenderImage::new([Frame::new(page)])))
}

/// Decoded page pieces kept by `(content hash, byte length, ink colors)` so GPU textures are not
/// rebuilt each frame, decode failures don't retry each repaint, and freed buffers cannot alias.
#[derive(Default)]
struct Pictures(Vec<(u64, usize, Ink, Option<Arc<RenderImage>>)>);

impl Global for Pictures {}

fn hash_bytes(bytes: &[u8]) -> u64 {
	let mut hasher = DefaultHasher::new();
	bytes.hash(&mut hasher);
	hasher.finish()
}

/// Decodes `bytes` into a cached picture, as printed or in the text's ink on `paper`.
pub(super) fn picture_on(bytes: &[u8], printed: bool, paper: Hsla, cx: &mut App) -> Option<Arc<RenderImage>> {
	let ink = (!printed).then(|| (rgb(cx.look().tokens.text.one), rgb(paper)));
	let (hash, len) = (hash_bytes(bytes), bytes.len());
	let kept = cx.default_global::<Pictures>();
	if let Some((_, _, _, picture)) = kept.0.iter().find(|(h, n, made, _)| *h == hash && *n == len && *made == ink) {
		return picture.clone();
	}
	let decoded = match drawn(bytes, ink) {
		Ok(picture) => Some(picture),
		Err(why) => {
			eprintln!("[lesson] the printed page could not be drawn: {why}");
			None
		}
	};
	if kept.0.len() >= 48
		&& let (_, _, _, Some(old)) = kept.0.remove(0)
	{
		free(old, cx);
	}
	let kept = cx.default_global::<Pictures>();
	kept.0.push((hash, len, ink, decoded.clone()));
	decoded
}

/// Decodes `bytes` into a cached `RenderImage`, either as printed or in Quiet's ink on the page.
pub(crate) fn inked_image(bytes: &[u8], printed: bool, cx: &mut App) -> Option<Arc<RenderImage>> {
	let page = cx.look().tokens.surface.page;
	picture_on(bytes, printed, page, cx)
}

/// Frees a picture the cache let go of from every window's GPU atlas, which gpui keeps until told.
/// A window still drawing it uploads it again.
pub(crate) fn free(image: Arc<RenderImage>, cx: &mut App) {
	cx.defer(move |cx| {
		for window in cx.windows() {
			let image = image.clone();
			if let Ok(Err(why)) | Err(why) = window.update(cx, |_, window, _| window.drop_image(image)) {
				eprintln!("[lesson] could not free a picture: {why}");
			}
		}
	});
}

struct CachedVisual {
	hash: u64,
	inks: [Rgb; 4],
	image: Arc<RenderImage>,
	width: f32,
	height: f32,
}

/// Rasterized SVG figures cached by `(svg hash, background/ink colors)` to avoid re-rasterizing each frame.
#[derive(Default)]
struct VisualCache(Vec<CachedVisual>);

impl Global for VisualCache {}

fn hex_of(c: Rgb) -> String {
	format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn rasterize_svg(svg: &str, bg: Rgb) -> Result<(Arc<RenderImage>, f32, f32), String> {
	let fontdb = crate::reading::diagram_render::shared_svg_fonts().0.clone();
	let opts = usvg::Options { font_family: String::new(), font_size: 14.0, languages: vec!["en".to_owned()], fontdb, ..usvg::Options::default() };
	let tree = usvg::Tree::from_str(svg, &opts).map_err(|err| err.to_string())?;
	let natural = tree.size();
	let (w, h) = (natural.width().max(1.0), natural.height().max(1.0));
	// Rasterize at 2x up to 1280px wide so strokes and labels stay crisp on Retina screens.
	let scale = (2.0_f32).min(1280.0 / w).max(1.0);
	let px_w = (w * scale).round().clamp(1.0, 2048.0) as u32;
	let px_h = (h * scale).round().clamp(1.0, 2048.0) as u32;
	let mut pixmap = tiny_skia::Pixmap::new(px_w, px_h).ok_or("zero-sized figure")?;
	pixmap.fill(tiny_skia::Color::from_rgba8(bg[0], bg[1], bg[2], 255));
	let transform = tiny_skia::Transform::from_scale(px_w as f32 / w, px_h as f32 / h);
	resvg::render(&tree, transform, &mut pixmap.as_mut());
	// All pixels are opaque over `bg`, so premultiplied RGBA swaps directly to GPUI BGRA.
	let bgra: Vec<u8> = pixmap.data().as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
	let image = RgbaImage::from_raw(px_w, px_h, bgra).ok_or("figure buffer size mismatch")?;
	Ok((Arc::new(RenderImage::new([Frame::new(image)])), w, h))
}

pub(super) fn cached_visual(svg: &str, inks: [Rgb; 4], cx: &mut App) -> Option<(Arc<RenderImage>, f32, f32)> {
	let mut hasher = DefaultHasher::new();
	svg.hash(&mut hasher);
	let hash = hasher.finish();
	let cache = cx.default_global::<VisualCache>();
	if let Some(entry) = cache.0.iter().find(|entry| entry.hash == hash && entry.inks == inks) {
		return Some((entry.image.clone(), entry.width, entry.height));
	}
	let hexes = [hex_of(inks[0]), hex_of(inks[1]), hex_of(inks[2]), hex_of(inks[3])];
	let themed = themed_figure(svg, [&hexes[0], &hexes[1], &hexes[2], &hexes[3]]);
	let (shown, bg) = match &themed {
		Some(recolored) => (recolored.as_str(), inks[3]),
		None => (svg, [255, 255, 255]),
	};
	match rasterize_svg(shown, bg) {
		Ok((image, width, height)) => {
			let cache = cx.default_global::<VisualCache>();
			if cache.0.len() >= 48 {
				let old = cache.0.remove(0).image;
				free(old, cx);
			}
			cx.default_global::<VisualCache>().0.push(CachedVisual { hash, inks, image: image.clone(), width, height });
			Some((image, width, height))
		}
		Err(why) => {
			eprintln!("[lesson] teacher visual could not be drawn: {why}");
			None
		}
	}
}

/// The inks a figure is drawn in: text, quiet text, the space's color and the sheet it lies on.
pub(super) fn figure_inks(accent: Hsla, cx: &App) -> [Rgb; 4] {
	let tokens = &cx.look().tokens;
	[rgb(tokens.text.one), rgb(tokens.text.three), rgb(accent), rgb(tokens.surface.sheet)]
}

/// The figure's SVG as shown, recolored in `inks` when it can be, so a download matches the page.
pub(super) fn shown_svg(svg: &str, inks: [Rgb; 4]) -> SharedString {
	let hexes = inks.map(hex_of);
	themed_figure(svg, [&hexes[0], &hexes[1], &hexes[2], &hexes[3]]).map_or_else(|| SharedString::from(svg.to_owned()), SharedString::from)
}

#[cfg(test)]
mod tests {
	use std::io::Cursor;

	use super::*;

	#[test]
	fn paper_takes_the_surface_ink_takes_the_text_and_the_order_is_blue_green_red() {
		let (ink, paper) = ([237, 237, 237], [16, 16, 16]);
		let white_then_black = [255, 255, 255, 255, 0, 0, 0, 255];
		assert_eq!(ink_in(&white_then_black, ink, paper), [16, 16, 16, 255, 237, 237, 237, 255]);
		let red = ink_in(&[0, 0, 0, 128], [200, 100, 50], [0, 0, 0]);
		assert_eq!(red, [50, 100, 200, 128], "blue first, and the alpha kept");
	}

	#[test]
	fn a_png_page_decodes_at_its_dimensions() {
		let img = RgbaImage::from_pixel(12, 6, image::Rgba([255, 255, 255, 255]));
		let mut encoded = Vec::new();
		img.write_to(&mut Cursor::new(&mut encoded), image::ImageFormat::Png).unwrap();
		let picture = drawn(&encoded, None).unwrap();
		let size = picture.size(0);
		assert_eq!((size.width.0, size.height.0), (12, 6));
	}

	#[test]
	fn a_jpeg_attachment_decodes_and_corrupt_bytes_fail_cleanly() {
		let img = image::RgbImage::from_pixel(16, 10, image::Rgb([180, 120, 60]));
		let mut jpeg = Vec::new();
		img.write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg).unwrap();
		let picture = drawn(&jpeg, None).expect("JPEG bytes should decode via load_from_memory");
		let size = picture.size(0);
		assert_eq!((size.width.0, size.height.0), (16, 10));
		assert!(drawn(b"not-a-valid-image", None).is_err());
	}

	#[test]
	fn picture_hash_tracks_content_rather_than_buffer_address() {
		let first = vec![1_u8, 2, 3, 4];
		let same = vec![1_u8, 2, 3, 4];
		let different = vec![1_u8, 2, 3, 5];
		assert_ne!(first.as_ptr(), same.as_ptr());
		assert_eq!(hash_bytes(&first), hash_bytes(&same));
		assert_ne!(hash_bytes(&first), hash_bytes(&different));
	}
}
