//! Command's values, from its design file's token, depth and motion tables: a neutral mid graphite
//! in six tone steps, lifted by a lit top edge and soft shadows, with Raycast's sizes a step larger
//! and two springs for what slides.

use std::time::Duration;

use gpui_kit::{App, BoxShadow, FontWeight, Hsla, px};

use crate::look::ActiveLook as _;
use crate::look::moves::{ActivityMoves, Back, Curve, DoneMoves, Hover, MeterMoves, Move, Moves, Press, Pulse, Roll, SpringSpec, SwapMoves};
use crate::look::tokens::{ByWidth, Fonts, KeyTones, Keys, Radii, Shadows, Sizes, Spacing, Status, Surfaces, TextTiers, Tokens, TypeRole, TypeScale, clear, hex, shadow, space_fills};

/// Spring A, "snap", and spring B, "settle". Each plays until it is within half a percent of its
/// end, which the curve spreads over the move so it ends in place.
const SNAP: SpringSpec = SpringSpec { stiffness: 520., damping: 34., mass: 1. };
const SETTLE: SpringSpec = SpringSpec { stiffness: 380., damping: 30., mass: 1. };
pub(super) const SNAP_MOVE: Move = Move::ms(320, Curve::Spring(SNAP));
pub(super) const SETTLE_MOVE: Move = Move::ms(400, Curve::Spring(SETTLE));
const OUT: Curve = Curve::Bezier(0.22, 0.9, 0.3, 1.);
const INTO: Curve = Curve::Bezier(0.5, 0., 0.9, 0.4);
/// The palette fades in as it grows on the settle spring, over a dim that fades in a little slower,
/// and fades out as it closes.
/// The height of every key in the frame's bars and the page head.
pub(super) const KEY: f32 = 32.;
/// The height of a group's head, in a list and in the palette.
pub(super) const GROUP_HEAD: f32 = 32.;
pub(super) const PALETTE_IN: Move = Move::ms(100, OUT);
pub(super) const PALETTE_DIM: Move = Move::ms(140, OUT);
pub(super) const PALETTE_OUT: Move = Move::ms(120, INTO);

/// The ink of words and glyphs on each space's fill, in the spaces' stored order.
const INKS: [u32; 8] = [0x0f232f, 0x2c1a24, 0x132518, 0x2f1a17, 0x26200b, 0x082625, 0x1e230f, 0x2d1c10];

/// The words and glyphs drawn on the fill of space colour `colour`.
pub(super) fn ink(colour: usize) -> Hsla {
	hex(INKS[colour % INKS.len()])
}

/// The lit top edge of something raised: one inset point of light along its top.
fn lit(colour: u32) -> BoxShadow {
	BoxShadow { inset: true, ..shadow(colour, 1., 0.) }
}

/// The panel recipe: the list column, the detail, the spaces panel, Activity.
pub(super) fn panel_shadow() -> Vec<BoxShadow> {
	vec![lit(0xffff_ff0d), shadow(0x0000_004d, 1., 3.), shadow(0x0000_003d, 8., 24.)]
}

/// The overlay recipe: the palette, menus.
pub(super) fn overlay_shadow() -> Vec<BoxShadow> {
	vec![lit(0x5b5b_5bff), shadow(0x0000_004d, 2., 6.), shadow(0x0000_0075, 18., 44.)]
}

pub(crate) fn tokens() -> Tokens {
	Tokens {
		surface: Surfaces {
			frame: hex(0x232323),
			page: hex(0x232323),
			side: hex(0x2c2c2c),
			nav_selected: hex(0x3e3e3e),
			selected: hex(0x3e3e3e),
			overlay: hex(0x3b3b3b),
			placeholder: hex(0x353535),
			dim: hex(0x232323).opacity(0.45),
			raised: hex(0x353535),
			raised_hover: hex(0x3b3b3b),
			track: hex(0x191919),
			well: hex(0x191919),
			today: hex(0x313131),
			data: hex(0x6c6c6c),
		},
		text: TextTiers { one: hex(0xf0f0f0), two: hex(0xc4c4c4), three: hex(0xa9a9a9), on_main: hex(0xf0f0f0), main_mark: hex(0xc4c4c4) },
		status: Status { wrong: hex(0xf3958d), late: hex(0xefb46f), right: hex(0x83d494) },
		spaces: space_fills([0x81bee6, 0xdea0c2, 0x94cea3, 0xe7a199, 0xd2bc79, 0x78cfcc, 0xb6c784, 0xe1a881]),
		fonts: Fonts { ui: "Instrument Sans", display: "Instrument Sans", reading: "Source Serif 4", mono: "IBM Plex Mono", numbers: "Instrument Sans" },
		type_: TypeScale {
			ui: TypeRole { size: px(15.), line: px(20.), weight: FontWeight::NORMAL },
			body: TypeRole { size: px(15.), line: px(20.), weight: FontWeight::NORMAL },
			key: TypeRole { size: px(15.), line: px(20.), weight: FontWeight::NORMAL },
			field: TypeRole { size: px(17.), line: px(24.), weight: FontWeight::NORMAL },
			section: TypeRole { size: px(22.), line: px(28.), weight: FontWeight::SEMIBOLD },
			mark: TypeRole { size: px(30.), line: px(36.), weight: FontWeight::SEMIBOLD },
			mark_narrow: TypeRole { size: px(24.), line: px(30.), weight: FontWeight::SEMIBOLD },
			strong: TypeRole { size: px(15.), line: px(20.), weight: FontWeight::SEMIBOLD },
			sub: TypeRole { size: px(17.), line: px(24.), weight: FontWeight::MEDIUM },
			count: TypeRole { size: px(15.), line: px(20.), weight: FontWeight::NORMAL },
			count_lead: TypeRole { size: px(56.), line: px(56.), weight: FontWeight::SEMIBOLD },
		},
		space: Spacing {
			// The gutter round the panels and between them.
			inset: ByWidth { narrow: px(8.), medium: px(8.), wide: px(8.), very_wide: px(8.) },
			// The detail's padding.
			page_side: ByWidth { narrow: px(24.), medium: px(24.), wide: px(40.), very_wide: px(40.) },
			key_side: px(10.),
			sparse_top: 0.26,
			section: px(16.),
			inside: px(6.),
		},
		size: Sizes {
			nav: ByWidth { narrow: None, medium: None, wide: None, very_wide: None },
			nav_with_activity: ByWidth { narrow: None, medium: None, wide: None, very_wide: None },
			nav_over: px(0.),
			activity: px(380.),
			nav_row: px(40.),
			head: px(56.),
			starter_row: px(44.),
			spaces_row: px(44.),
			key: px(KEY),
			bar_key: px(KEY),
			block: px(22.),
			mark_key: px(16.),
			chip: px(24.),
			meter: px(6.),
			day: px(6.),
		},
		radius: Radii { panel: px(12.), key: px(8.), square: px(6.), menu: px(14.), field: px(8.), block: px(8.), mark_key: px(6.) },
		keys: Keys {
			flat: KeyTones { rest: clear(0x313131), hover: hex(0x313131), pressed: hex(0x2a2a2a) },
			plain: KeyTones { rest: hex(0x353535), hover: hex(0x3b3b3b), pressed: hex(0x2f2f2f) },
			on_raised: KeyTones { rest: hex(0x3e3e3e), hover: hex(0x494949), pressed: hex(0x353535) },
			main: KeyTones { rest: hex(0x5b5b5b), hover: hex(0x636363), pressed: hex(0x525252) },
		},
		shadow: Shadows {
			lift: vec![lit(0xffff_ff24), shadow(0x0000_0066, 1., 2.), shadow(0x0000_0038, 4., 10.)],
			raised: vec![lit(0x5b5b_5bcc), shadow(0x0000_0059, 1., 3.), shadow(0x0000_0038, 4., 12.)],
			well: vec![BoxShadow { inset: true, ..shadow(0x0000_0073, 1., 3.) }],
		},
	}
}

/// A row inside an overlay (the palette's, a menu's): clear at rest and the overlay's hover step
/// under the pointer; picked, the selected-overlay tone.
pub(super) fn overlay_row(picked: bool) -> KeyTones {
	if picked { KeyTones { rest: hex(0x494949), hover: hex(0x494949), pressed: hex(0x424242) } } else { KeyTones { rest: clear(0x424242), hover: hex(0x424242), pressed: hex(0x3e3e3e) } }
}

/// A space key's fills: the space's fill, a step lighter under the pointer and a step darker held.
pub(super) fn space_key(colour: usize, cx: &App) -> KeyTones {
	let fill = cx.look().tokens.spaces[colour % 8].fill;
	KeyTones { rest: fill, hover: Hsla { l: (fill.l + 0.03).min(1.), ..fill }, pressed: Hsla { l: (fill.l - 0.03).max(0.), ..fill } }
}

pub(crate) fn moves() -> Moves {
	let (out, into) = (OUT, INTO);
	Moves {
		hover: Hover { enter: Move::ms(80, out), leave: Move::ms(120, out) },
		press: Press { down: Move::ms(60, out), back: Back::Move(Move::ms(120, out)) },
		// A place change: the page's panels fade in and come 12 points from the side.
		page: SwapMoves { leave: Move::ms(80, into), enter: Move::ms(180, out), from: (px(12.), px(0.)) },
		// A detail swap: the old content out, the new in from 6 points below.
		next: SwapMoves { leave: Move::ms(80, into), enter: Move::ms(180, out), from: (px(0.), px(6.)) },
		placeholder: Pulse { period: Duration::from_millis(1200), low: 0.5, high: 1., reveal: Move::ms(120, out) },
		roll: Roll { step: Move::ms(220, out), travel: px(12.) },
		fill: SNAP_MOVE,
		slide: SETTLE_MOVE,
		activity: ActivityMoves { width: SETTLE_MOVE, contents: Move::ms(120, out), after: Duration::from_millis(80), from: 0., out: Move::ms(100, into), into: Move::ms(160, out) },
		// Segments 6 ms apart, so the last of a long meter starts by 600 ms.
		meter: MeterMoves { first: Move::ms(240, out), apart: Duration::from_millis(6), glide: Move::ms(240, out) },
		done: DoneMoves { check: Move::ms(240, out), strike: Move::ms(200, out) },
		glide: SETTLE_MOVE,
		focus: Move::ms(120, out),
		nudge: Duration::from_millis(400),
		arrive: Move::ms(180, out),
	}
}
