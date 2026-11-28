//! Tool's values, from its design file's token and motion tables: Zed's structure in one warm grey,
//! edge to edge, with a serif for reading, and Zed's quick quint curve.

use std::time::Duration;

use gpui_kit::{FontWeight, px};

use crate::look::moves::{ActivityMoves, Back, Curve, Hover, Move, Moves, PageChange, Press, Pulse, Roll};
use crate::look::tokens::{ByWidth, Fonts, KeyTones, Keys, Radii, Shadows, Sizes, Spacing, Status, Surfaces, TextTiers, Tokens, TypeRole, TypeScale, clear, hex, space_fills};

pub(crate) fn tokens() -> Tokens {
	Tokens {
		surface: Surfaces {
			frame: hex(0x282825),
			page: hex(0x151513),
			side: hex(0x1f1f1c),
			nav_selected: hex(0x3d3c36),
			selected: hex(0x3d3c36),
			overlay: hex(0x2c2c28),
			placeholder: hex(0x353530),
			dim: hex(0x000000).opacity(0.45),
		},
		text: TextTiers { one: hex(0xebe9e2), two: hex(0xaeaba1), three: hex(0x97948a) },
		status: Status { wrong: hex(0xe3959a) },
		spaces: space_fills([0x7b9fc2, 0xb08aae, 0x84b08f, 0xcf7a6d, 0xd4b765, 0x6fb0ab, 0xa3a86c, 0xc4936f]),
		fonts: Fonts { ui: "IBM Plex Sans", reading: "Literata", mono: "Lilex" },
		type_: TypeScale {
			ui: TypeRole { size: px(15.), line: px(22.), weight: FontWeight::NORMAL },
			body: TypeRole { size: px(16.), line: px(24.), weight: FontWeight::NORMAL },
			key: TypeRole { size: px(15.), line: px(22.), weight: FontWeight::NORMAL },
		},
		space: Spacing {
			inset: ByWidth { narrow: px(0.), medium: px(0.), wide: px(0.), very_wide: px(0.) },
			page_side: ByWidth { narrow: px(16.), medium: px(24.), wide: px(24.), very_wide: px(24.) },
			key_side: px(10.),
			sparse_top: 0.22,
		},
		size: Sizes {
			nav: ByWidth { narrow: None, medium: Some(px(240.)), wide: Some(px(240.)), very_wide: Some(px(240.)) },
			nav_over: px(280.),
			activity: px(320.),
			nav_row: px(32.),
			head: px(40.),
			starter_row: px(32.),
			spaces_row: px(52.),
			key: px(28.),
			bar_key: px(28.),
		},
		radius: Radii { panel: px(0.), key: px(4.), square: px(2.), menu: px(6.) },
		keys: Keys {
			flat: KeyTones { rest: clear(0x353530), hover: hex(0x353530), pressed: hex(0x3d3c36) },
			plain: KeyTones { rest: hex(0x2e2e2a), hover: hex(0x353530), pressed: hex(0x3d3c36) },
		},
		shadow: Shadows { lift: Vec::new() },
	}
}

pub(crate) fn moves() -> Moves {
	Moves {
		hover: Hover { enter: Move::ms(50, Curve::Linear), leave: Move::ms(50, Curve::Linear) },
		press: Press { down: Move::NONE, back: Back::Move(Move::ms(150, Curve::Quint)) },
		page: PageChange { leave: Move::ms(80, Curve::Quint), enter: Move::ms(150, Curve::Quint), rise: px(6.) },
		// The Kit skeleton's pulse: full to half and back every 2 s.
		placeholder: Pulse { period: Duration::from_secs(2), low: 0.5, high: 1., reveal: Move::ms(150, Curve::Quint) },
		roll: Roll { step: Move::ms(300, Curve::Quint), travel: px(10.) },
		fill: Move::ms(180, Curve::Quint),
		slide: Move::ms(240, Curve::Quint),
		// Where Activity takes the page, the swap is Tool's page change.
		activity: ActivityMoves {
			width: Move::ms(240, Curve::Quint),
			contents: Move::ms(240, Curve::Quint),
			after: Duration::ZERO,
			from: 0.4,
			out: Move::ms(80, Curve::Quint),
			into: Move::ms(150, Curve::Quint),
		},
	}
}
