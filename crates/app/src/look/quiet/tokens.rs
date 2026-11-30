//! Exact `v0.6.83` ("Book + Color") Graphite default tokens from `src/frontend/globals.css` and
//! `src/frontend/components/settings/appearance-model.ts`, plus the look's motion curves.

use std::time::Duration;

use gpui_kit::{FontWeight, px};

use crate::look::controls::{CardLook, ChoiceLook, DropLook, FieldLook, FoldLook, MenuLook, NoticeLook, PaneEdgeLook, SelectLook, SwitchLook};
use crate::look::moves::{ActivityMoves, Curve, DialogMoves, DoneMoves, Hover, LessonMoves, MeterMoves, Move, Moves, PopMoves, Press, Pulse, Roll, SpringSpec, SwapMoves};
use crate::look::tokens::{BarTones, ByWidth, DialogLook, Fonts, KeyTones, Keys, Radii, Ring, Shadows, Sizes, Spacing, Status, Surfaces, TextTiers, Tokens, TypeRole, TypeScale, bar_tones, clear, hex, space_palette};

pub(crate) fn tokens() -> Tokens {
	let bar_fill = hex(0x000000);
	let bar_ink = hex(0xc7c4bd);
	let border = hex(0x3b3b3b);
	let edge = hex(0x65625e);
	let sheet = hex(0x141414);
	let accent = hex(0x222222);
	let highlight = hex(0x5a5332);
	let right = hex(0x5c9f76);
	let wrong = hex(0xca7166);
	let soon = hex(0xc9a938);
	let bar = bar_tones(bar_fill, bar_ink, border, highlight, (right, wrong, soon));
	let (dialog, menu, card, notice, field, switch, choice, select, fold, pane_edge, drop) = control_looks(bar, sheet, accent, border, edge, wrong);

	Tokens {
		is_light: false,
		surface: Surfaces {
			frame: bar_fill,
			bar: bar_fill,
			bar_ink,
			page: hex(0x0c0c0c),
			sheet,
			sheet_lip: hex(0x3a3a3a),
			well: sheet,
			border,
			edge,
			highlight,
			tint: hex(0xd4d1ca),
			stamp: hex(0xb3665c),
			selected: accent,
			overlay: bar_fill,
			placeholder: accent,
			dim: hex(0x000000).opacity(0.6),
			raised: sheet,
			raised_hover: accent,
			track: border,
			hover: accent,
		},
		text: TextTiers {
			one: hex(0xc7c4bd),
			body: hex(0xb7b4ad),
			two: hex(0x9e9b94),
			three: hex(0x8c8982),
			four: edge,
			max: hex(0xe8e4dd),
			on_main: hex(0x0c0c0c),
			on_space: hex(0x0c0c0c),
			main_mark: edge,
		},
		bar,
		status: Status {
			right,
			wrong,
			soon,
			ramp: [wrong, hex(0xcc8141), soon, hex(0x8e9650), right],
			right_wash: hex(0x19291e),
			wrong_wash: hex(0x321e1c),
		},
		spaces: space_palette([
			(0x6f8da6, 0x98c3e7),
			(0x957b94, 0xd5b0d4),
			(0x6f9a7e, 0x91cea7),
			(0xb3665c, 0xff9a8b),
			(0xc2aa5c, 0xddbb46),
			(0x6e9c9a, 0x8accc9),
			(0x8e9467, 0xbcc584),
			(0xa9836a, 0xe7b18d),
		]),
		fonts: Fonts { ui: "Literata", display: "Literata", reading: "Literata".into(), mono: "Monaspace Neon", pixel: "DotGothic16" },
		type_: type_scale(),
		space: spacing(),
		size: sizes(),
		radius: Radii { panel: px(0.), key: px(2.), square: px(0.), menu: px(2.), field: px(2.), block: px(2.), mark_key: px(0.), raised: px(2.), row: px(2.) },
		keys: Keys {
			flat: KeyTones { rest: clear(0x171716), hover: hex(0x171716), pressed: hex(0x262624) },
			plain: KeyTones { rest: hex(0x1e1e1d), hover: hex(0x2c2c2a), pressed: hex(0x363633) },
			on_raised: KeyTones { rest: hex(0x252524), hover: hex(0x31312f), pressed: hex(0x3b3b39) },
			main: KeyTones { rest: hex(0xc7c4bd), hover: hex(0xdad7d0), pressed: hex(0xb0ada6) },
		},
		shadow: Shadows { raised: Vec::new(), float: Vec::new() },
		ring: Ring { color: hex(0x9e9b94), width: px(2.), outside: px(2.) },
		dialog,
		menu,
		card,
		notice,
		field,
		switch,
		choice,
		select,
		fold,
		pane_edge,
		drop,
	}
}

fn spacing() -> Spacing {
	Spacing {
		page_side: ByWidth { narrow: px(24.), medium: px(32.), wide: px(32.), very_wide: px(32.) },
		key_side: px(16.),
		sparse_top: 0.34,
		section: px(32.),
		inside: px(16.),
	}
}

fn sizes() -> Sizes {
	Sizes {
		bar_h: px(48.),
		bar_h_narrow: px(96.),
		strip_w: px(28.),
		page_max_w: px(1460.),
		activity: px(360.),
		nav_row: px(36.),
		head: px(44.),
		starter_row: px(40.),
		spaces_row: px(52.),
		key: px(40.),
		small_key: px(30.),
		bar_key: px(30.),
		block: px(28.),
		mark_key: px(16.),
		chip: px(24.),
		meter: px(6.),
	}
}

fn type_scale() -> TypeScale {
	TypeScale {
		small: TypeRole { size: px(13.), line: px(20.), weight: FontWeight::NORMAL },
		ui: TypeRole { size: px(15.), line: px(21.), weight: FontWeight::NORMAL },
		body: TypeRole { size: px(15.), line: px(24.), weight: FontWeight::NORMAL },
		key: TypeRole { size: px(15.), line: px(21.), weight: FontWeight::MEDIUM },
		field: TypeRole { size: px(15.), line: px(21.), weight: FontWeight::NORMAL },
		section: TypeRole { size: px(17.), line: px(24.), weight: FontWeight::NORMAL },
		title: TypeRole { size: px(22.), line: px(28.), weight: FontWeight::LIGHT },
		display: TypeRole { size: px(28.), line: px(34.), weight: FontWeight::LIGHT },
		page_title: TypeRole { size: px(64.), line: px(72.), weight: FontWeight::LIGHT },
		page_title_narrow: TypeRole { size: px(44.), line: px(50.), weight: FontWeight::LIGHT },
		count: TypeRole { size: px(16.), line: px(20.), weight: FontWeight::NORMAL },
		note: TypeRole { size: px(15.), line: px(24.), weight: FontWeight::NORMAL },
		mark: TypeRole { size: px(44.), line: px(50.), weight: FontWeight::LIGHT },
		mark_narrow: TypeRole { size: px(36.), line: px(42.), weight: FontWeight::LIGHT },
		reading: TypeRole { size: px(17.), line: px(28.), weight: FontWeight::NORMAL },
		question: TypeRole { size: px(22.), line: px(29.), weight: FontWeight::LIGHT },
		talk: TypeRole { size: px(17.), line: px(28.), weight: FontWeight::NORMAL },
	}
}

type ControlLooks = (DialogLook, MenuLook, CardLook, NoticeLook, FieldLook, SwitchLook, ChoiceLook, SelectLook, FoldLook, PaneEdgeLook, DropLook);

fn control_looks(
	bar: BarTones,
	sheet: gpui_kit::Hsla,
	accent: gpui_kit::Hsla,
	border: gpui_kit::Hsla,
	edge: gpui_kit::Hsla,
	wrong: gpui_kit::Hsla,
) -> ControlLooks {
	(
		DialogLook { fill: bar.fill, rim: bar.rim, radius: px(2.), width: px(560.), padding: px(24.), margin: px(16.) },
		MenuLook { fill: bar.fill, rim: bar.rim, radius: px(2.), padding: px(6.), row: px(34.), row_hover: bar.hover, width: px(250.) },
		CardLook { fill: bar.fill, rim: bar.rim, radius: px(2.), padding: px(16.), width: px(320.) },
		NoticeLook { height: px(40.), fill: bar.fill, rim: bar.rim, radius: px(2.), square: px(8.) },
		FieldLook { height: px(40.), fill: sheet, focused: sheet, border: edge, focus_border: hex(0x9e9b94), radius: px(2.), side: px(12.), error: wrong, error_gap: px(6.) },
		SwitchLook {
			width: px(34.),
			height: px(20.),
			off: border,
			on: hex(0xc7c4bd),
			knob: px(14.),
			knob_off: hex(0x9e9b94),
			knob_on: hex(0x0c0c0c),
			slide: Move::ms(110, Curve::Bezier(0.2, 0., 0., 1.)),
		},
		ChoiceLook { height: px(36.), fill: sheet, border: edge, picked: accent, radius: px(2.), gap: px(2.) },
		SelectLook { height: px(40.), fill: sheet, border: edge, open: accent, radius: px(2.) },
		FoldLook { head: px(34.), fill: accent, radius: px(2.) },
		PaneEdgeLook { grab: px(6.), rest: clear(0x3b3b3b), hover: border },
		DropLook { fill: accent, words: hex(0x9e9b94) },
	)
}

pub(crate) fn moves() -> Moves {
	let out = Curve::Bezier(0.2, 0., 0., 1.);
	let leave = Curve::Bezier(0.4, 0., 1., 1.);
	let across = Curve::Bezier(0.65, 0., 0.35, 1.);
	Moves {
		hover: Hover { enter: Move::ms(110, out), leave: Move::ms(110, leave) },
		press: Press { down: Move::ms(60, out), back: SpringSpec { stiffness: 700., damping: 38., mass: 1. } },
		page: SwapMoves { leave: Move::ms(80, leave), enter: Move::ms(160, out), from: (px(0.), px(6.)) },
		next: SwapMoves { leave: Move::NONE, enter: Move::ms(160, out), from: (px(16.), px(0.)) },
		placeholder: Pulse { period: Duration::from_millis(1200), low: 0.5, high: 0.8, reveal: Move::ms(160, out) },
		roll: Roll { step: Move::ms(220, out), travel: px(8.) },
		fill: Move::ms(160, across),
		activity: ActivityMoves {
			width: Move::ms(220, across),
			contents: Move::ms(160, out),
			after: Duration::from_millis(60),
			from: 0.,
			out: Move::ms(110, leave),
			into: Move::ms(160, out),
		},
		meter: MeterMoves { first: Move::ms(480, out), apart: Duration::from_millis(20), glide: Move::ms(240, across) },
		done: DoneMoves { check: Move::ms(160, out), strike: Move::ms(200, across) },
		glide: Move::ms(200, across),
		focus: Move::ms(110, out),
		nudge: Duration::from_millis(400),
		arrive: Move::ms(160, out),
		turn: Move::ms(160, across),
		lesson: LessonMoves {
			wait: Move::ms(160, out),
			rise: px(8.),
			sentence: Move::ms(110, leave),
			verdict: Move::ms(160, out),
			lit_in: Move::ms(160, out),
			lit_held: Duration::from_secs(2),
			lit_out: Move::ms(1000, leave),
			turn: Move::ms(160, out),
		},
		pop: PopMoves { enter: Move::ms(160, out), travel: px(4.), leave: Move::ms(110, leave) },
		dialog: DialogMoves { enter: Move::ms(220, out), rise: px(8.), dim: Move::ms(160, out), leave: Move::ms(110, leave) },
	}
}
