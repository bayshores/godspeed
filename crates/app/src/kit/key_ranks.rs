//! How a key looks and answers the pointer, in the glass look: a key with words is a glass tile, a
//! row or a bar word is a list row (no fill at rest), and a destructive key is the danger tile. The
//! pointer adds white over 0.1 s, a press adds more and squeezes the key about its center, and
//! nothing sinks, grows or bounces.

use gpui_kit::{App, ElementId, Hsla, Pixels, Window};

use super::glass::{self, push_white, pushed};
use super::keys::KeyKind;
use super::press;
use crate::look::ActiveLook as _;
use crate::look::glass::{Glass, Light, Rim};
use crate::motion::{self, Travel};

/// One frame of a key: its glass, its tone (0 at rest, 1 under the pointer, 2 held) and its press
/// (0 to 1), from which the scale comes.
pub(super) struct KeyFrame {
	pub(super) glass: Glass,
	pub(super) press: f32,
	/// How far the pointer's hover has come in, for a key that draws its own wash.
	pub(super) hover_t: f32,
}

/// What one key needs to be drawn.
pub(super) struct RankInput<'a> {
	pub(super) id: &'a ElementId,
	pub(super) kind: KeyKind,
	pub(super) picked: bool,
	pub(super) slid: bool,
	pub(super) fill_share: f32,
	pub(super) radius: Pixels,
	pub(super) custom_fill: Option<Hsla>,
}

/// Whether the key at rest wears the lit glass. A picked key that a sliding fill marks draws
/// nothing of its own; another picked key is lit, unless it is in the top bar, whose one lit thing
/// is the open tab. No tile is filled with a solid color on glass: a solid fill reads as lit.
pub(super) fn lit_at_rest(input: &RankInput<'_>) -> bool {
	(input.picked && !input.slid && !matches!(input.kind, KeyKind::Danger | KeyKind::BarTile)) || input.custom_fill.is_some_and(|fill| fill.a >= 0.5)
}

/// The key's look at rest.
fn rest_glass(input: &RankInput<'_>, picked: bool, cx: &App) -> Glass {
	let tokens = &cx.look().tokens;
	let looks = &tokens.glass;
	let base = match input.kind {
		KeyKind::Danger => looks.danger,
		KeyKind::Row | KeyKind::Bar => looks.list_row,
		// A lesser action is a filled tile with no rim: still a button shape, never bare words.
		KeyKind::Quiet => looks.card,
		KeyKind::Tile | KeyKind::BarTile => looks.tile,
		KeyKind::Lesson => looks.lesson,
	};
	let base = if lit_at_rest(&RankInput { picked, ..*input }) { looks.lit } else { base };
	let base = match input.custom_fill {
		Some(fill) if fill.a < 0.5 => Glass { fill, ..base },
		_ => base,
	};
	let base = Glass { radius: input.radius, ..base };
	if picked && input.slid { Glass { fill: gpui_kit::transparent_black(), tint: None, rim: None, frost: None, ..base } } else { base }
}

pub(super) fn animate_key(input: &RankInput<'_>, over: bool, pressed_down: bool, window: &mut Window, cx: &mut App) -> KeyFrame {
	let hover = cx.look().moves.hover;
	let (plain, lit) = (rest_glass(input, false, cx), rest_glass(input, true, cx));
	window.with_element_namespace(input.id.clone(), |window| {
		// Being picked is a tone too: it moves in the pointer's 0.1 s.
		let picked = motion::to("picked", if input.picked { 1. } else { 0. }, hover.enter, Travel::Tone, window, cx).clamp(0., 1.);
		let rest = glass::between(plain, lit, picked);
		let held = press::amount(pressed_down, window, cx);
		let mv = if over { hover.enter } else { hover.leave };
		let hover_t = motion::to("hover", if over { 1. } else { 0. }, mv, Travel::Tone, window, cx).clamp(0., 1.);
		let push = cx.look().tokens.glass.push;
		// A list's sliding fill draws its own hover and is the open tab's lit glass, so the key adds
		// only the press's white over it. A key just picked lets go of its own hover and press tone
		// in the pointer's tenth of a second, as the pick's glass glides to it, so nothing drops
		// in one frame and the glass is the only lit tile.
		let shown = if input.picked && input.slid && input.kind != KeyKind::BarTile {
			if picked >= 1. {
				if held > 0. { Glass { fill: gpui_kit::white().opacity(press::white_over_hover(held, cx)), ..rest } } else { rest }
			} else {
				pushed(rest, &push, (hover_t + held) * (1. - picked))
			}
		} else {
			pushed(rest, &push, hover_t + held)
		};
		let share = input.fill_share;
		let fade = |tone: Hsla| tone.opacity(share);
		let glass = Glass { fill: fade(shown.fill), light: Light { top: shown.light.top * share, bottom: shown.light.bottom * share }, tint: shown.tint.map(fade), rim: shown.rim.map(|rim| Rim { top: fade(rim.top), bottom: fade(rim.bottom) }), frost: shown.frost.map(fade), ..shown };
		KeyFrame { glass, press: held, hover_t }
	})
}

/// The tone of a key that draws its own surface at `wash` (`Key::content_with_wash`: 0 at rest, 1
/// under the pointer, 1.4 held): the wash counts a press as 0.4 past the pointer's 1, a key's tone
/// counts it as 1.
fn tone_of(wash: f32) -> f32 {
	if wash <= 1. { wash } else { 1. + (wash - 1.) / 0.4 }
}

/// The glass tile as a key that draws its own surface shows it at `wash`, so a tile inside a larger
/// key answers for it.
pub(crate) fn washed_tile(wash: f32, cx: &App) -> Glass {
	let tokens = &cx.look().tokens;
	pushed(Glass { radius: tokens.radius.key, ..tokens.glass.tile }, &tokens.glass.push, tone_of(wash))
}

/// The white a key that is all picture lays over it at `wash`.
pub(super) fn washed_white(wash: f32, cx: &App) -> Hsla {
	gpui_kit::white().opacity(push_white(&cx.look().tokens.glass.push, tone_of(wash)))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use std::cell::Cell;
	use std::rc::Rc;
	use std::time::Duration;

	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::prelude::*;
	use gpui_kit::{Context, Render, div, px, size};

	use super::*;
	use crate::kit::ctl;
	use crate::look::derive_theme::contrast_ratio;

	/// The glass a key of `kind` shows once its moves end.
	fn settled(kind: KeyKind, (picked, slid, over, held): (bool, bool, bool, bool), custom_fill: Option<Hsla>) -> Glass {
		struct Probe {
			kind: KeyKind,
			state: (bool, bool, bool, bool),
			custom_fill: Option<Hsla>,
			seen: Rc<Cell<Option<Glass>>>,
		}
		impl Render for Probe {
			fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
				let id = ctl("test", "rank-probe");
				let (picked, slid, over, held) = self.state;
				let input = RankInput { id: &id, kind: self.kind, picked, slid, fill_share: 1., radius: px(10.), custom_fill: self.custom_fill };
				self.seen.set(Some(animate_key(&input, over, held, window, cx).glass));
				div().size_full()
			}
		}
		let mut cx = crate::headless::context();
		let seen = Rc::new(Cell::new(None));
		let out = seen.clone();
		let (window, _) = crate::headless::open(&mut cx, size(px(200.), px(80.)), |_, cx| cx.new(|_| Probe { kind, state: (picked, slid, over, held), custom_fill, seen: out }));
		for _ in 0..20 {
			cx.background_executor.advance_clock(Duration::from_millis(20));
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		}
		seen.get().expect("the probe drew")
	}

	#[test]
	fn a_tile_whitens_under_the_pointer_and_more_when_held() {
		for kind in [KeyKind::Tile, KeyKind::Quiet] {
			let rest = settled(kind, (false, false, false, false), None).fill.a;
			let over = settled(kind, (false, false, true, false), None).fill.a;
			let held = settled(kind, (false, false, true, true), None).fill.a;
			assert!((rest - 0.07).abs() < 1e-3 && (over - 0.17).abs() < 1e-3 && (held - 0.25).abs() < 1e-3, "{kind:?}: {rest} {over} {held}");
		}
	}

	#[test]
	fn a_quiet_key_is_a_tile_without_a_rim_and_the_others_keep_theirs() {
		let rim = |kind| settled(kind, (false, false, false, false), None).rim;
		assert!(rim(KeyKind::Quiet).is_none(), "a quiet key wears no rim");
		for kind in [KeyKind::Tile, KeyKind::Danger] {
			assert!(rim(kind).is_some(), "{kind:?} keeps its rim");
		}
	}

	#[test]
	fn a_row_has_no_fill_at_rest_and_lights_under_the_pointer_or_when_picked() {
		assert_eq!(settled(KeyKind::Row, (false, false, false, false), None).fill.a, 0.);
		assert!((settled(KeyKind::Row, (false, false, true, false), None).fill.a - 0.10).abs() < 1e-3);
		assert!(settled(KeyKind::Bar, (true, false, false, false), None).fill.a > 0.14);
		let slid = settled(KeyKind::Bar, (true, true, true, false), None);
		assert_eq!(slid.fill.a, 0., "a picked key under a sliding fill draws nothing of its own");
		let held = settled(KeyKind::Bar, (true, true, true, true), None);
		assert!((held.fill.a - 0.08).abs() < 1e-3, "held, it adds only the press's white over the sliding fill");
	}

	#[test]
	fn no_key_is_filled_with_a_solid_color_on_glass() {
		let space_colored = settled(KeyKind::Tile, (false, false, false, false), Some(crate::look::tint::space_color(Some(2))));
		assert!(space_colored.fill.a < 0.2 && space_colored.fill.l > 0.9, "{space_colored:?}");
	}

	#[test]
	fn the_danger_tile_keeps_its_words_readable() {
		let tokens = crate::look::quiet::tokens();
		// Blue's page as the spec measured it beside the panel.
		let fog = crate::look::tokens::hex(0x354f6a);
		// At rest and under the pointer; a press lasts a tenth of a second.
		for over in [false, true] {
			let fill = crate::kit::glass::as_drawn(settled(KeyKind::Danger, (false, false, over, false), None));
			let under = fog.blend(fill);
			let rgb = |c: Hsla| {
				let c = c.to_rgb();
				[f64::from(c.r), f64::from(c.g), f64::from(c.b)]
			};
			let ratio = contrast_ratio(rgb(under.blend(tokens.text.one)), rgb(under));
			assert!(ratio >= 4.5, "over {over}: {ratio:.2}");
		}
	}

	/// A key that is pressed and then picked, one frame at a time: the alpha of its own fill.
	fn alphas_when_picked_after_a_press() -> Vec<f32> {
		struct Probe {
			state: Rc<Cell<(bool, bool)>>,
			seen: Rc<Cell<f32>>,
		}
		impl Render for Probe {
			fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
				let id = ctl("test", "rank-probe");
				let (picked, down) = self.state.get();
				let input = RankInput { id: &id, kind: KeyKind::Row, picked, slid: true, fill_share: 1., radius: px(10.), custom_fill: None };
				self.seen.set(animate_key(&input, true, down, window, cx).glass.fill.a);
				div().size_full()
			}
		}
		let mut cx = crate::headless::context();
		let (state, seen) = (Rc::new(Cell::new((false, true))), Rc::new(Cell::new(0.)));
		let (probe_state, probe_seen) = (state.clone(), seen.clone());
		let (window, _) = crate::headless::open(&mut cx, size(px(200.), px(80.)), |_, cx| cx.new(|_| Probe { state: probe_state, seen: probe_seen }));
		let frame = |cx: &mut gpui_kit::HeadlessAppContext| {
			cx.background_executor.advance_clock(Duration::from_micros(8333));
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
			seen.get()
		};
		for _ in 0..30 {
			frame(&mut cx);
		}
		let held = seen.get();
		state.set((true, false));
		let mut alphas = vec![held];
		alphas.extend((0..30).map(|_| frame(&mut cx)));
		alphas
	}

	/// The pointer let go on a key of a sliding pick: its own pressed tone goes in the pointer's tenth
	/// of a second, never in a frame, and the pick's glass glides to it alone.
	#[test]
	fn a_key_just_picked_gives_up_its_own_tone_over_a_tenth_of_a_second_not_at_once() {
		let alphas = alphas_when_picked_after_a_press();
		let first = alphas[0];
		assert!(first > 0.1, "the held key shows its own tone: {first}");
		assert!(alphas.windows(2).all(|pair| (pair[0] - pair[1]).abs() <= first / 4.), "its tone jumped: {alphas:?}");
		assert!(alphas[14] < 0.01, "its own tone lingers past a tenth of a second: {alphas:?}");
	}
}
