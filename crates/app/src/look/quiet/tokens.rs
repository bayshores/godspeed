//! Quiet's values, from its design file's token and motion tables: true greys with no hue, one tone
//! step between the window and the panel instead of a line.

use std::time::Duration;

use gpui_kit::{FontWeight, px};

use crate::look::controls::{CardLook, ChoiceLook, DropLook, FieldLook, FoldLook, MenuLook, NoticeLook, PaneEdgeLook, SelectLook, SwitchLook};
use crate::look::moves::{ActivityMoves, Curve, DialogMoves, DoneMoves, Hover, LessonMoves, MeterMoves, Move, Moves, PopMoves, SwapMoves, Press, Pulse, Roll, SpringSpec};
use crate::look::tokens::{ByWidth, DialogLook, Fonts, KeyTones, Keys, Radii, Ring, Shadows, Sizes, Spacing, Status, Surfaces, TextTiers, Tokens, TypeRole, TypeScale, clear, hex, shadow, space_fills};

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
			raised: hex(0x1e1e1e),
			raised_hover: hex(0x252525),
			track: hex(0x303030),
			hover: hex(0x171717),
		},
		text: TextTiers { one: hex(0xededed), two: hex(0xb0b0b0), three: hex(0x939393), four: hex(0x606060), on_main: hex(0x050505), main_mark: hex(0x6b6b6b) },
		status: Status { right: hex(0x76cf8a), wrong: hex(0xec7b74), soon: hex(0xf2b966), ramp: [hex(0xec7b74), hex(0xee9a6c), hex(0xf2b966), hex(0xb9c97a), hex(0x76cf8a)], right_wash: hex(0x17321e), wrong_wash: hex(0x3e1e1c) },
		spaces: space_fills([0x7db1dd, 0xcd97c0, 0x84ba8f, 0xdb968e, 0xbeaa6b, 0x64bcbb, 0xa6b274, 0xd59d77]),
		fonts: Fonts { ui: "Mona Sans", display: "Mona Sans Display", reading: "Mona Sans".into(), mono: "Monaspace Neon" },
		type_: TypeScale {
			ui: TypeRole { size: px(14.), line: px(20.), weight: FontWeight::NORMAL },
			body: TypeRole { size: px(15.), line: px(22.), weight: FontWeight::NORMAL },
			key: TypeRole { size: px(14.), line: px(20.), weight: FontWeight::MEDIUM },
			field: TypeRole { size: px(17.), line: px(24.), weight: FontWeight::NORMAL },
			section: TypeRole { size: px(17.), line: px(24.), weight: FontWeight::MEDIUM },
			title: TypeRole { size: px(22.), line: px(28.), weight: FontWeight::MEDIUM },
			display: TypeRole { size: px(28.), line: px(34.), weight: FontWeight::MEDIUM },
			note: TypeRole { size: px(16.), line: px(24.), weight: FontWeight::NORMAL },
			mark: TypeRole { size: px(44.), line: px(48.), weight: FontWeight::SEMIBOLD },
			mark_narrow: TypeRole { size: px(36.), line: px(40.), weight: FontWeight::SEMIBOLD },
			reading: TypeRole { size: px(17.), line: px(28.), weight: FontWeight::NORMAL },
			question: TypeRole { size: px(19.), line: px(28.), weight: FontWeight::MEDIUM },
			talk: TypeRole { size: px(16.), line: px(24.), weight: FontWeight::NORMAL },
		},
		space: Spacing {
			inset: ByWidth { narrow: px(6.), medium: px(8.), wide: px(8.), very_wide: px(8.) },
			page_side: ByWidth { narrow: px(16.), medium: px(32.), wide: px(40.), very_wide: px(56.) },
			key_side: px(14.),
			sparse_top: 0.38,
			section: px(40.),
			inside: px(16.),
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
			block: px(28.),
			mark_key: px(16.),
			chip: px(22.),
			meter: px(6.),
			day: px(7.),
		},
		radius: Radii { panel: px(10.), key: px(7.), square: px(2.5), menu: px(10.), field: px(14.), block: px(6.), mark_key: px(4.), raised: px(12.), row: px(8.) },
		keys: Keys {
			flat: KeyTones { rest: clear(0x171717), hover: hex(0x171717), pressed: hex(0x252525) },
			plain: KeyTones { rest: hex(0x1e1e1e), hover: hex(0x252525), pressed: hex(0x292929) },
			on_raised: KeyTones { rest: hex(0x252525), hover: hex(0x292929), pressed: hex(0x303030) },
			main: KeyTones { rest: hex(0xfdfdfd), hover: hex(0xffffff), pressed: hex(0xe0e0e0) },
		},
		shadow: Shadows {
			lift: vec![shadow(0x0000_0066, 1., 2.)],
			raised: vec![shadow(0x0000_0073, 10., 30.), shadow(0x0000_0059, 1., 3.)],
			float: vec![shadow(0x0000_008c, 12., 32.), shadow(0x0000_0066, 2., 6.)],
			dialog: vec![shadow(0x0000_0099, 24., 64.)],
		},
		ring: Ring { color: hex(0xb0b0b0), width: px(1.5), outside: px(2.) },
		dialog: DialogLook { fill: hex(0x222222), radius: px(14.), width: px(480.), padding: px(24.), margin: px(16.) },
		menu: MenuLook { fill: hex(0x222222), radius: px(10.), padding: px(4.), row: px(32.), row_hover: hex(0x292929), width: px(220.) },
		card: CardLook { fill: hex(0x1e1e1e), radius: px(10.), padding: px(16.), width: px(320.) },
		notice: NoticeLook { height: px(40.), fill: hex(0x1e1e1e), radius: px(8.), square: px(8.) },
		field: FieldLook { height: px(32.), fill: hex(0x1e1e1e), focused: hex(0x252525), radius: px(7.), side: px(10.), error: hex(0xec7b74), error_gap: px(6.) },
		switch: SwitchLook {
			width: px(32.),
			height: px(18.),
			off: hex(0x303030),
			on: hex(0xfdfdfd),
			knob: px(14.),
			knob_off: hex(0xb0b0b0),
			knob_on: hex(0x050505),
			slide: Move::ms(120, Curve::Bezier(0.65, 0., 0.35, 1.)),
		},
		choice: ChoiceLook { height: px(28.), fill: hex(0x171717), picked: hex(0x292929), radius: px(7.), gap: px(2.) },
		select: SelectLook { height: px(32.), fill: hex(0x1e1e1e), open: hex(0x252525), radius: px(7.) },
		fold: FoldLook { head: px(32.), fill: hex(0x171717), radius: px(6.) },
		pane_edge: PaneEdgeLook { grab: px(6.), rest: clear(0x303030), hover: hex(0x303030) },
		drop: DropLook { fill: hex(0x252525), words: hex(0xb0b0b0) },
	}
}

pub(crate) fn moves() -> Moves {
	let out = Curve::Bezier(0.22, 1., 0.36, 1.);
	let leave = Curve::Bezier(0.4, 0., 1., 1.);
	// The design's move curve, for things that travel across the window.
	let across = Curve::Bezier(0.65, 0., 0.35, 1.);
	Moves {
		hover: Hover { enter: Move::ms(80, out), leave: Move::ms(120, leave) },
		press: Press { down: Move::ms(60, out), back: SpringSpec { stiffness: 700., damping: 38., mass: 1. } },
		page: SwapMoves { leave: Move::ms(80, leave), enter: Move::ms(140, out), from: (px(0.), px(6.)) },
		// As a detail column opening beside a list: the new one slides in from the right.
		next: SwapMoves { leave: Move::NONE, enter: Move::ms(200, out), from: (px(16.), px(0.)) },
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
		meter: MeterMoves { first: Move::ms(480, out), apart: Duration::from_millis(20), glide: Move::ms(240, across) },
		done: DoneMoves { check: Move::ms(160, out), strike: Move::ms(200, across) },
		glide: Move::ms(200, across),
		focus: Move::ms(120, out),
		nudge: Duration::from_millis(400),
		arrive: Move::ms(120, out),
		turn: Move::ms(160, across),
		lesson: LessonMoves {
			wait: Move::ms(180, out),
			rise: px(8.),
			sentence: Move::ms(120, leave),
			verdict: Move::ms(160, out),
			lit_in: Move::ms(160, out),
			lit_held: Duration::from_secs(2),
			lit_out: Move::ms(1000, leave),
			turn: Move::ms(160, out),
		},
		pop: PopMoves { enter: Move::ms(140, out), travel: px(4.), leave: Move::ms(90, leave) },
		dialog: DialogMoves { enter: Move::ms(200, out), rise: px(8.), dim: Move::ms(160, out), leave: Move::ms(140, leave) },
	}
}
