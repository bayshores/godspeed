//! What the window draws behind its glass, and the page as seen where words are hardest to read
//! for that background: every contrast floor is judged there. The fog is washed in the one color the
//! learner picked for it; the desktop, the learner's picture and a plain color stay as they are.
//! No background follows the open space.

use std::sync::Arc;

use gpui_kit::{Hsla, RenderImage, rgb};
use gs_core::contracts::oklch::{Oklch, oklch_of, rgb_of};
use gs_core::records::settings_look::{BACKGROUND_MAX_LIGHTNESS, DARKNESS_LEAST, DARKNESS_MAX, DARKNESS_START, FOG_COLOR_START, FOG_LIGHTEST_GRAY};

use super::tint::{layer, seen};

/// The darkness up to which the fog's color shows whole. Above it the color fades with the
/// darkness and is gone at the most, so the most darkness is black on every background.
const WASH_FADES_FROM: f32 = 0.6;

/// The background as drawn.
#[derive(Clone)]
pub(crate) enum Backdrop {
	/// The gray fog picture, washed in this color (`tint::layer`).
	Fog(Hsla),
	/// The Mac's blurred desktop behind a see-through window.
	SeeThrough,
	/// The learner's softened picture, decoded.
	Picture(Arc<RenderImage>),
	/// A plain color, already held dark enough to read (`plain`).
	Color(Hsla),
}

impl Backdrop {
	/// The fog in the color a new learner starts with.
	pub(crate) fn fog_start() -> Backdrop {
		Backdrop::fog(FOG_COLOR_START)
	}

	/// The fog in the saved color `rgb`, held at the lightness its strips give, so a color no strip
	/// could save is drawn as one they could.
	pub(crate) fn fog(rgb: u32) -> Backdrop {
		Backdrop::Fog(super::tint::free_color(gs_core::contracts::oklch::oklch_of(rgb)))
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
			(Backdrop::Color(a), Backdrop::Color(b)) | (Backdrop::Fog(a), Backdrop::Fog(b)) => a == b,
			_ => self.same_kind(other),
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

/// What a part over words is on a see-through window, evenly: the desktop cannot be drawn inside
/// it. Dark and a little cool, so with the darkness and the panel's black over it a pop-up reads as
/// the same dark glass as the page around it, never as a gray slab. The page itself stays judged as
/// the fog's lightest gray, since the desktop behind it is unknown.
pub(crate) fn plate() -> Hsla {
	gpui_kit::hsla(0.65, 0.12, 0.20, 1.)
}

/// What lies under the glass at its lightest, for the background being drawn.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Ground {
	/// The background itself, opaque.
	under: Hsla,
	/// The background as a part over words holds it, opaque: itself, or the plate where it is
	/// the desktop.
	in_part: Hsla,
	/// Black over it at this alpha.
	pub(crate) darkness: f32,
	/// The fog's color washed over the darkness, where the background is the fog.
	wash: Option<Hsla>,
	/// Whether the background is a picture, the learner's or the desktop, whose colors show
	/// through a key's glass.
	pictured: bool,
}

impl Ground {
	pub(crate) fn of(backdrop: &Backdrop, darkness: f32) -> Ground {
		let under = match backdrop {
			Backdrop::Color(color) => *color,
			Backdrop::Fog(_) | Backdrop::SeeThrough | Backdrop::Picture(_) => gpui_kit::hsla(0., 0., FOG_LIGHTEST, 1.),
		};
		let wash = match backdrop {
			Backdrop::Fog(color) => {
				let left = 1. - ((darkness - WASH_FADES_FROM) / (DARKNESS_MAX as f32 - WASH_FADES_FROM)).clamp(0., 1.);
				Some(layer(*color).opacity(left))
			}
			_ => None,
		};
		let in_part = if matches!(backdrop, Backdrop::SeeThrough) { plate() } else { under };
		Ground { under, in_part, darkness, wash, pictured: matches!(backdrop, Backdrop::Picture(_) | Backdrop::SeeThrough) }
	}

	/// The fog at the darkness a new learner starts with.
	pub(crate) fn start() -> Ground {
		Ground::of(&Backdrop::fog_start(), DARKNESS_START as f32)
	}

	/// The window's page as seen: the background under the darkness, and the fog's wash over that.
	/// Opaque.
	pub(crate) fn page(self) -> Hsla {
		self.seen(self.under)
	}

	/// The background inside a part over words as seen, opaque: the page, or on a see-through
	/// window the plate under the darkness.
	pub(crate) fn in_part(self) -> Hsla {
		self.seen(self.in_part)
	}

	fn seen(self, under: Hsla) -> Hsla {
		let dark = seen(gpui_kit::black().opacity(self.darkness), under);
		self.wash.map_or(dark, |wash| seen(wash, dark))
	}

	/// The fog's wash over the window, or None for a background that has none.
	pub(crate) fn wash(self) -> Option<Hsla> {
		self.wash
	}

	/// How much of its frost gray a key's glass lays under its own fill, so a picture's colors
	/// behind it are held back and its edge reads: `FROST_MOST` at the least darkness, none from
	/// the start darkness on, where the darkness holds the picture back itself. The fog and a
	/// plain color are even, so a key on them needs none.
	pub(crate) fn frost(self) -> f32 {
		if !self.pictured {
			return 0.;
		}
		let (least, start) = (DARKNESS_LEAST as f32, DARKNESS_START as f32);
		FROST_MOST * ((start - self.darkness) / (start - least)).clamp(0., 1.)
	}
}

/// The most of its frost gray a key lays under its fill over a picture.
const FROST_MOST: f32 = 0.85;

/// The page's gray at the start darkness, 0 to 1, as a picture's page is judged there.
pub(crate) fn start_gray() -> f32 {
	FOG_LIGHTEST * (1. - DARKNESS_START as f32)
}

/// How dark the panel reads inside, its own shadow under its fill: black 40% as seen.
pub(crate) const PANEL_SEEN: f32 = 0.40;

/// The panel as seen over `under`, opaque: the fill for a part that cannot draw the window's
/// background inside itself (GPUI Kit's own pop-ups, the page map).
pub(crate) fn panel(under: Hsla) -> Hsla {
	seen(gpui_kit::black().opacity(PANEL_SEEN), under)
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
	fn the_page_is_the_dark_fog_under_its_wash() {
		assert_eq!(bytes(Ground::start().page()), [91, 117, 144]);
	}

	#[test]
	fn only_the_fog_is_washed_and_a_light_color_is_held_dark() {
		let color = Ground::of(&Backdrop::Color(plain(0x10141a)), 0.);
		assert_eq!(bytes(color.page()), [0x10, 0x14, 0x1a]);
		assert!(oklch_of(rgb_hex(plain(0xf0f0f0))).lightness <= BACKGROUND_MAX_LIGHTNESS + 0.005);
		let (fog, desktop) = (Ground::of(&Backdrop::Fog(space_color(Some(3))), 0.3), Ground::of(&Backdrop::SeeThrough, 0.3));
		assert!(fog.wash().is_some() && desktop.wash().is_none() && color.wash().is_none(), "only the fog is washed");
	}

	#[test]
	fn the_fogs_color_is_whole_up_to_its_fade_and_gone_at_the_most_darkness() {
		for index in 0..8 {
			let fog = Backdrop::Fog(space_color(Some(index)));
			let whole = layer(space_color(Some(index))).a;
			assert_eq!(Ground::of(&fog, WASH_FADES_FROM).wash().map(|w| w.a), Some(whole), "space color {index}");
			assert_eq!(bytes(Ground::of(&fog, DARKNESS_MAX as f32).page()), [0, 0, 0], "space color {index}");
		}
	}

	fn rgb_hex(color: Hsla) -> u32 {
		let [r, g, b] = bytes(color);
		(u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
	}
}
