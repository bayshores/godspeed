//! Reading a drawn frame's pixels and the WCAG contrast between them: the one way every check of
//! the gate measures what it sees.

use std::sync::OnceLock;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Hsla, Pixels, px};
use image::{Rgba, RgbaImage};

use super::{step_asked, step_frame};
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

fn luma_of(linear: &[f64; 256], pixel: Rgba<u8>) -> f64 {
	luminance_of_linear([linear[pixel.0[0] as usize], linear[pixel.0[1] as usize], linear[pixel.0[2] as usize]])
}

/// Clamped RGBA pixel rectangle inside a `Picture`.
struct PixelRegion<'a> {
	raw: &'a [u8],
	stride: usize,
	x0: usize,
	x1: usize,
	y0: usize,
	y1: usize,
	count: usize,
}

impl<'a> PixelRegion<'a> {
	fn of(picture: &'a Picture, bounds: Bounds<Pixels>) -> Option<Self> {
		let image = &picture.image;
		let width = image.width();
		let at = |v: Pixels, most: u32| ((f32::from(v) * picture.scale).round().max(0.) as u32).min(most);
		let (x0, x1) = (at(bounds.left(), width) as usize, at(bounds.right(), width) as usize);
		let (y0, y1) = (at(bounds.top(), image.height()) as usize, at(bounds.bottom(), image.height()) as usize);
		(x0 < x1 && y0 < y1).then(|| Self { raw: image.as_raw(), stride: width as usize * 4, x0, x1, y0, y1, count: (x1 - x0) * (y1 - y0) })
	}

	fn rows(&self) -> impl Iterator<Item = &'a [[u8; 4]]> + '_ {
		(self.y0..self.y1).map(|y| self.raw[y * self.stride + self.x0 * 4..y * self.stride + self.x1 * 4].as_chunks::<4>().0)
	}
}

/// Every device pixel of `picture` inside `bounds`.
pub(super) fn pixels_in(picture: &Picture, bounds: Bounds<Pixels>) -> Vec<Rgba<u8>> {
	let Some(region) = PixelRegion::of(picture, bounds) else { return Vec::new() };
	let mut out = Vec::with_capacity(region.count);
	for row in region.rows() {
		for &chunk in row {
			out.push(Rgba(chunk));
		}
	}
	out
}

/// The pixel of middle brightness among `pixels`: the ground most of them show.
pub(super) fn middle_tone(pixels: Vec<Rgba<u8>>) -> Option<Rgba<u8>> {
	if pixels.is_empty() {
		return None;
	}
	let linear = linear_u8();
	let mut keyed: Vec<(f64, Rgba<u8>)> = pixels.into_iter().map(|pixel| (luma_of(linear, pixel), pixel)).collect();
	let middle = keyed.len() / 2;
	Some(keyed.select_nth_unstable_by(middle, |a, b| a.0.total_cmp(&b.0)).1.1)
}

/// How far down the window the middle of what is drawn in `area` is, from the first row that differs
/// from the area's own top left corner to the last, or `None` for an empty area.
pub(super) fn drawn_middle(picture: &Picture, area: Bounds<Pixels>) -> Option<f32> {
	let region = PixelRegion::of(picture, area)?;
	let ground = Rgba(*region.rows().next()?.first()?);
	let drawn: Vec<usize> = region.rows().enumerate().filter(|(_, row)| row.iter().any(|pixel| max_channel_diff(Rgba(*pixel), ground) > 40)).map(|(at, _)| at).collect();
	let middle = (drawn.first()? + drawn.last()? + 1) as f32 / 2.;
	Some((region.y0 as f32 + middle) / picture.scale)
}

/// Finds the median ground pixel and the strongest contrast against it inside `bounds` in one pass
/// over the image bytes. Because WCAG contrast is strictly monotonic in luminance on each side of
/// the ground, only the darkest and brightest pixels need to be compared against it.
pub(super) fn contrast_span(picture: &Picture, bounds: Bounds<Pixels>) -> Option<(f64, Rgba<u8>, Rgba<u8>)> {
	let region = PixelRegion::of(picture, bounds)?;
	let linear = linear_u8();
	let mut keyed: Vec<(f64, Rgba<u8>)> = Vec::with_capacity(region.count);
	let mut min_entry: Option<(f64, Rgba<u8>)> = None;
	let mut max_entry: Option<(f64, Rgba<u8>)> = None;
	for row in region.rows() {
		for &chunk in row {
			let pixel = Rgba(chunk);
			let luma = luma_of(linear, pixel);
			let entry = (luma, pixel);
			if min_entry.is_none_or(|best| luma < best.0) {
				min_entry = Some(entry);
			}
			if max_entry.is_none_or(|best| luma > best.0) {
				max_entry = Some(entry);
			}
			keyed.push(entry);
		}
	}
	let middle = keyed.len() / 2;
	let (ground_luma, ground) = *keyed.select_nth_unstable_by(middle, |a, b| a.0.total_cmp(&b.0)).1;
	let (min_luma, min_pixel) = min_entry?;
	let (max_luma, max_pixel) = max_entry?;
	let min_ratio = contrast_of_luminance(min_luma, ground_luma);
	let max_ratio = contrast_of_luminance(max_luma, ground_luma);
	if max_ratio > min_ratio { Some((max_ratio, max_pixel, ground)) } else { Some((min_ratio, min_pixel, ground)) }
}

pub(super) fn pixel_luminance(pixel: Rgba<u8>) -> f64 {
	luma_of(linear_u8(), pixel)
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

/// Where the part named `name` is drawn now, if it is.
pub(super) fn bounds_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) -> Option<Bounds<Pixels>> {
	cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(name.to_owned().into())).map(|found| found.bounds())).unwrap()
}

/// How much ink the words in `words` show: the sum of how far each pixel of their box is from the
/// glass just left of it, so a fade changes it by nearly the share it fades by.
pub(super) fn ink_in(picture: &Picture, words: Bounds<Pixels>) -> u64 {
	let glass = sample_pixel(picture, words.left() - px(2.), words.top() + words.size.height / 2.);
	pixels_in(picture, words).into_iter().map(|pixel| u64::from(max_channel_diff(pixel, glass))).sum()
}

/// The part of `picture` inside `bounds`, at half its size, one frame of a film.
pub(super) fn crop(picture: &Picture, bounds: Bounds<Pixels>) -> RgbaImage {
	let at = |value: Pixels| (f32::from(value) * picture.scale).round().max(0.) as u32;
	let (left, top) = (at(bounds.left()).min(picture.image.width() - 1), at(bounds.top()).min(picture.image.height() - 1));
	let (width, height) = (at(bounds.size.width).min(picture.image.width() - left).max(1), at(bounds.size.height).min(picture.image.height() - top).max(1));
	let part = image::imageops::crop_imm(&picture.image, left, top, width, height).to_image();
	image::imageops::resize(&part, (width / 2).max(1), (height / 2).max(1), image::imageops::FilterType::Lanczos3)
}

/// Keeps `frames` side by side, `columns` to a row, as the picture `name`, for a person to look at.
pub(super) fn keep_film(name: &str, frames: &[RgbaImage], columns: usize) {
	let Some(first) = frames.first() else { return };
	let (width, height) = (first.width(), first.height());
	let rows = frames.len().div_ceil(columns) as u32;
	let mut sheet = RgbaImage::from_pixel((width + 4) * columns as u32, (height + 4) * rows, Rgba([72, 72, 76, 255]));
	for (at, frame) in frames.iter().enumerate() {
		image::imageops::overlay(&mut sheet, frame, i64::from((at % columns) as u32 * (width + 4)), i64::from((at / columns) as u32 * (height + 4)));
	}
	crate::headless::keep(&sheet, name);
}

/// How many pixels of `words` stand well clear of the glass beside them: the letters, not the
/// faint edge of a room.
pub(super) fn lit_in(picture: &Picture, words: Bounds<Pixels>) -> u64 {
	let glass = sample_pixel(picture, words.left() - px(2.), words.top() + words.size.height / 2.);
	pixels_in(picture, words).into_iter().filter(|pixel| max_channel_diff(*pixel, glass) >= 50).count() as u64
}

/// `sample` of each of `frames` frames of a window that draws only the frames it asks for, as a
/// quiet window does: the first is drawn by the change itself, and a frame nobody asked for is the
/// frame before again, so a part that stops asking while it moves ends the film unfinished.
/// `change` runs before each frame and says whether it changed what the window shows.
pub(super) fn asked_film<T: Clone>(
	cx: &mut HeadlessAppContext,
	window: AnyWindowHandle,
	frames: usize,
	mut change: impl FnMut(&mut HeadlessAppContext, usize) -> bool,
	mut sample: impl FnMut(&mut HeadlessAppContext, &Picture) -> T,
) -> Vec<T> {
	let mut film: Vec<T> = Vec::new();
	for at in 0..frames {
		let changed = change(cx, at);
		let drew = if at == 0 || changed {
			step_frame(cx, window);
			true
		} else {
			step_asked(cx, window)
		};
		match film.last().cloned() {
			Some(last) if !drew => film.push(last),
			_ => {
				let picture = crate::headless::capture(cx, window);
				film.push(sample(cx, &picture));
			}
		}
	}
	film
}

/// The average brightness of the pixels in `bounds`, 0 to 255.
pub(super) fn mean_light(picture: &Picture, bounds: Bounds<Pixels>) -> f32 {
	let pixels = pixels_in(picture, bounds);
	pixels.iter().map(|pixel| f32::from(pixel.0[0]) + f32::from(pixel.0[1]) + f32::from(pixel.0[2])).sum::<f32>() / (3. * pixels.len().max(1) as f32)
}

/// How many of `inks` (frames of words, by `lit_in`) are between a tenth and nine tenths of `full`:
/// the frames a fade is seen in.
pub(super) fn mid_frames(inks: impl IntoIterator<Item = u64>, full: u64) -> usize {
	inks.into_iter().filter(|ink| ink * 10 > full && ink * 10 < full * 9).count()
}

/// What a row's room and words show on one frame: the room's height, if it is drawn, and the ink
/// of the words (their pixels clear of the glass).
#[derive(Clone)]
pub(super) struct Seen {
	pub(super) room: Option<f32>,
	pub(super) ink: u64,
}

/// `room` and `words` (the first of these names that is drawn: a row that leaves is drawn under
/// another name) as the window draws them in `picture`, taken now: the ink counts only what the
/// room shows of the words.
pub(super) fn seen(cx: &mut HeadlessAppContext, window: AnyWindowHandle, picture: &Picture, (room, words): (&str, &[&str])) -> Seen {
	let room = bounds_of(cx, window, room);
	let ink = words.iter().find_map(|name| bounds_of(cx, window, name)).zip(room).map_or(0, |(words, room)| lit_in(picture, words.intersect(&room)));
	Seen { room: room.map(|room| f32::from(room.size.height)), ink }
}

/// On no frame do the words show (more than an eighth of `full` ink) while their room is under 85%
/// open.
pub(super) fn never_cut(frames: &[Seen], (full_room, full_ink): (f32, u64), what: &str) {
	for (at, frame) in frames.iter().enumerate() {
		if frame.room.is_some_and(|room| room < full_room * 0.85) {
			assert!(frame.ink * 8 <= full_ink, "frame {at}: {what} shows {} of {full_ink} of its words with its room {:?} of {full_room}", frame.ink, frame.room);
		}
	}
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
