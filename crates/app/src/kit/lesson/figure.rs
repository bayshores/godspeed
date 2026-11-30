//! A printed page figure shown in the reading column or beside a wait step. In the reading column
//! it is drawn in the look's ink, its dark marks in the text tone on the page's own surface, with
//! "As printed", which shows it as printed, white paper and all, and back. The wait shows it small
//! beside the file's name while the teacher reads it.

use std::sync::Arc;

use gpui_kit::base::Selectable as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Global, Hsla, ImageSource, RenderImage, TestSupportExt as _, div, img, px};
use image::{Frame, ImageFormat, RgbaImage};

use crate::kit::keys::{Key, KeyKind};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::lesson::LessonPage;
use crate::records::lesson::FigureData;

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

/// The page piece decoded, as printed or in `ink` on `paper`.
fn drawn(bytes: &[u8], ink: Ink) -> Result<Arc<RenderImage>, String> {
	let page = image::load_from_memory_with_format(bytes, ImageFormat::Png).map_err(|err| err.to_string())?.to_rgba8();
	let (width, height) = page.dimensions();
	let pixels = match ink {
		Some((ink, paper)) => ink_in(page.as_raw(), ink, paper),
		None => page.as_raw().as_chunks::<4>().0.iter().flat_map(|pixel| [pixel[2], pixel[1], pixel[0], pixel[3]]).collect(),
	};
	let page = RgbaImage::from_raw(width, height, pixels).ok_or("the page piece's pixels do not fill it")?;
	Ok(Arc::new(RenderImage::new([Frame::new(page)])))
}

/// Decoded page pieces kept by buffer pointer and ink colors so GPU textures are not rebuilt each frame.
#[derive(Default)]
struct Pictures(Vec<(usize, Ink, Arc<RenderImage>)>);

impl Global for Pictures {}

fn picture(bytes: &[u8], printed: bool, cx: &mut App) -> Option<Arc<RenderImage>> {
	let tokens = &cx.look().tokens;
	let ink = (!printed).then(|| (rgb(tokens.text.one), rgb(tokens.surface.page)));
	let key = bytes.as_ptr() as usize;
	let kept = cx.default_global::<Pictures>();
	if let Some((_, _, picture)) = kept.0.iter().find(|(id, made, _)| *id == key && *made == ink) {
		return Some(picture.clone());
	}
	match drawn(bytes, ink) {
		Ok(picture) => {
			kept.0.push((key, ink, picture.clone()));
			Some(picture)
		}
		Err(why) => {
			eprintln!("[lesson] the printed page could not be drawn: {why}");
			None
		}
	}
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

/// The page being read, small and as printed, beside its file's name and its page.
pub(crate) fn reading_row(data: &FigureData, cx: &mut App) -> AnyElement {
	let picture = picture(&data.bytes, true, cx);
	let tokens = &cx.look().tokens;
	let small = div().w(px(56.)).aspect_ratio(SHAPE).flex_none().rounded(px(3.)).overflow_hidden().children(picture.map(|picture| img(ImageSource::Render(picture)).size_full()));
	let words = div()
		.flex()
		.flex_col()
		.min_w_0()
		.child(Words::new(data.file.clone(), Role::Body, tokens.text.two).named("lesson", "reading-file").cut())
		.child(Words::new(data.page_label.clone(), Role::Ui, tokens.text.three).named("lesson", "reading-page"));
	div().flex().items_center().gap(px(12.)).child(small).child(words).into_any_element()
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
		img.write_to(&mut Cursor::new(&mut encoded), ImageFormat::Png).unwrap();
		let picture = drawn(&encoded, None).unwrap();
		let size = picture.size(0);
		assert_eq!((size.width.0, size.height.0), (12, 6));
	}
}
