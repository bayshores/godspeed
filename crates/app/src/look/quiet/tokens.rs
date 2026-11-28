//! Quiet's values, from its design file's token and motion tables: true greys with no hue, one tone
//! step between the window and the panel instead of a line.

use std::time::Duration;

use gpui_kit::{BoxShadow, FontWeight, point, px, rgba};

use crate::look::moves::{ActivityMoves, Back, Curve, Hover, Move, Moves, PageChange, Press, Pulse, Roll, SpringSpec};
use crate::look::tokens::{ByWidth, Fonts, KeyTones, Keys, Radii, Shadows, Sizes, Spacing, Status, Surfaces, TextTiers, Tokens, TypeRole, TypeScale, clear, hex, space_fills};

pub(crate) fn tokens() -> Tokens {
	Tokens {
		surface: Surfaces {
			frame: hex(0x050505),
			page: hex(0x101010),
			side: hex(0x050505),
			nav_selected: hex(0x1e1e1e),
			selected: hex(0x292929),
			overlay: hex(0x222222),
			placeholder: hex(0x1e1e1e),
			dim: hex(0x050505).opacity(0.6),
		},
		text: TextTiers { one: hex(0xededed), two: hex(0xb0b0b0), three: hex(0x939393) },
		status: Status { wrong: hex(0xec7b74) },
		spaces: space_fills([0x7db1dd, 0xcd97c0, 0x84ba8f, 0xdb968e, 0xbeaa6b, 0x64bcbb, 0xa6b274, 0xd59d77]),
		fonts: Fonts { ui: "Mona Sans", reading: "Mona Sans", mono: "Monaspace Neon" },
		type_: TypeScale {
			ui: TypeRole { size: px(14.), line: px(20.), weight: FontWeight::NORMAL },
			body: TypeRole { size: px(15.), line: px(22.), weight: FontWeight::NORMAL },
			key: TypeRole { size: px(14.), line: px(20.), weight: FontWeight::MEDIUM },
		},
		space: Spacing {
			inset: ByWidth { narrow: px(6.), medium: px(8.), wide: px(8.), very_wide: px(8.) },
			page_side: ByWidth { narrow: px(16.), medium: px(32.), wide: px(40.), very_wide: px(56.) },
			key_side: px(14.),
			sparse_top: 0.38,
		},
		size: Sizes {
			nav: ByWidth { narrow: None, medium: Some(px(200.)), wide: Some(px(240.)), very_wide: Some(px(240.)) },
			nav_over: px(240.),
			activity: px(360.),
			nav_row: px(32.),
			head: px(44.),
			starter_row: px(40.),
			spaces_row: px(52.),
			key: px(32.),
			bar_key: px(28.),
		},
		radius: Radii { panel: px(10.), key: px(7.), square: px(2.5), menu: px(10.) },
		keys: Keys {
			flat: KeyTones { rest: clear(0x171717), hover: hex(0x171717), pressed: hex(0x252525) },
			plain: KeyTones { rest: hex(0x1e1e1e), hover: hex(0x252525), pressed: hex(0x292929) },
		},
		shadow: Shadows {
			lift: vec![BoxShadow { color: rgba(0x0000_0066).into(), offset: point(px(0.), px(1.)), blur_radius: px(2.), spread_radius: px(0.), inset: false }],
		},
	}
}

pub(crate) fn moves() -> Moves {
	let out = Curve::Bezier(0.22, 1., 0.36, 1.);
	let leave = Curve::Bezier(0.4, 0., 1., 1.);
	// The design's move curve, for things that travel across the window.
	let across = Curve::Bezier(0.65, 0., 0.35, 1.);
	Moves {
		hover: Hover { enter: Move::ms(80, out), leave: Move::ms(120, leave) },
		press: Press { down: Move::ms(60, out), back: Back::Spring(SpringSpec { stiffness: 700., damping: 38., mass: 1. }) },
		page: PageChange { leave: Move::ms(80, leave), enter: Move::ms(140, out), rise: px(6.) },
		placeholder: Pulse { period: Duration::from_millis(1200), low: 0.5, high: 0.8, reveal: Move::ms(120, out) },
		roll: Roll { step: Move::ms(220, out), travel: px(8.) },
		fill: Move::ms(180, across),
		slide: Move::ms(220, across),
		activity: ActivityMoves {
			width: Move::ms(240, across),
			contents: Move::ms(120, out),
			after: Duration::from_millis(80),
			from: 0.,
			out: Move::ms(100, leave),
			into: Move::ms(160, out),
		},
	}
}
