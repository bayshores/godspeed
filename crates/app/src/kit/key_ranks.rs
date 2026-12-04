//! Three-rank tactile key physics: checkerboard-shadow tiles (`KeyKind::is_tile`), `Plain`/`OnRaised`/`OnPopup`
//! stepped-corner plates with bottom lip, and `Quiet` spot-ink highlighter sweeps.

use gpui_kit::base::Interpolate as _;
use gpui_kit::prelude::*;
use gpui_kit::{AbsoluteLength, AnyElement, App, DefiniteLength, ElementId, Hsla, Pixels, Window, checkerboard, div, px, relative, white};

use super::keys::KeyKind;
use super::pixel;
use crate::look::ActiveLook as _;
use crate::look::tokens::KeyTones;
use crate::motion::{self, Travel};

/// Visual state computed for one frame of a key.
pub(super) struct KeyFrame {
	pub(super) fill: Hsla,
	pub(super) sink: f32,
	pub(super) lift: f32,
	pub(super) hover_t: f32,
}

/// Parameters needed to animate and paint one key's rank layers.
pub(super) struct RankInput<'a> {
	pub(super) id: &'a ElementId,
	pub(super) kind: KeyKind,
	pub(super) picked: bool,
	pub(super) slid: bool,
	pub(super) small: bool,
	pub(super) fill_share: f32,
	pub(super) custom_fill: Option<Hsla>,
}

pub(super) fn px_pad(edge: Option<DefiniteLength>) -> f32 {
	match edge {
		Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(val))) => f32::from(val),
		_ => 0.,
	}
}

/// Computes `(top_pad, bottom_pad)` shifting vertically centred content by `dy` around a `foot`
/// offset without producing negative padding.
pub(super) fn vertical_pads(given_top: f32, given_bottom: f32, dy: f32, foot: f32) -> (Pixels, Pixels) {
	let diff = 2. * dy - foot;
	if diff >= 0. { (px(given_top + diff), px(given_bottom)) } else { (px(given_top), px(given_bottom - diff)) }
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
			hover: tokens.status.wrong.blend(tokens.text.max.opacity(0.20)),
			pressed: tokens.status.wrong.blend(tokens.surface.frame.opacity(0.16)),
		},
		// Tauri mixes white into a pop-up tile under the pointer, whatever the look.
		KeyKind::MainOnPopup => KeyTones { rest: tokens.bar.ink, hover: tokens.bar.ink.blend(white().opacity(0.18)), pressed: tokens.bar.ink },
		KeyKind::DangerOnPopup => KeyTones { rest: tokens.bar.wrong, hover: tokens.bar.wrong.blend(white().opacity(0.20)), pressed: tokens.bar.wrong },
		KeyKind::Quiet => KeyTones { rest: tokens.surface.page.opacity(0.), hover: tokens.surface.page.opacity(0.), pressed: tokens.surface.page.opacity(0.) },
		KeyKind::Bar => KeyTones { rest: tokens.bar.hover.opacity(0.), hover: tokens.bar.hover, pressed: tokens.bar.border },
		// A flat key; the plates are answered above.
		_ => tokens.keys.flat,
	}
}

pub(super) fn animate_key(input: &RankInput<'_>, over: bool, pressed_down: bool, window: &mut Window, cx: &mut App) -> KeyFrame {
	let look = cx.look();
	let (hover, press) = (look.moves.hover, look.moves.press);
	let tones = kind_tones(input.kind, cx);
	let plate = input.kind.plate(&look.tokens.keys).is_some();
	let picked = if input.kind == KeyKind::Bar { look.tokens.bar.hover } else { look.tokens.surface.selected };
	let press_tint = look.tokens.surface.frame.opacity(0.12);
	let share = input.fill_share;
	let custom_fill = input.custom_fill;
	window.with_element_namespace(input.id.clone(), |window| {
		let sink = motion::pressed(pressed_down, &press, window, cx).clamp(0., 1.);
		let lift_target = if over && !pressed_down { 1. } else { 0. };
		let mv = if over { hover.enter } else { hover.leave };
		let lift = motion::to("lift", lift_target, mv, Travel::Place, window, cx).clamp(0., 1.);
		let hover_t = motion::to("hover", if over { 1. } else { 0. }, mv, Travel::Place, window, cx).clamp(0., 1.);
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
			let mixed = if plate || input.kind.is_tile() || (input.picked && input.slid) {
				base_fill
			} else {
				base_fill.interpolate(&tones.pressed, sink)
			};
			mixed.opacity(share)
		};
		KeyFrame { fill, sink, lift, hover_t }
	})
}

pub(super) fn rank_backdrops(input: &RankInput<'_>, frame: &KeyFrame, cx: &App) -> Vec<AnyElement> {
	let tokens = &cx.look().tokens;
	let share = input.fill_share;
	if let Some(plate) = input.kind.plate(&tokens.keys) {
		let base_lip = if input.small { 2. } else { 3. };
		let top_y = (base_lip - 1.) * frame.sink - frame.lift;
		let lip_h = (base_lip + frame.lift - (base_lip - 1.) * frame.sink).max(1.);
		let backdrop = pixel::stepped_key_backdrop(frame.fill, plate.lip.opacity(share), lip_h);
		return vec![div().absolute().top(px(top_y)).left_0().right_0().bottom_0().child(backdrop).into_any_element()];
	}
	match input.kind {
		kind if kind.is_tile() => {
			let drop = if input.small { 3. } else { 4. };
			let edge = match kind {
				KeyKind::Danger => tokens.status.wrong,
				KeyKind::DangerOnPopup => tokens.bar.wrong,
				// On Paper light the active spot is too dark to see on the bar.
				KeyKind::MainOnPopup if tokens.is_light => tokens.bar.ink,
				_ => tokens.active_spot,
			};
			let d = drop * frame.sink - 2. * frame.lift;
			let shadow = div().absolute().top(px(drop)).left(px(drop)).right_0().bottom_0().bg(checkerboard(edge.opacity(share), 1.));
			let face = div().absolute().left(px(d)).top(px(d)).right(px(drop - d)).bottom(px(drop - d)).bg(frame.fill).border_2().border_color(edge.opacity(share));
			vec![shadow.into_any_element(), face.into_any_element()]
		}
		KeyKind::Quiet => {
			let sweep = (frame.hover_t > 0.005).then(|| {
				div().absolute().top_0().bottom_0().left_0().w(relative(frame.hover_t)).bg(tokens.active_spot.opacity(0.30 * share)).into_any_element()
			});
			sweep.into_iter().collect()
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
				let input = RankInput { id: &id, kind: self.kind, picked: self.picked, slid: self.slid, small: false, fill_share: 1., custom_fill: None };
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
