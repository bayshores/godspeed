//! Color in the window, after the Zen browser's recipe: the fog drawn gray, a black layer over it,
//! then the fog's own color mixed with Zen's dark base at a middle alpha. The words take a trace
//! of the open space's color.

use gpui_kit::{Hsla, Rgba, rgb};
use gs_core::contracts::oklch::{Oklch, oklch_of, rgb_of};
use gs_core::contracts::space::SPACE_VIVID;

use crate::records::spaces::Space;

/// The tint's alpha (Zen's default).
pub(crate) const TINT_ALPHA: f32 = 0.376;
/// Zen's dark base and its share of the tint: M = 0.85 C + 0.15 #131313, per sRGB channel.
const BASE: u32 = 0x131313;
const BASE_SHARE: f32 = 0.15;
/// The words are this much of the space's color, the rest white.
const WORDS_SHARE: f32 = 0.12;

/// `fill` as seen laid over the opaque `under`: how a see-through fill or word looks on screen,
/// the one way contrast is judged on glass.
pub(crate) fn seen(fill: Hsla, under: Hsla) -> Hsla {
	Hsla { a: 1., ..mix(Hsla { a: 1., ..under }, Hsla { a: 1., ..fill }, fill.a) }
}

/// `top` laid over `under`, both see-through, as one color.
pub(crate) fn over(top: Hsla, under: Hsla) -> Hsla {
	let alpha = top.a + under.a * (1. - top.a);
	if alpha <= 0. {
		return under;
	}
	let (t, u) = (top.to_rgb(), under.to_rgb());
	let channel = |above: f32, below: f32| (above * top.a + below * under.a * (1. - top.a)) / alpha;
	Rgba { r: channel(t.r, u.r), g: channel(t.g, u.g), b: channel(t.b, u.b), a: alpha }.into()
}

/// The color of the space at `index`; a page with no space takes the first.
pub(crate) fn space_color(index: Option<usize>) -> Hsla {
	rgb(SPACE_VIVID[index.unwrap_or(0) % SPACE_VIVID.len()]).into()
}

/// The lightness every space color is drawn at, Blue's, so the words stay readable on any hue.
pub(crate) fn held_lightness() -> f64 {
	oklch_of(SPACE_VIVID[0]).lightness
}

/// A free color as drawn: its hue and strength at the held lightness.
pub(crate) fn free_color(pick: Oklch) -> Hsla {
	rgb(rgb_of(Oklch { lightness: held_lightness(), ..pick })).into()
}

/// The color `space` is drawn in: its free color, or its one of the eight.
pub(crate) fn of_space(space: &Space) -> Hsla {
	space.tint.map_or_else(|| space_color(Some(space.color_index)), free_color)
}

/// `a` to `b` by `t`, channel by channel in sRGB.
pub(crate) fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
	let (a, b) = (a.to_rgb(), b.to_rgb());
	let lerp = |x: f32, y: f32| x + (y - x) * t;
	Rgba { r: lerp(a.r, b.r), g: lerp(a.g, b.g), b: lerp(a.b, b.b), a: lerp(a.a, b.a) }.into()
}

/// The wash laid over the fog for its color `color`.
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
	fn a_fill_is_seen_over_the_page() {
		let half_white = seen(gpui_kit::white().opacity(0.5), rgb(0x5b7590).into());
		assert_eq!(bytes(half_white), [173, 186, 200]);
		assert_eq!(half_white.a, 1.);
	}

	#[test]
	fn a_free_color_holds_blues_lightness_on_every_hue() {
		for hue in [0., 60., 120., 200., 300.] {
			let drawn = free_color(Oklch { lightness: 0.3, chroma: 0.12, hue }).to_rgb();
			let [r, g, b] = [drawn.r, drawn.g, drawn.b].map(|v| (v * 255.).round() as u32);
			assert!((oklch_of((r << 16) | (g << 8) | b).lightness - held_lightness()).abs() < 0.01, "hue {hue}");
		}
	}

	#[test]
	fn a_space_takes_its_own_color_and_home_the_first() {
		assert_eq!(space_color(Some(3)), rgb(0xf47d6f).into());
		assert_eq!(space_color(Some(8)), space_color(Some(0)));
	}
}
