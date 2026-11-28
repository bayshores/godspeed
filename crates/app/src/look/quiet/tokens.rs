//! Quiet's values, from its design file's token tables: true greys with no hue, one tone step
//! between the window and the panel instead of a line.

use gpui_kit::{FontWeight, px};

use crate::look::tokens::{ByWidth, Fonts, Radii, Sizes, Spacing, Status, Surfaces, TextTiers, Tokens, TypeRole, TypeScale, hex, space_fills};

pub(crate) fn tokens() -> Tokens {
	Tokens {
		surface: Surfaces {
			frame: hex(0x050505),
			page: hex(0x101010),
			side: hex(0x050505),
			nav_selected: hex(0x1e1e1e),
			hover: hex(0x171717),
			selected: hex(0x292929),
		},
		text: TextTiers { one: hex(0xededed), two: hex(0xb0b0b0), three: hex(0x939393) },
		status: Status { wrong: hex(0xec7b74) },
		spaces: space_fills([0x7db1dd, 0xcd97c0, 0x84ba8f, 0xdb968e, 0xbeaa6b, 0x64bcbb, 0xa6b274, 0xd59d77]),
		fonts: Fonts { ui: "Mona Sans", reading: "Mona Sans", mono: "Monaspace Neon" },
		type_: TypeScale {
			ui: TypeRole { size: px(14.), line: px(20.), weight: FontWeight::NORMAL },
			body: TypeRole { size: px(15.), line: px(22.), weight: FontWeight::NORMAL },
		},
		space: Spacing {
			inset: ByWidth { narrow: px(6.), medium: px(8.), wide: px(8.), very_wide: px(8.) },
			page_side: ByWidth { narrow: px(16.), medium: px(32.), wide: px(40.), very_wide: px(56.) },
		},
		size: Sizes {
			nav: ByWidth { narrow: None, medium: Some(px(200.)), wide: Some(px(240.)), very_wide: Some(px(240.)) },
			nav_row: px(32.),
			head: px(44.),
			starter_row: px(40.),
			spaces_row: px(52.),
		},
		radius: Radii { panel: px(10.), key: px(7.), square: px(2.5) },
	}
}
