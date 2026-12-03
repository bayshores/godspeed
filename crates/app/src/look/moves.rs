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
	/// The next thing, as Home's starter rows, when it becomes another one.
	pub(crate) next: SwapMoves,
	pub(crate) placeholder: Pulse,
	/// The picked row's or tab's fill, sliding to the next pick.
	pub(crate) fill: Move,
	pub(crate) activity: ActivityMoves,
	/// A meter's segments on first show, and gliding to a new share later.
	pub(crate) meter: MeterMoves,
	/// "Mark done": the check fills in the space's color, the name strikes through and dims.
	pub(crate) done: DoneMoves,
	/// A box glides to a new height.
	pub(crate) glide: Move,
	/// A field's box steps up as it takes the keys, and a control's ring fades in and out.
	pub(crate) focus: Move,
	/// How long a box stays stepped up when "Study" is pressed with nothing typed.
	pub(crate) nudge: Duration,
	/// A row arriving in a list fades in.
	pub(crate) arrive: Move,
	/// A thing arriving once in its place (`.lh-rise`), as a dialog's foot question does.
	pub(crate) rise: Rise,
	/// A group's chevron turning as the group folds or opens.
	pub(crate) turn: Move,
	pub(crate) lesson: LessonMoves,
	/// A menu, a pop-up or a tooltip opening toward its anchor, and closing.
	pub(crate) pop: PopMoves,
	pub(crate) dialog: DialogMoves,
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
	/// The strike through the name, left to right, while the words dim.
	pub(crate) strike: Move,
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

/// The placeholders' loop between two opacities, and the content's fade in after them.
#[derive(Clone, Copy)]
pub(crate) struct Pulse {
	pub(crate) period: Duration,
	pub(crate) low: f32,
	pub(crate) high: f32,
	pub(crate) reveal: Move,
}

#[derive(Clone, Copy)]
pub(crate) struct ActivityMoves {
	/// Its width, while the page beside it narrows or widens in step.
	pub(crate) width: Move,
	/// Its contents fading in from `from`, `after` it begins to open.
	pub(crate) contents: Move,
	pub(crate) after: Duration,
	pub(crate) from: f32,
	/// Where it takes the page's area: the one going fades out, then the one coming fades in.
	pub(crate) out: Move,
	pub(crate) into: Move,
}
