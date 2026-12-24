//! Every scroll the app makes by itself: no other file moves a view. The chat's view glides to its
//! growing end while it follows a reply: a spring chases the end, so new lines and blocks slide in
//! from below in one continuous motion that never restarts on a new line and never overshoots.
//! While letters still show behind the words laid out, it chases the caret instead, so the view
//! never shows room the letters have not reached. Any other scroll the app makes glides on the Zen
//! spring (`Glide`), or, for content that is replaced, is at its place at once (`place`). While the
//! learner reads, the chat and the open file also keep what they read in its place (`ReadingPlace`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::{App, Pixels, ScrollHandle, Window, point, px};

use super::spring::{Channel, Spring, ZEN};
use crate::derive::lesson_dock::{Marked, scroll_target};

/// One swing in 0.55 s, critically damped, as the lab picked: the view speeds up and slows down
/// over about half a second, by under 2 points a frame at 120 frames a second for a check card 232
/// points tall.
const FOLLOW: Spring = Spring { response: 0.55, damping: 1. };
/// Closer than this to the end, in points, and slower than twenty times this a second, the glide
/// is over.
const REST: f64 = 0.05;
/// For this long after the follow first places the view, the view jumps to the end: a page opens
/// at rest, and what lays out a moment after it shows (a formula, a late strip) is part of opening.
const OPENING: Duration = Duration::from_secs(1);
/// A view this near its end, in points, is at its end.
pub(crate) const AT_END: Pixels = px(8.);
/// Room under the caret's line while letters show, in points: one line.
const UNDER_CARET: f64 = 28.;

/// The glide's state: the view's place and speed, where it placed the view last, in points down
/// from the column's top, whether the last draw placed it there (so a view above it now was moved
/// by something else), the column's width then, and when it first placed the view, from which its
/// spring counts time. The spring is exact, so a late frame lands where steady frames would.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Follow {
	view: Channel,
	placed: f64,
	held: bool,
	width: Option<Pixels>,
	opened: Option<Instant>,
}

impl Default for Follow {
	fn default() -> Self {
		Self { view: Channel::at(0., REST, 0.), placed: 0., held: false, width: None, opened: None }
	}
}

impl Follow {
	/// Moves `handle`'s view toward the end the last layout found, from where the view is, at
	/// `now`, or while a caret was painted at `caret_foot` in the window, toward one line under it,
	/// never back up. A room `shutting` points tall under the column gives its height back to the
	/// view, so the view aims where that end will be once it has shut, never above where it is. The
	/// view is there at once under `reduced` motion, while the page opens (`OPENING`), when the
	/// column has a new width (its words rewrapped, which is nothing new to read), and when it is a
	/// screen or more away. Gives whether the glide still moves, so the caller asks for the next
	/// frame.
	pub(crate) fn toward_end(&mut self, handle: &ScrollHandle, caret_foot: Option<Pixels>, shutting: Pixels, reduced: bool, now: Instant) -> bool {
		let end = f64::from(handle.max_offset().y);
		let at = -f64::from(handle.offset().y);
		let bounds = handle.bounds();
		let view = bounds.size;
		let aim = caret_foot.map_or(end, |foot| (f64::from(foot - bounds.top()) + at + UNDER_CARET - f64::from(view.height)).clamp(at.min(end), end));
		let aim = (aim - f64::from(shutting)).max(at.min(aim));
		let rewrapped = self.width.replace(view.width) != Some(view.width);
		let since = now.saturating_duration_since(*self.opened.get_or_insert(now));
		if reduced || since < OPENING || rewrapped || aim - at >= f64::from(view.height) {
			if aim < end {
				handle.set_offset(point(handle.offset().x, px(-aim as f32)));
			} else {
				handle.scroll_to_bottom();
			}
			// The view is placed now, so a view above it next draw was moved by something else.
			*self = Self { view: Channel::at(aim, REST, 0.), placed: aim, width: self.width, opened: self.opened, ..Self::default() };
			return false;
		}
		let clock = since.as_secs_f64();
		// The glide starts from where the view is: at rest, or moved since the last frame by
		// something else (a page opened, the end shrinking under it).
		if !self.view.moving() || (self.placed - at).abs() > 0.5 {
			self.view = Channel::at(at, REST, clock);
		}
		self.view.to(aim, Some(FOLLOW), clock);
		self.placed = self.view.advance(clock);
		handle.set_offset(point(handle.offset().x, px(-self.placed as f32)));
		self.view.moving()
	}

	/// Whether the last draw placed the view, and from now on that it did not: the view is let go
	/// until a draw places it again.
	pub(crate) fn let_go(&mut self) -> bool {
		std::mem::replace(&mut self.held, false)
	}

	/// Whether this draw placed the view, so the next draw can tell a view moved since.
	pub(crate) fn hold(&mut self, held: bool) {
		self.held = held;
	}

	/// Where the glide placed the view last, down from the column's top; the last layout holds it
	/// no lower than the column's end.
	pub(crate) fn placed(&self, handle: &ScrollHandle) -> Pixels {
		px(self.placed as f32).min(handle.max_offset().y)
	}
}

/// A glide is taken a 120 Hz frame before the draw that takes it, so that draw already shows the
/// view on its way: it was asked before it.
const FRAME: f64 = 1. / 120.;
/// Within this many points of where a glide put the view, the view is still where it put it: the
/// round trip through the handle moves it far less, and any other move more, even the first frame of
/// a newer glide on the same view, which moves it a hundredth of the way to a place a line or more
/// off.
const HELD: f64 = 0.05;

/// A scroll the app makes by itself: Find showing a found place, a cited page in the Document
/// panel, the page asked for in the open file, a row of a menu, Search or Move lesson walked out of
/// sight, a space's page and the sidebar's lists going back to their top as a switch slides their
/// words, the chat going back to an answer or pinning a new check to its top, and the Plan tab
/// going back to its top for a new problem. The view glides there on the Zen spring from where it
/// is, and a new place asked on the way is taken at the speed the view has, so it never snaps.
/// Under Reduce Motion the view is there at once, and
/// a place a screen or more away is reached from a screen short of it, where the view is put at
/// once, so the glide is never longer than a screen's. (The chat's follow differs: a screen or more
/// from its end, it puts the view at the end at once.) The draw of what holds the view moves it
/// (`drive`), before the draw builds what the view shows, and asks for frames only while it moves.
/// A scroll by anything else on the way (the learner's wheel or trackpad, the scrollbar, another
/// scroll) takes the view over at once. Clones are the same glide.
#[derive(Clone, Default)]
pub(crate) struct Glide(Rc<Cell<Gliding>>);

#[derive(Clone, Copy, Default)]
struct Gliding {
	/// Where it was last sent, in points down from the view's top, until a draw takes it.
	asked: Option<f64>,
	/// Where it was last turned, taken as `asked` is only while the view is where it put it.
	turned: Option<f64>,
	/// The view on its way, while it glides, on a clock that counts from `origin`.
	view: Option<Channel>,
	/// Where it put the view last, so a view moved since by something else is let go.
	placed: f64,
	origin: Option<Instant>,
}

impl Glide {
	/// Sends the view to `y` points down from its top; the next draw that drives it starts the glide.
	pub(crate) fn to(&self, y: Pixels) {
		let mut glide = self.0.get();
		glide.asked = Some(f64::from(y));
		self.0.set(glide);
	}

	/// Sends `handle`'s view to its child `at`, a page, or to what is `marked` on it
	/// (`scroll_target`), where the last draw laid that out; whether it had.
	pub(crate) fn to_item(&self, handle: &ScrollHandle, at: usize, marked: Option<Marked>) -> bool {
		let Some(item) = handle.bounds_for_item(at) else { return false };
		let view = handle.bounds();
		let target = scroll_target(f32::from(item.top() - view.top()), f32::from(item.size.height), marked, f32::from(view.size.height), f32::from(handle.max_offset().y));
		self.to(px(target));
		true
	}

	/// Sends the view it moved to `y` instead, as the place it is sent to moves, if nothing else has
	/// moved `handle`'s view since it put it there; whether it will. The next draw that drives it
	/// looks again, so a turn asked just before the learner's wheel never pulls the view back.
	pub(crate) fn turn(&self, handle: &ScrollHandle, y: Pixels) -> bool {
		if !self.holds(handle) {
			return false;
		}
		let mut glide = self.0.get();
		glide.turned = Some(f64::from(y));
		self.0.set(glide);
		true
	}

	/// Whether `handle`'s view is where this glide put it, so nothing else has moved it since.
	pub(crate) fn holds(&self, handle: &ScrollHandle) -> bool {
		(-f64::from(handle.offset().y) - self.0.get().placed).abs() <= HELD
	}

	/// Ends the glide where the view is, for a move that takes the view over, such as the chat's
	/// follow once the chat follows its end again.
	pub(crate) fn stop(&self) {
		self.0.set(Gliding { asked: None, turned: None, view: None, ..self.0.get() });
	}

	/// Whether it is sent somewhere or still on its way there.
	pub(crate) fn gliding(&self) -> bool {
		let glide = self.0.get();
		glide.asked.is_some() || glide.view.is_some()
	}

	/// Where `handle`'s view comes to rest: where it is sent, else where it is.
	pub(crate) fn resting(&self, handle: &ScrollHandle) -> Pixels {
		let glide = self.0.get();
		glide.asked.or_else(|| glide.view.map(|view| view.target())).map_or(-handle.offset().y, |y| px(y as f32))
	}

	/// Moves `handle`'s view on its way, in a draw before the view lays out, and asks for the next
	/// frame while it still moves.
	pub(crate) fn drive(&self, handle: &ScrollHandle, window: &mut Window, cx: &App) {
		let mut glide = self.0.get();
		if glide.asked.is_none() && glide.turned.is_none() && glide.view.is_none() {
			return;
		}
		let now = cx.background_executor().now();
		let clock = now.saturating_duration_since(*glide.origin.get_or_insert(now)).as_secs_f64();
		let at = -f64::from(handle.offset().y);
		let still = self.holds(handle);
		let held = glide.view.is_some() && still;
		let turned = glide.turned.take().filter(|_| still);
		if let Some(asked) = glide.asked.take().or(turned) {
			let to = asked.clamp(0., f64::from(handle.max_offset().y));
			let screen = f64::from(handle.bounds().size.height);
			if cx.reduce_motion() {
				place(handle, px(to as f32));
				self.0.set(Gliding { view: None, placed: to, ..glide });
				return;
			}
			let start = if (to - at).abs() >= screen {
				Some(to - screen.copysign(to - at))
			} else {
				(!held).then_some(at)
			};
			glide.view = match (start, glide.view) {
				// On its way, it turns to the new place at the speed it has.
				(None, Some(mut view)) => {
					view.to(to, Some(ZEN), clock);
					Some(view)
				}
				(start, _) => {
					let mut view = Channel::at(start.unwrap_or(at), REST, clock - FRAME);
					view.to(to, Some(ZEN), clock - FRAME);
					Some(view)
				}
			};
		} else if !held {
			self.0.set(Gliding { view: None, ..glide });
			return;
		}
		if let Some(view) = &mut glide.view {
			glide.placed = view.advance(clock);
			handle.set_offset(point(handle.offset().x, px(-glide.placed as f32)));
			if view.moving() {
				window.request_animation_frame();
			} else {
				glide.view = None;
			}
		}
		self.0.set(glide);
	}
}

/// Puts `handle`'s view `y` points down from its top at once: for a view whose content is replaced
/// (a new list, another file), which opens at rest as a page does.
pub(crate) fn place(handle: &ScrollHandle, y: Pixels) {
	handle.set_offset(point(handle.offset().x, -y));
}

/// Puts `handle`'s view at the top of its child `index` at once, as the view next lays out: for a
/// view that opens now on a place it has not laid out yet.
pub(crate) fn place_at_item(handle: &ScrollHandle, index: usize) {
	handle.scroll_to_top_of_item(index);
}

/// Where a view `height` tall and scrolled down by `scrolled` goes so that what lies from `top` to
/// `bottom` in it is whole in sight, or `None` where it already is.
pub(crate) fn in_sight((top, bottom): (Pixels, Pixels), scrolled: Pixels, height: Pixels) -> Option<Pixels> {
	if top < scrolled {
		Some(top)
	} else if bottom > scrolled + height {
		Some(bottom - height)
	} else {
		None
	}
}

/// Keeps what the learner reads where it stands as the blocks above it change height: a block that
/// comes near the view is built for the first time in place of a guess at its height, a new width
/// rewraps every block, and a page of the open file comes or goes. The block is held inside the
/// layout that finds the new heights, so no frame shows the text away from its place.
#[derive(Default)]
pub(crate) struct ReadingPlace {
	/// The block each of the view's children showed in the last draw, or none for a gap.
	drawn: RefCell<Vec<Option<usize>>>,
	/// The view's offset as the last draw laid it out.
	laid: Cell<Pixels>,
	/// Whether the learner's wheel or trackpad has moved the view since that draw.
	wheeled: Cell<bool>,
}

impl ReadingPlace {
	/// Notes that the learner's wheel or trackpad moved the view since the last draw.
	pub(crate) fn wheeled(&self) {
		self.wheeled.set(true);
	}

	/// Notes where a draw laid `handle`'s view out.
	pub(crate) fn laid(&self, handle: &ScrollHandle) {
		self.laid.set(handle.offset().y);
	}

	/// Whether `handle`'s view stands elsewhere than the last draw laid it out.
	pub(crate) fn moved(&self, handle: &ScrollHandle) -> bool {
		handle.offset().y != self.laid.get()
	}

	/// Whether the last draw's children showed the same `blocks`, so its layout holds their places.
	pub(crate) fn drew(&self, blocks: &[Option<usize>]) -> bool {
		self.drawn.borrow().as_slice() == blocks
	}

	/// Holds the first block in `handle`'s view that this draw builds too, for a draw whose children
	/// show `blocks`, while the view is `free`: nothing else is placing it. A view moved by anything
	/// but the wheel, such as a dragged scrollbar, stays where that put it.
	pub(crate) fn keep(&self, handle: &ScrollHandle, blocks: Vec<Option<usize>>, free: bool) {
		let offset = handle.offset().y;
		let to_read = self.wheeled.take() || !self.moved(handle);
		let before = self.drawn.replace(blocks);
		if !free || !to_read {
			return;
		}
		let (view, now) = (handle.bounds(), self.drawn.borrow());
		let held = before.iter().enumerate().find_map(|(at, block)| {
			let was = block.and_then(|_| handle.bounds_for_item(at))?;
			let in_view = was.bottom() + offset > view.top() && was.top() + offset < view.bottom();
			in_view.then(|| now.iter().position(|new| new == block)).flatten().map(|at| (at, was))
		});
		if let Some((at, was)) = held {
			handle.hold_item(at, was);
		}
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use std::time::Duration;

	use gpui_kit::prelude::*;
	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{AnyWindowHandle, Context, HeadlessAppContext, ScrollDelta, ScrollHandle, TestSupportExt as _, Window, div, point, px, size};

	use super::{FRAME, Glide, REST, ZEN};
	use crate::headless;
	use crate::motion::spring::Channel;

	const ROWS: usize = 40;
	const ROW: f32 = 50.;
	/// The view's height: a screen.
	const SCREEN: f32 = 400.;

	/// A column of rows in a view a screen tall, moved by its glides in each draw, in order.
	struct Column {
		scroll: ScrollHandle,
		glides: Vec<Glide>,
	}

	impl Render for Column {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			for glide in &self.glides {
				glide.drive(&self.scroll, window, cx);
			}
			let rows = (0..ROWS).map(|row| div().flex_none().h(px(ROW)).child(format!("Row {row}")));
			div().id("column").size_full().overflow_y_scroll().track_scroll(&self.scroll).children(rows).test_support()
		}
	}

	fn open(cx: &mut HeadlessAppContext, glides: usize) -> (AnyWindowHandle, ScrollHandle, Vec<Glide>) {
		let (scroll, glides) = (ScrollHandle::new(), (0..glides).map(|_| Glide::default()).collect::<Vec<_>>());
		let column = Column { scroll: scroll.clone(), glides: glides.clone() };
		let (window, _) = headless::open(cx, size(px(320.), px(SCREEN)), move |_, cx| cx.new(|_| column));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		(window, scroll, glides)
	}

	/// One 120 Hz frame: the clock moves a frame, the frames asked for are given, and the window draws.
	fn next_frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
		cx.background_executor.advance_clock(Duration::from_micros(8_333));
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| {
			window.simulate_next_frame(cx);
			window.render_frame(cx);
		})
		.unwrap();
	}

	/// How many frames the window has asked for since the last one was given.
	fn asked(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> u64 {
		cx.update(|cx| headless::frame_flags(window, cx)).1
	}

	/// The view's place, in points down from its top.
	fn down(scroll: &ScrollHandle) -> f32 {
		-f32::from(scroll.offset().y)
	}

	/// Plays frames until the window asks for none, at most a second's, giving the view's place
	/// after each.
	fn play(cx: &mut HeadlessAppContext, window: AnyWindowHandle, scroll: &ScrollHandle) -> Vec<f32> {
		let mut places = Vec::new();
		for _ in 0..120 {
			next_frame(cx, window);
			places.push(down(scroll));
			if asked(cx, window) == 0 {
				break;
			}
		}
		places
	}

	/// The most the Zen spring moves in one 120 Hz frame on a way `distance` long from rest.
	fn most_a_frame(distance: f64) -> f32 {
		let mut spring = Channel::at(0., REST, 0.);
		spring.to(distance, Some(ZEN), 0.);
		let mut last = 0.;
		let mut most: f64 = 0.;
		for frame in 1..=120 {
			let now = spring.advance(f64::from(frame) * FRAME);
			most = most.max((now - last).abs());
			last = now;
		}
		most as f32
	}

	fn steps(from: f32, places: &[f32]) -> Vec<f32> {
		std::iter::once(from).chain(places.iter().copied()).collect::<Vec<_>>().windows(2).map(|pair| pair[1] - pair[0]).collect()
	}

	#[test]
	fn a_glide_moves_as_the_zen_spring_does_and_rests_at_its_place() {
		let mut cx = headless::context();
		let (window, scroll, glides) = open(&mut cx, 1);
		glides[0].to(px(300.));
		let places = play(&mut cx, window, &scroll);
		let steps = steps(0., &places);
		assert!(steps[0] > 0.5, "the first frame after the ask did not move: {places:?}");
		assert!(steps.iter().all(|step| *step >= 0.), "the view turned back: {places:?}");
		let most = most_a_frame(300.);
		assert!(steps.iter().all(|step| *step <= most + 0.5), "a frame moved more than the spring's {most}: {steps:?}");
		assert!(places.iter().all(|place| *place <= 300.), "the view passed its place: {places:?}");
		assert_eq!(places.last().copied(), Some(300.), "the view did not rest at its place: {places:?}");
		assert!(places.len() <= 72, "the glide took {} frames", places.len());
		assert_eq!(asked(&mut cx, window), 0, "the view asks for frames at rest");
	}

	#[test]
	fn under_reduce_motion_a_glide_is_there_at_once() {
		let mut cx = headless::context();
		cx.update(|cx| cx.set_reduce_motion(true));
		let (window, scroll, glides) = open(&mut cx, 1);
		glides[0].to(px(300.));
		next_frame(&mut cx, window);
		assert_eq!(down(&scroll), 300.);
		assert_eq!(asked(&mut cx, window), 0, "the view asks for frames under Reduce Motion");
	}

	#[test]
	fn a_place_a_screen_or_more_away_glides_in_from_a_screen_short_of_it() {
		let mut cx = headless::context();
		let (window, scroll, glides) = open(&mut cx, 1);
		glides[0].to(px(1500.));
		let places = play(&mut cx, window, &scroll);
		assert!((1100. ..1110.).contains(&places[0]), "the first frame is not a screen short of the place: {places:?}");
		let most = most_a_frame(f64::from(SCREEN));
		assert!(steps(places[0], &places[1..]).iter().all(|step| (0. ..=most + 0.5).contains(step)), "the last screen did not glide on the spring: {places:?}");
		assert_eq!(places.last().copied(), Some(1500.));
		// And back up, from below.
		glides[0].to(px(0.));
		let places = play(&mut cx, window, &scroll);
		assert!((390. ..400.).contains(&places[0]), "going up, the first frame is not a screen under the top: {places:?}");
		assert_eq!(places.last().copied(), Some(0.));
	}

	#[test]
	fn a_scroll_by_the_learner_on_the_way_takes_over_at_once() {
		let mut cx = headless::context();
		let (window, scroll, glides) = open(&mut cx, 1);
		glides[0].to(px(350.));
		for _ in 0..4 {
			next_frame(&mut cx, window);
		}
		let on_the_way = down(&scroll);
		assert!(on_the_way > 20. && on_the_way < 330., "the glide is not on its way: {on_the_way}");
		cx.update_window(window, |_, window, cx| window.scroll("column", ScrollDelta::Pixels(point(px(0.), px(20.))), cx)).unwrap();
		let left = down(&scroll);
		assert!((left - (on_the_way - 20.)).abs() < 1., "the wheel did not move the view: {on_the_way} to {left}");
		let places = play(&mut cx, window, &scroll);
		assert!(places.iter().all(|place| (place - left).abs() < 0.01), "the glide pulled the view back from the learner: {places:?}");
		assert_eq!(asked(&mut cx, window), 0, "the view asks for frames once the learner took it");
	}

	#[test]
	fn a_new_place_on_the_way_is_taken_at_the_speed_the_view_has() {
		let mut cx = headless::context();
		let (window, scroll, glides) = open(&mut cx, 1);
		glides[0].to(px(300.));
		let mut places = Vec::new();
		for _ in 0..6 {
			next_frame(&mut cx, window);
			places.push(down(&scroll));
		}
		glides[0].to(px(100.));
		places.extend(play(&mut cx, window, &scroll));
		let steps = steps(0., &places);
		let most = most_a_frame(300.);
		assert!(steps.iter().all(|step| step.abs() <= most + 0.5), "the view snapped on the new place: {steps:?}");
		// It goes on down a little at the speed it had, then turns back, never jumping.
		assert!(steps[6] > 0., "the view stopped dead on the new place: {places:?}");
		assert_eq!(places.last().copied(), Some(100.));
	}

	#[test]
	fn the_newest_of_two_glides_on_one_view_wins_whichever_draws_first() {
		for newest_first in [false, true] {
			let mut cx = headless::context();
			let (window, scroll, glides) = open(&mut cx, 2);
			let (older, newer) = if newest_first { (&glides[1], &glides[0]) } else { (&glides[0], &glides[1]) };
			older.to(px(350.));
			for _ in 0..4 {
				next_frame(&mut cx, window);
			}
			newer.to(px(60.));
			let places = play(&mut cx, window, &scroll);
			assert_eq!(places.last().copied(), Some(60.), "the older glide won (newest drawn first: {newest_first}): {places:?}");
			assert_eq!(asked(&mut cx, window), 0);
		}
	}
}
