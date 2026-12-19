//! The room of a part that comes and goes. Coming, its room opens first and the part fades in once
//! the room is nearly open; going, it fades out in its place and its room closes once it is all but
//! gone, so it is never cut off while it shows. Going is quicker than coming: its fade is short
//! and its room starts to close as the fade ends. A row of a list is boxed by `Presence::row`, which
//! holds the gap beside it with its room, so the rows below slide rather than jump.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Pixels, TestSupportExt as _, Window, div, px};

use super::{Travel, inert, redraw_next_frame, to};
use crate::kit::clipping;
use crate::look::ActiveLook as _;
use crate::look::moves::{Curve, Move};

/// How open a coming part's room is before the part starts to fade in.
pub(crate) const OPEN_BEFORE_FADE: f32 = 0.88;

/// How much of a going part still shows when its room starts to close: too little to read, so no
/// letter is cut while it shows.
const SHUT_AFTER_FADE: f32 = 0.08;

/// A going part's fade. Even, so that no frame at 120 Hz changes it by more than a tenth, and
/// shorter than a coming part's: with its room's closing, the whole going takes no more frames
/// than the whole coming.
pub(super) const LEAVE: Move = Move::ms(100, Curve::Linear);

/// A going part's room closing: short, and gentle enough that no frame at 120 Hz moves it by more
/// than a tenth of its way.
pub(super) const CLOSE: Move = Move::ms(125, Curve::Bezier(0.2, 0.05, 0.8, 1.));

/// How present a part that comes and goes is on one frame: how open its room is and how much of
/// it shows.
#[derive(Clone, Copy)]
pub(crate) struct Presence {
	shown: bool,
	/// How open its room is, 0 to 1.
	pub(crate) room: f32,
	/// How much of the part shows, 0 to 1.
	pub(crate) fade: f32,
	/// Whether the row's box takes its height from its content at once, because the content moves
	/// by rooms of its own.
	follows: bool,
	/// How far a row that changed place in its list stands from where its place is now, and how
	/// much of it shows: both at rest when it has not moved (`Presence::moved`).
	pub(super) shift: Pixels,
	pub(super) blend: f32,
}

impl Presence {
	/// The room named `id` as `shown` turns, on the look's key move. Called every frame, also while
	/// nothing is drawn, so the first time it comes it comes from nothing; its first frame is at
	/// rest.
	pub(crate) fn of(id: &ElementId, shown: bool, window: &mut Window, cx: &mut App) -> Presence {
		let key = cx.look().moves.key;
		let room = |open: bool, window: &mut Window, cx: &mut App| to("room", if open { 1. } else { 0. }, if shown { key } else { CLOSE }, Travel::Place, window, cx);
		Presence::moved_by(id, shown, (room, false), window, cx)
	}

	/// The room of a row of a list in its change. Rows leave and come together: a leaving row fades
	/// where it stands first, and while any still does (`hold`) no room opens or shuts; then the
	/// rooms that shut and the rooms that open do so together on one curve over one time (`slow`
	/// when rows come, as a coming row opens), so a row that stays moves by the net change only,
	/// one way, never back. A room already on its way goes on.
	pub(crate) fn in_list(id: &ElementId, shown: bool, (hold, slow): (bool, bool), window: &mut Window, cx: &mut App) -> Presence {
		let key = cx.look().moves.key;
		let room = |open: bool, window: &mut Window, cx: &mut App| {
			let last = window.use_keyed_state("last-room", cx, |_, _| 0_f32);
			// A room held is held only while it is wholly open or shut: one on its way goes on.
			let at = *last.read(cx);
			let open = if shown { open && (!hold || at > 0.) } else { open || (hold && at > 0.999) };
			let room = to("room", if open { 1. } else { 0. }, if slow { key } else { CLOSE }, Travel::Place, window, cx);
			last.update(cx, |last, _| *last = room);
			room
		};
		Presence::moved_by(id, shown, (room, false), window, cx)
	}

	/// Whether the room named `id` is not yet wholly open.
	pub(crate) fn filling(id: &ElementId, window: &mut Window, cx: &mut App) -> bool {
		window.with_element_namespace(id.clone(), |window| *window.use_keyed_state("last-room", cx, |_, _| 0_f32).read(cx) < 0.999)
	}

	/// Whether the part named `id` is still fading out, so its room has not begun to shut.
	pub(crate) fn fading(id: &ElementId, window: &mut Window, cx: &mut App) -> bool {
		window.with_element_namespace(id.clone(), |window| *window.use_keyed_state("last-share", cx, |_, _| 0_f32).read(cx) > SHUT_AFTER_FADE)
	}

	/// The same for a part whose room moves on its own: `room` sends it open or shut and gives how
	/// open it is. With `at_once` the fade is at its end on this frame too.
	pub(crate) fn moved_by(id: &ElementId, shown: bool, (room, at_once): (impl FnOnce(bool, &mut Window, &mut App) -> f32, bool), window: &mut Window, cx: &mut App) -> Presence {
		let key = cx.look().moves.key;
		let (fade, room) = window.with_element_namespace(id.clone(), |window| {
			// The fade as last drawn, which keeps the room open while the part still shows.
			let last = window.use_keyed_state("last-share", cx, |_, _| 0_f32);
			let open = shown || (*last.read(cx) > SHUT_AFTER_FADE && !at_once);
			let room = room(open, window, cx);
			let fade_move = if at_once { Move::NONE } else if shown { key } else { LEAVE };
			let fade = to("shown", if shown && room >= OPEN_BEFORE_FADE { 1. } else { 0. }, fade_move, Travel::Tone, window, cx);
			last.update(cx, |last, _| *last = fade);
			(fade, room)
		});
		// The fade ends on a frame that asks for no more, and the room's target turns only on the
		// next: ask for it, so a gap never stays open in a window with nothing else to draw.
		if !shown && fade <= 0. && room > 0. {
			redraw_next_frame(window);
		}
		Presence { shown, room, fade, follows: false, shift: px(0.), blend: 1. }
	}

	/// The same room for a row whose content moves by rooms and glides of its own: its box follows
	/// its height at once, so a line that opens inside it is never cut by a box still on its way.
	pub(crate) fn following(self) -> Presence {
		Presence { follows: true, ..self }
	}

	/// The same room for a row that changed place in its list: it stands `shift` from its place and
	/// shows `blend` of itself.
	pub(crate) fn moved(self, shift: Pixels, blend: f32) -> Presence {
		Presence { shift, blend, ..self }
	}

	/// The space the row of room `id` takes in its list when it is open, its own height and the
	/// gap under it, or none until it has been drawn.
	pub(crate) fn pitch(id: &ElementId, window: &mut Window, cx: &mut App) -> Pixels {
		let pitch = window.with_element_namespace(id.clone(), |window| window.use_keyed_state("pitch", cx, |_, _| px(0.)));
		*pitch.read(cx)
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
	/// held with the room. The box's height glides to the row's own height whenever that changes, a
	/// line added or a sentence rewrapped, so the rows below slide rather than jump. A row that is no
	/// longer shown takes no press. None once it has gone.
	pub(crate) fn row(self, id: &ElementId, gap: Pixels, row: AnyElement, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
		self.boxed(id, gap, row, |height| height, window, cx)
	}

	/// `row` for one of the rooms of a list in order, whose heights are rounded together: `above` is
	/// the exact height of the rooms before it, and the room's box takes the rounded total of them
	/// and itself less the rounded total of them. Rounded by itself each room would change by a
	/// device pixel on the same frame as the rest, so the rows below would step by all of them.
	pub(crate) fn row_in_list(self, id: &ElementId, gap: Pixels, row: AnyElement, above: &mut f32, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
		let pixel = 1. / window.scale_factor();
		let snapped = |height: f32| (height / pixel).round() * pixel;
		self.boxed(
			id,
			gap,
			row,
			|height| {
				let before = snapped(*above);
				*above += f32::from(height);
				px(snapped(*above) - before)
			},
			window,
			cx,
		)
	}

	fn boxed(self, id: &ElementId, gap: Pixels, row: AnyElement, round: impl FnOnce(Pixels) -> Pixels, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
		if !self.drawn() {
			return None;
		}
		let key = cx.look().moves.key;
		let (measured, pitch) = window.with_element_namespace(id.clone(), |window| (window.use_keyed_state("measured", cx, |_, _| None::<Pixels>), window.use_keyed_state("pitch", cx, |_, _| px(0.))));
		// The row's own height, measured as it is laid out: until then its room is shut or at rest.
		let own = *measured.read(cx);
		let height = match own {
			Some(own) if self.follows => (self.room < 1.).then(|| own * self.room),
			Some(own) => Some(px(window.with_element_namespace(id.clone(), |window| to("height", f32::from(own), key, Travel::Place, window, cx))) * self.room),
			None => (self.room < 1.).then_some(px(0.)),
		};
		let height = height.map(round);
		let inner = div().w_full().flex_none().on_children_prepainted(move |children, window, cx| {
			let Some(own) = children.first().map(|child| child.size.height) else { return };
			if *measured.read(cx) != Some(own) {
				measured.update(cx, |measured, _| *measured = Some(own));
				pitch.update(cx, |pitch, _| *pitch = own + gap);
				redraw_next_frame(window);
			}
		});
		let outer = div()
			.relative()
			.w_full()
			.mt(-gap * (1. - self.room))
			.when_some(height, |outer, height| outer.h(height))
			.when(self.shift != px(0.), |outer| outer.top(self.shift))
			.when(self.fade < 1. || self.blend < 1., |outer| outer.opacity(self.fade * self.blend))
			.when(self.room > 0., |outer| outer.child(clipping(div().w_full().h_full(), &format!("{id}")).test_support().child(inner.child(row))));
		let outer = if self.shown { outer } else { inert(outer) };
		Some(outer.id(id.clone()).test_support().into_any_element())
	}
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use gpui_kit::component::v_flex;
	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{Context, IntoElement, Render, TestAppContext, div};

	use super::*;
	use crate::look::{Look, quiet};

	struct Part {
		shown: bool,
		at: Option<Presence>,
	}

	impl Render for Part {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			let id = ElementId::Name("room:part".into());
			let room = Presence::of(&id, self.shown, window, cx);
			self.at = Some(room);
			div().children(room.row(&id, px(2.), div().h(px(34.)).into_any_element(), window, cx))
		}
	}

	/// The room and the fade on each frame, `frame` microseconds apart, for 800 ms after `shown` turns. Only the
	/// frames the part asks for are drawn, as in a quiet window: a part that stops asking while its
	/// room is open stays open.
	fn film(cx: &mut TestAppContext, from: bool, reduce_motion: bool, frame: u64) -> Vec<(f32, f32)> {
		cx.update(|cx| {
			cx.set_global(Look { tokens: quiet::tokens(), moves: quiet::moves(), backdrop: crate::look::ground::Backdrop::fog_start(), leaving: None });
			cx.set_reduce_motion(reduce_motion);
		});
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
		draw(cx);
		(0..800_000 / frame)
			.map(|_| {
				cx.executor().advance_clock(Duration::from_micros(frame));
				if cx.update(|window, cx| window.simulate_next_frame(cx)) > 0 {
					cx.update(|window, cx| {
						window.draw(cx).clear(cx);
					});
				}
				cx.update(|_, cx| view.read(cx).at.map(|at| (at.room, at.fade)).unwrap_or_default())
			})
			.collect()
	}

	/// Coming, a part's room opens before it fades in; going, it fades out and its room closes once
	/// it is all but gone; and neither changes by more than a tenth in a frame.
	#[gpui_kit::test]
	fn a_part_opens_its_room_before_it_fades_in_and_fades_out_before_its_room_closes(cx: &mut TestAppContext) {
		let coming = film(cx, false, false, 8_333);
		let first_fade = coming.iter().position(|(_, fade)| *fade > 0.).expect("the part never faded in");
		assert!(coming[first_fade].0 >= OPEN_BEFORE_FADE, "the part began to fade in with its room {:.2} open", coming[first_fade].0);
		assert!(coming.last().is_some_and(|(room, fade)| *room > 0.99 && *fade > 0.99), "the part did not come whole: {:?}", coming.last());

		let going = film(cx, true, false, 8_333);
		let first_shut = going.iter().position(|(room, _)| *room < 0.99).expect("the room never closed");
		assert!(going[first_shut].1 <= SHUT_AFTER_FADE + 0.1, "the room began to close with the part {:.2} showing", going[first_shut].1);
		assert!(going.iter().take(first_shut).all(|(room, _)| *room > 0.99), "the room moved while the part faded");
		assert!(going.last().is_some_and(|(room, fade)| *room < 0.01 && *fade < 0.01), "the part did not go: {:?}", going.last());

		for (what, film) in [("coming", &coming), ("going", &going)] {
			let steps = film.windows(2).map(|pair| ((pair[1].0 - pair[0].0).abs()).max((pair[1].1 - pair[0].1).abs())).fold(0., f32::max);
			assert!(steps <= 0.1, "{what}: the room or the fade moved {steps:.3} in one frame");
		}
	}

	/// Going takes less time than coming, from the turn until the part is whole or gone and its room
	/// is open or shut, at any frame rate.
	#[gpui_kit::test]
	fn a_part_goes_in_less_time_than_it_comes(cx: &mut TestAppContext) {
		for frame in [4_167, 8_333, 16_667] {
			let settled = |film: &[(f32, f32)], whole: bool| {
				let done = |(room, fade): &(f32, f32)| if whole { *room > 0.99 && *fade > 0.99 } else { *room < 0.01 && *fade < 0.01 };
				film.iter().position(done).expect("the part never settled")
			};
			let came = settled(&film(cx, false, false, frame), true);
			let went = settled(&film(cx, true, false, frame), false);
			assert!(went * 10 <= came * 9, "frames {frame} microseconds apart: it took {went} frames to go and {came} to come");
		}
	}

	/// Under Reduce Motion the fade is brief and the room then closes at once, in a window that asks
	/// for nothing but what the part needs.
	#[gpui_kit::test]
	fn under_reduce_motion_a_part_that_goes_closes_its_room_after_its_brief_fade(cx: &mut TestAppContext) {
		let going = film(cx, true, true, 8_333);
		assert!(going.last().is_some_and(|(room, fade)| *room < 0.01 && *fade < 0.01), "the part did not go under Reduce Motion: {:?}", going.last());
	}

	/// However the frames fall, a part's room closes once it has faded: the frame its fade ends on
	/// asks for the one that starts the room closing, so no gap is left open in a quiet window.
	#[gpui_kit::test]
	fn a_part_that_goes_closes_its_room_at_any_frame_rate(cx: &mut TestAppContext) {
		for frame in [4_000, 7_000, 8_333, 11_000, 13_000, 16_667, 20_000, 33_000] {
			let going = film(cx, true, false, frame);
			assert!(going.last().is_some_and(|(room, fade)| *room < 0.01 && *fade < 0.01), "frames {frame} microseconds apart: the part's room stayed open: {:?}", going.last());
		}
	}

	struct Stack {
		tall: bool,
		follows: bool,
	}

	impl Render for Stack {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			let (a, b) = (ElementId::Name("room:a".into()), ElementId::Name("room:b".into()));
			let a_height = if self.tall { 68. } else { 34. };
			let follows = self.follows;
			let rows = [(&a, a_height), (&b, 34.)].map(|(id, height)| {
				let room = Presence::of(id, true, window, cx);
				(if follows { room.following() } else { room }).row(id, px(2.), div().h(px(height)).into_any_element(), window, cx)
			});
			v_flex().gap(px(2.)).children(rows.into_iter().flatten())
		}
	}

	/// Where the second row's top is on each frame after the first row's content turns `tall`, only
	/// the frames the rows ask for drawn, and how many frames were asked of the 20 after it came to
	/// rest.
	fn stack_film(cx: &mut TestAppContext, (tall, follows): (bool, bool), reduce_motion: bool) -> (Vec<f32>, usize) {
		cx.update(|cx| {
			cx.set_global(Look { tokens: quiet::tokens(), moves: quiet::moves(), backdrop: crate::look::ground::Backdrop::fog_start(), leaving: None });
			cx.set_reduce_motion(reduce_motion);
		});
		let (view, cx) = cx.add_window_view(|_, _| Stack { tall: !tall, follows });
		let top = |cx: &mut gpui_kit::VisualTestContext| cx.update(|window, _| f32::from(window.find(ElementId::Name("room:b".into())).bounds().top()));
		let step = |cx: &mut gpui_kit::VisualTestContext| {
			cx.executor().advance_clock(Duration::from_micros(8_333));
			let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
			if asked > 0 {
				cx.update(|window, cx| {
					window.draw(cx).clear(cx);
				});
			}
			asked
		};
		for _ in 0..6 {
			cx.update(|window, cx| {
				window.refresh();
				window.draw(cx).clear(cx);
			});
			cx.executor().advance_clock(Duration::from_millis(300));
		}
		view.update(cx, |stack, _| stack.tall = tall);
		cx.update(|window, cx| {
			window.refresh();
			window.draw(cx).clear(cx);
		});
		let mut tops = vec![top(cx)];
		for _ in 0..80 {
			step(cx);
			tops.push(top(cx));
		}
		let asked = (0..20).map(|_| step(cx)).sum();
		(tops, asked)
	}

	/// A resting row whose content grows or shrinks glides its box to the new height, so the row
	/// below slides over many frames, a tenth of its way at most in each, and asks for no frame once
	/// it has come to rest.
	#[gpui_kit::test]
	fn a_resting_row_whose_content_changes_height_glides_the_rows_below(cx: &mut TestAppContext) {
		for (what, tall) in [("grows", true), ("shrinks", false)] {
			let (tops, asked) = stack_film(cx, (tall, false), false);
			let way = tops[tops.len() - 1] - tops[0];
			assert!((way.abs() - 34.).abs() < 0.5, "a row that {what}: the row below moved {way:.1}, not 34: {tops:.1?}");
			let steps: Vec<f32> = tops.windows(2).map(|pair| (pair[1] - pair[0]) * way.signum()).collect();
			assert!(steps.iter().all(|step| *step >= -0.01 && *step <= 0.1 * way.abs() + 0.5), "a row that {what}: the row below jumped or turned back: {tops:.1?}");
			assert!(steps.iter().filter(|step| **step > 0.05).count() > 10, "a row that {what}: the row below moved in too few frames: {tops:.1?}");
			assert_eq!(asked, 0, "a row that {what} asks for frames at rest");
		}
	}

	/// Under Reduce Motion the row below is at its place at once.
	#[gpui_kit::test]
	fn under_reduce_motion_a_resting_row_that_changes_height_moves_the_rows_below_at_once(cx: &mut TestAppContext) {
		let (tops, asked) = stack_film(cx, (true, false), true);
		assert!(tops.iter().skip(2).all(|top| (top - tops[tops.len() - 1]).abs() < 0.01), "the row below was still moving after two frames: {tops:.1?}");
		assert_eq!(asked, 0, "a row asks for frames at rest under Reduce Motion");
	}

	/// A row whose content moves by rooms of its own takes its height from it at once: the row
	/// below is where the content puts it on the first frame, with nothing left to glide.
	#[gpui_kit::test]
	fn a_following_row_takes_its_height_from_its_content_at_once(cx: &mut TestAppContext) {
		let (short, _) = stack_film(cx, (false, true), false);
		let (tall, asked) = stack_film(cx, (true, true), false);
		assert!(tall.iter().all(|top| (top - tall[0]).abs() < 0.01), "the row below was still moving: {tall:.1?}");
		assert!((tall[0] - short[0] - 34.).abs() < 0.5, "the row below moved {:.1}, not 34", tall[0] - short[0]);
		assert_eq!(asked, 0, "a following row asks for frames at rest");
	}
}
