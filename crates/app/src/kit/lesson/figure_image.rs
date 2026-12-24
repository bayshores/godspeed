//! The pictures behind the lesson's figures: printed pages decoded and drawn in the look's ink,
//! and the teacher's SVG figures recolored and rasterized, each kept in an LRU cache and decoded
//! off the UI thread so frames never block on image decoding or OS font scanning.

use std::sync::{Arc, Weak};

use gpui_kit::{App, Global, Hsla, RenderImage, SharedString};
use gs_core::session::figure::recolored;
use image::{Frame, RgbaImage, imageops};
use resvg::{tiny_skia, usvg};

use crate::records::files::page_shape;

/// Maximum cached decoded pictures and rasterized SVG figures kept in memory. Pictures on the
/// screen stay past it: letting one go would decode it again on every frame.
const MAX_CACHED: usize = 48;

/// One color as 0 to 255 for red, green and blue.
pub(super) type Rgb = [u8; 3];

/// The ink a picture is drawn in over the glass behind it; none for the page as printed.
type Ink = Option<Rgb>;

/// State of a cached picture decode: ready, still decoding off-thread, or failed.
#[derive(Clone)]
pub(crate) enum PictureState {
	Pending,
	Ready(Arc<RenderImage>),
	Failed,
}

pub(crate) fn rgb(color: Hsla) -> Rgb {
	let color = color.to_rgb();
	[color.r, color.g, color.b].map(|part| (part.clamp(0., 1.) * 255.).round() as u8)
}

/// The ink a recolored picture is made in. One neutral near-white, not the words' color, which
/// follows the window's tint and so changes on every frame of its 0.6 s glide: the picture is made
/// once and the cache never re-inks it while the tint moves.
const PICTURE_INK: Rgb = [236, 240, 244];
/// A figure's quiet lines are the ink at 70%, as the quiet words are.
const QUIET_ALPHA: u8 = 179;

/// The RGBA pixels `pixels` drawn as `ink` with each one's darkness as its opacity, so the paper
/// is clear and the glass behind shows, in the blue, green, red, alpha order gpui draws, with the
/// alpha straight (gpui multiplies it in).
fn ink_in(pixels: &[u8], ink: Rgb) -> Vec<u8> {
	pixels
		.as_chunks::<4>()
		.0
		.iter()
		.flat_map(|pixel| {
			let light = (u16::from(pixel[0]) * 3 + u16::from(pixel[1]) * 6 + u16::from(pixel[2])) / 10;
			let alpha = u16::from(pixel[3]) * (255 - light) / 255;
			[ink[2], ink[1], ink[0], u8::try_from(alpha).unwrap_or(u8::MAX)]
		})
		.collect()
}

/// The longest side a picture is drawn with. The graphics take one of 16,384 pixels at most, and
/// draw nothing at all of a longer one.
const LONGEST_SIDE: u32 = 16_000;

/// The page piece decoded (PNG, JPEG, WebP, etc.), as printed or in `ink`.
fn drawn(bytes: &[u8], ink: Ink) -> Result<Arc<RenderImage>, String> {
	let mut page = image::load_from_memory(bytes).map_err(|err| err.to_string())?.to_rgba8();
	let (width, height) = page.dimensions();
	let longest = width.max(height);
	if longest > LONGEST_SIDE {
		let shrunk = |side: u32| (f64::from(side) * f64::from(LONGEST_SIDE) / f64::from(longest)).round().max(1.0) as u32;
		page = imageops::thumbnail(&page, shrunk(width), shrunk(height));
	}
	let (width, height) = page.dimensions();
	let pixels = match ink {
		Some(ink) => ink_in(page.as_raw(), ink),
		None => page.as_raw().as_chunks::<4>().0.iter().flat_map(|pixel| [pixel[2], pixel[1], pixel[0], pixel[3]]).collect(),
	};
	let page = RgbaImage::from_raw(width, height, pixels).ok_or("the page piece's pixels do not fill it")?;
	Ok(Arc::new(RenderImage::new([Frame::new(page)])))
}

/// The shape of the box that holds `picture` with no blank sides.
pub(crate) fn shape_of(picture: &RenderImage) -> f32 {
	let size = picture.size(0);
	page_shape(size.width.0 as f32 / size.height.0.max(1) as f32)
}

struct PictureEntry {
	/// Weak reference to the live `Arc<[u8]>` so cache lookups are O(1) pointer checks without
	/// re-hashing megabytes per frame and freed allocations can never alias.
	source: Weak<[u8]>,
	len: usize,
	ink: Ink,
	/// The window draw that last asked for it.
	asked: u64,
	generation: u64,
	state: PictureState,
}

impl PictureEntry {
	fn matches(&self, bytes: &Arc<[u8]>, ink: Ink) -> bool {
		self.len == bytes.len() && self.ink == ink && self.source.strong_count() > 0 && std::ptr::eq(self.source.as_ptr(), Arc::as_ptr(bytes))
	}
}

/// LRU cache of decoded page pieces keyed by live `Arc<[u8]>` identity + ink colors.
#[derive(Default)]
struct Pictures {
	/// How many times the window has been drawn since the first picture.
	draw: u64,
	next_gen: u64,
	entries: Vec<PictureEntry>,
}

impl Global for Pictures {}

fn refresh_windows(cx: &mut App) {
	for window in cx.windows() {
		let _ = window.update(cx, |_, window, _| window.refresh());
	}
}

/// A new draw of the window starts. Pictures kept past the limit because they were on the screen
/// are let go once a whole draw has not asked for them.
pub(crate) fn new_draw(cx: &mut App) {
	if !cx.has_global::<Pictures>() {
		return;
	}
	let kept = cx.default_global::<Pictures>();
	kept.draw += 1;
	if kept.entries.len() > MAX_CACHED {
		shrink_to(MAX_CACHED, cx);
	}
}

/// Drops every entry whose bytes are gone, which nothing can ask for again, then the
/// least-recently-used ones past `limit` that neither this draw nor the one before asked for.
/// Frees their GPU textures.
fn shrink_to(limit: usize, cx: &mut App) {
	let kept = cx.default_global::<Pictures>();
	let (live, mut dropped): (Vec<_>, Vec<_>) = std::mem::take(&mut kept.entries).into_iter().partition(|entry| entry.source.strong_count() > 0);
	kept.entries = live;
	while kept.entries.len() > limit && kept.entries[0].asked + 1 < kept.draw {
		dropped.push(kept.entries.remove(0));
	}
	for entry in dropped {
		if let PictureState::Ready(old) = entry.state {
			free(old, cx);
		}
	}
}

/// Returns the cached decode state for `bytes` in `ink`, starting a background decode on cache miss
/// when `async_decode` is true (live UI) or decoding synchronously in single-frame tests.
fn request_picture(bytes: &Arc<[u8]>, ink: Ink, async_decode: bool, cx: &mut App) -> PictureState {
	let hit = {
		let kept = cx.default_global::<Pictures>();
		if let Some(pos) = kept.entries.iter().position(|entry| entry.matches(bytes, ink)) {
			let mut entry = kept.entries.remove(pos);
			entry.asked = kept.draw;
			let state = entry.state.clone();
			kept.entries.push(entry);
			Some(state)
		} else {
			None
		}
	};
	if let Some(state) = hit {
		return state;
	}
	shrink_to(MAX_CACHED - 1, cx);
	let source = Arc::downgrade(bytes);
	let len = bytes.len();
	if !async_decode {
		let state = match drawn(bytes, ink) {
			Ok(picture) => PictureState::Ready(picture),
			Err(why) => {
				eprintln!("[lesson] the printed page could not be drawn: {why}");
				PictureState::Failed
			}
		};
		let kept = cx.default_global::<Pictures>();
		kept.next_gen = kept.next_gen.wrapping_add(1);
		let generation = kept.next_gen;
		kept.entries.push(PictureEntry { source, len, ink, asked: kept.draw, generation, state: state.clone() });
		return state;
	}
	let generation = {
		let kept = cx.default_global::<Pictures>();
		kept.next_gen = kept.next_gen.wrapping_add(1);
		let generation = kept.next_gen;
		kept.entries.push(PictureEntry { source: source.clone(), len, ink, asked: kept.draw, generation, state: PictureState::Pending });
		generation
	};
	let bg_bytes = bytes.clone();
	cx.spawn(async move |cx| {
		let decoded = cx.background_executor().spawn(async move { drawn(&bg_bytes, ink) }).await;
		let next_state = match decoded {
			Ok(picture) => PictureState::Ready(picture),
			Err(why) => {
				eprintln!("[lesson] the printed page could not be drawn: {why}");
				PictureState::Failed
			}
		};
		cx.update(|cx| {
			let kept = cx.default_global::<Pictures>();
			if let Some(entry) = kept.entries.iter_mut().find(|e| e.generation == generation) {
				entry.state = next_state;
				refresh_windows(cx);
			}
		});
	})
	.detach();
	PictureState::Pending
}

/// Decodes `bytes` into a cached picture, as printed or in the text's ink on `paper`.
pub(super) fn picture_on(bytes: &Arc<[u8]>, printed: bool, cx: &mut App) -> Option<Arc<RenderImage>> {
	let ink = (!printed).then_some(PICTURE_INK);
	match request_picture(bytes, ink, cfg!(not(test)), cx) {
		PictureState::Ready(picture) => Some(picture),
		PictureState::Pending | PictureState::Failed => None,
	}
}

/// Decodes `bytes` into a cached `RenderImage`, either as printed or in Quiet's ink on the well.
pub(crate) fn inked_image(bytes: &Arc<[u8]>, printed: bool, cx: &mut App) -> Option<Arc<RenderImage>> {
	picture_on(bytes, printed, cx)
}

/// Returns the full decode state (`Pending` / `Ready` / `Failed`) so callers can distinguish an
/// in-flight background decode from a corrupt picture.
pub(crate) fn inked_image_state(bytes: &Arc<[u8]>, printed: bool, cx: &mut App) -> PictureState {
	let ink = (!printed).then_some(PICTURE_INK);
	request_picture(bytes, ink, cfg!(not(test)), cx)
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

#[derive(Clone)]
pub(super) enum VisualState {
	Pending,
	Ready(Arc<RenderImage>, f32, f32),
	Failed,
}

/// One color as 0 to 255 for red, green, blue and alpha.
type Rgba8 = [u8; 4];

struct CachedVisual {
	svg: SharedString,
	inks: [Rgba8; 3],
	generation: u64,
	state: VisualState,
}

/// LRU cache of rasterized SVG figures keyed by `(svg, background/ink colors)`.
#[derive(Default)]
struct VisualCache {
	next_gen: u64,
	entries: Vec<CachedVisual>,
}

impl Global for VisualCache {}

fn hex_of(c: Rgba8) -> String {
	if c[3] == u8::MAX {
		format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
	} else {
		format!("#{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], c[3])
	}
}

/// Draws `svg` over `bg`, or over nothing when it has none, with its width and height.
fn rasterize_svg(svg: &str, bg: Option<Rgb>) -> Result<(tiny_skia::Pixmap, f32, f32), String> {
	let fontdb = crate::reading::diagram_render::shared_svg_fonts().0.clone();
	let opts = usvg::Options { font_family: String::new(), font_size: 14.0, languages: vec!["en".to_owned()], fontdb, ..usvg::Options::default() };
	let tree = usvg::Tree::from_str(svg, &opts).map_err(|err| err.to_string())?;
	let natural = tree.size();
	let (nat_w, nat_h) = (natural.width().max(1.0), natural.height().max(1.0));
	// Expand the render viewport when serif labels or strokes extend past the declared SVG edge.
	let bbox = tree.root().bounding_box();
	let pad = 8.0_f32;
	let min_x = if bbox.left().is_finite() && bbox.left() < 0.0 { (bbox.left() - pad).max(-nat_w * 0.35) } else { 0.0 };
	let min_y = if bbox.top().is_finite() && bbox.top() < 0.0 { (bbox.top() - pad).max(-nat_h * 0.35) } else { 0.0 };
	let max_x = if bbox.right().is_finite() && bbox.right() > nat_w { (bbox.right() + pad).min(nat_w * 1.45) } else { nat_w };
	let max_y = if bbox.bottom().is_finite() && bbox.bottom() > nat_h { (bbox.bottom() + pad).min(nat_h * 1.35) } else { nat_h };
	let (w, h) = ((max_x - min_x).max(1.0), (max_y - min_y).max(1.0));
	// Rasterize at 2x up to 1280px wide so strokes and labels stay crisp on Retina screens. No side
	// goes past 2048px, and both get the same scale, so a tall figure keeps its shape.
	let scale = (2.0_f32).min(1280.0 / w).max(1.0).min(2048.0 / w.max(h));
	let px_w = (w * scale).round().max(1.0) as u32;
	let px_h = (h * scale).round().max(1.0) as u32;
	let mut pixmap = tiny_skia::Pixmap::new(px_w, px_h).ok_or("zero-sized figure")?;
	if let Some(bg) = bg {
		pixmap.fill(tiny_skia::Color::from_rgba8(bg[0], bg[1], bg[2], 255));
	}
	let transform = tiny_skia::Transform::from_translate(-min_x, -min_y).post_scale(px_w as f32 / w, px_h as f32 / h);
	resvg::render(&tree, transform, &mut pixmap.as_mut());
	Ok((pixmap, w, h))
}

/// `pixmap` as gpui draws it: gpui takes straight BGRA, and the pixmap holds premultiplied RGBA.
fn image_of(pixmap: &tiny_skia::Pixmap) -> Result<Arc<RenderImage>, String> {
	let bgra: Vec<u8> = pixmap
		.pixels()
		.iter()
		.flat_map(|p| {
			let c = p.demultiply();
			[c.blue(), c.green(), c.red(), c.alpha()]
		})
		.collect();
	let image = RgbaImage::from_raw(pixmap.width(), pixmap.height(), bgra).ok_or("figure buffer size mismatch")?;
	Ok(Arc::new(RenderImage::new([Frame::new(image)])))
}

/// A pixel drawn with black paper, `dark`, with the paper in it cut out, so the glass behind the
/// figure shows there. `light` is the pixel drawn with white paper: the paper is what differs.
fn without_paper(dark: tiny_skia::PremultipliedColorU8, light: tiny_skia::PremultipliedColorU8) -> tiny_skia::PremultipliedColorU8 {
	let paper = light.red().saturating_sub(dark.red()).max(light.green().saturating_sub(dark.green())).max(light.blue().saturating_sub(dark.blue()));
	let alpha = dark.alpha().saturating_sub(paper);
	let [red, green, blue] = [dark.red(), dark.green(), dark.blue()].map(|part| part.min(alpha));
	tiny_skia::PremultipliedColorU8::from_rgba(red, green, blue, alpha).unwrap_or(dark)
}

/// The figure in `inks` over nothing, its paper cut out of what it covers. One that brings its own
/// colors is drawn on a white sheet.
fn render_themed_svg(svg: &str, inks: [Rgba8; 3]) -> Result<(Arc<RenderImage>, f32, f32), String> {
	let [ink, soft, accent] = inks.map(hex_of);
	let on = |paper: &str| recolored(svg, [&ink, &soft, &accent, paper]);
	let (Some(dark), Some(light)) = (on("#000000"), on("#ffffff")) else {
		let (sheet, w, h) = rasterize_svg(svg, Some([255, 255, 255]))?;
		return Ok((image_of(&sheet)?, w, h));
	};
	let (mut picture, w, h) = rasterize_svg(&dark, None)?;
	if light != dark {
		let (light, _, _) = rasterize_svg(&light, None)?;
		for (pixel, light) in picture.pixels_mut().iter_mut().zip(light.pixels()) {
			*pixel = without_paper(*pixel, *light);
		}
	}
	Ok((image_of(&picture)?, w, h))
}

fn request_visual(svg: &SharedString, inks: [Rgba8; 3], async_render: bool, cx: &mut App) -> VisualState {
	let hit = {
		let cache = cx.default_global::<VisualCache>();
		if let Some(pos) = cache.entries.iter().position(|entry| entry.inks == inks && entry.svg == *svg) {
			let entry = cache.entries.remove(pos);
			let state = entry.state.clone();
			cache.entries.push(entry);
			Some(state)
		} else {
			None
		}
	};
	if let Some(state) = hit {
		return state;
	}
	let evicted = {
		let cache = cx.default_global::<VisualCache>();
		(cache.entries.len() >= MAX_CACHED).then(|| cache.entries.remove(0))
	};
	if let Some(CachedVisual { state: VisualState::Ready(old, _, _), .. }) = evicted {
		free(old, cx);
	}
	if !async_render {
		let state = match render_themed_svg(svg, inks) {
			Ok((image, width, height)) => VisualState::Ready(image, width, height),
			Err(why) => {
				eprintln!("[lesson] teacher visual could not be drawn: {why}");
				VisualState::Failed
			}
		};
		let cache = cx.default_global::<VisualCache>();
		cache.next_gen = cache.next_gen.wrapping_add(1);
		let generation = cache.next_gen;
		cache.entries.push(CachedVisual { svg: svg.clone(), inks, generation, state: state.clone() });
		return state;
	}
	let generation = {
		let cache = cx.default_global::<VisualCache>();
		cache.next_gen = cache.next_gen.wrapping_add(1);
		let generation = cache.next_gen;
		cache.entries.push(CachedVisual { svg: svg.clone(), inks, generation, state: VisualState::Pending });
		generation
	};
	let bg_svg = svg.clone();
	cx.spawn(async move |cx| {
		// Runs off the UI thread so `usvg`, `resvg`, and lazy `SVG_FONT_DB` font scanning never stall frames.
		let built = cx.background_executor().spawn(async move { render_themed_svg(&bg_svg, inks) }).await;
		let next_state = match built {
			Ok((image, width, height)) => VisualState::Ready(image, width, height),
			Err(why) => {
				eprintln!("[lesson] teacher visual could not be drawn: {why}");
				VisualState::Failed
			}
		};
		cx.update(|cx| {
			let cache = cx.default_global::<VisualCache>();
			if let Some(entry) = cache.entries.iter_mut().find(|e| e.generation == generation) {
				entry.state = next_state;
				refresh_windows(cx);
			}
		});
	})
	.detach();
	VisualState::Pending
}

pub(super) fn cached_visual(svg: &SharedString, inks: [Rgba8; 3], cx: &mut App) -> VisualState {
	request_visual(svg, inks, cfg!(not(test)), cx)
}

/// The inks a figure is drawn in: text, quiet text (the neutral `PICTURE_INK`, so a figure is not
/// made again as the tint glides, and the quiet one at 70%), and the space's readable spot accent.
pub(super) fn figure_inks(accent: Hsla) -> [Rgba8; 3] {
	let solid = |c: Rgb, alpha: u8| [c[0], c[1], c[2], alpha];
	[solid(PICTURE_INK, u8::MAX), solid(PICTURE_INK, QUIET_ALPHA), solid(rgb(accent), u8::MAX)]
}

#[cfg(test)]
mod tests {
	use std::io::Cursor;

	use gpui_kit::TestAppContext;

	use super::*;

	fn sample_png(w: u32, h: u32) -> Arc<[u8]> {
		let img = RgbaImage::from_pixel(w, h, image::Rgba([255, 255, 255, 255]));
		let mut encoded = Vec::new();
		img.write_to(&mut Cursor::new(&mut encoded), image::ImageFormat::Png).unwrap();
		Arc::from(encoded)
	}

	#[test]
	fn paper_is_clear_ink_takes_the_text_and_the_order_is_blue_green_red() {
		let white_then_black = [255, 255, 255, 255, 0, 0, 0, 255];
		assert_eq!(ink_in(&white_then_black, [237, 237, 237]), [237, 237, 237, 0, 237, 237, 237, 255]);
		let red = ink_in(&[0, 0, 0, 128], [200, 100, 50]);
		assert_eq!(red, [50, 100, 200, 128], "blue first, and the alpha kept straight");
	}

	#[test]
	fn a_png_page_decodes_at_its_dimensions() {
		let encoded = sample_png(12, 6);
		let picture = drawn(&encoded, None).unwrap();
		let size = picture.size(0);
		assert_eq!((size.width.0, size.height.0), (12, 6));
	}

	#[test]
	fn a_page_longer_than_the_graphics_take_is_shrunk_and_keeps_its_shape() {
		let picture = drawn(&sample_png(10, 20_000), None).unwrap();
		let size = picture.size(0);
		assert_eq!((size.width.0, size.height.0), (8, 16_000));
		assert_eq!(shape_of(&drawn(&sample_png(20, 160), None).unwrap()), 0.125, "a long sheet's box has another shape than the sheet");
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
	fn a_tall_or_wide_figure_keeps_its_shape() {
		for (wide, high) in [(600, 1500), (300, 4000), (3000, 400), (320, 200)] {
			let svg = format!(r##"<svg width="{wide}" height="{high}" viewBox="0 0 {wide} {high}" xmlns="http://www.w3.org/2000/svg"><rect width="{wide}" height="{high}" fill="#eeeeee"/></svg>"##);
			let (img, w, h) = rasterize_svg(&svg, None).expect("svg rasterizes");
			let (across, down) = (img.width() as f32 / w, img.height() as f32 / h);
			assert!((across / down - 1.).abs() < 0.01, "{wide} x {high} is drawn {across} times as wide and {down} times as high");
			assert!(img.width().max(img.height()) <= 2048, "{wide} x {high} is drawn too large: {} x {}", img.width(), img.height());
		}
	}

	#[test]
	fn svg_right_edge_label_expands_viewport_without_clipping() {
		let svg = r##"<svg width="360" height="120" viewBox="0 0 360 120" xmlns="http://www.w3.org/2000/svg"><line x1="20" y1="60" x2="250" y2="60" stroke="#eeeeee" stroke-width="2"/><text x="245" y="65" font-size="16" fill="#eeeeee">E₃ = span{(-1, 1, 0, 0)}</text></svg>"##;
		let (img, w, h) = rasterize_svg(svg, Some([20, 20, 20])).expect("svg rasterizes");
		assert!(w > 360.0, "expected viewport width to expand past 360 for overflowing right-edge label, got {w}");
		assert!((h - 120.0).abs() < 1.0, "height unchanged: {h}");
		let start_x = (360.0 * img.width() as f32 / w).floor() as usize;
		let past_edge = img.pixels().chunks(img.width() as usize).flat_map(|row| &row[start_x..]);
		let right_ink = past_edge.filter(|px| [px.red(), px.green(), px.blue()].iter().any(|part| part.abs_diff(20) > 30)).count();
		assert!(right_ink > 20, "right-edge label pixels past x=360 were clipped (right_ink={right_ink}, w={w})");
	}

	/// The figure's pixel at (`x`, `y`) of its view box as straight red, green, blue and alpha.
	fn pixel_of(svg: &str, (x, y): (u32, u32)) -> [u8; 4] {
		let (image, w, _) = render_themed_svg(svg, figure_inks(gpui_kit::hsla(0.6, 1., 0.5, 1.))).expect("the figure draws");
		let wide = image.size(0).width.0 as u32;
		let scale = wide / w as u32;
		let at = ((y * scale * wide + x * scale) * 4) as usize;
		let pixel = &image.as_bytes(0).expect("one frame")[at..at + 4];
		[pixel[2], pixel[1], pixel[0], pixel[3]]
	}

	#[test]
	fn paper_hides_what_is_under_it_and_shows_the_glass() {
		let svg = r#"<svg width="100" height="40" viewBox="0 0 100 40" xmlns="http://www.w3.org/2000/svg"><line x1="0" y1="20" x2="100" y2="20" stroke="var(--ink)" stroke-width="6"/><circle cx="50" cy="20" r="12" fill="var(--paper)"/><rect x="80" y="0" width="20" height="40" fill="var(--accent)"/><rect x="86" y="10" width="8" height="20" fill="var(--paper)"/></svg>"#;
		let [red, green, blue] = PICTURE_INK;
		assert_eq!(pixel_of(svg, (20, 20)), [red, green, blue, 255], "the line beside the circle");
		assert_eq!(pixel_of(svg, (50, 20))[3], 0, "the line under the paper circle still shows");
		assert_eq!(pixel_of(svg, (83, 20))[3], 255, "the accent box");
		assert_eq!(pixel_of(svg, (90, 20))[3], 0, "paper on the accent is clear");
	}

	#[gpui_kit::test]
	async fn async_picture_cache_decodes_off_thread_and_evicts_lru(cx: &mut TestAppContext) {
		let first = sample_png(8, 4);
		let second = sample_png(10, 6);
		let initial = cx.update(|cx| request_picture(&first, None, true, cx));
		assert!(matches!(initial, PictureState::Pending));
		cx.run_until_parked();
		let ready = cx.update(|cx| request_picture(&first, None, true, cx));
		assert!(matches!(ready, PictureState::Ready(img) if img.size(0).width.0 == 8));

		// Fill cache past MAX_CACHED while touching `first` so LRU keeps `first` and evicts `second`.
		let mut kept = vec![first.clone(), second.clone()];
		cx.update(|cx| {
			let _ = request_picture(&second, None, false, cx);
			for i in 0..MAX_CACHED {
				new_draw(cx);
				let buf = sample_png(4 + (i % 5) as u32, 4);
				let _ = request_picture(&buf, None, false, cx);
				if i == 0 {
					let _ = request_picture(&first, None, false, cx);
				}
				kept.push(buf);
			}
			let cache = cx.default_global::<Pictures>();
			assert_eq!(cache.entries.len(), MAX_CACHED);
			assert!(cache.entries.iter().any(|e| e.matches(&first, None)), "LRU hit must stay resident");
			assert!(!cache.entries.iter().any(|e| e.matches(&second, None)), "oldest untouched entry must evict");
		});
	}

	#[gpui_kit::test]
	fn more_pictures_than_the_cache_keeps_all_show_and_go_once_off_the_screen(cx: &mut TestAppContext) {
		let shown: Vec<Arc<[u8]>> = (0..MAX_CACHED + 12).map(|_| sample_png(8, 4)).collect();
		let draw = |cx: &mut TestAppContext| {
			cx.update(|cx| {
				new_draw(cx);
				shown.iter().filter(|bytes| matches!(request_picture(bytes, None, true, cx), PictureState::Ready(_))).count()
			})
		};
		draw(cx);
		cx.run_until_parked();
		for _ in 0..3 {
			assert_eq!(draw(cx), shown.len(), "a picture on the screen was let go");
			cx.run_until_parked();
		}
		cx.update(|cx| {
			let decodes = cx.default_global::<Pictures>().next_gen;
			assert_eq!(decodes, shown.len() as u64, "a picture on the screen was decoded again");
			// The pictures are off the screen now, though the chat still holds their bytes.
			new_draw(cx);
			new_draw(cx);
			assert_eq!(cx.default_global::<Pictures>().entries.len(), MAX_CACHED, "pictures off the screen stayed past the limit");
		});
	}

	#[gpui_kit::test]
	fn a_picture_whose_bytes_are_gone_is_dropped_by_the_next_decode(cx: &mut TestAppContext) {
		cx.update(|cx| {
			let gone = sample_png(8, 4);
			let _ = request_picture(&gone, None, false, cx);
			drop(gone);
			let next = sample_png(10, 6);
			let _ = request_picture(&next, None, false, cx);
			let cache = cx.default_global::<Pictures>();
			assert_eq!(cache.entries.len(), 1, "a decoded copy nothing can ask for stayed in memory");
			assert!(cache.entries[0].matches(&next, None));
		});
	}
}
