//! Three-rank tactile key motion and backdrops: high-contrast rounded `Main`/`Danger` primary
//! keys, tonal elevated `Plain`/`OnRaised`/`OnPopup` secondary keys, and subtle rounded `Quiet`
//! hover keys.

use gpui_kit::base::Interpolate as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, BoxShadow, ElementId, Hsla, Window, div, hsla, point, px, white};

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
			rest: tokens.bar.ink,
			hover: tokens.bar.ink.blend(white().opacity(0.18)),
			pressed: tokens.bar.ink.blend(tokens.bar.fill.opacity(0.12)),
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
	let picked = if input.kind == KeyKind::Bar { look.tokens.bar.hover } else { look.tokens.surface.selected };
	let press_tint = look.tokens.surface.frame.opacity(0.12);
	let share = input.fill_share;
	let custom_fill = input.custom_fill;
	window.with_element_namespace(input.id.clone(), |window| {
		let sink = motion::pressed(pressed_down, &press, window, cx).clamp(0., 1.);
		let mv = if over { hover.enter } else { hover.leave };
		let hover_t = motion::to("hover", if over { 1. } else { 0. }, mv, Travel::Tone, window, cx).clamp(0., 1.);
		let fill = if let Some(solid) = custom_fill {
			solid.interpolate(&solid.blend(press_tint), sink).opacity(share)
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
	if let Some(plate) = input.kind.plate(&tokens.keys) {
		let backdrop = pixel::stepped_key_backdrop(frame.fill, plate.lip.opacity(share), 0.);
		return vec![backdrop];
	}
	match input.kind {
		kind if kind.is_tile() => {
			let shadow_alpha = 0.24 * (1. - frame.sink) * share;
			let mut tile = div().absolute().inset_0().rounded(tokens.radius.key).bg(frame.fill);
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
				div().absolute().inset_0().rounded(tokens.radius.key).bg(tokens.active_spot.opacity(wash_alpha)).into_any_element()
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
		struct Probe {
			kind: KeyKind,
			picked: bool,
			slid: bool,
			over: bool,
			pressed_down: bool,
			seen: Rc<Cell<Hsla>>,
		}
		impl Render for Probe {
			fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
				let id = ctl("test", "rank-probe");
				let input = RankInput { id: &id, kind: self.kind, picked: self.picked, slid: self.slid, fill_share: 1., custom_fill: None };
				let frame = animate_key(&input, self.over, self.pressed_down, window, cx);
				self.seen.set(frame.fill);
				div().size_full()
			}
		}
		let mut cx = crate::headless::context();
		let seen = Rc::new(Cell::new(Hsla::default()));
		let out = seen.clone();
		let (window, _) = crate::headless::open(&mut cx, size(px(200.), px(80.)), |_, cx| cx.new(|_| Probe { kind, picked, slid, over, pressed_down, seen: out }));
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
}
