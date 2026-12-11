//! What the window draws behind its glass, and the page as seen where words are hardest to read
//! for that background: every contrast floor is judged there. On the fog and see-through the open
//! space's tint lies over the dark layer; on the learner's picture and a plain color the
//! background stays as chosen, so no tint lies over it.

use std::sync::Arc;

use gpui_kit::{Hsla, RenderImage, rgb};
use gs_core::contracts::oklch::{Oklch, oklch_of, rgb_of};
use gs_core::records::settings_look::{BACKGROUND_MAX_LIGHTNESS, DARK_LAYER_START, FOG_LIGHTEST_GRAY};

use super::tint::{layer, seen};

/// The background as drawn.
#[derive(Clone)]
pub(crate) enum Backdrop {
	Fog,
	/// The Mac's blurred desktop behind a see-through window.
	SeeThrough,
	/// The learner's softened picture, decoded.
	Picture(Arc<RenderImage>),
	/// A plain color, already held dark enough to read (`plain`).
	Color(Hsla),
}

impl Backdrop {
	/// Whether the open space's tint lies over this background.
	pub(crate) fn tinted(&self) -> bool {
		matches!(self, Backdrop::Fog | Backdrop::SeeThrough)
	}

	/// Whether `other` is the same kind of background, and for a picture the same picture: a change
	/// between two that are not fades.
	pub(crate) fn same_kind(&self, other: &Backdrop) -> bool {
		match (self, other) {
			(Backdrop::Picture(a), Backdrop::Picture(b)) => Arc::ptr_eq(a, b),
			_ => std::mem::discriminant(self) == std::mem::discriminant(other),
		}
	}

	/// Whether `other` draws the same background, a picture judged by the decoded copy it holds.
	pub(crate) fn same(&self, other: &Backdrop) -> bool {
		match (self, other) {
			(Backdrop::Picture(a), Backdrop::Picture(b)) => Arc::ptr_eq(a, b),
			(Backdrop::Color(a), Backdrop::Color(b)) => a == b,
			_ => std::mem::discriminant(self) == std::mem::discriminant(other),
		}
	}
}

/// `0xrrggbb` as a plain background draws it: `plain_pick`, as far as sRGB shows it.
pub(crate) fn plain(color: u32) -> Hsla {
	rgb(rgb_of(plain_pick(color))).into()
}

/// The plain color `color` as the window holds it: its hue and strength at its own lightness, no
/// lighter than `BACKGROUND_MAX_LIGHTNESS`. The strips show this pick.
pub(crate) fn plain_pick(color: u32) -> Oklch {
	let picked = oklch_of(color);
	Oklch { lightness: picked.lightness.min(BACKGROUND_MAX_LIGHTNESS), ..picked }
}

/// The fog's gray at its lightest, 0 to 1, which also bounds the learner's picture. The blurred
/// desktop is unknown and is judged as the fog.
const FOG_LIGHTEST: f32 = FOG_LIGHTEST_GRAY as f32 / 255.;

/// What lies under the glass at its lightest, for the background being drawn.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Ground {
	/// The background itself, opaque.
	under: Hsla,
	/// Black over it at this alpha.
	pub(crate) dark_layer: f32,
	/// Whether the space's tint lies over the dark layer.
	tinted: bool,
}

impl Ground {
	pub(crate) fn of(backdrop: &Backdrop, dark_layer: f32) -> Ground {
		let under = match backdrop {
			Backdrop::Color(color) => *color,
			Backdrop::Fog | Backdrop::SeeThrough | Backdrop::Picture(_) => gpui_kit::hsla(0., 0., FOG_LIGHTEST, 1.),
		};
		Ground { under, dark_layer, tinted: backdrop.tinted() }
	}

	/// The fog at the dark layer a new learner starts with.
	pub(crate) fn start() -> Ground {
		Ground::of(&Backdrop::Fog, DARK_LAYER_START as f32)
	}

	/// The window's page for the space color `color`, as seen: the background under the dark layer,
	/// and the tint over that where the background takes it. Opaque.
	pub(crate) fn page(self, color: Hsla) -> Hsla {
		let dark = seen(gpui_kit::black().opacity(self.dark_layer), self.under);
		if self.tinted { seen(layer(color), dark) } else { dark }
	}

	/// The tint over the window for `color`, or None where the background takes no tint.
	pub(crate) fn tint(self, color: Hsla) -> Option<Hsla> {
		self.tinted.then(|| layer(color))
	}
}

/// How dark the panel reads inside, its own shadow under its fill: black 40% as seen.
const PANEL_SEEN: f32 = 0.40;

/// The panel as seen over `page`, opaque: the fill for a part that cannot draw the window's
/// background inside itself (GPUI Kit's own pop-ups, the page map).
pub(crate) fn panel(page: Hsla) -> Hsla {
	seen(gpui_kit::black().opacity(PANEL_SEEN), page)
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::look::tint::space_color;

	#[test]
	fn a_plain_color_is_held_dark_and_a_dark_one_kept() {
		assert!(plain_pick(0xf0f0f0).lightness <= BACKGROUND_MAX_LIGHTNESS);
		assert!((plain_pick(0x10141a).lightness - oklch_of(0x10141a).lightness).abs() < 1e-9, "a dark color keeps its own lightness");
	}

	fn bytes(color: Hsla) -> [u8; 3] {
		let c = color.to_rgb();
		[c.r, c.g, c.b].map(|v| (v * 255.).round() as u8)
	}

	#[test]
	fn the_page_is_the_dark_fog_under_the_tint() {
		assert_eq!(bytes(Ground::start().page(space_color(None))), [91, 117, 144]);
	}

	#[test]
	fn a_plain_color_and_a_picture_take_no_tint_and_a_light_color_is_held_dark() {
		let blue = space_color(None);
		let color = Ground::of(&Backdrop::Color(plain(0x10141a)), 0.);
		assert_eq!(color.page(blue), color.page(space_color(Some(3))), "no tint lies over a plain color");
		assert_eq!(bytes(color.page(blue)), [0x10, 0x14, 0x1a]);
		assert!(oklch_of(rgb_hex(plain(0xf0f0f0))).lightness <= BACKGROUND_MAX_LIGHTNESS + 0.005);
		let picture = Ground::of(&Backdrop::Fog, 0.3);
		assert!(picture.tint(blue).is_some() && color.tint(blue).is_none());
	}

	fn rgb_hex(color: Hsla) -> u32 {
		let [r, g, b] = bytes(color);
		(u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
	}
}
