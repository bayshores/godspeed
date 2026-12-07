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
	/// Translucent lift for controls inside a recessed `page_well` (near-black on dark themes).
	OnPageWell,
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
	HoverTones { rest: hover.opacity(0.), hover, picked: hover, pressed: tokens.floating_popup_pressed() }
}

fn on_well_tones(tokens: &Tokens) -> HoverTones {
	if tokens.is_light {
		HoverTones {
			rest: white().opacity(0.),
			hover: white().opacity(0.32),
			picked: white().opacity(0.38),
			pressed: white().opacity(0.45),
		}
	} else {
		HoverTones {
			rest: hsla(0., 0., 0., 0.),
			hover: hsla(0., 0., 0., 0.40),
			picked: hsla(0., 0., 0., 0.48),
			pressed: hsla(0., 0., 0., 0.55),
		}
	}
}

fn on_page_well_tones(tokens: &Tokens) -> HoverTones {
	if tokens.is_light {
		on_well_tones(tokens)
	} else {
		HoverTones {
			rest: white().opacity(0.),
			hover: white().opacity(0.10),
			picked: white().opacity(0.13),
			pressed: white().opacity(0.16),
		}
	}
}

fn resolve_tones(input: &RankInput<'_>, cx: &App) -> (KeyTones, Hsla) {
	let tokens = &cx.look().tokens;
	if let Some(surface) = input.surface {
		let ht = match surface {
			KeySurface::LitTab { ink, bg } => lit_tab_tones(ink, bg),
			KeySurface::FloatingPopup => floating_popup_tones(tokens),
			KeySurface::OnWell => on_well_tones(tokens),
			KeySurface::OnPageWell => on_page_well_tones(tokens),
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
	} else if solid.l < 0.18 {
		// Deep dark fills (e.g. Graphite `bar.active`, Paper selected problem choice): lift gently.
		(solid.blend(white().opacity(0.07)), solid.blend(white().opacity(0.11)))
	} else if solid.l < 0.50 {
		// Mid-dark fills carrying light ink (e.g. Dark `surface.highlight`, Paper dark `bar.active` /
		// `bar.hover` / `bar.card`): darken on hover/press so light-ink contrast rises >= 4.5:1.
		(solid.blend(hsla(0., 0., 0., 0.14)), solid.blend(hsla(0., 0., 0., 0.22)))
	} else if solid.l <= 0.72 {
		// Mid-light fills carrying dark ink (e.g. Paper `surface.highlight`): brighten cleanly.
		(solid.blend(white().opacity(0.16)), solid.blend(white().opacity(0.24)))
	} else {
		// Very light fills carrying dark ink (e.g. Paper `quick_check`, Dark selected problem choice).
		(solid.blend(hsla(0., 0., 0., 0.06)), solid.blend(hsla(0., 0., 0., 0.10)))
	}
}

pub(super) fn animate_key(input: &RankInput<'_>, over: bool, pressed_down: bool, window: &mut Window, cx: &mut App) -> KeyFrame {
	let (hover, press) = {
		let look = cx.look();
		(look.moves.hover, look.moves.press)
	};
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
			let slid_picked = input.picked && input.slid;
			let target = match (input.picked, over) {
				(true, _) if slid_picked => tones.rest,
				(true, true) if input.kind.is_tile() => tones.hover,
				(true, _) => picked,
				(false, true) => tones.hover,
				(false, false) => tones.rest,
			};
			let base_fill = motion::to("fill", target, mv, Travel::Tone, window, cx);
			// A picked sliding key stays transparent while pressed so opaque or translucent fills
			// never paint over its sliding pill (e.g. active space tabs and segmented picks).
			let mixed = if slid_picked {
				base_fill
			} else {
				base_fill.interpolate(&tones.pressed, sink)
			};
			mixed.opacity(share)
		};
		KeyFrame { fill, sink, hover_t }
	})
}

pub(super) fn inset_ring_color(surface: Option<KeySurface>, cx: &App) -> Option<Hsla> {
	let Some(KeySurface::LitTab { ink, bg }) = surface else {
		return None;
	};
	let to_rgb = |c: Hsla| {
		let r = c.to_rgb();
		[f64::from(r.r), f64::from(r.g), f64::from(r.b)]
	};
	let ratio = crate::look::derive_theme::contrast_ratio(to_rgb(cx.look().tokens.ring.color), to_rgb(bg));
	(ratio < 4.5).then_some(ink)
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

	use crate::look::derive_theme::{AppearanceSpec, NIGHT_HEX, PAPER_HEX, contrast_ratio, derive_quiet_tokens};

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

		// Picked sliding lit tab (already active, no crumb) stays calm transparent on hover/press.
		let slid_rest = sample_fill_in(None, KeyKind::Bar, (true, true, false, false), None, Some(KeySurface::LitTab { ink: dark_ink, bg: coral }));
		let slid_press = sample_fill_in(None, KeyKind::Bar, (true, true, true, true), None, Some(KeySurface::LitTab { ink: dark_ink, bg: coral }));
		assert!(slid_rest.a < 0.01 && slid_press.a < 0.01);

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
	fn floating_popup_main_row_and_secondary_inks_stay_readable_across_all_themes() {
		let presets = [
			(None, "Graphite"),
			(Some(NIGHT_HEX), "Night"),
			(Some("#000000"), "Black"),
			(Some("#0d1320"), "Midnight"),
			(Some("#0e1712"), "Forest"),
			(Some("#777777"), "ClampedMid"),
			(Some(PAPER_HEX), "Paper"),
		];
		for (bg, label) in presets {
			let tokens = derive_quiet_tokens(&AppearanceSpec { background: bg.map(str::to_owned), ..Default::default() });
			let (card_bg, row_hover, row_press) = (tokens.floating_popup_fill(), tokens.floating_popup_hover(), tokens.floating_popup_pressed());
			assert!(row_hover.l > card_bg.l + 0.02, "{label}: floating row hover must lift above card");

			for (ink_name, ink) in [("ink", tokens.bar.ink), ("muted", tokens.floating_popup_muted()), ("wrong", tokens.floating_popup_wrong())] {
				for (state, surface) in [("rest", card_bg), ("hover", row_hover), ("pressed", row_press)] {
					let ratio = contrast_ratio(rgb_f(ink), rgb_f(surface));
					assert!(ratio >= 4.5, "{label} floating popup {ink_name} on {state} contrast {ratio:.2}:1 < 4.5:1");
				}
			}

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
	fn danger_highlight_and_on_well_surfaces_keep_contrast_across_themes() {
		let presets = [(None, "Graphite"), (Some(PAPER_HEX), "Paper"), (Some(NIGHT_HEX), "Night"), (Some("#777777"), "ClampedMid")];
		for (bg, label) in presets {
			let tokens = derive_quiet_tokens(&AppearanceSpec { background: bg.map(str::to_owned), ..Default::default() });
			let ink = rgb_f(tokens.on_status());
			for (state, fill) in [
				("rest", sample_fill_in(bg, KeyKind::Danger, (false, false, false, false), None, None)),
				("hover", sample_fill_in(bg, KeyKind::Danger, (false, false, true, false), None, None)),
				("pressed", sample_fill_in(bg, KeyKind::Danger, (false, false, true, true), None, None)),
			] {
				let ratio = contrast_ratio(ink, rgb_f(fill));
				assert!(ratio >= 4.5, "{label} Danger {state} contrast {ratio:.2}:1 < 4.5:1");
			}

			// Active highlight rows (`surface.highlight`) must hold >= 4.5:1 with active row ink.
			let hi_ink = rgb_f(tokens.on_highlight());
			let hi_hover = sample_fill_in(bg, KeyKind::Flat, (true, false, true, false), Some(tokens.surface.highlight), None);
			let hi_press = sample_fill_in(bg, KeyKind::Flat, (true, false, true, true), Some(tokens.surface.highlight), None);
			for (state, fill) in [("rest", tokens.surface.highlight), ("hover", hi_hover), ("pressed", hi_press)] {
				let ratio = contrast_ratio(hi_ink, rgb_f(fill));
				assert!(ratio >= 4.5, "{label} highlight {state} contrast {ratio:.2}:1 < 4.5:1");
			}

			// `.on_well()` over raised cards / fold wells raises secondary ink contrast >= 4.5:1.
			let card_base = tokens.surface.sheet.blend(tokens.keys.on_raised.face.rest);
			let well_hover = sample_fill_in(bg, KeyKind::Flat, (false, false, true, false), None, Some(KeySurface::OnWell));
			let well_press = sample_fill_in(bg, KeyKind::Flat, (false, false, true, true), None, Some(KeySurface::OnWell));
			for (state, overlay) in [("hover", well_hover), ("pressed", well_press)] {
				let ratio = contrast_ratio(rgb_f(tokens.text.two), rgb_f(card_base.blend(overlay)));
				assert!(ratio >= 4.5, "{label} OnWell text.two {state} contrast {ratio:.2}:1 < 4.5:1");
			}
		}
	}

	#[test]
	fn custom_filled_bar_highlight_and_problem_choice_keep_contrast_across_all_themes() {
		let presets = [
			(None, "Graphite"),
			(Some(PAPER_HEX), "Paper"),
			(Some(NIGHT_HEX), "Night"),
			(Some("#000000"), "Black"),
			(Some("#0d1320"), "Midnight"),
			(Some("#0e1712"), "Forest"),
			(Some("#777777"), "ClampedMid"),
		];
		for (bg, label) in presets {
			let tokens = derive_quiet_tokens(&AppearanceSpec { background: bg.map(str::to_owned), ..Default::default() });
			let cases = [
				("bar.active", KeyKind::Bar, tokens.bar.active, tokens.bar.ink),
				("bar.hover", KeyKind::Bar, tokens.bar.hover, tokens.bar.ink),
				("bar.card", KeyKind::Bar, tokens.bar.card, tokens.bar.ink),
				("surface.highlight", KeyKind::Flat, tokens.surface.highlight, tokens.on_highlight()),
				("problem-choice", KeyKind::Flat, tokens.text.one, tokens.surface.page),
			];
			for (name, kind, solid, ink) in cases {
				let hover = sample_fill_in(bg, kind, (true, false, true, false), Some(solid), None);
				let press = sample_fill_in(bg, kind, (true, false, true, true), Some(solid), None);
				for (state, fill) in [("rest", solid), ("hover", hover), ("pressed", press)] {
					let ratio = contrast_ratio(rgb_f(ink), rgb_f(fill));
					assert!(ratio >= 4.5, "{label} {name} {state} contrast {ratio:.2}:1 < 4.5:1 (fill={fill:?}, ink={ink:?})");
				}
			}
		}
	}
}
