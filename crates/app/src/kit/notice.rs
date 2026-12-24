//! Notices: a line that rises centered at the window's foot, with an optional space color square and
//! one key (Undo, Try again, Settings), leaves by itself after a few seconds with the window in
//! front, stacks cleanly when several arrive, and always reads out by its words (never an icon alone). The one corner card
//! stands in the window's bottom right corner, as far in from the right edge as from the foot,
//! whole or as its title (`kit/corner_card.rs`); where a centered notice would reach it, the
//! notices stack over it there, and they glide between the two places as a card comes, grows,
//! shrinks or goes. Controls fixed at the window's foot tell how far up they reach (`keep_clear`),
//! and the notices stand above them. A notice and the corner card come in with the look's pop move
//! (fading in while rising) and leave with its leave; under reduced motion both only fade, in their
//! place, and the next corner card fades in over the one leaving.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Div, Global, Hsla, Pixels, SharedString, Task, TestSupportExt as _, Window, anchored, deferred, div, point, px};

use super::corner_card::{self, Drawn, Stand};
use super::keys;
use super::marks::square;
use super::pixel;
use super::popup::OnAction;
use super::reg;
use super::words::{Role, Words};
use crate::derive::corner_card::notices_over_the_card;
use crate::look::ActiveLook as _;
use crate::look::tokens::Tokens;
use crate::motion::{self, Travel};
use crate::motion::moment::Moment;

type OnDismiss = Rc<dyn Fn(u64, &mut App)>;

/// How long a notice stays, with the window in front, before leaving by itself.
pub(crate) const NOTICE_FOR: Duration = Duration::from_secs(6);
/// Drawn over the page and under dialogs (10) and pop-ups (100).
const LAYER: usize = 5;
/// Room kept between the stack, or the corner card, and the window's bottom and side edges.
pub(crate) const MARGIN: f32 = 16.;
/// Room above and below a notice's key, which makes the pill as tall as the corner card's title row.
pub(crate) const PILL_PAD_Y: f32 = 6.;
/// Room between two notices, and between the notices and the card under them.
pub(crate) const GAP: f32 = 8.;

/// How far up from the window's foot the controls fixed there reach, as last drawn; 0 with none.
#[derive(Default)]
struct FixedFoot(f32);

impl Global for FixedFoot {}

/// Keeps the notices above controls fixed at the window's foot, drawn at `bounds`: their part's
/// `on_prepaint`. The place counts as on a page at 100%: on a magnified one the foot moves with
/// the page, and the learner can move it from under a notice.
pub(crate) fn keep_clear(bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
	let reach = f32::from(window.viewport_size().height - bounds.top());
	let foot = cx.default_global::<FixedFoot>();
	foot.0 = foot.0.max(reach);
}

/// What a caller hands `NoticeStack::push` to raise a notice.
pub(crate) struct NoticeSpec {
	pub(crate) space_color: Option<usize>,
	pub(crate) words: SharedString,
	pub(crate) error: bool,
	pub(crate) key: Option<NoticeKey>,
}

/// The one key a notice may carry. Pressing it closes the notice and then runs `act`.
#[derive(Clone)]
pub(crate) struct NoticeKey {
	pub(crate) label: SharedString,
	pub(crate) act: OnAction,
}

struct Entry {
	id: u64,
	space_color: Option<usize>,
	words: SharedString,
	error: bool,
	key: Option<NoticeKey>,
	pop: Pop,
	_timer: Task<()>,
}

/// When a thing that pops in came, and when it began to leave.
#[derive(Clone, Copy)]
pub(crate) struct Pop {
	came: Moment,
	leaving: Option<Moment>,
}

impl Pop {
	/// Coming in from now.
	pub(crate) fn now(cx: &App) -> Self {
		Self { came: Moment::now(cx), leaving: None }
	}

	/// Starts its leave; a second call does nothing.
	pub(crate) fn leave(&mut self, cx: &App) {
		self.leaving.get_or_insert_with(|| Moment::now(cx));
	}

	/// Whether its leave has begun.
	pub(crate) fn leaving(&self) -> bool {
		self.leaving.is_some()
	}

	/// Whether its leave has finished.
	pub(crate) fn gone(&self, window: &mut Window, cx: &App) -> bool {
		self.leaving.is_some_and(|leaving| leaving.at(cx.look().moves.pop.leave, Duration::ZERO, Travel::Tone, window, cx) >= 1.)
	}

	/// Its opacity at this frame, and how far below its place it stands. Under reduced motion it
	/// only fades, in its place.
	fn at(&self, window: &mut Window, cx: &App) -> (f32, Pixels) {
		let pop = cx.look().moves.pop;
		let came = self.came.at(pop.enter, Duration::ZERO, Travel::Tone, window, cx);
		let left = self.leaving.map_or(0., |leaving| leaving.at(pop.leave, Duration::ZERO, Travel::Tone, window, cx));
		if cx.reduce_motion() {
			return (came * (1. - left), px(0.));
		}
		let near = self.came.at(pop.enter, Duration::ZERO, Travel::Place, window, cx);
		let left_place = self.leaving.map_or(0., |leaving| leaving.at(pop.leave, Duration::ZERO, Travel::Place, window, cx));
		(came * (1. - left), pop.travel * (1. - near + left_place))
	}
}

/// A corner card drawn at this frame: how far through its pop it is, how it stands, what pressing its
/// title does while it rests as its title, and what a press outside it does while it is open.
pub(crate) struct SpotCard {
	pub(crate) card: Drawn,
	pub(crate) pop: Pop,
	pub(crate) stand: Stand,
	pub(crate) on_open: Option<OnAction>,
	pub(crate) on_close: Option<OnAction>,
}

/// What stands in the corner at this frame: the card that shows, and the one leaving the corner.
/// Under reduced motion the two are up together while one fades into the other.
pub(crate) struct Corner {
	pub(crate) shown: Option<SpotCard>,
	pub(crate) leaving: Option<SpotCard>,
	/// Whether pages keep room under the corner: while a card shows, or one leaves for a next.
	pub(crate) keeps_room: bool,
	/// How tall the card stands at this frame, with the room under it: what the notices stack over.
	pub(crate) stands: f32,
}

/// The notices currently on screen or leaving, stacked at the window's foot.
#[derive(Default)]
pub(crate) struct NoticeStack {
	next_id: u64,
	entries: Vec<Entry>,
	/// How far up from the window's foot the notices stood over the corner card last frame, so they
	/// wait there while it leaves.
	over_at: Option<f32>,
}

impl NoticeStack {
	/// The words of the notices on screen or leaving.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn words(&self) -> Vec<SharedString> {
		self.entries.iter().map(|entry| entry.words.clone()).collect()
	}

	/// Adds a notice to the stack with an auto-leave timer built from its assigned id.
	pub(crate) fn push(&mut self, spec: NoticeSpec, make_timer: impl FnOnce(u64) -> Task<()>, cx: &App) -> u64 {
		self.next_id += 1;
		let id = self.next_id;
		self.entries.push(Entry {
			id,
			space_color: spec.space_color,
			words: spec.words,
			error: spec.error,
			key: spec.key,
			pop: Pop::now(cx),
			_timer: make_timer(id),
		});
		id
	}

	/// Gives every notice still up its whole time again, with a timer built from its id.
	pub(crate) fn restart(&mut self, make_timer: impl Fn(u64) -> Task<()>) {
		for entry in self.entries.iter_mut().filter(|entry| !entry.pop.leaving()) {
			entry._timer = make_timer(entry.id);
		}
	}

	/// Whether notice `id` is on screen and not leaving.
	pub(crate) fn up(&self, id: u64) -> bool {
		self.entries.iter().any(|entry| entry.id == id && !entry.pop.leaving())
	}

	/// Starts the leave of notice `id`; a second call does nothing.
	pub(crate) fn leave(&mut self, id: u64, cx: &App) {
		if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
			entry.pop.leave(cx);
		}
	}

	/// Drops notices whose leave has finished.
	fn prune(&mut self, window: &mut Window, cx: &App) {
		self.entries.retain(|entry| !entry.pop.gone(window, cx));
	}

	/// Draws the corner card in the window's bottom right corner and the notices that leave by
	/// themselves centered at the window's foot, above the controls fixed there, or stacked over the
	/// card in the corner where they would reach it, or nothing while there are neither. The corner holds to the window's corner as
	/// it is resized, and the card never moves for a notice. A card that leaves takes no press, and one
	/// fading out under the next lies under it, from the same corner. Notices already up glide to their
	/// new place as the card comes, grows or shrinks, and wait over a card leaving for good until it is
	/// gone; notices that come while it leaves come in at the foot.
	pub(crate) fn draw_with_card(&mut self, corner: Corner, dismiss: impl Fn(u64, &mut App) + 'static, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
		self.prune(window, cx);
		// The page is drawn after this, so its foot is as the last frame left it.
		let foot = std::mem::take(cx.default_global::<FixedFoot>()).0;
		if corner.shown.is_none() && corner.leaving.is_none() && self.entries.is_empty() {
			return None;
		}
		let dismiss: OnDismiss = Rc::new(dismiss);
		let room = window.viewport_size();
		let tokens = &cx.look().tokens;
		let max_w = (room.width - px(MARGIN * 2.)).max(px(200.)).min(px(tokens.widen(560.)));
		let card_w = tokens.card.width;
		let reaches = notices_over_the_card(f32::from(room.width), f32::from(max_w), f32::from(card_w), MARGIN, GAP);
		self.over_at = match (self.entries.is_empty() || !reaches, corner.keeps_room, corner.leaving.is_some()) {
			(true, _, _) | (false, false, false) => None,
			(false, true, _) => (corner.stands > 0.).then_some(corner.stands + GAP).or(self.over_at),
			(false, false, true) => self.over_at,
		};
		let notices = (!self.entries.is_empty()).then(|| {
			let glide = cx.look().moves.glide;
			let over = motion::to("notices-over", if self.over_at.is_some() { 1. } else { 0. }, glide, Travel::Place, window, cx);
			let rest = if foot > 0. { foot + GAP } else { MARGIN };
			let bottom = motion::to("notices-bottom", self.over_at.map_or(rest, |over| over.max(rest)), glide, Travel::Place, window, cx);
			let rows = self.entries.iter().map(|entry| slid(draw_entry(entry, max_w, &dismiss, window, cx), over));
			let stack = v_flex().id(reg("notices")).gap(px(GAP)).children(rows).test_support();
			let placed = slid(stack.into_any_element(), over).absolute().left_0().right_0().bottom(px(bottom)).pr(px(MARGIN * over));
			placed.on_prepaint(move |_, window, cx| {
				if cx.default_global::<FixedFoot>().0 != foot {
					motion::redraw_next_frame(window);
				}
			})
		});
		let over_the_next = corner.shown.is_some();
		let shown = corner.shown.map(|card| spot_card("corner-card", card, window, cx));
		let leaving = corner.leaving.map(|card| {
			let held = spot_card("corner-card-leaving", card, window, cx);
			if over_the_next { div().absolute().right_0().bottom_0().child(held).into_any_element() } else { held }
		});
		let slot = (shown.is_some() || leaving.is_some()).then(|| {
			let spot = div().relative().children(leaving).children(shown);
			div().id(reg("corner-slot")).absolute().right(px(MARGIN)).bottom(px(MARGIN)).child(spot).test_support()
		});
		let host = div().relative().w(room.width).h(room.height).children(slot).children(notices);
		Some(deferred(anchored().position(point(px(0.), px(0.))).child(host)).with_priority(LAYER).into_any_element())
	}
}

/// `child` in a row as wide as what holds it: centered at `over` 0, at the row's right end at 1, and
/// on the way between.
fn slid(child: AnyElement, over: f32) -> Div {
	h_flex().w_full().child(div().flex_grow(1.)).child(child).child(div().flex_grow(1. - over))
}

/// A corner card in its holder named `name`, rising and fading with its pop, standing as its stand
/// says, closing when pressed outside while it is open, and taking no press while it leaves. Nothing
/// under it takes a press either.
fn spot_card(name: &str, SpotCard { card, pop, stand, on_open, on_close }: SpotCard, window: &mut Window, cx: &App) -> AnyElement {
	let (opacity, rise) = pop.at(window, cx);
	let no_press = pop.leaving().then(|| div().absolute().inset_0().occlude());
	let face = corner_card::face(card, stand, on_open.filter(|_| !pop.leaving()), cx.reduce_motion(), cx);
	v_flex()
		.id(reg(name))
		.relative()
		.top(rise)
		.opacity(opacity)
		.occlude()
		.child(face)
		.children(no_press)
		.when_some(on_close.filter(|_| !pop.leaving()), |holder, on_close| holder.on_mouse_down_out(move |_, window, cx| on_close(window, cx)))
		.test_support()
		.into_any_element()
}

/// A notice's words: an error's red made only as light as the menu's glass needs for its floor, as a
/// menu's danger row's, so it reads on every background, wash and darkness.
pub(crate) fn words_color(error: bool, tokens: &Tokens) -> Hsla {
	if error { tokens.error_ink() } else { tokens.bar.ink }
}

fn draw_entry(entry: &Entry, max_w: Pixels, dismiss: &OnDismiss, window: &mut Window, cx: &mut App) -> AnyElement {
	let (opacity, rise) = entry.pop.at(window, cx);
	let tokens = &cx.look().tokens;
	let look = &tokens.notice;
	let id = entry.id;
	let word_color = words_color(entry.error, tokens);
	let mark = entry.space_color.map(|color| square(color, cx).size(look.square));
	let words = div().flex_shrink_1().min_w_0().child(Words::new(entry.words.clone(), Role::Body, word_color).named("notice", &format!("words-{id}")).wraps());
	let key = entry.key.clone().map(|NoticeKey { label, act }| {
		let dismiss = dismiss.clone();
		let leaving = entry.pop.leaving();
		let mut key = keys::Key::new(super::ctl("notice", &format!("key-{id}")), keys::KeyKind::Tile)
			.h(tokens.size.key)
			.px(px(10.))
			.child(Words::new(label, Role::Key, tokens.bar.ink).named("notice", &format!("key-{id}")));
		if !leaving {
			key = key.on_click(move |_, window, cx| {
				dismiss(id, cx);
				act(window, cx);
			});
		}
		key
	});
	let close = {
		let dismiss = dismiss.clone();
		let leaving = entry.pop.leaving();
		let mut key = keys::close("notice", &format!("close-{id}"), cx);
		if !leaving {
			key = key.on_click(move |_, _, cx| dismiss(id, cx));
		}
		key
	};
	let card = h_flex()
		.id(reg(&format!("notice:{id}")))
		.relative()
		.top(rise)
		.min_h(look.height)
		.max_w(max_w)
		.px(px(14.))
		.py(px(PILL_PAD_Y))
		.gap(px(10.))
		.items_center()
		.rounded(look.radius)
		.opacity(opacity)
		.child(pixel::popup_backdrop(look.fill, cx))
		.children(mark)
		.child(words)
		.children(key)
		.child(close)
		.test_support();
	if entry.pop.leaving() { card.into_any_element() } else { card.occlude().into_any_element() }
}
