//! A printed page figure shown in the reading column or beside a wait step. In the reading column
//! it is drawn in the look's ink, its dark marks in the text tone on the page's own surface, with
//! "As printed", which shows it as printed, white paper and all, and back. The wait shows it small
//! beside the file's name while the teacher reads it.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use std::time::Duration;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Global, Hsla, ImageSource, RenderImage, SharedString, TestSupportExt as _, Window, div, img, px, relative};
use image::{Frame, RgbaImage};
use resvg::{tiny_skia, usvg};

use crate::derive::lesson_layout::{figure_size, themed_figure};
use crate::kit::dialog::{self, Card, Open};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pencil::WorkStripes;
use crate::kit::pixel;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::moves::{Curve, Move};
use crate::look::tokens::hex;
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::pages::lesson::{Enlarged, LessonPage};
use crate::records::lesson::FigureData;
use crate::records::lesson_sheets::VisualFigure;

/// The piece's width over its height.
const SHAPE: f32 = 1200. / 640.;

/// One color as 0 to 255 for red, green and blue.
type Rgb = [u8; 3];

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

fn picture(bytes: &[u8], printed: bool, cx: &mut App) -> Option<Arc<RenderImage>> {
	let tokens = &cx.look().tokens;
	let ink = (!printed).then(|| (rgb(tokens.text.one), rgb(tokens.surface.page)));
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

/// Decodes `bytes` into a cached `RenderImage`, either as printed or recolored in Quiet's ink.
pub(crate) fn inked_image(bytes: &[u8], printed: bool, cx: &mut App) -> Option<Arc<RenderImage>> {
	picture(bytes, printed, cx)
}

/// The page piece in the reading column, `printed` or in the look's ink, with its key and caption.
pub(crate) fn figure(page: &Entity<LessonPage>, data: &FigureData, printed: bool, cx: &mut App) -> AnyElement {
	let picture = picture(&data.bytes, printed, cx);
	let tokens = &cx.look().tokens;
	let page = page.clone();
	let key = Key::new(ctl("lesson", "as-printed"), KeyKind::Plain)
		.h(tokens.size.bar_key)
		.px(px(10.))
		.selected(printed)
		.child(Words::new("As printed", Role::Key, tokens.text.one).named("lesson", "as-printed"))
		.on_click(move |_, _, cx| page.update(cx, LessonPage::toggle_printed));
	let shown = div().id(reg("lesson:figure-image")).w_full().aspect_ratio(SHAPE).rounded(tokens.radius.row).overflow_hidden().children(picture.map(|picture| img(ImageSource::Render(picture)).size_full())).test_support();
	let caption = Words::new(data.caption.clone(), Role::Body, tokens.text.two).named("lesson", "figure-caption").wraps();
	div()
		.id(reg("lesson:figure"))
		.w_full()
		.flex()
		.flex_col()
		.gap(px(8.))
		.child(div().relative().w_full().child(shown).child(div().absolute().top(px(8.)).right(px(8.)).child(key)))
		.child(caption)
		.test_support()
		.into_any_element()
}

/// The desk paper slip (`.lh-paper`, `#e9e9e7` dimmed 0.82 on dark themes): `WorkStripes` top band,
/// `900ms` `.lh-read-mark` 6 px margin highlighter bar drawing top-to-bottom, and the file page.
pub(crate) fn reading_row(data: &FigureData, opened: Moment, window: &mut Window, cx: &mut App) -> AnyElement {
	let picture = picture(&data.bytes, true, cx);
	let tokens = &cx.look().tokens;
	// `.lh-paper`: `#e9e9e7` / lip `#bdbdb8` / ink `#2b2b2b`, dimmed to 0.82 brightness on dark themes.
	let (paper_bg, paper_lip, paper_ink, paper_muted) = if tokens.is_light {
		(hex(0xe9e9e7), hex(0xbdbdb8), hex(0x2b2b2b), hex(0x555552))
	} else {
		(hex(0xbfbfbd), hex(0x9b9b97), hex(0x232323), hex(0x4a4a47))
	};
	let highlight = tokens.surface.highlight;
	let mark_share = opened.at(Move::ms(900, Curve::Bezier(0.2, 0., 0., 1.)), Duration::ZERO, Travel::Place, window, cx).clamp(0., 1.);
	let small = div().w(px(56.)).aspect_ratio(SHAPE).flex_none().overflow_hidden().children(picture.map(|picture| img(ImageSource::Render(picture)).size_full()));
	let words = v_flex()
		.flex_1()
		.min_w_0()
		.gap(px(2.))
		.child(Words::new(data.file.clone(), Role::Body, paper_ink).named("lesson", "reading-file").cut())
		.child(Words::new(data.page_label.clone(), Role::Ui, paper_muted).named("lesson", "reading-page"));
	let read_mark = div()
		.w(px(6.))
		.flex_none()
		.self_stretch()
		.relative()
		.child(div().absolute().top_0().left_0().w(px(6.)).h(relative(mark_share)).bg(highlight));
	v_flex()
		.id(reg("lesson:desk-paper"))
		.relative()
		.w_full()
		.pb(px(4.))
		.overflow_hidden()
		.child(pixel::stepped_sheet_backdrop(paper_bg, paper_lip))
		.child(WorkStripes::new("lesson:paper-stripes").height(px(4.)))
		.child(h_flex().w_full().items_center().gap(px(12.)).px(px(12.)).py(px(10.)).child(read_mark).child(small).child(words))
		.test_support()
		.into_any_element()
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

fn cached_visual(svg: &str, inks: [Rgb; 4], cx: &mut App) -> Option<(Arc<RenderImage>, f32, f32)> {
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

/// The name a figure is saved under.
pub(crate) const FIGURE_FILE: &str = "figure.svg";

/// The inks a figure is drawn in: text, quiet text, the space's color and the page.
fn figure_inks(accent: Hsla, cx: &App) -> [Rgb; 4] {
	let tokens = &cx.look().tokens;
	[rgb(tokens.text.one), rgb(tokens.text.three), rgb(accent), rgb(tokens.surface.page)]
}

/// The figure's SVG as shown, recolored in `inks` when it can be, so a download matches the page.
fn shown_svg(svg: &str, inks: [Rgb; 4]) -> SharedString {
	let hexes = inks.map(hex_of);
	themed_figure(svg, [&hexes[0], &hexes[1], &hexes[2], &hexes[3]]).map_or_else(|| SharedString::from(svg.to_owned()), SharedString::from)
}

/// A teacher-drawn `visual` SVG figure rendered in Quiet's colors, with Download and Open
/// fullscreen in its corner on hover, or a quiet notice if it failed.
pub(crate) fn visual_figure(page: &Entity<LessonPage>, fig: &VisualFigure, at: usize, accent: Hsla, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	if let Some(reason) = &fig.failed {
		return v_flex()
			.id(reg(&format!("lesson:visual-failed-{at}")))
			.w_full()
			.p(px(14.))
			.gap(px(4.))
			.rounded(tokens.radius.row)
			.bg(tokens.surface.raised)
			.child(Words::new("Figure could not be drawn", Role::Ui, tokens.status.wrong).named("lesson", &format!("visual-failed-head-{at}")))
			.child(Words::new(reason.clone(), Role::Body, tokens.text.two).named("lesson", &format!("visual-failed-body-{at}")).wraps())
			.test_support()
			.into_any_element();
	}
	let radius_row = tokens.radius.row;
	let inks = figure_inks(accent, cx);
	let Some((rendered, nat_w, nat_h)) = cached_visual(&fig.svg, inks, cx) else {
		return div().into_any_element();
	};
	let (disp_w, aspect) = match figure_size(&fig.svg) {
		Some((w, Some(h))) if h > 0.0 => (w.min(640.0), w / h),
		Some((w, None)) => (w.min(640.0), nat_w / nat_h),
		_ => (nat_w.min(640.0), nat_w / nat_h),
	};
	let group = format!("visual-{at}");
	let svg = shown_svg(&fig.svg, inks);
	let (save_page, open_page, open_svg) = (page.clone(), page.clone(), fig.svg.clone());
	let download = keys::quiet("lesson", &format!("visual-download-{at}"), "Download", cx).on_click(move |_, _, cx| {
		let bytes = svg.as_bytes().to_vec();
		save_page.update(cx, |page, cx| page.save_file(FIGURE_FILE, bytes, cx));
	});
	let fullscreen = keys::quiet("lesson", &format!("visual-open-{at}"), "Open fullscreen", cx).on_click(move |_, window, cx| {
		let svg = SharedString::from(open_svg.to_string());
		open_page.update(cx, |page, cx| page.enlarge(Enlarged::Figure(svg, accent), window, cx));
	});
	let corner = h_flex().absolute().top_0().right_0().gap(px(6.)).opacity(0.).group_hover(group.clone(), |style| style.opacity(1.)).child(download).child(fullscreen);
	div()
		.id(reg(&format!("lesson:visual-{at}")))
		.group(group)
		.relative()
		.w_full()
		.flex()
		.justify_center()
		.child(div().id(reg(&format!("lesson:visual-image-{at}"))).w(px(disp_w)).max_w_full().aspect_ratio(aspect).rounded(radius_row).overflow_hidden().child(img(ImageSource::Render(rendered)).size_full()).test_support())
		.child(corner)
		.test_support()
		.into_any_element()
}

/// The figure large over the lesson, fitted to the window, with Download and Done.
pub(crate) fn enlarged_figure(
	(svg, accent): (&SharedString, Hsla),
	open: &Open,
	on_close: impl Fn(&mut Window, &mut App) + 'static,
	on_download: impl Fn(SharedString, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let card_w = dialog::width(px(1080.), window, cx);
	let inks = figure_inks(accent, cx);
	let (pad, sheet_bg, radius) = {
		let tokens = &cx.look().tokens;
		(f32::from(tokens.dialog.padding) * 2., tokens.surface.sheet, tokens.radius.row)
	};
	let room_h = (f32::from(window.viewport_size().height) - 234.).max(180.);
	let room_w = (f32::from(card_w) - pad - 24.).max(200.);
	let canvas = cached_visual(svg, inks, cx).map(|(image, w, h)| {
		let fit = (room_w / w.max(1.)).min(room_h / h.max(1.));
		div()
			.id(reg("lesson:figure-focus"))
			.w_full()
			.flex()
			.justify_center()
			.rounded(radius)
			.bg(sheet_bg)
			.p(px(12.))
			.child(img(ImageSource::Render(image)).w(px(w * fit)).h(px(h * fit)))
			.test_support()
	});
	let shown = shown_svg(svg, inks);
	let on_close = std::rc::Rc::new(on_close);
	let close_done = on_close.clone();
	let download = dialog::plain_key("figure-focus", "download", "Download", cx).on_click(move |_, _, cx| on_download(shown.clone(), cx));
	let done = dialog::plain_key("figure-focus", "done", "Done", cx).on_click(move |_, window, cx| close_done(window, cx));
	let foot = h_flex().w_full().items_center().justify_between().gap(px(8.)).child(download).child(done);
	let body = v_flex().w_full().gap(px(14.)).children(canvas).child(foot).into_any_element();
	let card = Card { name: "figure-focus", title: SharedString::from("Figure"), width: card_w, body };
	dialog::draw(open, card, move |window, cx| on_close(window, cx), window, cx)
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
