//! What the look's motion is made of: a length and a curve for each event the kit moves, filled
//! beside its `Tokens`. A field joins when something moves with it.

use std::time::Duration;

use gpui_kit::Pixels;

pub(crate) struct Moves {
	/// A key's fill as the pointer comes onto it and leaves it.
	pub(crate) hover: Hover,
	pub(crate) press: Press,
	/// The page area when the place changes.
	pub(crate) page: SwapMoves,
	/// The next thing, as the lesson foot's go-ahead line, when it becomes another one.
	pub(crate) next: SwapMoves,
	pub(crate) placeholder: Pulse,
	/// The wash on the sidebar's file the teacher is reading.
	pub(crate) reading: Breath,
	/// The picked row's or tab's fill, sliding to the next pick.
	pub(crate) fill: Move,
	/// A collapsible workspace side column, or the sidebar, sliding open (220 ms ease-out).
	pub(crate) column_open: Move,
	/// A collapsible workspace side column sliding shut (220 ms ease-in).
	pub(crate) column_close: Move,
	/// A meter's segments on first show, and gliding to a new share later.
	pub(crate) meter: MeterMoves,
	/// A check or an on mark fading in and out: a check box's fill and check, an on-off mark, a
	/// menu's picked row.
	pub(crate) done: DoneMoves,
	/// A box glides to a new height.
	pub(crate) glide: Move,
	/// A field's box steps up as it takes the keys, a control's ring fades in and out, and a key or
	/// a failure at the writing row fades as it comes and goes.
	pub(crate) focus: Move,
	/// A key coming into its row and leaving it (Send, Stop, Next), and any key switching off or on.
	pub(crate) key: Move,
	/// A row arriving in a list fades in.
	pub(crate) arrive: Move,
	/// A thing arriving once in its place (`.lh-rise`), as a dialog's foot question does.
	pub(crate) rise: Rise,
	/// A tip fading in. It does not fade out: gpui drops a tip the moment the pointer leaves it.
	pub(crate) tip: Move,
	/// A group's chevron turning as the group folds or opens.
	pub(crate) turn: Move,
	pub(crate) lesson: LessonMoves,
	/// A menu, a pop-up or a tooltip opening toward its anchor, and closing.
	pub(crate) pop: PopMoves,
	pub(crate) dialog: DialogMoves,
	/// The window's tint gliding to the next space's color.
	pub(crate) tint: Move,
	/// The window's background fading into another kind of background.
	pub(crate) backdrop: Move,
	/// Each half of the top bar's move between its one line and its two: the drop, then the slide.
	pub(crate) bar_lines: Move,
	/// A space page's parts on a tab switch between one column and side by side: apart sideways,
	/// then up or down, or the other way round, the way a resize takes them.
	pub(crate) restack: Move,
}

#[derive(Clone, Copy)]
pub(crate) struct PopMoves {
	/// In from `travel` away from its place, toward its anchor.
	pub(crate) enter: Move,
	pub(crate) travel: Pixels,
	pub(crate) leave: Move,
}

#[derive(Clone, Copy)]
pub(crate) struct Rise {
	/// It fades in as it rises `by` into its place.
	pub(crate) enter: Move,
	pub(crate) by: Pixels,
}

#[derive(Clone, Copy)]
pub(crate) struct DialogMoves {
	/// The card fading in as it rises `rise` into its place, and the dim behind it.
	pub(crate) enter: Move,
	pub(crate) rise: Pixels,
	pub(crate) dim: Move,
	/// The card and the dim fading out.
	pub(crate) leave: Move,
}

#[derive(Clone, Copy)]
pub(crate) struct LessonMoves {
	/// The wait block rising in, `rise` below its place, as something is sent.
	pub(crate) wait: Move,
	pub(crate) rise: Pixels,
	/// The wait's sentence going as the reply begins.
	pub(crate) sentence: Move,
	/// A verdict's wash on its row, and its word.
	pub(crate) verdict: Move,
	/// A step marked done: its row lights, stays lit for `lit_held`, then goes out.
	pub(crate) lit_in: Move,
	pub(crate) lit_held: Duration,
	pub(crate) lit_out: Move,
	/// Your turn's content when what waits changes, rising `rise`; "How sure?" rising under a pick.
	pub(crate) turn: Move,
}

#[derive(Clone, Copy)]
pub(crate) struct MeterMoves {
	/// Each segment from empty, `apart` after the one before it.
	pub(crate) first: Move,
	pub(crate) apart: Duration,
	pub(crate) glide: Move,
}

#[derive(Clone, Copy)]
pub(crate) struct DoneMoves {
	pub(crate) check: Move,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Move {
	pub(crate) length: Duration,
	pub(crate) curve: Curve,
}

impl Move {
	/// At once: the end state is drawn.
	pub(crate) const NONE: Move = Move { length: Duration::ZERO, curve: Curve::Linear };

	pub(crate) const fn ms(length: u64, curve: Curve) -> Move {
		Move { length: Duration::from_millis(length), curve }
	}
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Curve {
	/// cubic-bezier(x1, y1, x2, y2), as the design files write it.
	Bezier(f32, f32, f32, f32),
	Linear,
}

impl Curve {
	/// CSS `ease` (`cubic-bezier(0.25, 0.1, 0.25, 1.0)`).
	pub(crate) const EASE: Curve = Curve::Bezier(0.25, 0.1, 0.25, 1.);
	/// Standard ease-out curve (`cubic-bezier(0.2, 0, 0, 1)`).
	pub(crate) const EASE_OUT: Curve = Curve::Bezier(0.2, 0., 0., 1.);
	/// Standard ease-in curve (`cubic-bezier(0.4, 0, 1, 1)`).
	pub(crate) const EASE_IN: Curve = Curve::Bezier(0.4, 0., 1., 1.);
}

#[derive(Clone, Copy)]
pub(crate) struct Hover {
	pub(crate) enter: Move,
	pub(crate) leave: Move,
}

#[derive(Clone, Copy)]
pub(crate) struct Press {
	/// To the pressed state (110 ms ease-out).
	pub(crate) down: Move,
	/// Back on release (110 ms ease-out, no bounce or overshoot).
	pub(crate) back: Move,
}

/// A swap: the old content fading out, then the new one fading in as it travels into place.
#[derive(Clone, Copy)]
pub(crate) struct SwapMoves {
	pub(crate) leave: Move,
	pub(crate) enter: Move,
	/// Where the new content starts from its place, across and down.
	pub(crate) from: (Pixels, Pixels),
}

/// A loop between two opacities, eased on a cosine so it never turns sharply.
#[derive(Clone, Copy)]
pub(crate) struct Breath {
	pub(crate) period: Duration,
	pub(crate) low: f32,
	pub(crate) high: f32,
}

impl Breath {
	/// The opacity `delta` of the way through one loop.
	pub(crate) fn at(self, delta: f32) -> f32 {
		self.low + (self.high - self.low) * (1. - (std::f32::consts::TAU * delta).cos()) / 2.
	}

	/// The opacity held under Reduce Motion, half way between.
	pub(crate) fn steady(self) -> f32 {
		(self.low + self.high) / 2.
	}
}

/// The placeholders' loop, and the content's fade in after them.
#[derive(Clone, Copy)]
pub(crate) struct Pulse {
	pub(crate) breath: Breath,
	pub(crate) reveal: Move,
}

