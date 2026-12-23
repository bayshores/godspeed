//! The glass look's tokens and its motion curves.

use std::time::Duration;

use gpui_kit::{FontWeight, Hsla, px};

use crate::look::controls::{CardLook, ChoiceLook, DropLook, FieldLook, FoldLook, MenuLook, NoticeLook, PaneEdgeLook, SelectLook, SwitchLook};
use crate::look::derive_theme::{contrast_ratio, ensure_contrast};
use crate::look::glass::{Glass, GlassLooks, Light, Push, Rim};
use crate::look::moves::{Breath, Curve, DialogMoves, DoneMoves, Hover, LessonMoves, MeterMoves, Move, Moves, PopMoves, Press, Pulse, Rise, SwapMoves};
use crate::look::ground::{Ground, start_gray};
use crate::look::tint;
use crate::look::tokens::{BarTones, ByWidth, DialogLook, Fonts, Radii, Ring, Sizes, Spacing, SpaceColors, Status, Surfaces, TextTiers, Tokens, TypeRole, TypeScale, hex};

/// Semantic status hex values shared by `Status` tokens and tinted glass rims.
const STATUS_RIGHT: u32 = 0x86d4a0;
const STATUS_WRONG: u32 = 0xff9d90;

/// The glass look: every surface is white or black at an alpha over the window's fog, and every
/// word is the open space's words color (`look::tint::words`) at an alpha.
pub(crate) fn tokens() -> Tokens {
	let color = tint::space_color(None);
	let text = words(color);
	let right = hex(STATUS_RIGHT);
	let wrong = hex(STATUS_WRONG);
	let soon = hex(0xe9c75c);
	let highlight = hex(0xd8c25a).opacity(0.28);
	let bar = bar(&text, highlight, (right, soon));
	let base_type = type_scale();
	let mut tokens = Tokens {
		surface: Surfaces {
			bar: white(0.),
			page: white(0.),
			sheet: black(0.20),
			well: black(0.20),
			page_well: black(0.20),
			border: white(0.12),
			edge: white(0.30),
			highlight,
			tint: text.one,
			selected: white(0.14),
			placeholder: white(0.07),
			raised: black(0.20),
			track: white(0.12),
			hover: white(0.10),
		},
		text,
		bar,
		status: Status {
			right,
			wrong,
			soon,
			ramp: [wrong, hex(0xf2a66b), soon, hex(0xc2cc7a), right],
			right_wash: right.opacity(0.16),
			wrong_wash: wrong.opacity(0.16),
		},
		error_ink: wrong,
		spaces: std::array::from_fn(|i| {
			let fill = tint::space_color(Some(i));
			SpaceColors { fill, spot: tint::mix(gpui_kit::white(), fill, SPOT_SHARE) }
		}),
		active_spot: text.one,
		tint: color,
		ground: Ground::start(),
		frost: Ground::start().frost(),
		glass: glass_looks(color, Ground::start().frost()),
		fonts: Fonts { ui: "Geist", reading: "Literata".into(), mono: "Monaspace Neon" },
		type_: base_type,
		base_type,
		bar_type: base_type,
		space: spacing(),
		size: sizes(),
		radius: Radii { key: px(10.), square: px(3.), field: px(10.), block: px(10.), mark_key: px(5.), raised: px(22.), row: px(12.), large: px(15.) },
		ring: Ring { color: tint::words(color), width: px(2.), outside: px(2.) },
		dialog: DialogLook { fill: black(0.20), width: px(560.), padding: px(24.), margin: px(16.) },
		menu: MenuLook { fill: black(0.20), padding: px(6.), row: px(40.), short_row: px(32.), side: px(12.), row_hover: white(0.10), width: px(250.) },
		card: CardLook { fill: black(0.20), padding: px(16.), width: px(320.) },
		notice: NoticeLook { fill: black(0.26), height: px(40.), radius: px(13.), square: px(8.) },
		field: FieldLook {
			height: px(40.),
			radius: px(10.),
			side: px(12.),
			error_gap: px(6.),
		},
		switch: SwitchLook {
			width: px(44.),
			height: px(24.),
			off: white(0.12),
			on: text.one,
			knob: px(18.),
			knob_off: text.two,
			knob_on: hex(0x131313),
			slide: Move::ms(160, Curve::Bezier(0.2, 0., 0., 1.)),
		},
		choice: ChoiceLook { fill: black(0.20), picked: white(0.14), gap: px(3.) },
		select: SelectLook { height: px(40.), fill: black(0.20), open: white(0.14), radius: px(10.) },
		fold: FoldLook { fill: white(0.07), radius: px(10.) },
		pane_edge: PaneEdgeLook { grab: px(6.), rest: white(0.), hover: white(0.12) },
		drop: DropLook { fill: white(0.10), words: text.two },
	};
	tokens.error_ink = tokens.panel_ink(tokens.status.wrong, tokens.menu.fill, tokens.menu.row_hover);
	tokens
}

/// The tones of the bar and of what is made like it (pop-ups, the Follow slip).
fn bar(text: &TextTiers, highlight: Hsla, (right, soon): (Hsla, Hsla)) -> BarTones {
	BarTones {
		fill: black(0.20),
		ink: text.one,
		muted: text.two,
		hover: white(0.10),
		active: white(0.14),
		card: white(0.07),
		border: white(0.12),
		edge: white(0.30),
		rim: white(0.18),
		highlight,
		right,
		soon,
	}
}

/// A space's second ink: this much of its color, the rest white, so it reads on the fog.
pub(crate) const SPOT_SHARE: f32 = 0.5;

pub(crate) fn white(alpha: f32) -> Hsla {
	gpui_kit::white().opacity(alpha)
}

pub(crate) fn black(alpha: f32) -> Hsla {
	gpui_kit::black().opacity(alpha)
}

/// The least contrast words keep straight on the page as seen, at its lightest.
pub(crate) const WORDS_FLOOR: f64 = 2.8;

/// The least contrast a mark or a meter that carries meaning keeps against what is under it
/// (WCAG 1.4.11).
pub(crate) const MARKS_FLOOR: f64 = 3.;

/// The words of the space colored `color` over the page `page` as seen: `words`, with the quiet
/// tiers lifted just enough to keep `WORDS_FLOOR` where the darkness is too light for 0.7, and
/// never past full words. A tier that already keeps it is left exactly as `words` gives it.
pub(crate) fn words_on(color: Hsla, page: Hsla) -> TextTiers {
	let mut tiers = words(color);
	let rgb = |c: Hsla| {
		let c = c.to_rgb();
		[f64::from(c.r), f64::from(c.g), f64::from(c.b)]
	};
	let ratio = |ink: Hsla| contrast_ratio(rgb(tint::seen(ink, page)), rgb(page));
	let full = tiers.one;
	for tier in [&mut tiers.two, &mut tiers.three] {
		if ratio(*tier) < WORDS_FLOOR {
			// A hair over the floor, so storing the color in f32 does not take it under.
			let lifted = ensure_contrast(*tier, &[page], WORDS_FLOOR + 0.01, page);
			// Never past full words, so the quiet tier stays the quieter one; and full words where the
			// lift still falls short, which keep the floor from the least darkness up.
			*tier = if ratio(lifted) > ratio(full) || ratio(lifted) < WORDS_FLOOR { full } else { lifted };
		}
	}
	tiers
}

/// The words of the space colored `color`: full words at 0.9, quiet ones at 0.7 (stronger than the
/// lab's 0.6, so they keep a contrast floor over the fog under the start darkness), marks at 0.45.
pub(crate) fn words(color: Hsla) -> TextTiers {
	let full = tint::words(color);
	TextTiers {
		one: full.opacity(0.9),
		body: full.opacity(0.9),
		two: full.opacity(0.7),
		three: full.opacity(0.7),
		four: full.opacity(0.45),
		max: full,
		on_main: full.opacity(0.9),
		on_space: hex(0x0c0c0c),
	}
}

/// The glass parts for the window's tint `color`. The lit tile and the lesson carry a trace of the
/// space's color, and a key's glass lays `frost` of its frost gray under its fill (`Tokens::frost`,
/// which `Tokens::follow_tint` keeps in step). A key's glass has a stronger light from above than a box's
/// and a clear rim at its top, so it reads as a thing to press, with no shadow, lip or color of
/// its own.
pub(crate) fn glass_looks(color: Hsla, frost: f32) -> GlassLooks {
	let rim = |top: f32, bottom: f32| Some(Rim { top: white(top), bottom: white(bottom) });
	let tinted_rim = |tone: Hsla, top: f32, bottom: f32| Some(Rim { top: tone.opacity(top), bottom: tone.opacity(bottom) });
	let trace = Some(color.opacity(TRACE));
	let part = |fill: Hsla, light: Light, tint: Option<Hsla>, rim: Option<Rim>, radius: f32| Glass::new(fill, light, tint, rim, px(radius));
	let frost = frost_gray(frost);
	let key = |fill: Hsla, tint: Option<Hsla>, rim: Option<Rim>, radius: f32| Glass { frost, ..part(fill, KEY_LIGHT, tint, rim, radius) };
	let tile = key(white(TILE_WHITE), None, rim(0.24, 0.06), 10.);
	let right = hex(STATUS_RIGHT);
	let wrong = hex(STATUS_WRONG);
	GlassLooks {
		tile,
		lit: key(white(0.145), trace, rim(0.28, 0.08), 10.),
		lesson: key(white(0.14), trace, rim(0.24, 0.06), 15.),
		well: part(black(0.20), BOX_LIGHT, None, None, 13.),
		well_focus: part(black(0.30), BOX_LIGHT, None, rim(0.32, 0.10), 13.),
		card: part(white(0.07), BOX_LIGHT, None, None, 12.),
		list_row: part(white(0.), BOX_LIGHT, None, None, 12.),
		panel: Glass::panel(black(0.20), BOX_LIGHT, None, rim(0.18, 0.05), px(22.)),
		danger: Glass { fill: hex(0xa83232).opacity(0.40), ..tile },
		right: key(hex(0x217a46).opacity(0.38), None, tinted_rim(right, 0.58, 0.18), 10.),
		wrong: key(hex(0xa83232).opacity(0.36), None, tinted_rim(wrong, 0.54, 0.16), 10.),
		push: Push { hover: 0.10, press: 0.18, rim: Rim { top: white(0.30), bottom: white(0.08) }, press_in: 1., solid_step: 0.18 },
	}
}

/// A plain key's white over its ground.
pub(crate) const TILE_WHITE: f32 = 0.07;

/// The gray a key lays under its fill, at `share` (`Ground::frost`): the gray under which a plain
/// key shows the page's gray at the start darkness. So the key holds the picture's colors back,
/// and where it lightens a key, over a dark part of the picture, the key's words stand on no
/// lighter a ground than that page.
fn frost_gray(share: f32) -> Option<Hsla> {
	(share > 0.).then(|| gpui_kit::hsla(0., 0., (start_gray() - TILE_WHITE) / (1. - TILE_WHITE), share))
}

/// A box's light from above: its fill lighter at its top and darker at its bottom by as much.
const BOX_LIGHT: Light = Light { top: 0.02, bottom: 0.02 };
/// A key's is stronger, and deeper at its bottom than at its top, so the words in its middle lie
/// on no lighter a ground than a box's light gives them.
const KEY_LIGHT: Light = Light { top: 0.025, bottom: 0.045 };

/// How much of the space's color the lit tile and the lesson carry over their white.
const TRACE: f32 = 0.05;

fn spacing() -> Spacing {
	Spacing {
		page_side: ByWidth { narrow: px(24.), medium: px(32.), wide: px(32.), very_wide: px(32.) },
		key_side: px(16.),
		sparse_top: 0.34,
	}
}

fn sizes() -> Sizes {
	Sizes {
		bar_h: px(48.),
		bar_h_narrow: px(96.),
		page_max_w: px(1460.),
		key: px(40.),
		title_row: px(52.),
		big_key: px(48.),
		list_row: px(44.),
		chip: px(24.),
		meter: px(14.),
		lesson_tile: px(80.),
		lesson_side: px(22.),
	}
}

fn type_scale() -> TypeScale {
	TypeScale {
		small: TypeRole { size: px(13.), line: px(20.), weight: FontWeight::NORMAL },
		// Interface words and a row's name stand on the page's 1.6 lines (`body`); a key's on 1.4.
		ui: TypeRole { size: px(15.), line: px(24.), weight: FontWeight::NORMAL },
		body: TypeRole { size: px(15.), line: px(24.), weight: FontWeight::NORMAL },
		key: TypeRole { size: px(15.), line: px(21.), weight: FontWeight::NORMAL },
		main_key: TypeRole { size: px(15.), line: px(21.), weight: FontWeight::MEDIUM },
		field: TypeRole { size: px(15.), line: px(21.), weight: FontWeight::NORMAL },
		section: TypeRole { size: px(17.), line: px(27.), weight: FontWeight::NORMAL },
		title: TypeRole { size: px(22.), line: px(28.), weight: FontWeight::LIGHT },
		ask: TypeRole { size: px(34.), line: px(42.), weight: FontWeight::LIGHT },
		display: TypeRole { size: px(28.), line: px(34.), weight: FontWeight::LIGHT },
		large: TypeRole { size: px(56.), line: px(62.), weight: FontWeight::LIGHT },
		page_title: TypeRole { size: px(64.), line: px(72.), weight: FontWeight::LIGHT },
		page_title_narrow: TypeRole { size: px(44.), line: px(50.), weight: FontWeight::LIGHT },
		count: TypeRole { size: px(14.), line: px(20.), weight: FontWeight::NORMAL },
		note: TypeRole { size: px(15.), line: px(24.), weight: FontWeight::NORMAL },
		mark: TypeRole { size: px(44.), line: px(50.), weight: FontWeight::LIGHT },
		mark_narrow: TypeRole { size: px(36.), line: px(42.), weight: FontWeight::LIGHT },
		reading: TypeRole { size: px(17.), line: px(28.), weight: FontWeight::NORMAL },
		question: TypeRole { size: px(22.), line: px(29.), weight: FontWeight::LIGHT },
		talk: TypeRole { size: px(17.), line: px(28.), weight: FontWeight::NORMAL },
	}
}

pub(crate) fn moves() -> Moves {
	let out = Curve::Bezier(0.2, 0., 0., 1.);
	let leave = Curve::Bezier(0.4, 0., 1., 1.);
	// CSS `ease`, the Zen browser's own: a tone and a press, and the tint between spaces.
	let ease = Curve::Bezier(0.25, 0.1, 0.25, 1.);
	// CSS `ease-in-out`: a space page's parts between one column and side by side set out from
	// still and come to rest, as they cross most of the window.
	let across = Curve::Bezier(0.42, 0., 0.58, 1.);
	Moves {
		hover: Hover { enter: Move::ms(100, ease), leave: Move::ms(100, ease) },
		press: Press { down: Move::ms(100, ease), back: Move::ms(100, ease) },
		page: SwapMoves { leave: Move::ms(110, leave), enter: Move::ms(160, out), from: (px(0.), px(6.)) },
		next: SwapMoves { leave: Move::NONE, enter: Move::ms(160, out), from: (px(16.), px(0.)) },
		placeholder: Pulse { breath: Breath { period: Duration::from_millis(1200), low: 0.5, high: 0.8 }, reveal: Move::ms(160, out) },
		// Slow and shallow, as it can breathe for a minute at the side of the eye.
		reading: Breath { period: Duration::from_millis(2400), low: 0.12, high: 0.22 },
		fill: Move::ms(220, out),
		column_open: Move::ms(220, out),
		column_close: Move::ms(220, leave),
		meter: MeterMoves { first: Move::ms(420, out), apart: Duration::from_millis(20), glide: Move::ms(420, out) },
		// Even, so no frame of the fade changes the mark by more than a tenth.
		done: DoneMoves { check: Move::ms(160, Curve::Linear) },
		glide: Move::ms(220, out),
		focus: Move::ms(110, out),
		key: Move::ms(240, ease),
		arrive: Move::ms(160, out),
		rise: Rise { enter: Move::ms(240, ease), by: px(4.) },
		turn: Move::ms(160, out),
		// Even, and long enough that the glass and the words, each fading, change the drawn tip by
		// no more than a tenth in a frame.
		tip: Move::ms(140, Curve::Linear),
		lesson: LessonMoves {
			wait: Move::ms(240, ease),
			rise: px(8.),
			sentence: Move::ms(110, leave),
			verdict: Move::ms(240, ease),
			lit_in: Move::ms(160, out),
			lit_held: Duration::from_secs(2),
			lit_out: Move::ms(1000, leave),
			turn: Move::ms(160, out),
		},
		// Even enough that no frame at 120 a second changes a pop-up or a sheet by more than a tenth,
		// and leaving is quicker than coming.
		pop: PopMoves { enter: Move::ms(240, ease), travel: px(4.), leave: Move::ms(200, ease) },
		dialog: DialogMoves { enter: Move::ms(240, ease), rise: px(8.), dim: Move::ms(240, ease), leave: Move::ms(200, ease) },
		tint: Move::ms(600, ease),
		backdrop: Move::ms(420, ease),
		bar_lines: Move::ms(220, ease),
		restack: Move::ms(440, across),
	}
}
