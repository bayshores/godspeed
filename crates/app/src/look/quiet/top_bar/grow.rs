//! The teacher's key grows from its icon into a tile reading "Needs you" while the teacher waits on
//! the learner, and shrinks back after. Its width travels on the Zen spring, there at once under
//! Reduce Motion. While it grows the tab row lays out for the width it ends at, so tiles that fold
//! start their trip on the same frame and the same spring as the key and the two never cross; while
//! it shrinks the row takes the room as the key gives it back.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::{App, ElementId, Window};

use crate::kit::bar_tile::{ICON, INSIDE_GAP, PAD_X};
use crate::kit::teacher_sheet::NEEDS_YOU;
use crate::kit::words::{Role, bar_width_of};
use crate::look::ActiveLook as _;
use crate::motion::spring::{Channel, ZEN};

/// Closer than this, in points, the key is at its width.
const REST: f64 = 0.5;

struct GrowState {
	epoch: Instant,
	width: Option<Channel>,
}

/// The key's width this frame and the width it is on its way to.
#[derive(Clone, Copy)]
pub(super) struct Grow {
	pub(super) shown: f32,
	pub(super) target: f32,
}

impl Grow {
	/// The room the key will still take from the tab row before it arrives; none while it shrinks.
	pub(super) fn still_to_come(self) -> f32 {
		(self.target - self.shown).max(0.)
	}
}

/// The key's width while it reads "Needs you": the icon keeps its place from the square key, the
/// words follow it, then the tile's room. A whole point wide, so the key's sheet lines up with its
/// edge.
pub(super) fn needs_you_width(window: &Window, cx: &App) -> f32 {
	let square = f32::from(cx.look().tokens.size.bar_tile_h());
	let words_at = (square - ICON) / 2. + ICON + INSIDE_GAP;
	(words_at + f32::from(bar_width_of(NEEDS_YOU, Role::Ui, false, window, cx)) + PAD_X).ceil()
}

/// Sends the teacher's key toward its icon's width, or the width of the icon and "Needs you".
pub(super) fn teacher_key_width(needs_you: bool, window: &mut Window, cx: &mut App) -> Grow {
	let target = if needs_you { needs_you_width(window, cx) } else { f32::from(cx.look().tokens.size.bar_tile_h()) };
	let state = window.use_keyed_state(ElementId::Name("top-bar:teacher-grow".into()), cx, |_, cx| Rc::new(RefCell::new(GrowState { epoch: cx.background_executor().now(), width: None }))).read(cx).clone();
	let mut kept = state.borrow_mut();
	let now = cx.background_executor().now().saturating_duration_since(kept.epoch).as_secs_f64();
	let spring = (!cx.reduce_motion()).then_some(ZEN);
	let width = kept.width.get_or_insert_with(|| Channel::at(f64::from(target), REST, now));
	width.to(f64::from(target), spring, now);
	let shown = width.advance(now) as f32;
	if width.moving() {
		window.request_animation_frame();
	}
	Grow { shown, target }
}
