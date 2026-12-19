//! Animated slots for the Graph's foot row: action keys fade and close their room when Find opens
//! (and return when it closes), Find grows out of its key into its field and shrinks back, and
//! Counts glides to its new width as matches or the view change.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Pixels, TestSupportExt as _, Window, div, px};

use crate::derive::graph_foot::PART_GAP;
use crate::kit::clipping;
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::motion::spring::{Channel, ZEN};
use crate::motion::{self, FADE_BACK, SlotDraw, Travel};

/// Closer than this share, a part's room is open or shut.
const REST: f64 = 0.001;
/// Closer than this, in points, a resizing part is at its width.
const GROWN: f64 = 0.5;

/// One part requested for the foot row this frame.
pub(super) struct FootPart {
	pub(super) key: &'static str,
	pub(super) line: usize,
	pub(super) width: f32,
	pub(super) shown: bool,
	/// For a part that grows into a wider form (Find): whether it is in its wider form now.
	pub(super) grown: Option<bool>,
	pub(super) draw: SlotDraw,
}

/// A part that grows into a wider form: whether it is in it, and while it shrinks back, the wider
/// form it draws until it is back and when it set out.
struct Grows {
	grown: bool,
	shrinking: Option<(SlotDraw, Moment)>,
}

struct Slot {
	target_width: f32,
	width: Channel,
	room: Channel,
	coming: bool,
	tone_from: f32,
	turned: Moment,
	grows: Option<Grows>,
	/// Narrower previous drawer kept while a non-growing slot (Counts) widens so text is never clipped mid-word.
	prior: Option<(f32, SlotDraw)>,
	draw: SlotDraw,
}

impl Slot {
	fn new(part: FootPart, open: bool, now: f64, cx: &App) -> Slot {
		let share = if open { 1. } else { 0. };
		Slot {
			target_width: part.width,
			width: Channel::at(f64::from(part.width), GROWN, now),
			room: Channel::at(share, REST, now),
			coming: true,
			tone_from: share as f32,
			turned: Moment::now(cx),
			grows: part.grown.map(|grown| Grows { grown, shrinking: None }),
			prior: None,
			draw: part.draw,
		}
	}

	fn take(&mut self, part: FootPart, now: f64, cx: &App) {
		match (&mut self.grows, part.grown) {
			(Some(grows), Some(grown)) => {
				if grows.grown && !grown {
					grows.shrinking = Some((self.draw.clone(), Moment::now(cx)));
				} else if grown {
					grows.shrinking = None;
				}
				grows.grown = grown;
				self.prior = None;
			}
			(grows, grown) => {
				*grows = grown.map(|grown| Grows { grown, shrinking: None });
				if grown.is_some() {
					self.width = Channel::at(f64::from(part.width), GROWN, now);
					self.prior = None;
				} else {
					let shown_w = self.width.advance(now) as f32;
					if part.width > shown_w + GROWN as f32 {
						let keep_prior = self.prior.as_ref().is_some_and(|(w, _)| *w <= shown_w + GROWN as f32);
						if !keep_prior && self.target_width <= shown_w + GROWN as f32 {
							self.prior = Some((self.target_width, self.draw.clone()));
						}
					} else {
						self.prior = None;
					}
				}
			}
		}
		self.target_width = part.width;
		self.draw = part.draw;
	}

	fn tone(&self, window: &mut Window, cx: &App) -> f32 {
		let page = cx.look().moves.page;
		let (mv, to) = if self.coming { (page.enter, 1.) } else { (page.leave, 0.) };
		let t = self.turned.at(mv, std::time::Duration::ZERO, Travel::Tone, window, cx);
		self.tone_from + (to - self.tone_from) * t
	}

	fn turn(&mut self, coming: bool, window: &mut Window, cx: &App) {
		if self.coming == coming {
			return;
		}
		self.tone_from = self.tone(window, cx);
		self.coming = coming;
		self.turned = Moment::now(cx);
	}

	/// Its width, its room's share and its tone now. On its way back a growing part keeps its width until that form has faded;
	/// under Reduce Motion it is back at once, as rooms are.
	fn step(&mut self, now: f64, window: &mut Window, cx: &App) -> (f32, f32, f32) {
		let spring = (!cx.reduce_motion()).then_some(ZEN);
		self.room.to(if self.coming { 1. } else { 0. }, spring, now);
		let room = self.room.advance(now).clamp(0., 1.) as f32;
		let holding = spring.is_some()
			&& self.grows.as_ref().and_then(|grows| grows.shrinking.as_ref()).is_some_and(|(_, since)| since.at(FADE_BACK, Duration::ZERO, Travel::Tone, window, cx) < 1.);
		if !holding {
			self.width.to(f64::from(self.target_width), spring, now);
		}
		let width = self.width.advance(now).max(0.) as f32;
		if self.room.moving() || self.width.moving() || holding {
			window.request_animation_frame();
		}
		if holding {
			return (width, room, self.tone(window, cx));
		}
		if !self.width.moving() {
			if let Some(grows) = &mut self.grows {
				grows.shrinking = None;
			}
			self.prior = None;
		} else if width >= self.target_width {
			self.prior = None;
		}
		let tone = self.tone(window, cx);
		(width, room, tone)
	}
}

struct Kept {
	epoch: Instant,
	slots: HashMap<&'static str, Slot>,
	/// False on the very first draw so parts already present start at rest.
	drawn: bool,
}

struct LineItem {
	key: &'static str,
	width: f32,
	room: f32,
	tone: f32,
	resizing: bool,
	/// Whether it is on its way back to its narrow form.
	back: bool,
}

/// Renders `parts` into `line_count` rows, keeping leaving keys on their lines while they fade out
/// and close their room, growing Find smoothly out of its key, and gliding Counts' width.
pub(super) fn render_lines(
	parts: Vec<FootPart>,
	line_count: usize,
	line_h: f32,
	key_h: Pixels,
	window: &mut Window,
	cx: &mut App,
) -> Vec<Vec<AnyElement>> {
	let state = window
		.use_keyed_state(ElementId::Name("graph:foot-slots".into()), cx, |_, cx| {
			Rc::new(RefCell::new(Kept { epoch: cx.background_executor().now(), slots: HashMap::new(), drawn: false }))
		})
		.read(cx)
		.clone();
	let mut kept = state.borrow_mut();
	let now = motion::seconds_since(kept.epoch, cx);
	let first_draw = !kept.drawn;
	kept.drawn = true;

	let mut line_items: Vec<Vec<LineItem>> = (0..line_count).map(|_| Vec::new()).collect();
	for part in parts {
		let key = part.key;
		let line = part.line;
		if part.shown {
			match kept.slots.get_mut(key) {
				Some(slot) => {
					slot.turn(true, window, cx);
					slot.take(part, now, cx);
				}
				None => {
					kept.slots.insert(key, Slot::new(part, first_draw, now, cx));
				}
			}
		} else if let Some(slot) = kept.slots.get_mut(key) {
			slot.turn(false, window, cx);
		}
		let Some(slot) = kept.slots.get_mut(key) else { continue };
		let (width, room, tone) = slot.step(now, window, cx);
		if !slot.coming && room <= REST as f32 && tone <= REST as f32 {
			kept.slots.remove(key);
			continue;
		}
		let is_shrinking = slot.grows.as_ref().is_some_and(|grows| grows.shrinking.is_some());
		let resizing = is_shrinking || (width - slot.target_width).abs() > GROWN as f32;
		// Hide entering and leaving pills before the slot clip reaches their letters.
		let room_vis = if cx.reduce_motion() || slot.grows.is_some() { 1. } else { ((room - 0.88) / 0.12).clamp(0., 1.) };
		line_items[line].push(LineItem { key, width, room, tone: tone * room_vis, resizing, back: is_shrinking });
	}

	let mv = cx.look().moves.glide;
	let mut rows: Vec<Vec<AnyElement>> = (0..line_count).map(|_| Vec::new()).collect();
	for (line, items) in line_items.into_iter().enumerate() {
		let mut before = 0_f32;
		for (at, item) in items.into_iter().enumerate() {
			let Some(slot) = kept.slots.get(item.key) else { continue };
			let gap = PART_GAP * item.room * before.min(1.);
			before += item.room;
			let closed = if at == 0 { 0. } else { PART_GAP - gap };
			let shrinking = slot.grows.as_ref().and_then(|grows| grows.shrinking.as_ref().map(|(draw, _)| draw.clone()));
			let (el, inner_w) = if let Some((prior_w, prior_draw)) = &slot.prior {
				(prior_draw(None, window, cx), Some(*prior_w))
			} else {
				let draw_width = (slot.grows.is_some() && item.resizing).then_some((item.width, item.back));
				((shrinking.as_ref().unwrap_or(&slot.draw))(draw_width, window, cx), slot.grows.is_none().then_some(slot.target_width))
			};
			let inert = !slot.coming || shrinking.is_some();
			let tile = foot_tile(item.key, el, (item.width, item.room, item.tone, closed, item.resizing, key_h), inner_w, inert);
			let y_target = line as f32 * line_h;
			let y = window.with_element_namespace(ElementId::Name(format!("graph:foot:{}", item.key).into()), |window| {
				motion::to("y", y_target, mv, Travel::Place, window, cx)
			});
			rows[line].push(div().flex_none().relative().top(px(y - y_target)).child(tile).into_any_element());
		}
	}
	rows
}

/// One foot part in its animated slot. At rest it is drawn at its full width without clipping; while
/// growing, resizing, entering or leaving, it is held at its left edge and clipped to its current
/// width, and made `inert` while leaving or shrinking.
fn foot_tile(
	key: &str,
	el: AnyElement,
	(width, room, tone, closed, resizing, key_h): (f32, f32, f32, f32, bool, Pixels),
	inner_w: Option<f32>,
	inert: bool,
) -> AnyElement {
	let inner = if inert { motion::inert(div()) } else { div() }.id(ElementId::Name(format!("graph-foot-inner:{key}").into()));
	let slot = clipping(div(), &format!("graph-foot:{key}")).flex_none().ml(px(-closed));
	if room >= 1. && tone >= 1. && !resizing {
		return slot.w(px(width)).child(inner.w_full().child(el)).test_support().into_any_element();
	}
	let inner = inner.absolute().top_0().bottom_0().left_0().flex().items_center().when_some(inner_w, |el, w| el.w(px(w)));
	slot.relative()
		.w(px(width * room))
		.h(key_h)
		.opacity(tone)
		.child(inner.child(el))
		.test_support()
		.into_any_element()
}
