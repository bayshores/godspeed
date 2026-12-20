//! The bar's form and the frames between its forms. One line must hold the page's words, the open
//! tab's whole name with its crumb, and the teacher's key reading "Needs you", which is always kept
//! room for so the bar's height never changes with what the teacher is doing; when the two switch
//! points are is `bar_lines::two_lines`. The page's words count at their width at rest, worked out
//! from their words and tiles (`page_words.rs`), so a new page's form is known on its first frame;
//! the other groups count as drawn on the frame before. The choice takes no second layout.
//!
//! Going to two lines the bar grows, and the tabs and the keys after them drop to the new line;
//! then the page's words slide right into the room the keys left, while the tabs reach left to the
//! line's start. Going back it does the same in reverse. The drop takes the move's first half and
//! the slide its second, each starting and ending gently, so each part moves along one axis at a
//! time and none crosses another. Under Reduce Motion the bar is in its new form at once.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Pixels, TestSupportExt as _, Window, div, px};

use super::housing::traffic_gutter;
use super::RIGHT_PAD;
use crate::derive::bar_lines;
use crate::derive::bar_tabs::Fill;
use crate::frame::window::drags;
use crate::kit::bar_tile::GAP;
use crate::kit::popup::{self, Bar};
use crate::kit::reg;
use crate::look::ActiveLook as _;
use crate::look::moves::{Curve, Move};
use crate::motion::{self, Travel};
use crate::pages::Place;

/// Closer than this share of the way, the bar is in its form.
const REST: f32 = 0.0001;

/// How wide the bar's groups were when last drawn: the size word, the keys that end the bar, the
/// teacher's key among them, and the window's own buttons.
#[derive(Clone, Copy, Default)]
struct Groups {
	zoom: f32,
	keys: f32,
	teacher: f32,
	window: f32,
}

/// One of the groups `Groups` measures.
#[derive(Clone, Copy)]
pub(super) enum Group {
	Zoom,
	Keys,
	Teacher,
	Window,
}

/// What the bar holds besides the groups as drawn and the tab row: the teacher's key at its widest
/// and square, and the room after the bar's last key.
pub(super) struct Beside {
	pub(super) teacher: f32,
	pub(super) square: f32,
	pub(super) end_pad: f32,
	/// The room before the tabs: the window's buttons and the sidebar's key.
	pub(super) lead: f32,
}

/// The tab row as the bar's form counts it, at rest: the least room it takes with the crumb before
/// it, what a room shows of it, and the room the crumb before it takes as drawn.
pub(super) struct Fold {
	pub(super) least: f32,
	pub(super) fill: Fill,
	pub(super) before: f32,
}

fn after(width: f32) -> f32 {
	if width > 0. { width + GAP } else { 0. }
}

impl Groups {
	/// The keys that end the bar, with the teacher's key at its widest.
	fn keys(&self, beside: &Beside) -> f32 {
		self.keys - self.teacher + beside.teacher.max(self.teacher)
	}

	/// What one line takes besides the tab row and the crumb before it, with `words` the page's words.
	fn on_one(&self, beside: &Beside, words: f32) -> f32 {
		beside.lead + GAP + GAP + after(self.zoom) + after(words) + self.keys(beside) + beside.end_pad + self.window
	}

	/// What the second of two lines takes besides the tab row and the crumb before it.
	fn on_two(&self, beside: &Beside) -> f32 {
		RIGHT_PAD + RIGHT_PAD + GAP + after(self.zoom) + self.keys(beside)
	}

	/// Whether the bar is two lines in `room` points with `words` the page's words, from whether a
	/// bar on two lines `waits` for the tabs. A page with no words of its own keeps one line.
	fn two_lines(&self, (beside, words): (&Beside, f32), fold: &Fold, waits: bool, room: f32) -> bool {
		if words <= 0. {
			return false;
		}
		let on_one = self.on_one(beside, words);
		let need = on_one + fold.least;
		let extra = (beside.teacher - beside.square).max(0.);
		let from = bar_lines::one_line_from(need, (on_one + fold.before, self.on_two(beside) + fold.before), extra, &fold.fill);
		bar_lines::two_lines(waits, (need, from), room)
	}
}

/// What the bar keeps between frames.
#[derive(Default)]
struct Kept {
	/// The groups as drawn on the frame before.
	groups: Cell<Option<Groups>>,
	/// The text size (as bits) the groups were drawn for; keys drawn at another text size are
	/// re-measured before choosing the form.
	drawn_text_size: Cell<Option<u32>>,
	/// Whether the bar is two lines, once the groups have said.
	two: Cell<Option<bool>>,
	/// The page and text size (as bits) whose two lines wait for the tabs: two lines the bar took,
	/// or kept on a page's first frame, while the page's words were at rest in their look. Two
	/// lines taken while the words travel between their looks, which they measure wider than at
	/// rest, do not wait: once the words rest the bar chooses again as one line would.
	waiting_on: RefCell<Option<(Place, u32)>>,
	/// The room the moving line keeps for the page's words beside the keys, as last drawn. Going to
	/// two lines it only closes, so words growing on the first line never narrow the tabs' room.
	words_gap: Cell<Option<f32>>,
}

/// The bar's measures this frame: the groups as drawn on the frame before, none before the first,
/// whether they were drawn at this text size, the page's words at rest, the page and text size
/// now, and whether the words are at rest in their look.
pub(super) struct Measures {
	kept: Rc<Kept>,
	last: Option<Groups>,
	fresh: bool,
	words: f32,
	page: (Place, u32),
	words_still: bool,
}

/// The groups as drawn on the frame before, for a bar drawn now on `page` with `words` the page's
/// words at rest; `text_bits` is the text size's bits, and `words_still` whether the words are at
/// rest in their look. A new window starts with no groups, so its bar takes its form as one line
/// would.
pub(super) fn measures(page: Place, (text_bits, words, words_still): (u32, f32, bool), window: &mut Window, cx: &mut App) -> Measures {
	let kept = window.use_keyed_state(ElementId::Name("top-bar:lines".into()), cx, |_, _| Rc::new(Kept::default())).read(cx).clone();
	let last = kept.groups.replace(None);
	let fresh = kept.drawn_text_size.replace(Some(text_bits)) == Some(text_bits);
	Measures { kept, last, fresh, words, page: (page, text_bits), words_still }
}

impl Measures {
	/// `group` in a box that keeps its drawn width for the next frame's choice and moves.
	fn measured(&self, group: Group, content: impl IntoElement) -> AnyElement {
		let kept = self.kept.clone();
		div()
			.flex_none()
			.child(content)
			.on_prepaint(move |bounds, _, _| {
				let mut groups = kept.groups.get().unwrap_or_default();
				let width = f32::from(bounds.size.width);
				match group {
					Group::Zoom => groups.zoom = width,
					Group::Keys => groups.keys = width,
					Group::Teacher => groups.teacher = width,
					Group::Window => groups.window = width,
				}
				kept.groups.set(Some(groups));
			})
			.into_any_element()
	}

	/// Chooses one line or two for `room` points, and sends the bar toward it. With groups drawn
	/// at another text size it keeps its form a frame, and the first form it takes is there at once.
	pub(super) fn lines(self, beside: &Beside, fold: &Fold, room: f32, window: &mut Window, cx: &mut App) -> Lines {
		let was = self.kept.two.get();
		let holding_words = self.last.filter(|_| self.fresh).is_some() && was == Some(true) && !self.words_still;
		let chosen = match self.last.filter(|_| self.fresh) {
			// While the page's words travel between their looks they measure narrower or wider than at
			// rest, so two lines hold until the words rest.
			Some(_) if holding_words => was,
			Some(groups) => {
				let waiting_on = self.kept.waiting_on.borrow().clone();
				// Two lines taken on another page or text size, or while the words traveled, are
				// chosen again as one line would.
				let waits = was == Some(true) && waiting_on.as_ref() == Some(&self.page);
				let two = groups.two_lines((beside, self.words), fold, waits, room);
				if !(two && waits) {
					*self.kept.waiting_on.borrow_mut() = (two && self.words_still).then(|| self.page.clone());
				}
				Some(two)
			}
			None => was,
		};
		self.kept.two.set(chosen);
		let two = chosen == Some(true);
		if !self.fresh || (was.is_some() && chosen != was) {
			// Whatever drew before the bar this frame read its old height, or this frame draws the
			// groups the next frame chooses from.
			motion::redraw_next_frame(window);
		}
		let end = if two { 1. } else { 0. };
		let half_move = cx.look().moves.bar_lines;
		// Straight in time over both halves; each half then eases on its own curve.
		let whole = Move { length: half_move.length * 2, curve: Curve::Linear };
		let shift: f32 = if chosen.is_some() { motion::to("top-bar:lines-move", end, whole, Travel::Place, window, cx) } else { end };
		// A bar not yet drawn has no widths to move from, so it is in its form at once.
		let settled = self.last.is_none() || (shift - end).abs() < REST;
		if settled {
			self.kept.words_gap.set(None);
		}
		let ease = motion::easing(half_move.curve);
		let half = |from: f32| ease.sample(((shift - from) * 2.).clamp(0., 1.));
		Lines { drop: half(0.), slide: half(0.5), settled, two, holding_words, measures: self }
	}
}

/// How far the bar is from one line (0) to two (1): `drop` for the tabs and the keys after them
/// moving down a line, `slide` for the words moving to the line's end and the tabs to its start.
pub(super) struct Lines {
	drop: f32,
	slide: f32,
	settled: bool,
	two: bool,
	/// Holding two lines while the page's words travel between their looks, before choosing anew.
	holding_words: bool,
	measures: Measures,
}

impl Lines {
	/// In one of its two forms, not between them.
	pub(super) fn settled(&self) -> bool {
		self.settled
	}

	/// Two lines, or on the way to them.
	pub(super) fn two(&self) -> bool {
		self.two
	}

	/// The room the bar leaves the tab row and the crumb before it in `room` points, in the form it
	/// chose this frame, from the groups drawn on the frame before; none before the first, at
	/// another text size, or while two lines hold until the page's words rest.
	pub(super) fn nav_room(&self, beside: &Beside, room: f32) -> Option<f32> {
		let groups = self.measures.last.filter(|_| self.measures.fresh && !self.holding_words)?;
		Some(room - if self.two { groups.on_two(beside) } else { groups.on_one(beside, self.measures.words) })
	}

	/// While the bar moves between its forms: whether to two lines, and how far the words have slid
	/// toward that form.
	pub(super) fn slid(&self) -> Option<(bool, f32)> {
		(!self.settled).then_some((self.two, if self.two { self.slide } else { 1. - self.slide }))
	}

	pub(super) fn measured(&self, group: Group, content: impl IntoElement) -> AnyElement {
		self.measures.measured(group, content)
	}
}

/// The bar's parts for the frames between its forms, with the words' width as drawn.
pub(super) struct Parts {
	pub(super) nav: AnyElement,
	pub(super) zoom: Option<AnyElement>,
	pub(super) words: Option<AnyElement>,
	pub(super) words_width: f32,
	pub(super) keys: AnyElement,
	pub(super) window_buttons: Option<AnyElement>,
	pub(super) lead: f32,
}

/// The bar between its forms: the words on the first line, kept beside the keys' place by the
/// share not yet slid; the tabs, the size word and the keys on a line that drops from the first to
/// the second, its ends moving from the one-line places to the two-line ones as the words slide.
/// The keys keep room for the words as they are drawn, so words that come and go on the way take
/// it as they grow and shrink; going to two lines that room only closes, so the tabs' never narrows.
pub(super) fn between(lines: &Lines, parts: Parts, (row_h, narrow_h): (Pixels, Pixels), end_pad: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let groups = lines.measures.last.unwrap_or_default();
	let words_now = parts.words_width;
	let (drop, unslid) = (lines.drop, 1. - lines.slide);
	// One line ends before the window's buttons; the second line runs to the bar's end.
	let one_line_end = groups.window + f32::from(end_pad);
	let lead = parts.lead;
	let start = RIGHT_PAD + (lead + GAP - RIGHT_PAD) * unslid;
	let end = RIGHT_PAD + (one_line_end - RIGHT_PAD) * unslid;
	// The margins sit outside the measured boxes, so they are not measured as the groups' widths.
	let words = parts.words.map(|words| div().flex_none().mr(px(after(groups.keys) * unslid)).child(words));
	let zoom = parts.zoom.map(|zoom| lines.measured(Group::Zoom, zoom));
	// Moving back to one line, cap the gap at the words' resting width so a shrinking word (Find
	// closing from a wide query) never crushes the tab row while it finishes shrinking on line 1.
	let gap_words = if lines.two { words_now } else { words_now.min(lines.measures.words) };
	let words_gap = after(gap_words) * unslid;
	let words_gap = lines.measures.kept.words_gap.get().filter(|_| lines.two).map_or(words_gap, |was| words_gap.min(was));
	lines.measures.kept.words_gap.set(Some(words_gap));
	let keys = div().flex_none().ml(px(words_gap)).child(lines.measured(Group::Keys, parts.keys));
	let window_buttons = parts.window_buttons.map(|buttons| lines.measured(Group::Window, buttons));
	let first = h_flex()
		.absolute()
		.top_0()
		.left_0()
		.w_full()
		.h(row_h)
		.items_center()
		.child(drags(h_flex()).flex_1().min_w_0().h_full().pr(end_pad).items_center().child(traffic_gutter(lead, cx)).child(div().flex_1().min_w(px(GAP)).h_full()).children(words))
		.children(window_buttons);
	let second = drags(h_flex())
		.absolute()
		.top(row_h * drop)
		.left_0()
		.w_full()
		.h(row_h)
		.pl(px(start))
		.pr(px(end))
		.gap(px(GAP))
		.items_center()
		.child(parts.nav)
		.children(zoom)
		.child(keys);
	let span = popup::bar_span(Bar::Top, window, cx);
	div()
		.id(reg(Bar::Top.name()))
		.relative()
		.w_full()
		.h(row_h + (narrow_h - row_h) * drop)
		.flex_none()
		.child(second)
		.child(first)
		.on_prepaint(move |bounds, _, _| span.set(Some((bounds.top(), bounds.bottom()))))
		.test_support()
		.into_any_element()
}
