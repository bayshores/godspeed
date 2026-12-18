//! What the space page keeps between frames for its motion: where its layout is on the way between
//! side by side and one column, its two parts' heights, and the words a tab switch slides from.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::{App, SharedString};

use crate::derive::space_page::{SpaceWords, stacked_at};
use crate::kit::space_page::Measured;
use crate::look::ActiveLook as _;
use crate::motion::seconds_since;
use crate::motion::spring::{Channel, ZEN};
use crate::motion::words::{Layer, WordsChange};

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
	/// The tab switch under way goes between an empty space and another, so its layout moves with
	/// its words.
	crossing: bool,
	pub(crate) measured: Measured,
}

impl SpaceMotion {
	pub(crate) fn new(cx: &App) -> SpaceMotion {
		// Before its first layout the page is about as tall as the approved one.
		SpaceMotion { epoch: cx.background_executor().now(), stacked: None, pane: None, cover: None, closing_pane: None, words: None, slide: false, empty: None, switched: false, crossing: false, measured: Rc::new(Cell::new((172., 210., 0., 172.))) }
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
	/// empty space and another: its layout then moves with its words (`with_the_words`).
	pub(crate) fn stacked(&mut self, width: f32, empty: bool, cx: &App) -> (f32, bool, bool) {
		let now = self.now(cx);
		let crossed = self.empty.replace(empty).is_some_and(|was| was != empty);
		if std::mem::take(&mut self.switched) {
			self.crossing = crossed;
		}
		let (at, moving) = spring_to(&mut self.stacked, stacked_at(width, empty, cx.look().tokens.text_grow()), now, cx);
		(at, moving, self.crossing)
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

	/// The words to draw for `space`, whose tab is `tab`th in the bar, and whether they still
	/// move. Another space's words drawn last slide out if the page came by a tab switch.
	pub(crate) fn words(&mut self, space: &SharedString, tab: usize, words: Rc<SpaceWords>, cx: &App) -> (Vec<Layer<Rc<SpaceWords>>>, bool) {
		let now = self.now(cx);
		match &mut self.words {
			Some((shown, _, change)) if shown == space => change.renew(words),
			Some((shown, at, change)) if self.slide => {
				let way = if tab >= *at { 1. } else { -1. };
				change.go(words, way, cx.reduce_motion(), now);
				(*shown, *at) = (space.clone(), tab);
			}
			_ => self.words = Some((space.clone(), tab, WordsChange::settled(words))),
		}
		let change = self.words.as_ref().map(|(_, _, change)| change);
		(change.map(|change| change.layers(now)).unwrap_or_default(), change.is_some_and(|change| change.moving(now)))
	}
}

/// `slot` sent to `target` on the Zen spring, there at once under Reduce Motion or on its first
/// frame; where it is now and whether it still moves.
fn spring_to(slot: &mut Option<Channel>, target: f32, now: f64, cx: &App) -> (f32, bool) {
	let channel = slot.get_or_insert_with(|| Channel::at(f64::from(target), REST, now));
	channel.to(f64::from(target), (!cx.reduce_motion()).then_some(ZEN), now);
	(channel.advance(now) as f32, channel.moving())
}
