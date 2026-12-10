//! The window's tint, after the Zen browser's recipe: the fog drawn gray, a black dark layer over
//! it, then the open space's color mixed with Zen's dark base at a middle alpha. The words take a
//! trace of the same color.

use gpui_kit::{Hsla, Rgba, rgb};

/// Each space's color, by its stored index (1 to 8 is 0 to 7 here): one Oklch hue per space at
/// Blue's lightness and chroma, so every space reads as colored and its words stay readable.
pub(crate) const VIVID: [u32; 8] = [0x5aa9ff, 0xd682d5, 0x44c07d, 0xf47d6f, 0xc6a200, 0x00bdba, 0xa4af2c, 0xeb893e];

/// The dark layer over the fog: black at this alpha.
pub(crate) const DARK_LAYER: f32 = 0.30;
/// The tint's alpha (Zen's default).
pub(crate) const TINT_ALPHA: f32 = 0.376;
/// Zen's dark base and its share of the tint: M = 0.85 C + 0.15 #131313, per sRGB channel.
const BASE: u32 = 0x131313;
const BASE_SHARE: f32 = 0.15;
/// The words are this much of the space's color, the rest white.
const WORDS_SHARE: f32 = 0.12;

/// The fog's gray at its lightest, 0 to 1: where words are hardest to read.
const FOG_LIGHTEST: f32 = 141. / 255.;

/// The window's page at the fog's lightest point for the space color `color`, as seen: the fog's
/// gray under the dark layer and the tint over that. Opaque; the floor contrast is judged on.
pub(crate) fn page(color: Hsla) -> Hsla {
	let gray = FOG_LIGHTEST * (1. - DARK_LAYER);
	seen(layer(color), Rgba { r: gray, g: gray, b: gray, a: 1. }.into())
}

/// How dark the panel reads inside, its own shadow under its fill: black 40% as seen.
const PANEL_SEEN: f32 = 0.40;

/// The panel as seen over the page for the space color `color`, opaque: the fill for a part that
/// cannot draw the window's background inside itself (GPUI Kit's own pop-ups, the page map).
pub(crate) fn panel(color: Hsla) -> Hsla {
	seen(gpui_kit::black().opacity(PANEL_SEEN), page(color))
}

/// `fill` as seen laid over the opaque `under`: how a see-through fill or word looks on screen,
/// the one way contrast is judged on glass.
pub(crate) fn seen(fill: Hsla, under: Hsla) -> Hsla {
	Hsla { a: 1., ..mix(Hsla { a: 1., ..under }, Hsla { a: 1., ..fill }, fill.a) }
}

/// The color of the space at `index`; Home, which has no space, takes the first.
pub(crate) fn space_color(index: Option<usize>) -> Hsla {
	rgb(VIVID[index.unwrap_or(0) % VIVID.len()]).into()
}

/// `a` to `b` by `t`, channel by channel in sRGB.
pub(crate) fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
	let (a, b) = (a.to_rgb(), b.to_rgb());
	let lerp = |x: f32, y: f32| x + (y - x) * t;
	Rgba { r: lerp(a.r, b.r), g: lerp(a.g, b.g), b: lerp(a.b, b.b), a: lerp(a.a, b.a) }.into()
}

/// The tint laid over the whole window for the space color `color`.
pub(crate) fn layer(color: Hsla) -> Hsla {
	mix(color, rgb(BASE).into(), BASE_SHARE).opacity(TINT_ALPHA)
}

/// The words' color, at full strength, for the space color `color`.
pub(crate) fn words(color: Hsla) -> Hsla {
	mix(gpui_kit::white(), color, WORDS_SHARE)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn bytes(color: Hsla) -> [u8; 3] {
		let c = color.to_rgb();
		[c.r, c.g, c.b].map(|v| (v * 255.).round() as u8)
	}

	#[test]
	fn blue_tints_and_words_as_the_spec_measures() {
		let blue = space_color(None);
		let tint = layer(blue);
		assert_eq!(bytes(tint), [79, 147, 220]);
		assert!((tint.a - TINT_ALPHA).abs() < 1e-4);
		assert_eq!(bytes(words(blue)), [235, 245, 255]);
	}

	#[test]
	fn the_page_is_the_dark_fog_under_the_tint_and_a_fill_is_seen_over_it() {
		let blue = space_color(None);
		let light = page(blue);
		assert_eq!(bytes(light), [91, 117, 144]);
		let half_white = seen(gpui_kit::white().opacity(0.5), light);
		assert_eq!(bytes(half_white), [173, 186, 200]);
		assert_eq!(half_white.a, 1.);
	}

	#[test]
	fn a_space_takes_its_own_color_and_home_the_first() {
		assert_eq!(space_color(Some(3)), rgb(0xf47d6f).into());
		assert_eq!(space_color(Some(8)), space_color(Some(0)));
	}
}
