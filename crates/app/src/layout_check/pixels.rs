//! Reading a drawn frame's pixels and the WCAG contrast between them: the one way every check of
//! the gate measures what it sees.

use std::sync::OnceLock;

use gpui_kit::{Bounds, Hsla, Pixels};
use image::Rgba;

use crate::headless::Picture;
use crate::look::derive_theme::{contrast_of_luminance, luminance_of_linear, to_linear};

/// Linearized sRGB values for every `u8` channel (`0..=255`), matching `derive_theme::to_linear`.
fn linear_u8() -> &'static [f64; 256] {
	static TABLE: OnceLock<[f64; 256]> = OnceLock::new();
	TABLE.get_or_init(|| std::array::from_fn(|channel| to_linear(f64::from(channel as u8) / 255.)))
}

/// How many pixels inside `bounds` differ between two pictures of one window by more than `by`
/// levels in some channel.
pub(super) fn differing_from(a: &Picture, b: &Picture, bounds: Bounds<Pixels>, by: u8) -> usize {
	let to_pixel = |at: Pixels| (f32::from(at) * a.scale).round() as u32;
	let (left, top) = (to_pixel(bounds.left()), to_pixel(bounds.top()));
	let right = to_pixel(bounds.right()).min(a.image.width()).min(b.image.width());
	let bottom = to_pixel(bounds.bottom()).min(a.image.height()).min(b.image.height());
	(top..bottom).flat_map(|y| (left..right).map(move |x| (x, y))).filter(|&(x, y)| a.image.get_pixel(x, y).0.iter().zip(b.image.get_pixel(x, y).0).any(|(p, q)| p.abs_diff(q) > by)).count()
}

/// Largest per-channel RGB difference between two RGBA pixels.
pub(super) fn max_channel_diff(a: Rgba<u8>, b: Rgba<u8>) -> u8 {
	a.0[0].abs_diff(b.0[0]).max(a.0[1].abs_diff(b.0[1])).max(a.0[2].abs_diff(b.0[2]))
}

/// Samples a rendered headless `Picture` at logical point `(x, y)`.
pub(super) fn sample_pixel(picture: &Picture, x: Pixels, y: Pixels) -> Rgba<u8> {
	let px_x = (f32::from(x) * picture.scale).round().clamp(0., (picture.image.width().saturating_sub(1)) as f32) as u32;
	let px_y = (f32::from(y) * picture.scale).round().clamp(0., (picture.image.height().saturating_sub(1)) as f32) as u32;
	*picture.image.get_pixel(px_x, px_y)
}

/// Every device pixel of `picture` inside `bounds`.
pub(super) fn pixels_in(picture: &Picture, bounds: Bounds<Pixels>) -> Vec<Rgba<u8>> {
	let image = &picture.image;
	let width = image.width();
	let at = |v: Pixels, most: u32| ((f32::from(v) * picture.scale).round().max(0.) as u32).min(most);
	let (x0, x1) = (at(bounds.left(), width) as usize, at(bounds.right(), width) as usize);
	let (y0, y1) = (at(bounds.top(), image.height()) as usize, at(bounds.bottom(), image.height()) as usize);
	if x0 >= x1 || y0 >= y1 {
		return Vec::new();
	}
	let stride = width as usize * 4;
	let raw = image.as_raw();
	let mut out = Vec::with_capacity((x1 - x0) * (y1 - y0));
	for y in y0..y1 {
		let row = &raw[y * stride + x0 * 4..y * stride + x1 * 4];
		for &chunk in row.as_chunks::<4>().0 {
			out.push(Rgba(chunk));
		}
	}
	out
}

/// The pixel of middle brightness among `pixels`: the ground most of them show.
pub(super) fn middle_tone(mut pixels: Vec<Rgba<u8>>) -> Option<Rgba<u8>> {
	if pixels.is_empty() {
		return None;
	}
	let middle = pixels.len() / 2;
	Some(*pixels.select_nth_unstable_by(middle, |a, b| pixel_luminance(*a).total_cmp(&pixel_luminance(*b))).1)
}

pub(super) fn pixel_luminance(pixel: Rgba<u8>) -> f64 {
	let linear = linear_u8();
	luminance_of_linear([linear[pixel.0[0] as usize], linear[pixel.0[1] as usize], linear[pixel.0[2] as usize]])
}

pub(super) fn pixel_contrast(a: Rgba<u8>, b: Rgba<u8>) -> f64 {
	contrast_of_luminance(pixel_luminance(a), pixel_luminance(b))
}

/// `ink` painted over the pixel `ground`, as the frame shows it.
pub(super) fn painted_over(ink: Hsla, ground: Rgba<u8>) -> Rgba<u8> {
	let ink = ink.to_rgb();
	let channel = |top: f32, bottom: u8| (top * 255. * ink.a + f32::from(bottom) * (1. - ink.a)).round().clamp(0., 255.) as u8;
	Rgba([channel(ink.r, ground.0[0]), channel(ink.g, ground.0[1]), channel(ink.b, ground.0[2]), 255])
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::look::derive_theme::{contrast_ratio, luminance};

	#[test]
	fn lookup_luminance_and_contrast_match_derive_theme_exactly() {
		let samples = [Rgba([0, 0, 0, 255]), Rgba([10, 11, 12, 255]), Rgba([42, 128, 210, 255]), Rgba([255, 255, 255, 255])];
		let rgb = |p: Rgba<u8>| [f64::from(p.0[0]) / 255., f64::from(p.0[1]) / 255., f64::from(p.0[2]) / 255.];
		for a in samples {
			assert_eq!(pixel_luminance(a), luminance(rgb(a)));
			for b in samples {
				assert_eq!(pixel_contrast(a, b), contrast_ratio(rgb(a), rgb(b)));
			}
		}
	}
}
