//! Reading a drawn frame's pixels and the WCAG contrast between them: the one way every check of
//! the gate measures what it sees.

use gpui_kit::{Bounds, Hsla, Pixels};
use image::Rgba;

use crate::headless::Picture;
use crate::look::derive_theme::{contrast_ratio, luminance};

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
	a.0.iter().zip(b.0).take(3).map(|(x, y)| x.abs_diff(y)).max().unwrap_or(0)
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
	let at = |v: Pixels, most: u32| ((f32::from(v) * picture.scale).round().max(0.) as u32).min(most);
	let (x0, x1) = (at(bounds.left(), image.width()), at(bounds.right(), image.width()));
	let (y0, y1) = (at(bounds.top(), image.height()), at(bounds.bottom(), image.height()));
	(y0..y1).flat_map(|y| (x0..x1).map(move |x| *image.get_pixel(x, y))).collect()
}

/// The pixel of middle brightness among `pixels`: the ground most of them show.
pub(super) fn middle_tone(mut pixels: Vec<Rgba<u8>>) -> Option<Rgba<u8>> {
	if pixels.is_empty() {
		return None;
	}
	let middle = pixels.len() / 2;
	Some(*pixels.select_nth_unstable_by(middle, |a, b| pixel_luminance(*a).total_cmp(&pixel_luminance(*b))).1)
}

pub(super) fn rgb_of(pixel: Rgba<u8>) -> [f64; 3] {
	[pixel.0[0], pixel.0[1], pixel.0[2]].map(|channel| f64::from(channel) / 255.)
}

pub(super) fn pixel_luminance(pixel: Rgba<u8>) -> f64 {
	luminance(rgb_of(pixel))
}

pub(super) fn pixel_contrast(a: Rgba<u8>, b: Rgba<u8>) -> f64 {
	contrast_ratio(rgb_of(a), rgb_of(b))
}

/// `ink` painted over the pixel `ground`, as the frame shows it.
pub(super) fn painted_over(ink: Hsla, ground: Rgba<u8>) -> Rgba<u8> {
	let ink = ink.to_rgb();
	let channel = |top: f32, bottom: u8| (top * 255. * ink.a + f32::from(bottom) * (1. - ink.a)).round().clamp(0., 255.) as u8;
	Rgba([channel(ink.r, ground.0[0]), channel(ink.g, ground.0[1]), channel(ink.b, ground.0[2]), 255])
}
