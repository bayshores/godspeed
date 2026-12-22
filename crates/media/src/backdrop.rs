//! The learner's own background picture, softened once when it is chosen: shrunk, blurred, dimmed
//! when it is light, and saved as JPEG. gpui cannot blur while drawing, so this small copy is what
//! the window draws, scaled to cover it; a softened picture has no fine detail to lose.

use std::io::Cursor;

use gs_core::contracts::oklch::{oklch_of, to_linear, to_srgb};
use gs_core::records::settings_look::FOG_LIGHTEST_GRAY;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, Rgb, RgbImage, imageops};

use crate::attach::{JPEG_QUALITY, eight_bit, orientation_of};
use crate::jpeg;
use crate::resize::resize;

/// The copy's longest side in pixels (the glass lab's); a smaller picture is not enlarged.
const SOFT_SIDE: u32 = 960;
/// The most pixels a chosen picture may have.
pub const MAX_PIXELS: u64 = 100_000_000;
/// Room to decode the largest picture allowed at 16 bits a sample.
const MAX_DECODE_BYTES: u64 = 1024 * 1024 * 1024;
/// The blur's sigma as a share of the copy's longest side: the glass lab's 14 at 960 pixels,
/// frosted with the shapes still there.
const BLUR_SHARE: f32 = 14.0 / 960.0;
/// How many grays the JPEG's rounding can lift the lightest pixel of the saved copy.
const JPEG_ALLOWANCE: u8 = 3;
const ACCEPTED: [ImageFormat; 3] = [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP];

/// The softened copy of a PNG, JPEG or WebP picture of at most 100 million pixels, as JPEG bytes.
/// None for anything else, or a picture that does not decode.
pub fn soften_backdrop(bytes: &[u8]) -> Option<Vec<u8>> {
	let picture = decode(bytes)?;
	let (width, height) = (picture.width(), picture.height());
	let scale = (f64::from(SOFT_SIDE) / f64::from(width.max(height))).min(1.0);
	let side = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
	let picture = if scale < 1.0 { resize(picture, side(width), side(height)) } else { picture };
	let flat = over_black(&picture);
	let mut soft = imageops::fast_blur(&flat, BLUR_SHARE * flat.width().max(flat.height()) as f32);
	dim(&mut soft);
	let mut out = Vec::new();
	DynamicImage::ImageRgb8(soft).write_with_encoder(JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)).ok()?;
	Some(out)
}

/// Whether a saved copy still decodes.
pub fn backdrop_decodes(bytes: &[u8]) -> bool {
	decode(bytes).is_some()
}

/// The picture upright (EXIF turn applied), in 8 bits a sample.
fn decode(bytes: &[u8]) -> Option<DynamicImage> {
	let format = image::guess_format(bytes).ok().filter(|f| ACCEPTED.contains(f))?;
	if format == ImageFormat::Jpeg && !jpeg::is_complete(bytes) {
		return None;
	}
	let mut decoder = ImageReader::with_format(Cursor::new(bytes), format).into_decoder().ok()?;
	let (width, height) = decoder.dimensions();
	if u64::from(width) * u64::from(height) > MAX_PIXELS {
		return None;
	}
	let mut limits = Limits::no_limits();
	limits.max_alloc = Some(MAX_DECODE_BYTES);
	decoder.set_limits(limits).ok()?;
	let orientation = orientation_of(&mut decoder);
	let mut picture = eight_bit(DynamicImage::from_decoder(decoder).ok()?);
	picture.apply_orientation(orientation);
	Some(picture)
}

/// The picture laid over black: a see-through part shows the dark it is drawn on.
fn over_black(picture: &DynamicImage) -> RgbImage {
	let rgba = picture.to_rgba8();
	RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
		let [r, g, b, a] = rgba.get_pixel(x, y).0;
		Rgb([r, g, b].map(|c| ((u32::from(c) * u32::from(a) + 127) / 255) as u8))
	})
}

/// Scales a blurred picture whose lightest pixel is lighter than the fog's lightest gray down to
/// it, less the JPEG's allowance, judged by Oklch lightness so a bright saturated color counts as bright as it looks. The
/// lightest pixel and not a percentile, so a small bright patch (a sun, a window) is bounded too;
/// the blur has already smoothed away single noisy pixels. A darker picture is left.
fn dim(picture: &mut RgbImage) {
	let lightness = |[r, g, b]: [u8; 3]| oklch_of(u32::from_be_bytes([0, r, g, b])).lightness;
	let Some(top) = picture.pixels().map(|p| lightness(p.0)).max_by(f64::total_cmp) else { return };
	let most = lightness([FOG_LIGHTEST_GRAY - JPEG_ALLOWANCE; 3]);
	if top <= most {
		return;
	}
	// Oklch lightness is about the cube root of linear light, so this scale of the light brings
	// the lightest pixel to `most`.
	let keep = (most / top).powi(3);
	let table: Vec<u8> = (0..=255u8).map(|c| to_srgb(to_linear(c) * keep)).collect();
	for pixel in picture.pixels_mut() {
		pixel.0 = pixel.0.map(|c| table[usize::from(c)]);
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use image::{ImageBuffer, Rgba};

	fn encoded(picture: DynamicImage, format: ImageFormat) -> Vec<u8> {
		let mut out = Vec::new();
		picture.write_to(&mut Cursor::new(&mut out), format).unwrap();
		out
	}

	fn copy_of(bytes: &[u8]) -> RgbImage {
		image::load_from_memory(&soften_backdrop(bytes).unwrap()).unwrap().to_rgb8()
	}

	#[test]
	fn a_large_picture_is_shrunk_to_960_and_a_small_one_kept_at_its_size() {
		let large = encoded(DynamicImage::ImageRgb8(RgbImage::from_pixel(4000, 2000, Rgb([20, 30, 40]))), ImageFormat::Png);
		assert_eq!(copy_of(&large).dimensions(), (960, 480));
		let tall = encoded(DynamicImage::ImageRgb8(RgbImage::from_pixel(1000, 3000, Rgb([20, 30, 40]))), ImageFormat::Jpeg);
		assert_eq!(copy_of(&tall).dimensions(), (320, 960));
		let small = encoded(DynamicImage::ImageRgb8(RgbImage::from_pixel(300, 200, Rgb([20, 30, 40]))), ImageFormat::Jpeg);
		assert_eq!(copy_of(&small).dimensions(), (300, 200));
	}

	#[test]
	fn a_light_picture_is_dimmed_to_the_fog_and_a_dark_one_left() {
		let light = copy_of(&encoded(DynamicImage::ImageRgb8(RgbImage::from_pixel(64, 64, Rgb([240, 240, 240]))), ImageFormat::Png));
		let gray = light.get_pixel(32, 32).0[0];
		assert!(gray <= FOG_LIGHTEST_GRAY && gray + 6 >= FOG_LIGHTEST_GRAY, "{gray}");
		let dark = copy_of(&encoded(DynamicImage::ImageRgb8(RgbImage::from_pixel(64, 64, Rgb([40, 60, 80]))), ImageFormat::Png));
		let [r, g, b] = dark.get_pixel(32, 32).0;
		assert!(r.abs_diff(40) <= 3 && g.abs_diff(60) <= 3 && b.abs_diff(80) <= 3, "{:?}", (r, g, b));
	}

	/// A dark picture with one small warm bright patch is dimmed until the saved patch is no lighter
	/// than the fog's lightest gray, judged by Oklch lightness as the dimming is.
	#[test]
	fn a_bright_patch_on_a_dark_picture_is_bounded_by_the_fog() {
		let mut picture = RgbImage::from_pixel(640, 640, Rgb([20, 24, 30]));
		for (x, y) in (300..360).flat_map(|x| (300..360).map(move |y| (x, y))) {
			picture.put_pixel(x, y, Rgb([255, 250, 230]));
		}
		let copy = copy_of(&encoded(DynamicImage::ImageRgb8(picture), ImageFormat::Png));
		let lightness = |[r, g, b]: [u8; 3]| oklch_of(u32::from_be_bytes([0, r, g, b])).lightness;
		let lightest = copy.pixels().map(|p| lightness(p.0)).fold(0., f64::max);
		let fog = lightness([FOG_LIGHTEST_GRAY; 3]);
		assert!(lightest <= fog, "the patch stays at lightness {lightest:.4}, over the fog's {fog:.4}");
	}

	#[test]
	fn a_see_through_part_shows_black() {
		let clear = DynamicImage::ImageRgba8(ImageBuffer::from_pixel(32, 32, Rgba([200, 0, 0, 0])));
		assert_eq!(copy_of(&encoded(clear, ImageFormat::Png)).get_pixel(16, 16).0, [0, 0, 0]);
	}

	#[test]
	fn what_is_not_an_accepted_picture_is_refused() {
		let gif = encoded(DynamicImage::ImageRgb8(RgbImage::from_pixel(8, 8, Rgb([1, 2, 3]))), ImageFormat::Gif);
		assert!(soften_backdrop(&gif).is_none());
		assert!(soften_backdrop(b"not a picture").is_none());
		let jpeg = encoded(DynamicImage::ImageRgb8(RgbImage::from_pixel(64, 64, Rgb([1, 2, 3]))), ImageFormat::Jpeg);
		assert!(backdrop_decodes(&jpeg));
		assert!(!backdrop_decodes(&jpeg[..jpeg.len() / 2]), "a cut-off JPEG does not decode");
	}
}
