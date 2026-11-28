//! Tool's values, from its design file's token tables: Zed's structure in one warm grey, edge to
//! edge, with a serif for reading.

use gpui_kit::{FontWeight, px};

use crate::look::tokens::{ByWidth, Fonts, Radii, Sizes, Spacing, Status, Surfaces, TextTiers, Tokens, TypeRole, TypeScale, hex, space_fills};

pub(crate) fn tokens() -> Tokens {
	Tokens {
		surface: Surfaces {
			frame: hex(0x282825),
			page: hex(0x151513),
			side: hex(0x1f1f1c),
			nav_selected: hex(0x3d3c36),
			hover: hex(0x353530),
			selected: hex(0x3d3c36),
		},
		text: TextTiers { one: hex(0xebe9e2), two: hex(0xaeaba1), three: hex(0x97948a) },
		status: Status { wrong: hex(0xe3959a) },
		spaces: space_fills([0x7b9fc2, 0xb08aae, 0x84b08f, 0xcf7a6d, 0xd4b765, 0x6fb0ab, 0xa3a86c, 0xc4936f]),
		fonts: Fonts { ui: "IBM Plex Sans", reading: "Literata", mono: "Lilex" },
		type_: TypeScale {
			ui: TypeRole { size: px(15.), line: px(22.), weight: FontWeight::NORMAL },
			body: TypeRole { size: px(16.), line: px(24.), weight: FontWeight::NORMAL },
		},
		space: Spacing {
			inset: ByWidth { narrow: px(0.), medium: px(0.), wide: px(0.), very_wide: px(0.) },
			page_side: ByWidth { narrow: px(16.), medium: px(24.), wide: px(24.), very_wide: px(24.) },
		},
		size: Sizes {
			nav: ByWidth { narrow: None, medium: Some(px(240.)), wide: Some(px(240.)), very_wide: Some(px(240.)) },
			nav_row: px(32.),
			head: px(40.),
			starter_row: px(32.),
			spaces_row: px(52.),
		},
		radius: Radii { panel: px(0.), key: px(4.), square: px(2.) },
	}
}
