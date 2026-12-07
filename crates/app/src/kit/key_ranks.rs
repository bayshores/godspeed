//! Three-rank tactile key motion and backdrops: high-contrast rounded `Main`/`Danger` primary
//! keys, tonal elevated `Plain`/`OnRaised`/`OnPopup` secondary keys, and subtle rounded `Quiet`
//! hover keys.

use gpui_kit::base::Interpolate as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, BoxShadow, ElementId, Hsla, Pixels, Window, div, hsla, point, px, white};

use super::keys::KeyKind;
use super::pixel;
use crate::look::ActiveLook as _;
use crate::look::tokens::KeyTones;
use crate::motion::{self, Travel};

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
}

fn kind_tones(kind: KeyKind, cx: &App) -> KeyTones {
	let tokens = &cx.look().tokens;
	if let Some(plate) = kind.plate(&tokens.keys) {
		return plate.face;
	}
	match kind {
		KeyKind::Main => tokens.keys.main,
		KeyKind::Danger => KeyTones {
			rest: tokens.status.wrong,
			hover: tokens.status.wrong.blend(tokens.text.max.opacity(0.18)),
			pressed: tokens.status.wrong.blend(tokens.surface.frame.opacity(0.16)),
		},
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
	let tones = kind_tones(input.kind, cx);
	let picked = if input.kind == KeyKind::Bar {
		look.tokens.bar.hover
	} else if input.kind.plate(&look.tokens.keys).is_some() {
		tones.pressed
	} else {
		look.tokens.surface.selected
	};
	let press_tint = look.tokens.surface.frame.opacity(0.12);
	let hover_lift = look.tokens.text.max.opacity(0.16);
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
		sample_fill_with(kind, picked, slid, over, pressed_down, None)
	}

	fn sample_fill_with(kind: KeyKind, picked: bool, slid: bool, over: bool, pressed_down: bool, custom_fill: Option<Hsla>) -> Hsla {
		struct Probe {
			kind: KeyKind,
			picked: bool,
			slid: bool,
			over: bool,
			pressed_down: bool,
			custom_fill: Option<Hsla>,
			seen: Rc<Cell<Hsla>>,
		}
		impl Render for Probe {
			fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
				let id = ctl("test", "rank-probe");
				let input = RankInput { id: &id, kind: self.kind, picked: self.picked, slid: self.slid, fill_share: 1., radius: px(6.), custom_fill: self.custom_fill };
				let frame = animate_key(&input, self.over, self.pressed_down, window, cx);
				self.seen.set(frame.fill);
				div().size_full()
			}
		}
		let mut cx = crate::headless::context();
		let seen = Rc::new(Cell::new(Hsla::default()));
		let out = seen.clone();
		let (window, _) = crate::headless::open(&mut cx, size(px(200.), px(80.)), |_, cx| cx.new(|_| Probe { kind, picked, slid, over, pressed_down, custom_fill, seen: out }));
		for _ in 0..20 {
			cx.background_executor.advance_clock(Duration::from_millis(20));
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		}
		seen.get()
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
	fn custom_filled_space_primary_key_brightens_on_hover_and_darkens_on_press() {
		let green = hsla(0.39, 0.22, 0.52, 1.0);
		let rest = sample_fill_with(KeyKind::Main, false, false, false, false, Some(green));
		let hover = sample_fill_with(KeyKind::Main, false, false, true, false, Some(green));
		let pressed = sample_fill_with(KeyKind::Main, false, false, true, true, Some(green));
		assert!(hover.l > rest.l, "hovering a space-colored key must brighten it ({} vs {})", hover.l, rest.l);
		assert!(pressed.l < rest.l, "pressing a space-colored key must deepen its tone ({} vs {})", pressed.l, rest.l);
	}
}
