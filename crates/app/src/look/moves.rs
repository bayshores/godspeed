//! What a look's motion is made of: a length and a curve for each event the kit moves. Each look
//! fills one `Moves` beside its `Tokens`, and kit code reads it without asking which look is on.
//! A field joins when something moves with it.

use std::time::Duration;

use gpui_kit::Pixels;

pub(crate) struct Moves {
	/// A key's fill as the pointer comes onto it and leaves it.
	pub(crate) hover: Hover,
	pub(crate) press: Press,
	/// The page area when the place changes.
	pub(crate) page: PageChange,
	pub(crate) placeholder: Pulse,
	/// A countdown's changed digits.
	pub(crate) roll: Roll,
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
	/// Zed's ease_out_quint, 1 − (1 − t)^5.
	Quint,
	Linear,
}

#[derive(Clone, Copy)]
pub(crate) struct Hover {
	pub(crate) enter: Move,
	pub(crate) leave: Move,
}

#[derive(Clone, Copy)]
pub(crate) struct Press {
	/// To the pressed tone and one point down.
	pub(crate) down: Move,
	/// Back on release.
	pub(crate) back: Back,
}

#[derive(Clone, Copy)]
pub(crate) enum Back {
	Spring(SpringSpec),
	Move(Move),
}

/// A spring as the design files give it: stiffness, damping and mass.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SpringSpec {
	pub(crate) stiffness: f32,
	pub(crate) damping: f32,
	pub(crate) mass: f32,
}

#[derive(Clone, Copy)]
pub(crate) struct PageChange {
	/// The old page fading out.
	pub(crate) leave: Move,
	/// The new page fading in while it rises.
	pub(crate) enter: Move,
	pub(crate) rise: Pixels,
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
pub(crate) struct Roll {
	pub(crate) step: Move,
	/// How far a digit travels up and out.
	pub(crate) travel: Pixels,
}
