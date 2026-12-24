//! The one glass painter. gpui cannot blur behind one element, so a glass part is a see-through
//! fill lit from above and a 1 px rim that fades from its top to its foot; gpui draws a border in
//! one color, so the rim is that border drawn in bands, each clipped to its slice of the height.
//! gpui cuts every rounded quad into five pieces, so the fill and the foot's band are one quad.
//! The panel alone has a shadow. `Scaled` draws a pressed part smaller about its center.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{
	AnyElement, App, Background, BorderStyle, BoxShadow, Bounds, ContentMask, Corners, Element, ElementId, GlobalElementId, Hsla, InspectorElementId, LayoutId, PaintTransform, Pixels,
	Window, canvas, linear_color_stop, linear_gradient, point, px, quad, transparent_black,
};

use crate::look::glass::{Glass, Light, Push, Rim};
use crate::look::ground::PANEL_SEEN;
use crate::look::quiet::TILE_WHITE;
use crate::look::tint::mix;
use crate::motion::on_a_pixel;

/// A rim's bands: at most this many, one per this much alpha it fades through, and none shorter
/// than this many points.
const RIM_BANDS: usize = 12;
const RIM_STEP: f32 = 0.035;
const RIM_BAND_MIN: f32 = 8.;
/// The panel's shadow: black 25%, 12 down, blurred 32.
const SHADOW: (f32, f32, f32) = (0.25, 12., 32.);

/// The white alpha of `tone`: 0 at rest, `hover` under the pointer, `press` pressed.
pub(crate) fn push_white(push: &Push, tone: f32) -> f32 {
	if tone <= 1. { tone * push.hover } else { push.hover + (tone - 1.) * (push.press - push.hover) }
}

/// `glass` with the pointer's or the press's white over it: `tone` is 0 at rest, 1 under the
/// pointer, 2 pressed. A tile turns whiter; a well keeps its black and takes the white over it.
pub(crate) fn pushed(glass: Glass, push: &Push, tone: f32) -> Glass {
	let white = push_white(push, tone);
	if white <= 0. {
		return glass;
	}
	let rim = glass.rim.map(|rest| mix_rim(rest, push.rim, tone.min(1.)));
	if glass.fill.a == 0. || (glass.fill.s == 0. && glass.fill.l > 0.99) {
		Glass { fill: gpui_kit::white().opacity(glass.fill.a + white), rim, ..glass }
	} else {
		// A well or a colored fill: it keeps its own color and the white lies over it, which the
		// tint layer draws.
		let over = gpui_kit::white().opacity(white);
		Glass { tint: Some(glass.tint.map_or(over, |tint| tint.blend(over))), rim, ..glass }
	}
}

/// `glass`'s fill with its tint laid over it, as one color: what a caller that can only set a
/// background draws for a pushed glass.
pub(crate) fn as_drawn(glass: Glass) -> Hsla {
	glass.tint.map_or(glass.fill, |over| crate::look::tint::over(over, glass.fill))
}

/// `a` to `b` by `t`: fill, tint, frost and rim. A missing tint, frost or rim is the other side's
/// color at alpha 0, so a white rim fading in or out stays white and only its alpha moves. The
/// corners and shadow are `b`'s.
pub(crate) fn between(a: Glass, b: Glass, t: f32) -> Glass {
	if t <= 0. {
		return a;
	}
	if t >= 1. {
		return b;
	}
	let gone = |tone: Hsla| tone.opacity(0.);
	let layer = |a: Option<Hsla>, b: Option<Hsla>| match (a, b) {
		(Some(from), Some(to)) => Some(mix(from, to, t)),
		(Some(from), None) => Some(mix(from, gone(from), t)),
		(None, Some(to)) => Some(mix(gone(to), to, t)),
		(None, None) => None,
	};
	let (tint, frost) = (layer(a.tint, b.tint), layer(a.frost, b.frost));
	let rim = match (a.rim, b.rim) {
		(Some(from), Some(to)) => Some(mix_rim(from, to, t)),
		(Some(from), None) => Some(mix_rim(from, from.faded(0.), t)),
		(None, Some(to)) => Some(mix_rim(to.faded(0.), to, t)),
		(None, None) => None,
	};
	let fill = if a.fill.a == 0. { gone(b.fill) } else { a.fill };
	let to_fill = if b.fill.a == 0. { gone(a.fill) } else { b.fill };
	let light = Light { top: a.light.top + (b.light.top - a.light.top) * t, bottom: a.light.bottom + (b.light.bottom - a.light.bottom) * t };
	Glass { fill: mix(fill, to_fill, t), light, tint, frost, rim, ..b }
}

fn mix_rim(a: Rim, b: Rim, t: f32) -> Rim {
	Rim { top: mix(a.top, b.top, t), bottom: mix(a.bottom, b.bottom, t) }
}

/// `glass`'s fill and tint as one background over `frost`, lit from above by its `light`. The
/// light changes the part's own fill and the tint is laid over it after, so the pointer's white
/// never turns the light, and the frost lies under both, so it never steepens the light.
fn lit_from_above(glass: &Glass, frost: Option<Hsla>) -> Background {
	let on_frost = |drawn: Hsla| frost.map_or(drawn, |frost| crate::look::tint::over(drawn, frost));
	if glass.fill.a <= 0. {
		return on_frost(as_drawn(*glass)).into();
	}
	let at = |change: f32| on_frost(as_drawn(Glass { fill: lighter(glass.fill, change), ..*glass }));
	linear_gradient(180., linear_color_stop(at(glass.light.top), 0.), linear_color_stop(at(-glass.light.bottom), 1.))
}

/// `fill` made lighter by `change` (darker below 0) over any ground, its alpha changing by
/// `change`. A black fill thins its black. Any other takes white laid over it, or taken from it,
/// which lightens or darkens it whatever its color and whatever lies beneath.
fn lighter(fill: Hsla, change: f32) -> Hsla {
	if fill.l <= 0. {
		return Hsla { a: (fill.a - change).clamp(0., 1.), ..fill };
	}
	let alpha = (fill.a + change).clamp(0., 1.);
	if alpha <= 0. {
		return Hsla { a: 0., ..fill };
	}
	// Over a ground g the fill shows g (1 - a) + a c. White w over that, with w (1 - a) the change,
	// is one color of alpha a + change, and a white fill stays white.
	let white = if fill.a < 1. { change / (1. - fill.a) } else { change };
	let rgb = fill.to_rgb();
	let channel = |c: f32| ((fill.a * c * (1. - white) + white) / alpha).clamp(0., 1.);
	gpui_kit::Rgba { r: channel(rgb.r), g: channel(rgb.g), b: channel(rgb.b), a: alpha }.into()
}

#[cfg(all(test, target_os = "macos"))]
thread_local! {
	/// The glass parts painted since the last `take_painted`, each where it was painted: the looks
	/// sweep holds words to the floor of the glass they lie on.
	static PAINTED: std::cell::RefCell<Vec<(Bounds<Pixels>, Glass)>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) fn take_painted() -> Vec<(Bounds<Pixels>, Glass)> {
	PAINTED.take()
}

thread_local! {
	/// The glass parts painted so far in the frame being drawn, each where it shows: a part
	/// scrolled partly out of its box is kept only where it shows. None is the window's own
	/// background painted anew, which hides the parts before it.
	static UNDER: RefCell<Vec<(Bounds<Pixels>, Option<Glass>)>> = const { RefCell::new(Vec::new()) };
}

/// Keeps `part` for the keys painted over it, as far as it shows.
fn keep_under(part: Option<Glass>, bounds: Bounds<Pixels>, window: &Window) {
	UNDER.with_borrow_mut(|under| under.push((bounds.intersect(&window.content_mask().bounds), part)));
}

/// The parts of `under` that a key painted at `at` stands on, none of them hidden.
fn stood_on(under: &[(Bounds<Pixels>, Option<Glass>)], at: gpui_kit::Point<Pixels>) -> Vec<Glass> {
	let mut parts: Vec<Glass> = under.iter().rev().filter(|(shown, _)| shown.contains(&at)).map_while(|(_, part)| *part).collect();
	parts.reverse();
	parts
}

/// How black the panel that lies at `at` reads there: its shadow deepens from its top down and its
/// light goes the other way, so a part painted as the panel's glass matches it at every height. Far
/// down in a tall panel, and where none was painted, it is `PANEL_SEEN`.
pub(crate) fn panel_black(at: gpui_kit::Point<Pixels>) -> f32 {
	let panel = UNDER.with_borrow(|under| under.iter().rev().filter(|(shown, _)| shown.contains(&at)).map_while(|(shown, part)| part.map(|glass| (*shown, glass))).find(|(_, glass)| glass.shadow));
	let Some((shown, glass)) = panel else { return PANEL_SEEN };
	let (alpha, down, blur) = SHADOW;
	let below = f32::from(at.y - shown.top());
	let shadow = alpha * ((below - down) / blur).clamp(0., 1.);
	let change = glass.light.top - (glass.light.top + glass.light.bottom) * below / f32::from(shown.size.height).max(1.);
	1. - (1. - shadow) * (1. - lighter(glass.fill, change).a)
}

/// Starts a frame: no glass is painted yet. The window's root calls it as it draws.
pub(crate) fn new_frame() {
	UNDER.with_borrow_mut(Vec::clear);
}

/// The frost `glass` lays under its fill at `bounds`. At its full share a plain key's face would
/// show what the start page shows where the key stands: the page's gray, or that gray through the
/// panels and wells the key stands on, which let the picture through. A key on another key's
/// frosted glass lays none of its own. The part is kept, as far as it shows, for the keys painted
/// over it.
fn frost_at(glass: &Glass, bounds: Bounds<Pixels>, window: &Window) -> Option<Hsla> {
	let center = bounds.center();
	let frost = glass.frost.and_then(|frost| {
		UNDER.with_borrow(|under| {
			let parts = stood_on(under, center);
			if parts.iter().any(|part| part.frost.is_some()) {
				return None;
			}
			let plain = gpui_kit::white().opacity(TILE_WHITE);
			let face = parts.iter().fold(crate::look::tint::over(plain, Hsla { a: 1., ..frost }), |face, part| crate::look::tint::over(as_drawn(*part), face)).to_rgb();
			let under = |channel: f32| ((channel - TILE_WHITE) / (1. - TILE_WHITE)).max(0.);
			Some(gpui_kit::Rgba { r: under(face.r), g: under(face.g), b: under(face.b), a: frost.a }.into())
		})
	});
	keep_under(Some(*glass), bounds, window);
	frost
}

/// Paints `glass` over `bounds`: its fill and tint as one quad, the panel's shadow as it shows
/// inside the panel, and its rim. A part with no fill and no rim paints nothing.
pub(crate) fn paint(glass: &Glass, bounds: Bounds<Pixels>, window: &mut Window) {
	let frost = frost_at(glass, bounds, window);
	let corners = Corners::all(glass.radius);
	if glass.shadow {
		window.paint_quad(quad(bounds, corners, shadow_inside(bounds), px(0.), transparent_black(), BorderStyle::Solid));
	}
	let fill = as_drawn(*glass);
	#[cfg(all(test, target_os = "macos"))]
	PAINTED.with_borrow_mut(|painted| painted.push((bounds, *glass)));
	match glass.rim {
		Some(rim) => paint_rim(rim, lit_from_above(glass, frost), bounds, glass.radius, window),
		None if fill.a > 0. => window.paint_quad(quad(bounds, corners, lit_from_above(glass, frost), px(0.), transparent_black(), BorderStyle::Solid)),
		None => {}
	}
}

/// The panel's shadow as seen through its fill: it starts `down` below the top and reaches its
/// full black a blur further down. Painted inside the panel's own corners, so a clipped parent
/// never cuts it into a square.
fn shadow_inside(bounds: Bounds<Pixels>) -> Background {
	let (alpha, down, blur) = SHADOW;
	let height = f32::from(bounds.size.height).max(1.);
	let full = ((down + blur) / height).min(1.);
	linear_gradient(180., linear_color_stop(gpui_kit::black().opacity(0.), (down / height).min(full)), linear_color_stop(gpui_kit::black().opacity(alpha), full))
}

/// The panel's shadow outside it, for a part over words, whose own background covers the inside.
fn paint_shadow_outside(bounds: Bounds<Pixels>, radius: Pixels, window: &mut Window) {
	let (alpha, down, blur) = SHADOW;
	let shadow = BoxShadow { color: gpui_kit::black().opacity(alpha), offset: point(px(0.), px(down)), blur_radius: px(blur), spread_radius: px(0.), inset: false };
	window.paint_drop_shadows(bounds, Corners::all(radius), &[shadow]);
}

/// How many bands draw `rim` on a part `height` tall: one per `RIM_STEP` of alpha the rim fades
/// through, at most one per `RIM_BAND_MIN` of height and `RIM_BANDS` in all. A 40 point key takes
/// 5 and the panel 4; at 2x they still read as one fade.
fn rim_bands(rim: Rim, height: Pixels) -> usize {
	let by_fade = ((rim.top.a - rim.bottom.a).abs() / RIM_STEP).ceil() as usize;
	let by_height = (f32::from(height) / RIM_BAND_MIN).floor() as usize;
	by_fade.min(by_height).clamp(1, RIM_BANDS)
}

/// The fill and the rim as bands, each the 1 px border clipped to its slice of the height. Slices
/// meet on whole device pixels, so no row is drawn twice or missed. The foot's band goes all round
/// with the fill, and each band above it is drawn over it in the tone that lands on its own.
fn paint_rim(rim: Rim, fill: Background, bounds: Bounds<Pixels>, radius: Pixels, window: &mut Window) {
	let scale = window.scale_factor();
	let snap = |y: Pixels| on_a_pixel(y, scale);
	let height = bounds.size.height;
	let bands = rim_bands(rim, height);
	let tone = |band: usize| if bands == 1 { mix(rim.top, rim.bottom, 0.5) } else { mix(rim.top, rim.bottom, (band as f32 + 0.5) / bands as f32) };
	let foot = tone(bands - 1);
	let over_foot: Option<Vec<Hsla>> = (0..bands - 1).map(|band| tone_over(tone(band), foot)).collect();
	// A rim that cannot be drawn over its foot's band is drawn as before, band by band.
	let (first, under) = match over_foot {
		Some(_) => (bands - 1, foot),
		None => (bands, transparent_black()),
	};
	if over_foot.is_some() || !fill.is_transparent() {
		let width = if over_foot.is_some() { px(1.) } else { px(0.) };
		window.paint_quad(quad(bounds, Corners::all(radius), fill, width, under, BorderStyle::Solid));
	}
	for band in 0..first {
		let top = snap(bounds.origin.y + height * (band as f32 / bands as f32));
		let bottom = snap(bounds.origin.y + height * ((band + 1) as f32 / bands as f32));
		let shown = over_foot.as_ref().map_or_else(|| tone(band), |tones| tones[band]);
		let slice = Bounds::from_corners(point(bounds.origin.x - px(1.), top), point(bounds.origin.x + bounds.size.width + px(1.), bottom));
		window.with_content_mask(Some(ContentMask { bounds: slice }), |window| {
			window.paint_quad(quad(bounds, Corners::all(radius), transparent_black(), px(1.), shown, BorderStyle::Solid));
		});
	}
}

/// The tone that, drawn over `under`, shows `wanted`: the same color with less alpha. None when no
/// such tone exists (another color, or `wanted` fainter than `under`).
fn tone_over(wanted: Hsla, under: Hsla) -> Option<Hsla> {
	let same = (wanted.h - under.h).abs() < 1e-4 && (wanted.s - under.s).abs() < 1e-4 && (wanted.l - under.l).abs() < 1e-4;
	(same && wanted.a >= under.a && under.a < 1.).then(|| Hsla { a: (wanted.a - under.a) / (1. - under.a), ..wanted })
}

/// `glass` as an element that fills its parent, drawn under the parent's content.
pub(crate) fn backdrop(glass: Glass) -> AnyElement {
	canvas(|_, _, _| {}, move |bounds, _, window, _| paint(&glass, bounds, window)).absolute().inset_0().into_any_element()
}

/// `radius`, or less where the part is too short for it: a corner is never bigger than half the part's
/// height, so a sheet that is still opening has no cut corners.
fn corner_in(radius: Pixels, height: Pixels) -> Pixels {
	radius.min(height / 2.)
}

/// The window's own background inside the part, then `glass` over it: for a part that opens over
/// words, so nothing beneath shows through.
pub(crate) fn over_words(glass: Glass) -> AnyElement {
	over_words_at(glass, 1.)
}

/// `over_words` fading at `opacity` (`0..=1`). While fading, a black panel folds its backdrop,
/// inside shadow, and fill into one linear blend (`backdrop::paint_panel_seen`) so bright words
/// beneath do not dim twice as fast from independent alpha stacking.
pub(crate) fn over_words_at(glass: Glass, opacity: f32) -> AnyElement {
	canvas(
		|_, _, _| {},
		move |bounds, _, window, cx| {
			if opacity <= 0. {
				return;
			}
			let drawn = crate::kit::backdrop::drawn(cx);
			let glass = Glass { radius: corner_in(glass.radius, bounds.size.height), ..glass };
			keep_under(None, bounds, window);
			if drawn.is_plate() {
				// The plate is even and dark, so a key on it needs no frost: it is kept as frosted.
				keep_under(Some(Glass { frost: Some(transparent_black()), ..glass }), bounds, window);
			}
			if opacity >= 1. {
				if glass.shadow {
					paint_shadow_outside(bounds, glass.radius, window);
				}
				crate::kit::backdrop::paint(bounds, glass.radius, &drawn, window);
				paint(&glass, bounds, window);
				return;
			}
			if glass.shadow && glass.fill.l <= 0. && glass.tint.is_none() && glass.frost.is_none() {
				keep_under(Some(glass), bounds, window);
				window.with_element_opacity(Some(opacity), |window| paint_shadow_outside(bounds, glass.radius, window));
				let black = 1. - (1. - SHADOW.0) * (1. - glass.fill.a);
				crate::kit::backdrop::paint_panel_seen(bounds, glass.radius, &drawn, black, opacity, window);
				if let Some(rim) = glass.rim {
					window.with_element_opacity(Some(opacity), |window| paint_rim(rim, transparent_black().into(), bounds, glass.radius, window));
				}
				return;
			}
			window.with_element_opacity(Some(opacity), |window| {
				if glass.shadow {
					paint_shadow_outside(bounds, glass.radius, window);
				}
				crate::kit::backdrop::paint(bounds, glass.radius, &drawn, window);
				paint(&glass, bounds, window);
			});
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

/// How far a press squeezes a part: each end of its longer side comes in by this many points, so a
/// wide tab and a small key show the same press.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Squeeze(pub(crate) f32);

impl Squeeze {
	/// The scale a part `longer` points along its longer side is drawn at.
	pub(crate) fn of(self, longer: f32) -> f32 {
		if self.0 <= 0. || longer <= 0. { 1. } else { 1. - 2. * self.0 / longer }
	}
}

/// A child drawn scaled about its center, as CSS `transform: scale()` does, or about its top left
/// corner. It is laid out at its own size; the pointer finds its parts where they are drawn.
pub(crate) struct Scaled {
	child: AnyElement,
	by: By,
}

enum By {
	/// Squeezed about its center.
	Squeeze(Squeeze),
	/// Squeezed about its center as far as a part inside it says, which that part sets as it is
	/// drawn, before this is placed.
	Inside(Rc<Cell<Squeeze>>),
	/// Grown about its top left corner by this scale.
	Grown(f32),
	/// Scaled about its center by this factor (e.g. foreground panels receding to reveal the sky).
	Centered(f32),
}

/// `child` squeezed about its center: a key held down.
pub(crate) fn scaled(child: impl IntoElement, squeeze: Squeeze) -> Scaled {
	Scaled { child: child.into_any_element(), by: By::Squeeze(squeeze) }
}

/// `child` squeezed about its center by the press of a key inside it that is one part of its glass
/// (`Key::squeezes`), so the glass and the key move as one.
pub(crate) fn squeezed_as(child: impl IntoElement, inside: Rc<Cell<Squeeze>>) -> Scaled {
	Scaled { child: child.into_any_element(), by: By::Inside(inside) }
}

/// `child` grown about its top left corner: a page drawn one size up.
pub(crate) fn scaled_from_corner(child: impl IntoElement, scale: f32) -> Scaled {
	Scaled { child: child.into_any_element(), by: By::Grown(scale) }
}

/// `child` scaled about its center by `scale`: foreground panels receding to reveal the sky.
pub(crate) fn scaled_centered(child: impl IntoElement, scale: f32) -> Scaled {
	Scaled { child: child.into_any_element(), by: By::Centered(scale) }
}

impl Scaled {
	fn transform(&self, bounds: Bounds<Pixels>) -> PaintTransform {
		let longer = f32::from(bounds.size.width.max(bounds.size.height));
		match &self.by {
			By::Squeeze(squeeze) => PaintTransform::about(squeeze.of(longer), bounds.center()),
			By::Inside(inside) => PaintTransform::about(inside.get().of(longer), bounds.center()),
			By::Grown(scale) => PaintTransform::about(*scale, bounds.origin),
			By::Centered(scale) => PaintTransform::about(*scale, bounds.center()),
		}
	}
}

impl Element for Scaled {
	type RequestLayoutState = ();
	type PrepaintState = ();

	fn id(&self) -> Option<ElementId> {
		None
	}

	fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
		None
	}

	fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
		// The child's own layout: the wrapper adds no box, so the press changes nothing in the layout.
		(self.child.request_layout(window, cx), ())
	}

	fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
		let transform = self.transform(bounds);
		window.with_paint_transform(transform, |window| self.child.prepaint(window, cx));
	}

	fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
		let transform = self.transform(bounds);
		window.with_paint_transform(transform, |window| self.child.paint(window, cx));
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::look::quiet;

	#[test]
	fn a_corner_is_never_bigger_than_half_the_height_of_a_part_still_opening() {
		assert_eq!(corner_in(px(18.), px(200.)), px(18.), "a tall part keeps its corners");
		assert_eq!(corner_in(px(18.), px(12.)), px(6.), "a sliver's ends are half round, no more");
		assert_eq!(corner_in(px(18.), px(0.)), px(0.), "no height, no corner");
	}

	#[test]
	fn a_key_on_a_part_over_words_does_not_stand_on_what_the_part_hides() {
		let looks = quiet::tokens().glass;
		let at = |x: f32| Bounds::new(point(px(x), px(0.)), gpui_kit::size(px(100.), px(40.)));
		let under = [(at(0.), Some(looks.tile)), (at(50.), None), (at(50.), Some(looks.panel)), (at(50.), Some(looks.well))];
		assert_eq!(stood_on(&under, point(px(75.), px(20.))), [looks.panel, looks.well]);
		assert_eq!(stood_on(&under, point(px(25.), px(20.))), [looks.tile], "beside the part, the page's key still counts");
	}

	#[test]
	fn a_tile_whitens_and_a_well_keeps_its_black_under_the_white() {
		let looks = quiet::tokens().glass;
		let hovered = pushed(looks.tile, &looks.push, 1.);
		assert!((hovered.fill.a - 0.17).abs() < 1e-4 && hovered.rim == Some(looks.push.rim));
		let pressed = pushed(looks.tile, &looks.push, 2.);
		assert!((pressed.fill.a - 0.25).abs() < 1e-4);
		let well = pushed(looks.well, &looks.push, 2.);
		assert_eq!(well.fill, looks.well.fill);
		assert!((well.tint.unwrap().a - 0.18).abs() < 1e-4);
		assert_eq!(pushed(looks.tile, &looks.push, 0.), looks.tile);
	}

	#[test]
	fn a_band_drawn_over_the_foots_band_shows_its_own_tone() {
		let (wanted, foot) = (gpui_kit::white().opacity(0.12), gpui_kit::white().opacity(0.03));
		let drawn = tone_over(wanted, foot).unwrap();
		assert!((drawn.a + foot.a * (1. - drawn.a) - wanted.a).abs() < 1e-6);
		assert_eq!(tone_over(foot, wanted), None, "a fainter band cannot be drawn over a brighter one");
		assert_eq!(tone_over(wanted, gpui_kit::black().opacity(0.03)), None, "nor over another color");
	}

	#[test]
	fn a_rim_takes_a_band_per_step_of_its_fade_and_no_more_than_its_height_allows() {
		let looks = quiet::tokens().glass;
		let bands = |glass: Glass, height: f32| rim_bands(glass.rim.unwrap(), px(height));
		// A key's rim fades through 6 steps: a 40 point key has room for 5 bands, a 36 point lit
		// tile for 4, and a tall one takes all 6. The panel's rim fades through 4.
		let counts = (bands(looks.tile, 40.), bands(looks.lit, 36.), bands(looks.tile, 200.), bands(looks.panel, 600.));
		assert_eq!(counts, (5, 4, 6, 4));
	}

	#[test]
	fn a_white_rim_and_fill_fading_in_stay_white_halfway() {
		let looks = quiet::tokens().glass;
		let half = between(looks.list_row, looks.lit, 0.5);
		let rim = half.rim.expect("the lit rim is fading in");
		for tone in [rim.top, rim.bottom, half.fill] {
			assert!(tone.l > 0.99 && tone.a > 0., "{tone:?}");
		}
		assert!((rim.top.a - looks.lit.rim.unwrap().top.a / 2.).abs() < 1e-3);
	}

	#[test]
	fn a_pushed_dark_glass_is_drawn_lighter_as_one_color() {
		let looks = quiet::tokens().glass;
		let rest = as_drawn(looks.panel);
		let over = as_drawn(pushed(looks.panel, &looks.push, 1.));
		let held = as_drawn(pushed(looks.panel, &looks.push, 2.));
		assert_eq!(rest, looks.panel.fill);
		assert!(over.l > rest.l && held.l > over.l && over.a > rest.a, "{rest:?} {over:?} {held:?}");
	}
}
