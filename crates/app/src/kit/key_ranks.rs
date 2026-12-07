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
struct HoverTones {
	rest: Hsla,
	hover: Hsla,
	picked: Hsla,
	pressed: Hsla,
}

/// Surface-aware hover/open tones that override the default `KeyKind` palette.
#[derive(Clone, Copy)]
pub(super) enum KeySurface {
	/// Translucent highlight over a lit top-bar tab (`ink` = foreground, `bg` = tab fill).
	LitTab { ink: Hsla, bg: Hsla },
	/// Elevated highlight inside a floating dark pop-up (`tokens.floating_popup_fill()`).
	FloatingPopup,
	/// Translucent ink wash for controls inside a filled tonal well or fold header.
	OnWell,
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

/// Text ink paired with `KeyKind::Danger`: dark `on_space` over bright status red on dark themes,
/// light `on_main` over darkened red on Paper light.
pub(super) fn danger_ink(tokens: &Tokens) -> Hsla {
	if tokens.is_light { tokens.text.on_main } else { tokens.text.on_space }
}

fn lit_tab_tones(ink: Hsla, bg: Hsla) -> HoverTones {
	if ink.l >= 0.5 {
		// Light ink on a dark lit tab (Graphite's Home tab): soft translucent wash of the ink itself.
		HoverTones { rest: ink.opacity(0.), hover: ink.opacity(0.12), picked: ink.opacity(0.18), pressed: ink.opacity(0.22) }
	} else if bg.l >= 0.65 {
		// Dark ink on a light lit tab (Paper's warm beige Home tab): subtle dark-ink tint stays
		// crisp and high-contrast instead of bleaching chalky white.
		HoverTones { rest: ink.opacity(0.), hover: ink.opacity(0.08), picked: ink.opacity(0.13), pressed: ink.opacity(0.17) }
	} else {
		// Dark `on_space` ink on all eight colored space tabs: lift toward white so hovering or
		// opening a menu raises contrast above 4.5:1 even on Coral and Plum.
		HoverTones { rest: white().opacity(0.), hover: white().opacity(0.18), picked: white().opacity(0.24), pressed: white().opacity(0.28) }
	}
}

fn floating_popup_tones(tokens: &Tokens) -> HoverTones {
	let hover = tokens.floating_popup_hover();
	HoverTones { rest: hover.opacity(0.), hover, picked: hover, pressed: hover.blend(tokens.bar.ink.opacity(0.08)) }
}

fn on_well_tones(tokens: &Tokens) -> HoverTones {
	let ink = tokens.text.one;
	HoverTones { rest: ink.opacity(0.), hover: ink.opacity(0.10), picked: ink.opacity(0.15), pressed: ink.opacity(0.18) }
}

fn resolve_tones(input: &RankInput<'_>, cx: &App) -> (KeyTones, Hsla) {
	let tokens = &cx.look().tokens;
	if let Some(surface) = input.surface {
		let ht = match surface {
			KeySurface::LitTab { ink, bg } => lit_tab_tones(ink, bg),
			KeySurface::FloatingPopup => floating_popup_tones(tokens),
			KeySurface::OnWell => on_well_tones(tokens),
		};
		return (KeyTones { rest: ht.rest, hover: ht.hover, pressed: ht.pressed }, ht.picked);
	}
	let tones = kind_tones(input.kind, cx);
	let picked = if input.kind.is_tile() {
		tones.rest
	} else if input.kind == KeyKind::Bar {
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
			if tokens.is_light {
				KeyTones {
					rest: tokens.status.wrong,
					hover: tokens.status.wrong.blend(tokens.text.max.opacity(0.18)),
					pressed: tokens.status.wrong.blend(tokens.text.max.opacity(0.26)),
				}
			} else {
				KeyTones {
					rest: tokens.status.wrong,
					hover: tokens.status.wrong.blend(white().opacity(0.18)),
					pressed: tokens.status.wrong.blend(white().opacity(0.05)),
				}
			}
		}
		KeyKind::MainOnPopup => {
			let base = tokens.floating_popup_fill();
			KeyTones {
				rest: base.blend(tokens.bar.ink.opacity(0.20)),
				hover: base.blend(tokens.bar.ink.opacity(0.25)),
				pressed: base.blend(tokens.bar.ink.opacity(0.14)),
			}
		}
		KeyKind::DangerOnPopup => KeyTones {
			rest: tokens.bar.wrong,
			hover: tokens.bar.wrong.blend(white().opacity(0.18)),
			pressed: tokens.bar.wrong.blend(white().opacity(0.05)),
		},
		KeyKind::Quiet => KeyTones { rest: tokens.surface.page.opacity(0.), hover: tokens.surface.page.opacity(0.), pressed: tokens.surface.page.opacity(0.) },
		KeyKind::Bar => KeyTones { rest: tokens.bar.hover.opacity(0.), hover: tokens.bar.hover, pressed: tokens.bar.border },
		_ => tokens.keys.flat,
	}
}

fn custom_fill_states(solid: Hsla, is_tile: bool) -> (Hsla, Hsla) {
	if is_tile {
		if solid.l >= 0.35 {
			// Space-colored primary tiles carry dark `on_space` ink: brighten on hover and stay
			// above rest on press so Coral/Plum/Blue never dip below 4.5:1 while pressed.
			(solid.blend(white().opacity(0.16)), solid.blend(white().opacity(0.05)))
		} else {
			(solid.blend(white().opacity(0.08)), solid.blend(hsla(0., 0., 0., 0.12)))
		}
	} else if solid.a <= 0.01 {
		(solid, solid)
	} else if solid.a < 0.5 {
		(solid.opacity((solid.a + 0.08).min(1.)), solid.opacity((solid.a + 0.14).min(1.)))
	} else if solid.l < 0.5 {
		(solid.blend(white().opacity(0.08)), solid.blend(white().opacity(0.14)))
	} else {
		(solid.blend(hsla(0., 0., 0., 0.08)), solid.blend(hsla(0., 0., 0., 0.14)))
	}
}

pub(super) fn animate_key(input: &RankInput<'_>, over: bool, pressed_down: bool, window: &mut Window, cx: &mut App) -> KeyFrame {
	let look = cx.look();
	let (hover, press) = (look.moves.hover, look.moves.press);
	let (tones, picked) = resolve_tones(input, cx);
	let share = input.fill_share;
	let custom_fill = input.custom_fill;
	window.with_element_namespace(input.id.clone(), |window| {
		let sink = motion::pressed(pressed_down, &press, window, cx).clamp(0., 1.);
		let mv = if over { hover.enter } else { hover.leave };
		let hover_t = motion::to("hover", if over { 1. } else { 0. }, mv, Travel::Tone, window, cx).clamp(0., 1.);
		let fill = if let Some(solid) = custom_fill {
			let (hovered, pressed_fill) = custom_fill_states(solid, input.kind.is_tile());
			let target = if over { hovered } else { solid };
			let base_fill = motion::to("fill", target, mv, Travel::Tone, window, cx);
			base_fill.interpolate(&pressed_fill, sink).opacity(share)
		} else {
			let target = match (input.picked, over) {
				(true, _) if input.slid => tones.rest,
				(true, true) if input.kind.is_tile() => tones.hover,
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
		sample_fill_in(None, kind, (picked, slid, over, pressed_down), None, None)
	}

	fn sample_fill_in(
		bg_hex: Option<&str>,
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
		if let Some(bg) = bg_hex {
			let bg = bg.to_owned();
			cx.update(|cx| {
				crate::look::apply_appearance(&crate::look::derive_theme::AppearanceSpec { background: Some(bg), ..Default::default() }, cx);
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

	const NIGHT_HEX: &str = "#1b1b19";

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
	fn custom_filled_space_primary_key_keeps_wcag_contrast_across_rest_hover_and_press() {
		use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX, contrast_ratio, derive_quiet_tokens};

		for (bg, label) in [(None, "Graphite"), (Some(PAPER_HEX), "Paper"), (Some(NIGHT_HEX), "Night")] {
			let tokens = derive_quiet_tokens(&AppearanceSpec { background: bg.map(str::to_owned), ..Default::default() });
			let ink = rgb_f(tokens.text.on_space);
			for (idx, space) in tokens.spaces.iter().enumerate() {
				let rest = sample_fill_in(bg, KeyKind::Main, (false, false, false, false), Some(space.fill), None);
				let hover = sample_fill_in(bg, KeyKind::Main, (false, false, true, false), Some(space.fill), None);
				let pressed = sample_fill_in(bg, KeyKind::Main, (false, false, true, true), Some(space.fill), None);
				assert!(hover.l > rest.l, "{label} space {idx}: hovering must brighten ({} vs {})", hover.l, rest.l);
				assert!(pressed.l < hover.l, "{label} space {idx}: pressing must step down from hover ({} vs {})", pressed.l, hover.l);
				let rest_ratio = contrast_ratio(ink, rgb_f(rest));
				let hover_ratio = contrast_ratio(ink, rgb_f(hover));
				let pressed_ratio = contrast_ratio(ink, rgb_f(pressed));
				assert!(rest_ratio >= 4.5, "{label} space {idx}: rest contrast {rest_ratio:.2}:1 < 4.5:1");
				assert!(hover_ratio > rest_ratio && hover_ratio >= 4.5, "{label} space {idx}: hover contrast {hover_ratio:.2}:1 must beat rest {rest_ratio:.2}:1");
				assert!(pressed_ratio >= 4.5, "{label} space {idx}: pressed contrast {pressed_ratio:.2}:1 < 4.5:1");
			}
		}
	}

	#[test]
	fn selected_main_key_keeps_main_fill_and_hover_across_themes() {
		use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX, contrast_ratio, derive_quiet_tokens};

		for (bg, label) in [(None, "Graphite"), (Some(PAPER_HEX), "Paper"), (Some(NIGHT_HEX), "Night")] {
			let tokens = derive_quiet_tokens(&AppearanceSpec { background: bg.map(str::to_owned), ..Default::default() });
			let ink = rgb_f(tokens.text.on_main);
			let rest = sample_fill_in(bg, KeyKind::Main, (true, false, false, false), None, None);
			let hover = sample_fill_in(bg, KeyKind::Main, (true, false, true, false), None, None);
			let rest_ratio = contrast_ratio(ink, rgb_f(rest));
			let hover_ratio = contrast_ratio(ink, rgb_f(hover));
			assert!(rest_ratio >= 4.5, "{label} selected Main rest contrast {rest_ratio:.2}:1 < 4.5:1");
			assert!(hover_ratio >= 4.5, "{label} selected Main hover contrast {hover_ratio:.2}:1 < 4.5:1");
			assert!((hover.l - rest.l).abs() > 0.02, "{label} selected Main hover must visibly shift ({} vs {})", hover.l, rest.l);
		}
	}

	#[test]
	fn lit_tab_surface_adapts_to_space_colors_graphite_home_and_paper_home() {
		use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX, contrast_ratio, derive_quiet_tokens};

		let dark_tokens = derive_quiet_tokens(&AppearanceSpec::default());
		let dark_ink = dark_tokens.text.on_space;
		let coral = dark_tokens.spaces[3].fill;
		let rest = sample_fill_in(None, KeyKind::Bar, (false, false, false, false), None, Some(KeySurface::LitTab { ink: dark_ink, bg: coral }));
		let hover = sample_fill_in(None, KeyKind::Bar, (false, false, true, false), None, Some(KeySurface::LitTab { ink: dark_ink, bg: coral }));
		let picked = sample_fill_in(None, KeyKind::Bar, (true, false, false, false), None, Some(KeySurface::LitTab { ink: dark_ink, bg: coral }));
		let pressed = sample_fill_in(None, KeyKind::Bar, (false, false, true, true), None, Some(KeySurface::LitTab { ink: dark_ink, bg: coral }));
		assert!(rest.a < 0.01);
		assert!(hover.l > 0.95 && (hover.a - 0.18).abs() < 0.02);
		assert!(picked.l > 0.95 && (picked.a - 0.24).abs() < 0.02);
		assert!(pressed.l > 0.95 && (pressed.a - 0.28).abs() < 0.02);
		for (idx, space) in dark_tokens.spaces.iter().enumerate() {
			for (state, overlay) in [("hover", hover), ("picked", picked), ("pressed", pressed)] {
				let ratio = contrast_ratio(rgb_f(dark_ink), rgb_f(space.fill.blend(overlay)));
				assert!(ratio >= 4.5, "space {idx} {state} contrast dropped to {ratio:.2}:1");
			}
		}

		// Graphite Home tab carries light ink (`l >= 0.5`) over `#0c0c0c`.
		let light_ink = dark_tokens.text.one;
		let home_hover = sample_fill_in(None, KeyKind::Bar, (false, false, true, false), None, Some(KeySurface::LitTab { ink: light_ink, bg: dark_tokens.surface.page }));
		assert!((home_hover.a - 0.12).abs() < 0.02);
		assert!(contrast_ratio(rgb_f(light_ink), rgb_f(dark_tokens.surface.page.blend(home_hover))) >= 7.0);

		// Paper Home tab carries dark ink over light beige (`bg.l >= 0.65`) -> dark-ink tint, not chalky white.
		let paper_tokens = derive_quiet_tokens(&AppearanceSpec { background: Some(PAPER_HEX.into()), ..Default::default() });
		let paper_hover = sample_fill_in(
			Some(PAPER_HEX),
			KeyKind::Bar,
			(false, false, true, false),
			None,
			Some(KeySurface::LitTab { ink: paper_tokens.text.one, bg: paper_tokens.surface.page }),
		);
		assert!(paper_hover.l < 0.3 && (paper_hover.a - 0.08).abs() < 0.02, "Paper Home hover must tint with dark ink, got {paper_hover:?}");
		assert!(contrast_ratio(rgb_f(paper_tokens.text.one), rgb_f(paper_tokens.surface.page.blend(paper_hover))) >= 7.0);
	}

	#[test]
	fn floating_popup_main_and_row_surfaces_stay_bright_and_readable_across_themes() {
		use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX, contrast_ratio, derive_quiet_tokens};

		for (bg, label) in [(None, "Graphite"), (Some(PAPER_HEX), "Paper"), (Some(NIGHT_HEX), "Night")] {
			let tokens = derive_quiet_tokens(&AppearanceSpec { background: bg.map(str::to_owned), ..Default::default() });
			let card_bg = tokens.floating_popup_fill();
			let row_hover = sample_fill_in(bg, KeyKind::Bar, (false, false, true, false), None, Some(KeySurface::FloatingPopup));
			assert!(row_hover.l > card_bg.l + 0.04, "{label}: floating row hover must lift above card");

			let skip_rest = card_bg.blend(tokens.keys.on_popup.face.rest);
			let main_rest = sample_fill_in(bg, KeyKind::MainOnPopup, (false, false, false, false), None, None);
			let main_hover = sample_fill_in(bg, KeyKind::MainOnPopup, (false, false, true, false), None, None);
			let main_press = sample_fill_in(bg, KeyKind::MainOnPopup, (false, false, true, true), None, None);
			assert!(main_rest.l > skip_rest.l, "{label}: MainOnPopup ({}) must read stronger than OnPopup ({})", main_rest.l, skip_rest.l);
			assert!(main_press.l > card_bg.l, "{label}: pressed MainOnPopup ({}) must not sink below card ({})", main_press.l, card_bg.l);
			for (state, fill) in [("rest", main_rest), ("hover", main_hover), ("pressed", main_press)] {
				let ratio = contrast_ratio(rgb_f(tokens.bar.ink), rgb_f(fill));
				assert!(ratio >= 4.5, "{label} MainOnPopup {state} contrast {ratio:.2}:1 < 4.5:1");
			}
		}
	}

	#[test]
	fn danger_key_and_custom_non_tile_fills_keep_contrast_and_visible_hover() {
		use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX, contrast_ratio, derive_quiet_tokens};

		for (bg, label) in [(None, "Graphite"), (Some(PAPER_HEX), "Paper"), (Some(NIGHT_HEX), "Night")] {
			let tokens = derive_quiet_tokens(&AppearanceSpec { background: bg.map(str::to_owned), ..Default::default() });
			let ink = rgb_f(danger_ink(&tokens));
			let rest = sample_fill_in(bg, KeyKind::Danger, (false, false, false, false), None, None);
			let hover = sample_fill_in(bg, KeyKind::Danger, (false, false, true, false), None, None);
			let pressed = sample_fill_in(bg, KeyKind::Danger, (false, false, true, true), None, None);
			for (state, fill) in [("rest", rest), ("hover", hover), ("pressed", pressed)] {
				let ratio = contrast_ratio(ink, rgb_f(fill));
				assert!(ratio >= 4.5, "{label} Danger {state} contrast {ratio:.2}:1 < 4.5:1");
			}
			// Non-tile `.fill(...)` must hover visibly instead of freezing at rest.
			let active_rest = sample_fill_in(bg, KeyKind::Bar, (true, false, false, false), Some(tokens.bar.active), None);
			let active_hover = sample_fill_in(bg, KeyKind::Bar, (true, false, true, false), Some(tokens.bar.active), None);
			assert!(active_hover.l > active_rest.l + 0.02, "{label}: filled bar word must visibly hover");
		}
	}
}
