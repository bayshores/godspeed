//! How a key looks and answers the pointer, in the glass look: a key with words is a glass tile, a
//! row or a bar word is a list row (no fill at rest), and a destructive key is the danger tile. The
//! pointer adds white over 0.1 s, a press adds more and squeezes the key about its center, and
//! nothing sinks, grows or bounces.

use gpui_kit::{App, ElementId, Hsla, Pixels, Window};

use super::glass::{self, pushed};
use super::keys::KeyKind;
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
	if picked && input.slid { Glass { fill: gpui_kit::transparent_black(), tint: None, rim: None, ..base } } else { base }
}

pub(super) fn animate_key(input: &RankInput<'_>, over: bool, pressed_down: bool, window: &mut Window, cx: &mut App) -> KeyFrame {
	let (hover, press) = {
		let look = cx.look();
		(look.moves.hover, look.moves.press)
	};
	let (plain, lit) = (rest_glass(input, false, cx), rest_glass(input, true, cx));
	window.with_element_namespace(input.id.clone(), |window| {
		// Being picked is a tone too: it moves in the pointer's 0.1 s.
		let picked = motion::to("picked", if input.picked { 1. } else { 0. }, hover.enter, Travel::Tone, window, cx).clamp(0., 1.);
		let rest = glass::between(plain, lit, picked);
		let held = motion::to("press", if pressed_down { 1. } else { 0. }, if pressed_down { press.down } else { press.back }, Travel::Tone, window, cx).clamp(0., 1.);
		let mv = if over { hover.enter } else { hover.leave };
		let hover_t = motion::to("hover", if over { 1. } else { 0. }, mv, Travel::Tone, window, cx).clamp(0., 1.);
		let push = cx.look().tokens.glass.push;
		// A list's sliding fill draws its own hover; the open tab's lit glass does not, so the
		// pointer's white lies over it.
		let shown = if input.picked && input.slid && input.kind != KeyKind::BarTile { rest } else { pushed(rest, &push, hover_t + held) };
		let share = input.fill_share;
		let fade = |tone: Hsla| tone.opacity(share);
		let glass = Glass { fill: fade(shown.fill), light: Light { top: shown.light.top * share, bottom: shown.light.bottom * share }, tint: shown.tint.map(fade), rim: shown.rim.map(|rim| Rim { top: fade(rim.top), bottom: fade(rim.bottom) }), ..shown };
		KeyFrame { glass, press: held, hover_t }
	})
}

/// The glass tile as a key that draws its own surface shows it at `wash` (`Key::content_with_wash`:
/// 0 at rest, 1 under the pointer, 1.4 held), so a tile inside a larger key answers for it.
pub(crate) fn washed_tile(wash: f32, cx: &App) -> Glass {
	let tokens = &cx.look().tokens;
	// The wash counts a press as 0.4 past the pointer's 1; a key's tone counts it as 1.
	let tone = if wash <= 1. { wash } else { 1. + (wash - 1.) / 0.4 };
	pushed(Glass { radius: tokens.radius.key, ..tokens.glass.tile }, &tokens.glass.push, tone)
}

/// How small a press squeezes a key at `press`, the same for every key; none under Reduce Motion.
pub(super) fn press_scale(press: f32, cx: &App) -> f32 {
	if cx.reduce_motion() {
		return 1.;
	}
	1. - (1. - cx.look().tokens.glass.push.tile_scale) * press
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
		let slid = settled(KeyKind::Bar, (true, true, true, true), None);
		assert_eq!(slid.fill.a, 0., "a picked key under a sliding fill draws nothing of its own");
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

	#[test]
	fn a_press_squeezes_every_key_to_the_zen_press_and_not_at_all_under_reduce_motion() {
		let mut cx = crate::headless::context();
		cx.update(|cx| {
			assert!((press_scale(1., cx) - 0.985).abs() < 1e-6);
			cx.set_reduce_motion(true);
			assert_eq!(press_scale(1., cx), 1.);
		});
	}
}
