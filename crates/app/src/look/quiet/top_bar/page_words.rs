//! The page's own words in the top bar, the column toggles among them, as one group. A word that two
//! pages both have keeps its place in the group and glides with it; a word only one page has fades
//! in (160 ms) or out (110 ms) in its place while its room opens or closes on the Zen spring, the
//! spring the bar's tiles travel on, so the words before it glide aside and none covers another.
//! While the bar moves between its forms the rooms open and close with the words' slide instead, so
//! each word moves one way, and a word on its way out keeps its place until its room has closed. A
//! word on its way is cut to its room and shows no letters until its room is nearly open, Find
//! included, so no half word shows; one on its way out takes no click. Under Reduce Motion the rooms
//! are there at once and the words still fade, briefly. A word that grows into a wider one, as Find
//! into its field, travels to its new width on the Zen spring, its inside held at its start and cut
//! at its end, the way the teacher's key grows into "Needs you" (`grow.rs`); shrinking back, it
//! draws the wider word, which takes no click, until it is back, and keeps its width while that
//! word fades out (`FADE_BACK`), so no letter of it is cut while it shows. The bar's form counts the
//! words at their width at rest (`BarWord::width`), so it knows a new page's form on that page's
//! first frame.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::bar_tabs::riding_out;
use crate::kit::bar_tile::GAP;
use crate::kit::clipping;
use crate::look::ActiveLook as _;
use crate::look::moves::{Curve, Move};
use crate::motion::moment::Moment;
use crate::motion::spring::{Channel, ZEN};
use crate::motion::{self, Travel};

/// Closer than this share of its room, a word's room is open or shut.
const REST: f64 = 0.001;
/// Closer than this, in points, a growing word is at its width.
const GROWN: f64 = 0.5;

/// How long a growing word on its way back keeps its width while its wider form fades out where it
/// stands: even, so no frame at 120 a second changes it by more than a tenth. Under Reduce Motion
/// it is back at once.
pub(in crate::look::quiet) const FADE_BACK: Move = Move::ms(90, Curve::Linear);

/// How a word is drawn: given, while it grows or shrinks, its width on screen and whether it is on
/// its way back, and nothing at rest.
type WordDraw = Rc<dyn Fn(Option<(f32, bool)>, &mut Window, &mut App) -> AnyElement>;

/// One of a page's own words in the top bar: its key, which the same word keeps on every page, its
/// width at rest, and how it is drawn.
pub(in crate::look::quiet) struct BarWord {
	key: SharedString,
	width: f32,
	draw: WordDraw,
	/// For a word that grows: whether it is in its wider form.
	grown: Option<bool>,
}

impl BarWord {
	/// The word keyed `key` (its control's page and thing, `"head:find"`), `width` wide at rest.
	pub(in crate::look::quiet) fn new(key: &str, width: f32, draw: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) -> BarWord {
		BarWord { key: key.into(), width, draw: Rc::new(move |_, window, cx| draw(window, cx)), grown: None }
	}

	/// A word keyed `key` that grows into a wider form (`grown`) and back; `draw` receives its
	/// width on screen while it travels, and whether it is on its way back (`None` at rest), so its
	/// rounded box and inner padding stay whole instead of being clipped mid-letter, and it can fade
	/// out before it shrinks.
	pub(in crate::look::quiet) fn growing(
		key: &str,
		width: f32,
		grown: bool,
		draw: impl Fn(Option<(f32, bool)>, &mut Window, &mut App) -> AnyElement + 'static,
	) -> BarWord {
		BarWord { key: key.into(), width, draw: Rc::new(draw), grown: Some(grown) }
	}
}

/// A growing word's width as drawn, whether it is in its wider form, and while it shrinks back, the
/// wider form it draws until it is back and when it set out.
struct Grows {
	width: Channel,
	grown: bool,
	shrinking: Option<(WordDraw, Moment)>,
	/// Its width when it began to grow with the words' slide, and how far they had slid then.
	held: Option<(f32, f32)>,
}

/// Where a word's room was when it began to follow the words' slide, how far they had slid then,
/// and which way the bar and the word were going; a change of either starts it again from there.
#[derive(Clone, Copy)]
struct Held {
	share: f32,
	slid: f32,
	way: (bool, bool),
}

/// A word in the group, as it shows or leaves.
struct Slot {
	width: f32,
	draw: WordDraw,
	/// Whether it shows or is on its way in, rather than out.
	coming: bool,
	/// How much of its room it takes.
	room: Channel,
	/// Where its room was when it began to follow the words' slide, while it does.
	held: Option<Held>,
	/// Its tone when it last turned, and when that was.
	tone_from: f32,
	turned: Moment,
	grows: Option<Grows>,
}

impl Slot {
	fn new(word: BarWord, open: bool, now: f64, cx: &App) -> Slot {
		let share = if open { 1. } else { 0. };
		let grows = word.grown.map(|grown| Grows { width: Channel::at(f64::from(word.width), GROWN, now), grown, shrinking: None, held: None });
		Slot { width: word.width, draw: word.draw, coming: true, room: Channel::at(share, REST, now), held: None, tone_from: share as f32, turned: Moment::now(cx), grows }
	}

	/// Takes this frame's `word`: a growing word that leaves its wider form keeps drawing it.
	fn take(&mut self, word: BarWord, now: f64, cx: &App) {
		match (&mut self.grows, word.grown) {
			(Some(grows), Some(grown)) => {
				if grows.grown && !grown {
					grows.shrinking = Some((self.draw.clone(), Moment::now(cx)));
				} else if grown {
					grows.shrinking = None;
				}
				grows.grown = grown;
			}
			(grows, grown) => *grows = grown.map(|grown| Grows { width: Channel::at(f64::from(word.width), GROWN, now), grown, shrinking: None, held: None }),
		}
		self.width = word.width;
		self.draw = word.draw;
	}

	/// Its width now: a growing word's on its way, any other's at rest. While the bar moves to two
	/// lines (`slid`) a word grows with the words' slide, as a word's room opens, so it waits while
	/// the tabs drop and never grows over them.
	fn shown(&mut self, now: f64, slid: Option<(bool, f32)>, window: &mut Window, cx: &App) -> f32 {
		let Some(grows) = &mut self.grows else { return self.width };
		let at = grows.width.advance(now) as f32;
		if let Some((true, slid)) = slid
			&& (grows.held.is_some() || (at - self.width).abs() > GROWN as f32)
		{
			let (from, from_slid) = *grows.held.get_or_insert((at, slid));
			let left = 1. - from_slid;
			let width = if left <= 0. { self.width } else { from + (self.width - from) * ((slid - from_slid) / left).clamp(0., 1.) };
			grows.width = Channel::at(f64::from(width), GROWN, now);
			return width;
		}
		grows.held = None;
		let spring = (!cx.reduce_motion()).then_some(ZEN);
		// On its way back it keeps its width until its wider form has faded; under Reduce Motion it
		// is back at once, as rooms are.
		if let Some((_, since)) = &grows.shrinking
			&& spring.is_some()
			&& since.at(FADE_BACK, Duration::ZERO, Travel::Tone, window, cx) < 1.
		{
			return at;
		}
		grows.width.to(f64::from(self.width), spring, now);
		let width = grows.width.advance(now) as f32;
		if grows.width.moving() {
			window.request_animation_frame();
		} else {
			grows.shrinking = None;
		}
		width
	}

	/// Sends it on its way in, or out.
	fn turn(&mut self, coming: bool, window: &mut Window, cx: &mut App) {
		if self.coming != coming {
			self.tone_from = self.tone(window, cx);
			self.coming = coming;
			self.turned = Moment::now(cx);
		}
	}

	/// Its tone now, from 0 to 1.
	fn tone(&self, window: &mut Window, cx: &mut App) -> f32 {
		let page = cx.look().moves.page;
		let (mv, to) = if self.coming { (page.enter, 1.) } else { (page.leave, 0.) };
		self.tone_from + (to - self.tone_from) * self.turned.at(mv, Duration::ZERO, Travel::Tone, window, cx)
	}

	/// Its room's share now, from 0 to 1, on its way toward open or shut: with the words' slide while
	/// the bar moves between its forms (`slid`: to two lines, and how far the words have slid), and
	/// on the spring otherwise.
	fn room(&mut self, now: f64, slid: Option<(bool, f32)>, window: &mut Window, cx: &App) -> f32 {
		let target = if self.coming { 1. } else { 0. };
		let at = self.room.advance(now).clamp(0., 1.) as f32;
		if let Some((two, slid)) = slid
			&& (self.held.is_some() || (at - target).abs() > REST as f32)
		{
			let way = (two, self.coming);
			let held = match self.held {
				Some(held) if held.way == way => held,
				_ => Held { share: at, slid, way },
			};
			self.held = Some(held);
			let left = 1. - held.slid;
			let share = if left <= 0. { target } else { held.share + (target - held.share) * ((slid - held.slid) / left).clamp(0., 1.) };
			self.room = Channel::at(f64::from(share), REST, now);
			return share;
		}
		self.held = None;
		let spring = (!cx.reduce_motion()).then_some(ZEN);
		self.room.to(f64::from(target), spring, now);
		let share = self.room.advance(now).clamp(0., 1.) as f32;
		if self.room.moving() {
			window.request_animation_frame();
		}
		share
	}
}

/// What the group keeps between frames.
struct Kept {
	/// The moment its springs count their seconds from.
	epoch: Instant,
	slots: HashMap<SharedString, Slot>,
	/// The keys in the order last drawn, those leaving among them.
	order: Vec<SharedString>,
	/// Whether the group has drawn yet: the window's first words are there at once.
	drawn: bool,
}

/// The page's words gathered for this frame: their width at rest, which the bar's form counts, and
/// what to draw once the bar knows where it is between its forms.
pub(super) struct Gathered {
	kept: Rc<RefCell<Kept>>,
	order: Vec<(SharedString, bool)>,
	pub(super) rest: f32,
}

/// The page's `words` in their order, with those the page before had and this one has not on their
/// way out.
pub(super) fn gather(words: Vec<BarWord>, window: &mut Window, cx: &mut App) -> Gathered {
	let kept = window
		.use_keyed_state(ElementId::Name("top-bar:words".into()), cx, |_, cx| Rc::new(RefCell::new(Kept { epoch: cx.background_executor().now(), slots: HashMap::new(), order: Vec::new(), drawn: false })))
		.read(cx)
		.clone();
	let keys: Vec<SharedString> = words.iter().map(|word| word.key.clone()).collect();
	let rest = words.iter().map(|word| word.width).sum::<f32>() + GAP * keys.len().saturating_sub(1) as f32;
	let order = {
		let mut kept = kept.borrow_mut();
		let now = motion::seconds_since(kept.epoch, cx);
		let order = riding_out(&kept.order, &keys);
		let open = !kept.drawn;
		kept.drawn = true;
		for word in words {
			match kept.slots.get_mut(&word.key) {
				Some(slot) => {
					slot.turn(true, window, cx);
					slot.take(word, now, cx);
				}
				None => {
					let key = word.key.clone();
					kept.slots.insert(key, Slot::new(word, open, now, cx));
				}
			}
		}
		for (key, _) in order.iter().filter(|(_, leaving)| *leaving) {
			if let Some(slot) = kept.slots.get_mut(key) {
				slot.turn(false, window, cx);
			}
		}
		order
	};
	Gathered { kept, order, rest }
}

impl Gathered {
	/// The group, none with no words, and its width as drawn, with `slid` how far the words have
	/// slid toward the bar's next form while it moves between its forms.
	pub(super) fn draw(self, slid: Option<(bool, f32)>, window: &mut Window, cx: &mut App) -> (Option<AnyElement>, f32) {
		let mut kept = self.kept.borrow_mut();
		let now = motion::seconds_since(kept.epoch, cx);
		let mut drawn: Vec<(SharedString, Shown)> = Vec::new();
		for (key, leaving) in self.order {
			let Some(slot) = kept.slots.get_mut(&key) else { continue };
			let room = slot.room(now, slid, window, cx);
			let tone = slot.tone(window, cx);
			// On its way out while the bar moves, a word stays as long as its room.
			let tone = if leaving && slot.held.is_some() { tone.max(room) } else { tone };
			if leaving && room <= 0. && tone <= 0. {
				kept.slots.remove(&key);
				continue;
			}
			let width = slot.shown(now, slid, window, cx);
			let is_shrinking = slot.grows.as_ref().is_some_and(|grows| grows.shrinking.is_some());
			let growing = is_shrinking || (width - slot.width).abs() > GROWN as f32;
			// Hide entering and leaving words before the slot clip reaches their letters, Find among
			// them: its growing is cut inside its own well, at a room already open.
			let room_vis = if cx.reduce_motion() { 1. } else { ((room - 0.88) / 0.12).clamp(0., 1.) };
			drawn.push((key, Shown { width, room, tone: tone * room_vis, closed: 0., growing }));
		}
		kept.order = drawn.iter().map(|(key, _)| key.clone()).collect();
		let (mut width, mut before) = (0_f32, 0_f32);
		let mut tiles = Vec::with_capacity(drawn.len());
		for (at, (key, shown)) in drawn.iter().enumerate() {
			let Some(slot) = kept.slots.get(key) else { continue };
			// The gap before a word opens and closes with its room, and only once a word before it takes
			// room, so a word with none, first, last or between two, leaves one gap between the others.
			let gap = GAP * shown.room * before.min(1.);
			before += shown.room;
			width += shown.width * shown.room + gap;
			let shrinking = slot.grows.as_ref().and_then(|grows| grows.shrinking.as_ref()).map(|(draw, _)| draw.clone());
			let way = shown.growing.then_some((shown.width, shrinking.is_some()));
			let word = (shrinking.as_ref().unwrap_or(&slot.draw))(way, window, cx);
			let closed = if at == 0 { 0. } else { GAP - gap };
			tiles.push(word_tile(key, word, Shown { closed, ..*shown }, !slot.coming || shrinking.is_some(), cx));
		}
		let el = (!tiles.is_empty()).then(|| h_flex().id("top-bar:words").flex_none().items_center().gap(px(GAP)).children(tiles).test_support().into_any_element());
		(el, width)
	}
}

/// How a word is drawn this frame: its `width`, the share of it its `room` takes, its `tone`,
/// `closed` points of the gap before it shut, and whether it is `growing` to a new width.
#[derive(Clone, Copy)]
struct Shown {
	width: f32,
	room: f32,
	tone: f32,
	closed: f32,
	growing: bool,
}

/// A word in its room. At rest it is drawn as it is; growing it keeps its start and is cut at its
/// end; coming or going it keeps its place at the room's end and is cut to the room. `inert`: it
/// takes no click.
fn word_tile(key: &str, word: AnyElement, shown: Shown, inert: bool, cx: &App) -> AnyElement {
	let inner = if inert { motion::inert(div()) } else { div() }.id(ElementId::Name(format!("bar-word-tile:{key}").into()));
	let slot = clipping(div(), &format!("bar-word:{key}")).flex_none().ml(px(-shown.closed));
	if shown.room >= 1. && shown.tone >= 1. && !shown.growing {
		return slot.child(inner.child(word)).test_support().into_any_element();
	}
	let inner = inner.absolute().top_0().bottom_0().flex().items_center();
	slot.relative()
		.w(px(shown.width * shown.room))
		.h(cx.look().tokens.size.bar_tile_h())
		.opacity(shown.tone)
		.child(if shown.growing { inner.left_0() } else { inner.right_0() }.child(word))
		.test_support()
		.into_any_element()
}
