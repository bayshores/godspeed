//! Small indicators: a space's color square, a check box, the on and off mark, step progress
//! blocks, and the turning mark of a wait. Those that carry meaning are noted in tests where they are painted, for the looks
//! sweep's marks floor.

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Div, ElementId, Hsla, Pixels, Window, div, px, transparent_black};
#[cfg(all(test, target_os = "macos"))]
use gpui_kit::{Bounds, TestSupportExt as _};

use crate::derive::all_facts::TickMark;
use crate::look::ActiveLook as _;
use crate::look::moves::Move;
use crate::look::tokens::Tokens;
use crate::motion::{self, Travel};

/// The turning mark of a wait, `size` across: the Kit's spinner on a steady turn, since its own
/// speeds up and slows down on every turn, which reads as a ratchet.
pub(crate) fn spinner(color: Hsla, size: Pixels) -> Spinner {
	Spinner::new().ease(|turned| turned).color(color).with_size(size)
}

/// A mark that carries meaning, as painted: its kind, where it is painted, the part of that the
/// content mask shows, and its own color.
#[cfg(all(test, target_os = "macos"))]
#[derive(Clone, Copy)]
pub(crate) struct Noted {
	pub(crate) name: &'static str,
	pub(crate) bounds: Bounds<Pixels>,
	pub(crate) shown: Bounds<Pixels>,
	pub(crate) ink: Hsla,
}

#[cfg(all(test, target_os = "macos"))]
thread_local! {
	/// The marks painted since the last `take_noted`: the looks sweep holds them to the marks floor.
	static NOTED: std::cell::RefCell<Vec<Noted>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) fn take_noted() -> Vec<Noted> {
	NOTED.take()
}

/// Notes that the mark `name`, which carries meaning, was painted over `bounds` in `ink`.
#[cfg(all(test, target_os = "macos"))]
pub(crate) fn note(name: &'static str, bounds: Bounds<Pixels>, ink: Hsla, window: &Window) {
	NOTED.with_borrow_mut(|noted| noted.push(Noted { name, bounds, shown: bounds.intersect(&window.content_mask().bounds), ink }));
}

/// `mark`, which carries meaning in `ink`, noted where it is painted (`note`).
#[cfg(all(test, target_os = "macos"))]
pub(crate) fn noted(mark: Div, name: &'static str, ink: Hsla) -> Div {
	mark.child(gpui_kit::canvas(|_, _, _| {}, move |bounds, (), window, _| note(name, bounds, ink, window)).absolute().inset_0())
}

/// The name of the mark every check box and on-off mark carries for the layout gate, which holds the
/// key around them to saying aloud whether it is ticked.
#[cfg(all(test, target_os = "macos"))]
pub(crate) const TICK_MARK: &str = "tick-mark";

#[cfg(all(test, target_os = "macos"))]
pub(crate) fn tick_mark() -> impl IntoElement {
	div().id(TICK_MARK).absolute().test_support()
}

/// A 16 pt check box: `on` with a check in `mark` once checked, else `off`. Fill and check fade
/// as the box is checked and cleared (`moves.done.check`); a box first drawn is already as it stands.
/// `ring`, for an `off` that is see-through, is the empty box's ring, which fades out as it fills.
/// `id` names the box, so its fade is kept between frames.
pub(crate) fn check_box(id: ElementId, checked: bool, (on, off, mark): (Hsla, Hsla, Hsla), ring: Option<Hsla>, window: &mut Window, cx: &mut App) -> Div {
	let (radius, mv) = {
		let look = cx.look();
		(look.tokens.radius.mark_key, look.moves.done.check)
	};
	let (fill, shown) = check_fade(id, checked, (on, off), mv, window, cx);
	let check_box = div()
		.size(px(16.))
		.flex_none()
		.rounded(radius)
		.bg(fill)
		.flex()
		.items_center()
		.justify_center()
		.when_some(ring, |check_box, ring| check_box.border_2().border_color(ring.opacity(1. - shown)))
		.children((shown > 0.01).then(|| Icon::new(IconName::Check).size(px(11.)).text_color(mark.opacity(shown))));
	#[cfg(all(test, target_os = "macos"))]
	let check_box = if checked || off.a > 0. || ring.is_some() { noted(check_box, "check-box", if checked { on } else { ring.unwrap_or(off) }) } else { check_box };
	#[cfg(all(test, target_os = "macos"))]
	let check_box = check_box.child(tick_mark());
	check_box
}

/// A check box on the bar's surfaces, a dialog's or a pop-up's: the bar's ink with a dark check once
/// checked, else an empty box in `empty_box_ring`.
pub(crate) fn bar_check_box(id: ElementId, checked: bool, window: &mut Window, cx: &mut App) -> Div {
	let tokens = &cx.look().tokens;
	let (on, mark, ring) = (tokens.bar.ink, tokens.text.on_space, empty_box_ring(tokens));
	check_box(id, checked, (on, transparent_black(), mark), Some(ring), window, cx)
}

/// The ring of an empty check box on glass or the bar's surfaces: the quiet words' tone, which keeps
/// the marks' floor of 3 to 1 there in every look, where a fainter ring or fill does not.
pub(crate) fn empty_box_ring(tokens: &Tokens) -> Hsla {
	tokens.text.two
}

/// A check box's fill, and how far its mark has come from 0 to 1, with `mv`.
fn check_fade(id: ElementId, checked: bool, (on, off): (Hsla, Hsla), mv: Move, window: &mut Window, cx: &mut App) -> (Hsla, f32) {
	// A see-through `off` fades from the `on` color's own hue, never through black.
	let off = if off.a == 0. { Hsla { a: 0., ..on } } else { off };
	window.with_element_namespace(id, |window| (motion::to("fill", if checked { on } else { off }, mv, Travel::Tone, window, cx), share("mark", checked, mv, window, cx)))
}

/// How far the mark `name` has come toward on (1) or off (0) with `mv`. First drawn, it is there.
fn share(name: &'static str, on: bool, mv: Move, window: &mut Window, cx: &mut App) -> f32 {
	motion::to(name, if on { 1. } else { 0. }, mv, Travel::Tone, window, cx).clamp(0., 1.)
}

/// How far a mark under `id`, such as a menu's picked row's check, has come in (0 to 1) with the
/// check's move. It fades in as it comes on and is gone at once as it goes off, so when a pick
/// moves, no two marks show together.
pub(crate) fn arrives(id: ElementId, on: bool, window: &mut Window, cx: &mut App) -> f32 {
	let check = cx.look().moves.done.check;
	arrives_with(id, on, check, window, cx)
}

fn arrives_with(id: ElementId, on: bool, check: Move, window: &mut Window, cx: &mut App) -> f32 {
	window.with_element_namespace(id, |window| share("mark", on, if on { check } else { Move::NONE }, window, cx))
}

/// The mark that carries on or off, never a fill: a check when on, a 16 pt empty ring in its
/// place when off, and the ring with a short line in it when only some of a group is on. Each
/// fades in and out as the state changes (`moves.done.check`); one first drawn is already as it
/// stands. `id` names the mark, so its fade is kept between frames.
pub(crate) fn on_off(id: ElementId, tick: TickMark, window: &mut Window, cx: &mut App) -> Div {
	let (one, ring_ink, radius, mv) = {
		let look = cx.look();
		let text = &look.tokens.text;
		(text.one, if tick == TickMark::Mixed { text.two } else { text.four }, look.tokens.radius.mark_key, look.moves.done.check)
	};
	let (check, dash, ring_ink) = on_off_fade(id, tick, ring_ink, mv, window, cx);
	let centered = || div().absolute().inset_0().flex().items_center().justify_center();
	let mark = div()
		.relative()
		.size(px(16.))
		.flex_none()
		.children((check < 0.99).then(|| div().absolute().inset_0().rounded_full().border_2().border_color(ring_ink.opacity(1. - check))))
		.children((dash > 0.01).then(|| centered().child(div().w(px(8.)).h(px(2.)).rounded(radius).bg(one.opacity(dash)))))
		.children((check > 0.01).then(|| centered().child(Icon::new(IconName::Check).size(px(16.)).text_color(one.opacity(check)))));
	#[cfg(all(test, target_os = "macos"))]
	let mark = noted(mark, "on-off", on_off_ink(tick, &cx.look().tokens)).child(tick_mark());
	mark
}

/// How far an on-off mark's check and its short line have come from 0 to 1 with `mv`, and the
/// color of its ring.
fn on_off_fade(id: ElementId, tick: TickMark, ring_ink: Hsla, mv: Move, window: &mut Window, cx: &mut App) -> (f32, f32, Hsla) {
	window.with_element_namespace(id, |window| {
		let check = share("check", tick == TickMark::Checked, mv, window, cx);
		let dash = share("dash", tick == TickMark::Mixed, mv, window, cx);
		(check, dash, motion::to("ring", ring_ink, mv, Travel::Tone, window, cx))
	})
}

#[cfg(all(test, target_os = "macos"))]
fn on_off_ink(tick: TickMark, tokens: &crate::look::tokens::Tokens) -> Hsla {
	match tick {
		TickMark::Checked => tokens.text.one,
		TickMark::Empty => tokens.text.four,
		TickMark::Mixed => tokens.text.two,
	}
}

/// The 10 pt square in the space color `color`, 0 to 7.
pub(crate) fn square(color_index: usize, cx: &App) -> Div {
	color_square(cx.look().tokens.spaces[color_index].fill, cx)
}

/// The 10 pt square every space's and topic's color is shown in, filled with `color`.
pub(crate) fn color_square(color: Hsla, cx: &App) -> Div {
	blank_square(cx).bg(color)
}

fn blank_square(cx: &App) -> Div {
	div().size(px(10.)).flex_none().rounded(cx.look().tokens.radius.square)
}

/// Steps or problems as 12 px blocks 3 apart, the done ones in ink.
pub(crate) fn step_blocks(done: u32, total: u32, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	h_flex().flex_wrap().gap(px(3.)).children((0..total).map(|at| {
		let fill = if at < done { tokens.text.one } else { tokens.text.four };
		let block = div().size(px(12.)).flex_none().bg(fill);
		#[cfg(all(test, target_os = "macos"))]
		let block = noted(block, "step", fill);
		block
	}))
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use gpui_kit::{Context, IntoElement, Render, TestAppContext, VisualTestContext, hsla};

	use super::*;
	use crate::look::quiet;

	/// A check box and an on-off mark, each with the check's own move, and what they drew last.
	struct Marks {
		checked: bool,
		tick: TickMark,
		box_drawn: (Hsla, f32),
		mark_drawn: (f32, f32, Hsla),
		/// Which of two menu rows is picked, and how far each row's check has come in.
		pick: usize,
		picks: (f32, f32),
	}

	const ON: Hsla = hsla(0.6, 0.8, 0.8, 1.);
	const OFF: Hsla = hsla(0.6, 0.2, 0.2, 1.);

	impl Render for Marks {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			let mv = quiet::moves().done.check;
			self.box_drawn = check_fade(ElementId::Name("box".into()), self.checked, (ON, OFF), mv, window, cx);
			self.mark_drawn = on_off_fade(ElementId::Name("mark".into()), self.tick, hsla(0., 0., 0.5, 1.), mv, window, cx);
			let row = |at: usize, window: &mut Window, cx: &mut Context<Self>| arrives_with(ElementId::Name(format!("row-{at}").into()), self.pick == at, quiet::moves().done.check, window, cx);
			self.picks = (row(0, window, cx), row(1, window, cx));
			div()
		}
	}

	fn draw(cx: &mut VisualTestContext) {
		cx.update(|window, cx| {
			window.refresh();
			window.draw(cx).clear(cx);
		});
	}

	/// A window whose marks start as `checked` and `tick`, drawn once.
	fn first_drawn(cx: &mut TestAppContext, checked: bool, tick: TickMark) -> (gpui_kit::Entity<Marks>, &mut VisualTestContext) {
		cx.update(|cx| cx.set_reduce_motion(false));
		let (view, cx) = cx.add_window_view(|_, _| Marks { checked, tick, box_drawn: (OFF, -1.), mark_drawn: (-1., -1., OFF), pick: 0, picks: (-1., -1.) });
		draw(cx);
		(view, cx)
	}

	/// What `read` takes from the marks before `change` and then on each of the frames, 120 a
	/// second, that follow it.
	fn frames<T>(view: &gpui_kit::Entity<Marks>, cx: &mut VisualTestContext, change: impl FnOnce(&mut Marks), read: impl Fn(&Marks) -> T) -> Vec<T> {
		let mut seen = vec![cx.update(|_, cx| read(view.read(cx)))];
		view.update(cx, |marks, _| change(marks));
		for _ in 0..30 {
			draw(cx);
			seen.push(cx.update(|_, cx| read(view.read(cx))));
			cx.executor().advance_clock(Duration::from_micros(8333));
		}
		seen
	}

	/// The most a series of shares moves in one frame, and whether it only ever goes one way.
	fn steepest(shares: &[f32]) -> (f32, bool) {
		let steps: Vec<f32> = shares.windows(2).map(|pair| pair[1] - pair[0]).collect();
		let one_way = steps.iter().all(|step| *step >= -1e-4) || steps.iter().all(|step| *step <= 1e-4);
		(steps.iter().fold(0_f32, |most, step| most.max(step.abs())), one_way)
	}

	/// Where the fill is between `OFF` (0) and `ON` (1).
	fn fill_share(fill: Hsla) -> f32 {
		(fill.l - OFF.l) / (ON.l - OFF.l)
	}

	#[gpui_kit::test]
	fn a_mark_set_when_its_box_first_draws_shows_at_once(cx: &mut TestAppContext) {
		let (view, cx) = first_drawn(cx, true, TickMark::Checked);
		let (box_drawn, mark_drawn) = cx.update(|_, cx| (view.read(cx).box_drawn, view.read(cx).mark_drawn));
		assert!(box_drawn.1 == 1. && box_drawn.0 == ON, "a checked box first drawn is at {box_drawn:?}");
		assert!(mark_drawn.0 == 1. && mark_drawn.1 == 0., "a checked mark first drawn is at {mark_drawn:?}");
		let (view, cx) = first_drawn(cx, false, TickMark::Mixed);
		let (box_drawn, mark_drawn) = cx.update(|_, cx| (view.read(cx).box_drawn, view.read(cx).mark_drawn));
		assert!(box_drawn.1 == 0. && box_drawn.0 == OFF, "an empty box first drawn is at {box_drawn:?}");
		assert!(mark_drawn.0 == 0. && mark_drawn.1 == 1., "a mixed mark first drawn is at {mark_drawn:?}");
	}

	#[gpui_kit::test]
	fn a_check_box_fades_its_fill_and_check_in_and_out_a_tenth_a_frame_at_most(cx: &mut TestAppContext) {
		let (view, cx) = first_drawn(cx, false, TickMark::Empty);
		for (checked, goes_to) in [(true, 1.), (false, 0.)] {
			let marks = frames(&view, cx, |marks| marks.checked = checked, |marks| marks.box_drawn.1);
			let fills = frames(&view, cx, |_| {}, |marks| fill_share(marks.box_drawn.0));
			let (steepest_check, one_way) = steepest(&marks);
			assert!(one_way && steepest_check <= 0.1 + 1e-4, "checked {checked}: the check moves {steepest_check} in a frame: {marks:?}");
			assert!((marks[0] - (1. - goes_to)).abs() < 1e-4, "checked {checked}: the check does not start where it was: {marks:?}");
			assert!((marks[30] - goes_to).abs() < 1e-4, "checked {checked}: the check ends at {}", marks[30]);
			assert!((fills[0] - goes_to).abs() < 1e-3, "the fill is at rest at the end of the fade: {fills:?}");
			let all = [marks.clone(), fills].concat();
			assert!(all.iter().all(|share| (-1e-4..=1. + 1e-4).contains(share)), "a share left its range: {all:?}");
		}
	}

	#[gpui_kit::test]
	fn a_check_boxs_fill_changes_a_tenth_of_its_whole_change_a_frame_at_most(cx: &mut TestAppContext) {
		let (view, cx) = first_drawn(cx, false, TickMark::Empty);
		let fills = frames(&view, cx, |marks| marks.checked = true, |marks| fill_share(marks.box_drawn.0));
		let (steepest_fill, one_way) = steepest(&fills);
		assert!(one_way && steepest_fill <= 0.1 + 1e-4, "the fill moves {steepest_fill} of its change in a frame: {fills:?}");
		assert!(fills[0] < 1e-3 && fills[30] > 0.999, "the fill goes from one tone to the other: {fills:?}");
	}

	#[gpui_kit::test]
	fn an_on_off_mark_fades_between_its_three_forms_a_tenth_a_frame_at_most(cx: &mut TestAppContext) {
		let (view, cx) = first_drawn(cx, false, TickMark::Empty);
		for tick in [TickMark::Checked, TickMark::Mixed, TickMark::Empty] {
			let drawn = frames(&view, cx, |marks| marks.tick = tick, |marks| marks.mark_drawn);
			for (name, shares, goes_to) in [("check", drawn.iter().map(|d| d.0).collect::<Vec<_>>(), tick == TickMark::Checked), ("line", drawn.iter().map(|d| d.1).collect(), tick == TickMark::Mixed)] {
				let (steepest, one_way) = steepest(&shares);
				assert!(one_way && steepest <= 0.1 + 1e-4, "to {tick:?}: the {name} moves {steepest} in a frame: {shares:?}");
				assert!((shares[30] - if goes_to { 1. } else { 0. }).abs() < 1e-4, "to {tick:?}: the {name} ends at {}", shares[30]);
			}
		}
	}

	#[gpui_kit::test]
	fn when_a_pick_moves_the_old_check_is_gone_at_once_and_the_new_one_fades_in(cx: &mut TestAppContext) {
		let (view, cx) = first_drawn(cx, false, TickMark::Empty);
		let picks = frames(&view, cx, |marks| marks.pick = 1, |marks| marks.picks);
		assert!(picks[0] == (1., 0.), "the first row is picked and the second is not: {:?}", picks[0]);
		assert!(picks[1..].iter().all(|(old, _)| *old == 0.), "the row that lost the pick still shows a check: {picks:?}");
		let new: Vec<f32> = picks.iter().map(|(_, new)| *new).collect();
		let (steepest_new, one_way) = steepest(&new);
		assert!(one_way && steepest_new <= 0.1 + 1e-4 && (new[30] - 1.).abs() < 1e-4, "the new check moves {steepest_new} in a frame: {new:?}");
	}

	#[gpui_kit::test]
	fn a_mark_at_rest_asks_for_no_frames(cx: &mut TestAppContext) {
		let (view, cx) = first_drawn(cx, false, TickMark::Empty);
		frames(&view, cx, |marks| {
			marks.checked = true;
			marks.tick = TickMark::Checked;
		}, |_| ());
		// The frames asked for before now are not this draw's.
		cx.update(|window, cx| window.simulate_next_frame(cx));
		draw(cx);
		let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
		assert_eq!(asked, 0, "marks at rest asked for {asked} frames");
	}
}
