//! Three-rank tactile key motion and backdrops: high-contrast rounded `Main`/`Danger` primary
//! keys, tonal elevated `Plain`/`OnRaised`/`OnPopup` secondary keys, and subtle rounded `Quiet`
//! hover keys.

use gpui_kit::base::Interpolate as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, BoxShadow, ElementId, Hsla, Pixels, Window, div, hsla, point, px, white};

use super::keys::KeyKind;
use super::pixel;
use crate::look::ActiveLook as _;
use crate::look::tokens::{KeyTones, Tokens};
use crate::motion::{self, Travel};

/// Custom rest, hover, picked, and pressed fill tones for a key on a non-default surface.
#[derive(Clone, Copy)]
pub(crate) struct HoverTones {
	pub(crate) rest: Hsla,
	pub(crate) hover: Hsla,
	pub(crate) picked: Hsla,
	pub(crate) pressed: Hsla,
}

/// Surface-aware hover/open tones that override the default `KeyKind` palette.
#[derive(Clone, Copy)]
pub(crate) enum KeySurface {
	/// Translucent highlight over a lit top-bar tab, keyed to the tab's foreground `ink`.
	LitTab(Hsla),
	/// Elevated highlight inside a floating dark pop-up (`tokens.floating_popup_fill()`).
	FloatingPopup,
	/// Explicit tones for a control sitting inside a filled well.
	Tones(HoverTones),
}

/// Visual state computed for one frame of a key.
pub(super) struct KeyFrame {
	pub(super) fill: Hsla,
	pub(super) sink: f32,
	pub(super) hover_t: f32,
}

/// Parameters needed to animate and paint one key's rank layers.
pub(super) struct RankInput<'a> {
	pub(super) id: &'a ElementId,
	pub(super) kind: KeyKind,
	pub(super) picked: bool,
	pub(super) slid: bool,
	pub(super) fill_share: f32,
	pub(super) radius: Pixels,
	pub(super) custom_fill: Option<Hsla>,
	pub(super) surface: Option<KeySurface>,
}

fn lit_tab_tones(ink: Hsla) -> HoverTones {
	if ink.l < 0.5 {
		// Dark ink (`on_space` on all eight space colors, and Paper's Home ink): lift toward white
		// so hovering or opening a menu increases contrast instead of dipping below 4.5:1.
		HoverTones { rest: white().opacity(0.), hover: white().opacity(0.18), picked: white().opacity(0.24), pressed: white().opacity(0.28) }
	} else {
		// Light ink on a dark lit tab (Graphite's Home tab): soft translucent wash of the ink itself.
		HoverTones { rest: ink.opacity(0.), hover: ink.opacity(0.12), picked: ink.opacity(0.18), pressed: ink.opacity(0.22) }
	}
}

fn floating_popup_tones(tokens: &Tokens) -> HoverTones {
	let hover = tokens.floating_popup_hover();
	HoverTones { rest: hover.opacity(0.), hover, picked: hover, pressed: hover.blend(tokens.bar.ink.opacity(0.08)) }
}

fn resolve_tones(input: &RankInput<'_>, cx: &App) -> (KeyTones, Hsla) {
	let tokens = &cx.look().tokens;
	if let Some(surface) = input.surface {
		let ht = match surface {
			KeySurface::LitTab(ink) => lit_tab_tones(ink),
			KeySurface::FloatingPopup => floating_popup_tones(tokens),
			KeySurface::Tones(tones) => tones,
		};
		return (KeyTones { rest: ht.rest, hover: ht.hover, pressed: ht.pressed }, ht.picked);
	}
	let tones = kind_tones(input.kind, cx);
	let picked = if input.kind == KeyKind::Bar {
		tokens.bar.hover
	} else if input.kind.plate(&tokens.keys).is_some() {
		tones.pressed
	} else {
		tokens.surface.selected
	};
	(tones, picked)
}

fn kind_tones(kind: KeyKind, cx: &App) -> KeyTones {
	let tokens = &cx.look().tokens;
	if let Some(plate) = kind.plate(&tokens.keys) {
		return plate.face;
	}
	match kind {
		KeyKind::Main => tokens.keys.main,
		KeyKind::Danger => {
			let lift = if tokens.is_light { tokens.text.max.opacity(0.18) } else { white().opacity(0.18) };
			KeyTones {
				rest: tokens.status.wrong,
				hover: tokens.status.wrong.blend(lift),
				pressed: tokens.status.wrong.blend(tokens.surface.frame.opacity(0.16)),
			}
		}
		KeyKind::MainOnPopup => KeyTones {
			rest: tokens.bar.fill.blend(tokens.bar.ink.opacity(0.22)),
			hover: tokens.bar.fill.blend(tokens.bar.ink.opacity(0.30)),
			pressed: tokens.bar.fill.blend(tokens.bar.ink.opacity(0.16)),
		},
		KeyKind::DangerOnPopup => KeyTones {
			rest: tokens.bar.wrong,
			hover: tokens.bar.wrong.blend(white().opacity(0.18)),
			pressed: tokens.bar.wrong.blend(tokens.bar.fill.opacity(0.14)),
		},
		KeyKind::Quiet => KeyTones { rest: tokens.surface.page.opacity(0.), hover: tokens.surface.page.opacity(0.), pressed: tokens.surface.page.opacity(0.) },
		KeyKind::Bar => KeyTones { rest: tokens.bar.hover.opacity(0.), hover: tokens.bar.hover, pressed: tokens.bar.border },
		_ => tokens.keys.flat,
	}
}

pub(super) fn animate_key(input: &RankInput<'_>, over: bool, pressed_down: bool, window: &mut Window, cx: &mut App) -> KeyFrame {
	let look = cx.look();
	let (hover, press) = (look.moves.hover, look.moves.press);
	let (tones, picked) = resolve_tones(input, cx);
	let press_tint = look.tokens.surface.frame.opacity(0.12);
	// Space-colored primary tiles carry dark `on_space` ink on both dark and light themes, so
	// hovering brightens toward white to keep and raise contrast on Paper as well as Graphite.
	let hover_lift = white().opacity(0.16);
	let share = input.fill_share;
	let custom_fill = input.custom_fill;
	window.with_element_namespace(input.id.clone(), |window| {
		let sink = motion::pressed(pressed_down, &press, window, cx).clamp(0., 1.);
		let mv = if over { hover.enter } else { hover.leave };
		let hover_t = motion::to("hover", if over { 1. } else { 0. }, mv, Travel::Tone, window, cx).clamp(0., 1.);
		let fill = if let Some(solid) = custom_fill {
			let hovered = if input.kind.is_tile() { solid.blend(hover_lift) } else { solid };
			let target = if over { hovered } else { solid };
			let base_fill = motion::to("fill", target, mv, Travel::Tone, window, cx);
			base_fill.interpolate(&solid.blend(press_tint), sink).opacity(share)
		} else {
			let target = match (input.picked, over) {
				(true, _) if input.slid => tones.rest,
				(true, _) => picked,
				(false, true) => tones.hover,
				(false, false) => tones.rest,
			};
			let base_fill = motion::to("fill", target, mv, Travel::Tone, window, cx);
			// A picked key whose fill is drawn by a sliding surface behind it must stay
			// transparent while pressed, or opaque `tones.pressed` covers the sliding fill.
			let mixed = if input.picked && input.slid {
				base_fill
			} else {
				base_fill.interpolate(&tones.pressed, sink)
			};
			mixed.opacity(share)
		};
		KeyFrame { fill, sink, hover_t }
	})
}

pub(super) fn rank_backdrops(input: &RankInput<'_>, frame: &KeyFrame, cx: &App) -> Vec<AnyElement> {
	let tokens = &cx.look().tokens;
	let share = input.fill_share;
	let radius = input.radius;
	if input.kind.plate(&tokens.keys).is_some() {
		return vec![pixel::key_backdrop(frame.fill, radius)];
	}
	match input.kind {
		kind if kind.is_tile() => {
			let shadow_alpha = 0.24 * (1. - frame.sink) * share;
			let mut tile = div().absolute().inset_0().rounded(radius).bg(frame.fill);
			if shadow_alpha > 0.01 {
				tile = tile.shadow(vec![BoxShadow {
					color: hsla(0., 0., 0., shadow_alpha),
					offset: point(px(0.), px(1.)),
					blur_radius: px(3.),
					spread_radius: px(0.),
					inset: false,
				}]);
			}
			vec![tile.into_any_element()]
		}
		KeyKind::Quiet => {
			let wash_alpha = 0.12 * frame.hover_t * share;
			let wash = (wash_alpha > 0.004).then(|| {
				div().absolute().inset_0().rounded(radius).bg(tokens.active_spot.opacity(wash_alpha)).into_any_element()
			});
			wash.into_iter().collect()
		}
		_ => Vec::new(),
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use std::cell::Cell;
	use std::rc::Rc;
	use std::time::Duration;

	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{Context, Hsla, Render, size};

	use super::*;
	use crate::kit::ctl;

	fn sample_fill(kind: KeyKind, picked: bool, slid: bool, over: bool, pressed_down: bool) -> Hsla {
		sample_fill_in(false, kind, (picked, slid, over, pressed_down), None, None)
	}

	fn sample_fill_in(
		paper: bool,
		kind: KeyKind,
		(picked, slid, over, pressed_down): (bool, bool, bool, bool),
		custom_fill: Option<Hsla>,
		surface: Option<KeySurface>,
	) -> Hsla {
		struct Probe {
			kind: KeyKind,
			picked: bool,
			slid: bool,
			over: bool,
			pressed_down: bool,
			custom_fill: Option<Hsla>,
			surface: Option<KeySurface>,
			seen: Rc<Cell<Hsla>>,
		}
		impl Render for Probe {
			fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
				let id = ctl("test", "rank-probe");
				let input = RankInput {
					id: &id,
					kind: self.kind,
					picked: self.picked,
					slid: self.slid,
					fill_share: 1.,
					radius: px(6.),
					custom_fill: self.custom_fill,
					surface: self.surface,
				};
				let frame = animate_key(&input, self.over, self.pressed_down, window, cx);
				self.seen.set(frame.fill);
				div().size_full()
			}
		}
		let mut cx = crate::headless::context();
		if paper {
			cx.update(|cx| {
				crate::look::apply_appearance(&crate::look::derive_theme::AppearanceSpec { background: Some(crate::look::derive_theme::PAPER_HEX.into()), ..Default::default() }, cx);
			});
		}
		let seen = Rc::new(Cell::new(Hsla::default()));
		let out = seen.clone();
		let (window, _) = crate::headless::open(&mut cx, size(px(200.), px(80.)), |_, cx| {
			cx.new(|_| Probe { kind, picked, slid, over, pressed_down, custom_fill, surface, seen: out })
		});
		for _ in 0..20 {
			cx.background_executor.advance_clock(Duration::from_millis(20));
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		}
		seen.get()
	}

	fn rgb_f(c: Hsla) -> [f64; 3] {
		let rg = c.to_rgb();
		[f64::from(rg.r), f64::from(rg.g), f64::from(rg.b)]
	}

	#[test]
	fn pressing_a_picked_sliding_key_keeps_its_fill_transparent() {
		let bar_lit_pressed = sample_fill(KeyKind::Bar, true, true, true, true);
		assert!(bar_lit_pressed.a < 0.01, "a pressed lit top-bar tab must stay transparent over its sliding fill, got alpha {}", bar_lit_pressed.a);

		let flat_lit_pressed = sample_fill(KeyKind::Flat, true, true, true, true);
		assert!(flat_lit_pressed.a < 0.01, "a pressed picked sliding choice/row must stay transparent over its sliding fill, got alpha {}", flat_lit_pressed.a);

		let bar_unlit_pressed = sample_fill(KeyKind::Bar, false, false, true, true);
		assert!(bar_unlit_pressed.a > 0.9, "an unlit bar tab must still paint its pressed fill, got alpha {}", bar_unlit_pressed.a);
	}

	#[test]
	fn custom_filled_space_primary_key_brightens_on_hover_in_graphite_and_paper() {
		use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX, contrast_ratio, derive_quiet_tokens};

		for (paper, label) in [(false, "Graphite"), (true, "Paper")] {
			let tokens = derive_quiet_tokens(&AppearanceSpec { background: paper.then(|| PAPER_HEX.into()), ..Default::default() });
			let ink = rgb_f(tokens.text.on_space);
			for (idx, space) in tokens.spaces.iter().enumerate() {
				let rest = sample_fill_in(paper, KeyKind::Main, (false, false, false, false), Some(space.fill), None);
				let hover = sample_fill_in(paper, KeyKind::Main, (false, false, true, false), Some(space.fill), None);
				let pressed = sample_fill_in(paper, KeyKind::Main, (false, false, true, true), Some(space.fill), None);
				assert!(hover.l > rest.l, "{label} space {idx}: hovering a space-colored key must brighten it ({} vs {})", hover.l, rest.l);
				assert!(pressed.l < rest.l, "{label} space {idx}: pressing a space-colored key must deepen its tone ({} vs {})", pressed.l, rest.l);
				let rest_ratio = contrast_ratio(ink, rgb_f(rest));
				let hover_ratio = contrast_ratio(ink, rgb_f(hover));
				assert!(rest_ratio >= 4.5, "{label} space {idx}: rest contrast {rest_ratio:.2}:1 < 4.5:1");
				assert!(hover_ratio > rest_ratio && hover_ratio >= 4.5, "{label} space {idx}: hover contrast {hover_ratio:.2}:1 must beat rest {rest_ratio:.2}:1");
			}
		}
	}

	#[test]
	fn lit_tab_surface_uses_translucent_white_for_dark_ink_and_ink_wash_for_light_ink() {
		use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX, contrast_ratio, derive_quiet_tokens};

		let dark_tokens = derive_quiet_tokens(&AppearanceSpec::default());
		let dark_ink = dark_tokens.text.on_space;
		let rest = sample_fill_in(false, KeyKind::Bar, (false, false, false, false), None, Some(KeySurface::LitTab(dark_ink)));
		let hover = sample_fill_in(false, KeyKind::Bar, (false, false, true, false), None, Some(KeySurface::LitTab(dark_ink)));
		let picked = sample_fill_in(false, KeyKind::Bar, (true, false, false, false), None, Some(KeySurface::LitTab(dark_ink)));
		let pressed = sample_fill_in(false, KeyKind::Bar, (false, false, true, true), None, Some(KeySurface::LitTab(dark_ink)));
		assert!(rest.a < 0.01, "lit tab rest must stay transparent, got alpha {}", rest.a);
		assert!(hover.l > 0.95 && (hover.a - 0.18).abs() < 0.02, "dark-ink lit hover must be translucent white (~0.18), got {hover:?}");
		assert!(picked.l > 0.95 && (picked.a - 0.24).abs() < 0.02, "dark-ink lit picked must be translucent white (~0.24), got {picked:?}");
		assert!(pressed.l > 0.95 && (pressed.a - 0.28).abs() < 0.02, "dark-ink lit pressed must be translucent white (~0.28), got {pressed:?}");

		// Blending every space color with dark-ink lit hover/picked/pressed keeps contrast >= 4.5:1.
		for (idx, space) in dark_tokens.spaces.iter().enumerate() {
			for (state, overlay) in [("hover", hover), ("picked", picked), ("pressed", pressed)] {
				let composited = space.fill.blend(overlay);
				let ratio = contrast_ratio(rgb_f(dark_ink), rgb_f(composited));
				assert!(ratio >= 4.5, "space {idx} {state} contrast dropped to {ratio:.2}:1");
			}
		}

		// Graphite Home tab carries light ink (`l >= 0.5`) over dark `#0c0c0c`.
		let light_ink = dark_tokens.text.one;
		let home_rest = sample_fill_in(false, KeyKind::Bar, (false, false, false, false), None, Some(KeySurface::LitTab(light_ink)));
		let home_hover = sample_fill_in(false, KeyKind::Bar, (false, false, true, false), None, Some(KeySurface::LitTab(light_ink)));
		let home_picked = sample_fill_in(false, KeyKind::Bar, (true, false, false, false), None, Some(KeySurface::LitTab(light_ink)));
		let home_pressed = sample_fill_in(false, KeyKind::Bar, (false, false, true, true), None, Some(KeySurface::LitTab(light_ink)));
		assert!(home_rest.a < 0.01);
		assert!((home_hover.a - 0.12).abs() < 0.02, "light-ink lit hover must be ~0.12 alpha, got {home_hover:?}");
		assert!((home_picked.a - 0.18).abs() < 0.02, "light-ink lit picked must be ~0.18 alpha, got {home_picked:?}");
		assert!((home_pressed.a - 0.22).abs() < 0.02, "light-ink lit pressed must be ~0.22 alpha, got {home_pressed:?}");
		let home_ratio = contrast_ratio(rgb_f(light_ink), rgb_f(dark_tokens.surface.page.blend(home_hover)));
		assert!(home_ratio >= 7.0, "Graphite Home lit hover contrast dropped to {home_ratio:.2}:1");

		// Paper Home tab carries dark ink (`l < 0.5`) over `#c9c7bd`.
		let paper_tokens = derive_quiet_tokens(&AppearanceSpec { background: Some(PAPER_HEX.into()), ..Default::default() });
		let paper_hover = sample_fill_in(true, KeyKind::Bar, (false, false, true, false), None, Some(KeySurface::LitTab(paper_tokens.text.one)));
		let paper_ratio = contrast_ratio(rgb_f(paper_tokens.text.one), rgb_f(paper_tokens.surface.page.blend(paper_hover)));
		assert!(paper_ratio >= 7.0, "Paper Home lit hover contrast dropped to {paper_ratio:.2}:1");
	}

	#[test]
	fn floating_popup_surface_lifts_brighter_than_card_fill_on_graphite_and_paper() {
		use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX, derive_quiet_tokens};

		for (paper, label) in [(false, "Graphite"), (true, "Paper")] {
			let tokens = derive_quiet_tokens(&AppearanceSpec { background: paper.then(|| PAPER_HEX.into()), ..Default::default() });
			let card_bg = tokens.floating_popup_fill();
			let rest = sample_fill_in(paper, KeyKind::Bar, (false, false, false, false), None, Some(KeySurface::FloatingPopup));
			let hover = sample_fill_in(paper, KeyKind::Bar, (false, false, true, false), None, Some(KeySurface::FloatingPopup));
			let pressed = sample_fill_in(paper, KeyKind::Bar, (false, false, true, true), None, Some(KeySurface::FloatingPopup));
			assert!(rest.a < 0.01, "{label}: floating popup key must be transparent at rest");
			assert!(hover.l > card_bg.l + 0.04, "{label}: floating popup hover ({}) must lift above card fill ({})", hover.l, card_bg.l);
			assert!(pressed.l > hover.l, "{label}: floating popup pressed ({}) must step past hover ({})", pressed.l, hover.l);
		}
	}

	#[test]
	fn danger_key_keeps_wcag_contrast_at_rest_and_hover_on_graphite_and_paper() {
		use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX, contrast_ratio, derive_quiet_tokens};

		for (paper, label) in [(false, "Graphite"), (true, "Paper")] {
			let tokens = derive_quiet_tokens(&AppearanceSpec { background: paper.then(|| PAPER_HEX.into()), ..Default::default() });
			let ink = rgb_f(if tokens.is_light { tokens.text.on_main } else { tokens.text.on_space });
			let rest = sample_fill_in(paper, KeyKind::Danger, (false, false, false, false), None, None);
			let hover = sample_fill_in(paper, KeyKind::Danger, (false, false, true, false), None, None);
			let rest_ratio = contrast_ratio(ink, rgb_f(rest));
			let hover_ratio = contrast_ratio(ink, rgb_f(hover));
			assert!(rest_ratio >= 4.5, "{label} Danger rest contrast {rest_ratio:.2}:1 < 4.5:1");
			assert!(hover_ratio >= rest_ratio && hover_ratio >= 4.5, "{label} Danger hover contrast {hover_ratio:.2}:1 < rest {rest_ratio:.2}:1");
		}
	}
}
