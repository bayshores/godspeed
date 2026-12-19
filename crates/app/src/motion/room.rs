//! The room of a part that comes and goes. Coming, its room opens first and the part fades in once
//! the room is nearly open; going, it fades out in its place first and only then does its room close,
//! so it is never cut off while it shows. A row of a list is boxed by `Room::row`, which holds the
//! gap beside it with its room, so the rows below slide rather than jump.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Pixels, TestSupportExt as _, Window, div, px};

use super::{Travel, inert, redraw_next_frame, to};
use crate::look::ActiveLook as _;

/// How open a coming part's room is before the part starts to fade in.
const OPEN_BEFORE_FADE: f32 = 0.88;

/// Where a part that comes and goes is on one frame.
#[derive(Clone, Copy)]
pub(crate) struct Room {
	shown: bool,
	/// How open its room is, 0 to 1.
	pub(super) room: f32,
	/// How much of the part shows, 0 to 1.
	pub(super) fade: f32,
}

impl Room {
	/// The room named `id` as `shown` turns, on the look's key move. Called every frame, also while
	/// nothing is drawn, so the first time it comes it comes from nothing; its first frame is at
	/// rest.
	pub(crate) fn of(id: &ElementId, shown: bool, window: &mut Window, cx: &mut App) -> Room {
		let key = cx.look().moves.key;
		let (fade, room) = window.with_element_namespace(id.clone(), |window| {
			// The fade as last drawn, which keeps the room open while the part still shows.
			let last = window.use_keyed_state("last-share", cx, |_, _| 0_f32);
			let room = to("room", if shown || *last.read(cx) > 0. { 1. } else { 0. }, key, Travel::Place, window, cx);
			let fade = to("shown", if shown && room >= OPEN_BEFORE_FADE { 1. } else { 0. }, key, Travel::Tone, window, cx);
			last.update(cx, |last, _| *last = fade);
			(fade, room)
		});
		Room { shown, room, fade }
	}

	/// Whether the part is still drawn: while it is wanted, shows or holds room.
	pub(crate) fn drawn(self) -> bool {
		self.shown || self.fade > 0. || self.room > 0.
	}

	/// Whether the part is on its way in or out, not at rest.
	pub(crate) fn moving(self) -> bool {
		self.drawn() && (self.room < 1. || self.fade < 1.)
	}

	/// `row` in a box named `id` as tall as its room lets it be, with `gap` (the list's gap above it)
	/// held with the room. A row that is no longer shown takes no press. None once it has gone.
	pub(crate) fn row(self, id: &ElementId, gap: Pixels, row: AnyElement, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
		if !self.drawn() {
			return None;
		}
		let measured = window.with_element_namespace(id.clone(), |window| window.use_keyed_state("measured", cx, |_, _| None::<Pixels>));
		// The row's own height, measured as it is laid out: until then its room is shut or at rest.
		let height = match *measured.read(cx) {
			Some(own) => (self.room < 1.).then(|| own * self.room),
			None => (self.room < 1.).then_some(px(0.)),
		};
		let inner = div().w_full().flex_none().on_children_prepainted(move |children, window, cx| {
			let Some(own) = children.first().map(|child| child.size.height) else { return };
			if *measured.read(cx) != Some(own) {
				measured.update(cx, |measured, _| *measured = Some(own));
				redraw_next_frame(window);
			}
		});
		let outer = div()
			.relative()
			.w_full()
			.mt(-gap * (1. - self.room))
			.when_some(height, |outer, height| outer.h(height).overflow_hidden())
			.when(self.fade < 1., |outer| outer.opacity(self.fade))
			.child(inner.child(row));
		let outer = if self.shown { outer } else { inert(outer) };
		Some(outer.id(id.clone()).test_support().into_any_element())
	}
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use gpui_kit::{Context, IntoElement, Render, TestAppContext, div};

	use super::*;
	use crate::look::{Look, quiet};

	struct Part {
		shown: bool,
		at: Option<Room>,
	}

	impl Render for Part {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			let id = ElementId::Name("room:part".into());
			let room = Room::of(&id, self.shown, window, cx);
			self.at = Some(room);
			div().children(room.row(&id, px(2.), div().h(px(34.)).into_any_element(), window, cx))
		}
	}

	/// The room and the fade on each of the 90 frames at 120 a second after `shown` turns.
	fn film(cx: &mut TestAppContext, from: bool) -> Vec<(f32, f32)> {
		cx.update(|cx| cx.set_global(Look { tokens: quiet::tokens(), moves: quiet::moves(), backdrop: crate::look::ground::Backdrop::fog_start(), leaving: None }));
		let (view, cx) = cx.add_window_view(|_, _| Part { shown: from, at: None });
		let draw = |cx: &mut gpui_kit::VisualTestContext| {
			cx.update(|window, cx| {
				window.refresh();
				window.draw(cx).clear(cx);
			});
		};
		for _ in 0..3 {
			draw(cx);
		}
		view.update(cx, |part, _| part.shown = !from);
		(0..90)
			.map(|_| {
				cx.executor().advance_clock(Duration::from_micros(8_333));
				draw(cx);
				cx.update(|_, cx| view.read(cx).at.map(|at| (at.room, at.fade)).unwrap_or_default())
			})
			.collect()
	}

	/// Coming, a part's room opens before it fades in; going, it fades out before its room closes;
	/// and neither changes by more than a tenth in a frame.
	#[gpui_kit::test]
	fn a_part_opens_its_room_before_it_fades_in_and_fades_out_before_its_room_closes(cx: &mut TestAppContext) {
		let coming = film(cx, false);
		let first_fade = coming.iter().position(|(_, fade)| *fade > 0.).expect("the part never faded in");
		assert!(coming[first_fade].0 >= OPEN_BEFORE_FADE, "the part began to fade in with its room {:.2} open", coming[first_fade].0);
		assert!(coming.last().is_some_and(|(room, fade)| *room > 0.99 && *fade > 0.99), "the part did not come whole: {:?}", coming.last());

		let going = film(cx, true);
		let first_shut = going.iter().position(|(room, _)| *room < 0.99).expect("the room never closed");
		assert!(going[first_shut].1 < 0.01, "the room began to close with the part {:.2} showing", going[first_shut].1);
		assert!(going.iter().take(first_shut).all(|(room, _)| *room > 0.99), "the room moved while the part faded");
		assert!(going.last().is_some_and(|(room, fade)| *room < 0.01 && *fade < 0.01), "the part did not go: {:?}", going.last());

		for (what, film) in [("coming", &coming), ("going", &going)] {
			let steps = film.windows(2).map(|pair| ((pair[1].0 - pair[0].0).abs()).max((pair[1].1 - pair[0].1).abs())).fold(0., f32::max);
			assert!(steps <= 0.1, "{what}: the room or the fade moved {steps:.3} in one frame");
		}
	}
}
