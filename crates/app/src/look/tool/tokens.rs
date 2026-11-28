//! Tool's values, from its design file's token and motion tables: Zed's structure in one warm grey,
//! edge to edge, with a serif for reading, and Zed's quick quint curve.

use std::time::Duration;

use gpui_kit::{BoxShadow, FontWeight, px};

use crate::look::moves::{ActivityMoves, Back, Curve, DoneMoves, Hover, MeterMoves, Move, Moves, SwapMoves, Press, Pulse, Roll};
use crate::look::tokens::{ByWidth, Fonts, KeyTones, Keys, Radii, Shadows, Sizes, Spacing, Status, Surfaces, TextTiers, Tokens, TypeRole, TypeScale, clear, hex, shadow, space_fills};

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
			raised: hex(0x2c2c28),
			raised_hover: hex(0x353530),
			track: hex(0x353530),
			well: hex(0x0b0b0a),
			// Today's band down the week's well is the page showing through.
			today: hex(0x151513),
			data: hex(0x5a5850),
		},
		text: TextTiers { one: hex(0xebe9e2), two: hex(0xaeaba1), three: hex(0x97948a), on_main: hex(0x151513), main_mark: hex(0x6f6c64) },
		status: Status { wrong: hex(0xe3959a), late: hex(0xe3959a), right: hex(0xa1c181) },
		spaces: space_fills([0x7b9fc2, 0xb08aae, 0x84b08f, 0xcf7a6d, 0xd4b765, 0x6fb0ab, 0xa3a86c, 0xc4936f]),
		fonts: Fonts { ui: "IBM Plex Sans", display: "IBM Plex Sans", reading: "Literata", mono: "Lilex", numbers: "Lilex" },
		type_: TypeScale {
			ui: TypeRole { size: px(15.), line: px(22.), weight: FontWeight::NORMAL },
			body: TypeRole { size: px(16.), line: px(24.), weight: FontWeight::NORMAL },
			key: TypeRole { size: px(15.), line: px(22.), weight: FontWeight::NORMAL },
			field: TypeRole { size: px(16.), line: px(24.), weight: FontWeight::NORMAL },
			section: TypeRole { size: px(20.), line: px(28.), weight: FontWeight::SEMIBOLD },
			mark: TypeRole { size: px(24.), line: px(32.), weight: FontWeight::SEMIBOLD },
			mark_narrow: TypeRole { size: px(24.), line: px(32.), weight: FontWeight::SEMIBOLD },
			strong: TypeRole { size: px(15.), line: px(22.), weight: FontWeight::SEMIBOLD },
			sub: TypeRole { size: px(17.), line: px(24.), weight: FontWeight::SEMIBOLD },
			count: TypeRole { size: px(15.), line: px(22.), weight: FontWeight::NORMAL },
			count_lead: TypeRole { size: px(44.), line: px(48.), weight: FontWeight::BOLD },
		},
		space: Spacing {
			inset: ByWidth { narrow: px(0.), medium: px(0.), wide: px(0.), very_wide: px(0.) },
			page_side: ByWidth { narrow: px(16.), medium: px(24.), wide: px(24.), very_wide: px(24.) },
			key_side: px(10.),
			sparse_top: 0.22,
			section: px(32.),
			inside: px(12.),
		},
		size: Sizes {
			nav: ByWidth { narrow: None, medium: Some(px(240.)), wide: Some(px(240.)), very_wide: Some(px(240.)) },
			// At medium the tree folds away while Activity is open, so the page keeps its room.
			nav_with_activity: ByWidth { narrow: None, medium: None, wide: Some(px(240.)), very_wide: Some(px(240.)) },
			nav_over: px(280.),
			activity: px(320.),
			nav_row: px(28.),
			head: px(44.),
			starter_row: px(32.),
			spaces_row: px(36.),
			key: px(28.),
			bar_key: px(28.),
			block: px(24.),
			mark_key: px(16.),
			chip: px(24.),
			meter: px(4.),
			day: px(7.),
		},
		radius: Radii { panel: px(0.), key: px(4.), square: px(2.), menu: px(6.), field: px(4.), block: px(4.), mark_key: px(2.) },
		keys: Keys {
			flat: KeyTones { rest: clear(0x353530), hover: hex(0x353530), pressed: hex(0x3d3c36) },
			plain: KeyTones { rest: hex(0x2e2e2a), hover: hex(0x353530), pressed: hex(0x3d3c36) },
			on_raised: KeyTones { rest: hex(0x353530), hover: hex(0x3d3c36), pressed: hex(0x45443d) },
			main: KeyTones { rest: hex(0xebe9e2), hover: hex(0xf7f5ef), pressed: hex(0xd6d3c9) },
		},
		shadow: Shadows {
			lift: Vec::new(),
			// The lead slab: the one raised thing on a page.
			raised: vec![shadow(0x0000_0059, 1., 2.), shadow(0x0000_004d, 8., 24.)],
			well: vec![BoxShadow { inset: true, ..shadow(0x0000_0080, 1., 2.) }],
		},
	}
}

pub(crate) fn moves() -> Moves {
	Moves {
		hover: Hover { enter: Move::ms(50, Curve::Linear), leave: Move::ms(50, Curve::Linear) },
		press: Press { down: Move::NONE, back: Back::Move(Move::ms(150, Curve::Quint)) },
		page: SwapMoves { leave: Move::ms(80, Curve::Quint), enter: Move::ms(150, Curve::Quint), from: (px(0.), px(6.)) },
		// Tool's cross-fade, as the new one fading in where the old one was.
		next: SwapMoves { leave: Move::NONE, enter: Move::ms(150, Curve::Quint), from: (px(0.), px(0.)) },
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
		// Tool names no first fill for its meters, and no timing for Mark done: its quick move.
		meter: MeterMoves { first: Move::NONE, apart: Duration::ZERO, glide: Move::ms(240, Curve::Quint) },
		done: DoneMoves { check: Move::ms(150, Curve::Quint), strike: Move::ms(150, Curve::Quint) },
		glide: Move::ms(240, Curve::Quint),
		focus: Move::ms(150, Curve::Quint),
		nudge: Duration::from_millis(400),
		arrive: Move::ms(150, Curve::Quint),
	}
}
