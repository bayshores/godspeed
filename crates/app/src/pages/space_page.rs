//! What the space page keeps between frames for its motion: where its layout is on the way between
//! side by side and one column, its two parts' heights, and the words a tab switch slides from.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::{App, SharedString};

use crate::derive::space_page::{SpaceWords, down_of, stacked_at, up_of};
use crate::kit::space_page::Measured;
use crate::look::ActiveLook as _;
use crate::motion::seconds_since;
use crate::motion::spring::{Channel, ZEN};
use crate::motion::words::{Layer, Pace, WordsChange};

/// Closer than this share of the way, the layout is at rest.
const REST: f64 = 0.001;

pub(crate) struct SpaceMotion {
	/// The moment its springs count their seconds from.
	epoch: Instant,
	stacked: Option<Channel>,
	/// How far the file pane at the window's right is open, 0 to 1.
	pane: Option<Channel>,
	/// Where the open file stands, from beside the page (0) to over the whole page (1).
	cover: Option<Channel>,
	/// The space whose file pane was closed: the pane leaves first, then its file closes.
	closing_pane: Option<SharedString>,
	/// The space whose words were drawn last, its tab's place in the bar, and its words.
	words: Option<(SharedString, usize, WordsChange<Rc<SpaceWords>>)>,
	/// The next space drawn came by a tab switch from another space's page, so its words slide.
	slide: bool,
	/// Whether the page drawn last was an empty space's, which stands in one column.
	empty: Option<bool>,
	/// A tab switch just arrived, and is not yet told whether it crosses into or out of one column.
	switched: bool,
	/// The tab switch under way goes between an empty space and another whose layout is the other
	/// one, so its layout moves with its words.
	crossing: bool,
	/// The width the page lays out at while a tab switch slides its words (`laid_width`), and
	/// whether one just began.
	laid: Option<Laid>,
	begun: bool,
	pub(crate) measured: Measured,
	/// The room the sidebar beside the page has yet to take, or give back, before it rests: the
	/// window sets it each frame, so the layout heads at once for the room the page will have.
	pub(crate) sidebar_to_come: f32,
}

impl SpaceMotion {
	pub(crate) fn new(cx: &App) -> SpaceMotion {
		// Before its first layout the page is about as tall as the approved one.
		SpaceMotion { epoch: cx.background_executor().now(), stacked: None, pane: None, cover: None, closing_pane: None, words: None, slide: false, empty: None, switched: false, crossing: false, laid: None, begun: false, measured: Rc::new(Cell::new((172., 210., 0., 172.))), sidebar_to_come: 0. }
	}

	fn now(&self, cx: &App) -> f64 {
		seconds_since(self.epoch, cx)
	}

	/// The page arrives: from another space's page its words slide in. Its layout and its file pane
	/// start where they rest, so nothing of the page drawn before travels on.
	pub(crate) fn arrive(&mut self, slide: bool) {
		(self.slide, self.switched, self.crossing) = (slide, slide, false);
		(self.stacked, self.pane, self.cover) = (None, None, None);
	}

	/// Where the open file stands, from beside the page (0) to over it (1), when the page is
	/// `beside` or not, and whether it still travels.
	pub(crate) fn cover(&mut self, beside: bool, cx: &App) -> (f32, bool) {
		let now = self.now(cx);
		spring_to(&mut self.cover, if beside { 0. } else { 1. }, now, cx)
	}

	/// Where the layout is for a page `width` wide, `empty` or not, from side by side (0) to one
	/// column (1), whether it still travels, and whether the tab switch under way goes between an
	/// empty space and another whose layout is the other one, the space left's in its room `room_w`
	/// wide now: its layout then moves with its words (`with_the_words`). Call it before `words`,
	/// which paces such a switch.
	pub(crate) fn stacked(&mut self, width: f32, room_w: f32, empty: bool, cx: &App) -> (f32, bool, bool) {
		let now = self.now(cx);
		let grow = cx.look().tokens.text_grow();
		let target = stacked_at(width, empty, grow);
		let was = self.empty.replace(empty);
		if std::mem::take(&mut self.switched) {
			// The space left rested in its room as the switch began, the sidebar where it stood then
			// and no file open, as the switch shuts it at once.
			self.crossing = was.is_some_and(|was| stacked_at(room_w, was, grow) != target);
			self.begun = true;
		}
		let (at, moving) = spring_to(&mut self.stacked, target, now, cx);
		(at, moving, self.crossing)
	}

	/// How far a switch that carries the layout between one column and side by side has gone: as far
	/// as its parts, `stacked` of the way to one column, have gone sideways toward where they end.
	pub(crate) fn crossed(&self, stacked: f32) -> f32 {
		let sideways = stacked.powi(4);
		if self.empty == Some(true) { sideways } else { 1. - sideways }
	}

	/// The width the page lays out at, against its room's right edge, in a room `width` wide now and
	/// `rest_w` once the sidebar rests. While a switch slides the words, `gone` of the way (by its
	/// words, or by `crossed` while it carries the layout across), the width goes from the one it had
	/// as the switch began to the one at rest as far as the switch has gone, so the sidebar coming
	/// or going at its own pace moves no part on a curve of its own, and no part turns back or bends
	/// its way. Once both rest it is the room's width again.
	pub(crate) fn laid_width(&mut self, width: f32, rest_w: f32, gone: Option<f32>) -> f32 {
		if std::mem::take(&mut self.begun)
			&& let Some(gone) = gone
		{
			let from = self.laid.map_or(width, |laid| laid.now);
			self.laid = Some(Laid { from, gone, now: from, words_to: self.measured.get().3 });
		}
		let Some(laid) = &mut self.laid else { return width };
		if gone.is_none() && (width - rest_w).abs() < 0.5 {
			self.laid = None;
			return width;
		}
		let gone = gone.unwrap_or(1.);
		let to_go = if laid.gone < 1. { ((1. - gone) / (1. - laid.gone)).clamp(0., 1.) } else { 0. };
		laid.now = rest_w + (laid.from - rest_w) * to_go;
		laid.now
	}

	/// The height of the words that stand in one column while a switch carries the layout across:
	/// the empty space's, as it rests in one column. Into one column they are the words come; out of
	/// it, the words gone, as tall as they were when the switch began.
	pub(crate) fn column_words_to(&self) -> f32 {
		match self.laid {
			Some(laid) if self.empty != Some(true) => laid.words_to,
			_ => self.measured.get().3,
		}
	}

	/// How far the file pane is open, 0 to 1, whether it still moves, and the space whose file
	/// closes now that its pane has left.
	pub(crate) fn pane(&mut self, open: bool, cx: &App) -> (f32, bool, Option<SharedString>) {
		if !open {
			self.closing_pane = None;
		}
		let now = self.now(cx);
		let (at, moving) = spring_to(&mut self.pane, if open && self.closing_pane.is_none() { 1. } else { 0. }, now, cx);
		(at, moving, self.closing_pane.clone().filter(|_| !moving))
	}

	/// Starts the file pane of `space` leaving; its file closes once it has left.
	pub(crate) fn close_pane(&mut self, space: SharedString) {
		self.closing_pane = Some(space);
	}

	/// Whether the pane is leaving.
	pub(crate) fn pane_closing(&self) -> bool {
		self.closing_pane.is_some()
	}

	/// The space whose file pane was leaving, which stops: a file opens in it again, or the page is
	/// left and the file closes at once.
	pub(crate) fn take_closing_pane(&mut self) -> Option<SharedString> {
		self.closing_pane.take()
	}

	/// The pace of a words change: a switch that moves the layout between one column and side by
	/// side changes its words as the layout's parts go down or up, so the layout travels the way a
	/// resize takes, at the look's restack pace, and never jumps sideways.
	fn pace(&self, cx: &App) -> Pace {
		let restack = cx.look().moves.restack;
		match (self.crossing, self.empty) {
			(true, Some(true)) => Pace::Along(restack, into_column),
			(true, _) => Pace::Along(restack, out_of_column),
			(false, _) => Pace::Zen,
		}
	}

	/// The page shows no words, as while its space is not read: words a switch brings next come in.
	pub(crate) fn no_words(&mut self) {
		self.words = None;
	}

	/// The words to draw for `space`, whose tab is `tab`th in the bar, and whether they still
	/// move. Another space's words drawn last slide out if the page came by a tab switch.
	pub(crate) fn words(&mut self, space: &SharedString, tab: usize, words: Rc<SpaceWords>, cx: &App) -> (Vec<Layer<Rc<SpaceWords>>>, bool) {
		let (now, pace) = (self.now(cx), self.pace(cx));
		match &mut self.words {
			Some((shown, _, change)) if shown == space => change.renew(words),
			// Words the same as those shown hold still, whoever's they are.
			Some((shown, at, change)) if **change.words() == *words => {
				change.renew(words);
				(*shown, *at) = (space.clone(), tab);
			}
			Some((shown, at, change)) if self.slide => {
				let way = if tab >= *at { 1. } else { -1. };
				let back = words.clone();
				change.go(words, way, (cx.reduce_motion(), pace), now, move |left| **left == *back);
				(*shown, *at) = (space.clone(), tab);
			}
			// After a page that showed none, as one that could not be read, they come in.
			None if self.slide => self.words = Some((space.clone(), tab, WordsChange::coming(words, 1., (cx.reduce_motion(), pace), now))),
			_ => self.words = Some((space.clone(), tab, WordsChange::settled(words))),
		}
		let change = self.words.as_ref().map(|(_, _, change)| change);
		(change.map(|change| change.layers(now)).unwrap_or_default(), change.is_some_and(|change| change.moving(now)))
	}
}

/// The width a page laid out at as a switch began carrying its layout across, how far sideways its
/// parts had gone then, the width it lays out at now, and the height its words came to then.
#[derive(Clone, Copy)]
struct Laid {
	from: f32,
	gone: f32,
	now: f32,
	words_to: f32,
}

/// A switch into one column, `along` of the layout's way: the words change as the parts go down,
/// which they do early on it (`derive::space_page::down_of`), so the panel's parts that come and
/// go with the words close up as the parts under them travel.
fn into_column(along: f64) -> f64 {
	down_of(along)
}

/// A switch out of one column: the parts go apart sideways first, then the words change as they
/// go up.
fn out_of_column(along: f64) -> f64 {
	up_of(1. - along)
}

/// `slot` sent to `target` on the Zen spring, there at once under Reduce Motion or on its first
/// frame; where it is now and whether it still moves.
fn spring_to(slot: &mut Option<Channel>, target: f32, now: f64, cx: &App) -> (f32, bool) {
	let channel = slot.get_or_insert_with(|| Channel::at(f64::from(target), REST, now));
	channel.to(f64::from(target), (!cx.reduce_motion()).then_some(ZEN), now);
	(channel.advance(now) as f32, channel.moving())
}
